//! Optional research inside the captured command's foreground lifetime.
use super::{
    interpretation, memory, research, research_assessment, research_policy, terminal_capture,
    web_query,
};
use std::io::{self, IsTerminal, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

extern "C" fn record_interrupt(_: libc::c_int) {
    INTERRUPTED.store(true, Ordering::Relaxed);
}

// The command has already exited. Cancel the supplemental stage on Ctrl+C
// without replacing the native exit status with that of the researcher.
struct InterruptGuard(libc::sigaction);

impl InterruptGuard {
    fn install() -> Option<Self> {
        // SAFETY: sigaction is a C record initialized before use. The handler
        // only writes a lock-free atomic, and no handlers are installed by the
        // command runner once the child has exited.
        unsafe {
            let mut previous = std::mem::zeroed::<libc::sigaction>();
            if libc::sigaction(libc::SIGINT, std::ptr::null(), &mut previous) != 0 {
                return None;
            }
            INTERRUPTED.store(false, Ordering::Relaxed);
            let mut action = std::mem::zeroed::<libc::sigaction>();
            action.sa_sigaction = record_interrupt as *const () as libc::sighandler_t;
            libc::sigemptyset(&mut action.sa_mask);
            if previous.sa_sigaction != libc::SIG_IGN
                && libc::sigaction(libc::SIGINT, &action, std::ptr::null_mut()) != 0
            {
                return None;
            }
            Some(Self(previous))
        }
    }
}

impl Drop for InterruptGuard {
    fn drop(&mut self) {
        // SAFETY: this record was obtained from sigaction in install().
        unsafe { libc::sigaction(libc::SIGINT, &self.0, std::ptr::null_mut()) };
    }
}

pub(super) fn is_foreground_terminal() -> bool {
    let stderr = io::stderr();
    if !(io::stdin().is_terminal() && io::stdout().is_terminal() && stderr.is_terminal()) {
        return false;
    }
    // SAFETY: stderr is an open descriptor and getpgrp takes no arguments.
    unsafe { libc::tcgetpgrp(stderr.as_raw_fd()) == libc::getpgrp() }
}

fn read_consent(message: &str, width: usize) -> Option<bool> {
    let mut tty = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK)
        .open("/dev/tty")
        .ok()?;
    let fd = tty.as_raw_fd();
    // SAFETY: tcgetattr writes this record on success.
    let canonical = unsafe {
        let mut mode = std::mem::zeroed::<libc::termios>();
        libc::tcgetattr(fd, &mut mode) == 0 && mode.c_lflag & libc::ICANON != 0
    };
    if !canonical {
        return None;
    }
    terminal_capture::human_line("  Research consent:", message, width);
    terminal_capture::line("  Type yes within 10 seconds to allow; no to decline.");
    let mut input = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: poll has one initialized descriptor and does not retain it.
    let ready = unsafe { libc::poll(&mut input, 1, 10_000) } > 0;
    if !ready || input.revents & libc::POLLIN == 0 || INTERRUPTED.load(Ordering::Relaxed) {
        return None;
    }
    let mut answer = [0_u8; 4096];
    let read = tty.read(&mut answer).ok()?;
    let line = &answer[..read];
    if !line.ends_with(b"\n") {
        return None;
    }
    match std::str::from_utf8(line).ok()?.trim() {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

fn prompt(provider: research::Provider, query: &str, width: usize) -> bool {
    let name = match provider {
        research::Provider::AskUbuntu => "Ask Ubuntu via Stack Exchange",
        research::Provider::StackOverflow => "Stack Overflow via Stack Exchange",
        research::Provider::Github => "GitHub Issues",
    };
    read_consent(&format!("Send only \"{query}\" to {name}?"), width) == Some(true)
}

// A foreground-only progress display. Never hide the cursor or emit color;
// dumb terminals get a single plain status line instead of redraws.
struct Progress {
    animated: bool,
    frame: usize,
}

impl Progress {
    fn start(width: usize) -> Self {
        let mut progress = Self {
            animated: width >= 42
                && std::env::var("TERM").is_ok_and(|term| term != "dumb" && !term.is_empty()),
            frame: 0,
        };
        if progress.animated {
            progress.tick();
        } else {
            terminal_capture::line("  Searching the web / checking cache...");
        }
        progress
    }

    fn tick(&mut self) {
        if self.animated && !INTERRUPTED.load(Ordering::Relaxed) {
            const FRAMES: &[char] = &['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
            let mut stderr = io::stderr().lock();
            let _ = write!(
                stderr,
                "\r\x1b[2K  {} Searching the web / checking cache...",
                FRAMES[self.frame % FRAMES.len()]
            );
            let _ = stderr.flush();
            self.frame = self.frame.wrapping_add(1);
        }
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        if self.animated {
            let mut stderr = io::stderr().lock();
            let _ = stderr.write_all(b"\r\x1b[2K");
            let _ = stderr.flush();
        }
    }
}

pub(super) fn with_page_progress<T: Send>(work: impl FnOnce() -> T + Send) -> Option<T> {
    if !is_foreground_terminal() {
        return None;
    }
    let _interrupt = InterruptGuard::install()?;
    let mut progress = Progress::start(80);
    let value = std::thread::scope(|scope| {
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("termsense-public-docs".into())
            .spawn_scoped(scope, move || {
                let _ = sender.send(work());
            })
            .ok()?;
        loop {
            match receiver.recv_timeout(Duration::from_millis(80)) {
                Ok(result) => return Some(result),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => progress.tick(),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return None,
            }
        }
    });
    drop(progress);
    if INTERRUPTED.load(Ordering::Relaxed) {
        terminal_capture::line("  Web research cancelled; local diagnosis retained.");
        return None;
    }
    value
}

pub(super) fn reviewed_name(query: &str) -> Option<(research::Provider, serde_json::Value)> {
    if !is_foreground_terminal() {
        return None;
    }
    let guard = InterruptGuard::install()?;
    let grant = research_policy::review_name(query, |provider, query| {
        terminal_capture::line("  Approved searches use the private research cache.");
        prompt(provider, query, terminal_capture::terminal_width())
    })?;
    if INTERRUPTED.load(Ordering::Relaxed) {
        return None;
    }
    drop(guard);
    let provider = grant.provider();
    let result = with_page_progress(|| {
        research::automatic(
            provider,
            query,
            Instant::now() + research::AUTOMATIC_TIMEOUT,
        )
    })??;
    Some((provider, result.report))
}

type Attempt<'a> = (research::Provider, &'a str, research::ResearchResult);

// The two Stack Exchange sites share a cache bucket and rate-limit scope.
// Search the selected site first, then consider the other only if the
// primary supplied no usable candidates and the shared deadline permits.
fn research_chain<'a>(
    providers: &[research::Provider],
    query: &'a str,
    deadline: Instant,
    issue: Option<&str>,
    facts: &research_assessment::LocalEvidence,
    refine: bool,
) -> Vec<Attempt<'a>> {
    let mut results = Vec::new();
    for &provider in providers {
        if INTERRUPTED.load(Ordering::Relaxed) || Instant::now() >= deadline {
            break;
        }
        if let Some(result) = research::automatic(provider, query, deadline) {
            let usable = research_assessment::synchronize(
                provider,
                query,
                issue,
                &result.report,
                facts,
                result.cached,
            )
            .is_some_and(|finding| {
                issue.is_none() || finding.kind != research_assessment::FindingKind::Lead
            });
            results.push((provider, query, result));
            if usable {
                break;
            }
        }
    }
    if refine
        && !INTERRUPTED.load(Ordering::Relaxed)
        && Instant::now() < deadline
        && !results.iter().any(|(provider, attempted_query, result)| {
            research_assessment::synchronize(
                *provider,
                attempted_query,
                issue,
                &result.report,
                facts,
                result.cached,
            )
            .is_some_and(|finding| {
                issue.is_none() || finding.kind != research_assessment::FindingKind::Lead
            })
        })
    {
        if let (Some(&provider), Some(refined)) =
            (providers.first(), web_query::refined_query(query))
        {
            if let Some(result) = research::automatic(provider, refined, deadline) {
                results.push((provider, refined, result));
            }
        }
    }
    results
}

pub(super) fn run(
    program: &str,
    text: &str,
    local: &interpretation::Report,
    width: usize,
    local_time: Option<Duration>,
    local_verification: Option<&str>,
) {
    let Some(query) = web_query::query_for_automatic(program, text, local) else {
        return;
    };
    run_query_with_context(
        query,
        local.diagnostic.as_deref(),
        width,
        local_time,
        local_verification,
        None,
    );
}

pub(super) fn run_query(
    query: &str,
    issue: Option<&str>,
    width: usize,
    local_time: Option<Duration>,
) {
    run_query_with_context(query, issue, width, local_time, None, None);
}

pub(super) fn collect_for_repair(
    query: &str,
    issue: Option<&str>,
    width: usize,
    repair_scope: &super::repair_web::Scope<'_>,
) -> super::repair_web::Assessment {
    run_query_with_context(query, issue, width, None, None, Some(repair_scope))
}

fn run_query_with_context(
    query: &str,
    issue: Option<&str>,
    width: usize,
    local_time: Option<Duration>,
    local_verification: Option<&str>,
    repair_scope: Option<&super::repair_web::Scope<'_>>,
) -> super::repair_web::Assessment {
    if !is_foreground_terminal() {
        return super::repair_web::Assessment::default();
    }
    let Some(_interrupt) = InterruptGuard::install() else {
        return super::repair_web::Assessment::default();
    };
    let Some(grant) =
        research_policy::authorize(query, |provider, query| prompt(provider, query, width))
    else {
        return super::repair_web::Assessment::default();
    };
    if INTERRUPTED.load(Ordering::Relaxed) {
        return super::repair_web::Assessment::default();
    }

    let started = Instant::now();
    let deadline = started + research::AUTOMATIC_TIMEOUT;
    let route = grant.route(query);
    let memory = memory::configured_path();
    let facts = research_assessment::LocalEvidence::collect(issue, memory.as_deref());
    let mut progress = Progress::start(width);
    // For a documented command spelling, a matching official page is enough.
    // Do not start unrelated provider requests once the spelling is verified.
    if grant.is_automatic()
        && repair_scope.is_none()
        && super::command_lookup::public_tool(query).is_some()
    {
        if let Some(result) = super::web_discovery::official(issue, query, deadline) {
            drop(progress);
            if !INTERRUPTED.load(Ordering::Relaxed) {
                terminal_capture::line(&format!("  Official documentation: {}", result.doc.url));
                if let Some(tool) = super::command_lookup::public_tool(query) {
                    terminal_capture::line(&format!("  Documented executable: {}", tool.name));
                }
                terminal_capture::line(
                    "  Web research: spelling supported by official documentation.",
                );
            }
            return super::repair_web::Assessment::default();
        }
    }
    let (results, official, general) = std::thread::scope(|scope| {
        // The final worker dropping its sender wakes the renderer immediately,
        // including when every provider returns from cache before the first frame.
        let (working, finished) = std::sync::mpsc::channel::<()>();
        let expanded = grant.is_automatic();
        let official = if expanded {
            let working = working.clone();
            std::thread::Builder::new()
                .name("termsense-official-docs".into())
                .spawn_scoped(scope, move || {
                    let _working = working;
                    super::web_discovery::official(issue, query, deadline)
                })
                .ok()
        } else {
            None
        };
        let index = if grant.allow_index {
            let working = working.clone();
            let facts = &facts;
            std::thread::Builder::new()
                .name("termsense-index".into())
                .spawn_scoped(scope, move || {
                    let _working = working;
                    super::web_search::discover(query, issue, facts, deadline)
                })
                .ok()
        } else {
            None
        };
        let general = if grant.allows_general_search() {
            let working = working.clone();
            let facts = &facts;
            std::thread::Builder::new()
                .name("termsense-general-web".into())
                .spawn_scoped(scope, move || {
                    let _working = working;
                    super::web_discovery::general(query, issue, facts, deadline)
                })
                .ok()
        } else {
            None
        };
        // Two independent transport buckets can run concurrently. Never
        // parallelize Stack Exchange sites against their shared backoff.
        let chains = if route.len() > 1 {
            vec![&route[..1], &route[1..]]
        } else {
            vec![route.as_slice()]
        };
        let mut workers = Vec::new();
        for chain in chains {
            let facts = &facts;
            let working = working.clone();
            if let Ok(worker) = std::thread::Builder::new()
                .name("termsense-research".into())
                .spawn_scoped(scope, move || {
                    let _working = working;
                    research_chain(chain, query, deadline, issue, facts, expanded)
                })
            {
                workers.push(worker);
            }
        }
        drop(working);
        while finished.recv_timeout(Duration::from_millis(80))
            == Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        {
            progress.tick();
        }
        let results = workers
            .into_iter()
            .filter_map(|worker| worker.join().ok())
            .flatten()
            .collect::<Vec<_>>();
        let official = official.and_then(|worker| worker.join().ok()).flatten();
        let mut general = general
            .and_then(|worker| worker.join().ok())
            .unwrap_or_default();
        if let Some(leads) = index.and_then(|worker| worker.join().ok()) {
            for lead in leads {
                if !general.iter().any(|other| other.url == lead.url) {
                    general.push(lead);
                }
            }
        }
        (results, official, general)
    });
    drop(progress);
    if INTERRUPTED.load(Ordering::Relaxed) {
        terminal_capture::line("  Web research cancelled; local diagnosis retained.");
        return super::repair_web::Assessment::default();
    }

    if let Some(scope) = repair_scope {
        let mut assessment = super::repair_web::Assessment {
            isolated_install_source: official
                .as_ref()
                .filter(|result| result.isolated_install)
                .map(|result| result.doc.url),
            ..Default::default()
        };
        for (provider, attempted_query, result) in &results {
            assessment.merge(research_assessment::collect_repair_evidence(
                scope,
                *provider,
                attempted_query,
                issue,
                &result.report,
                &facts,
                result.cached,
            ));
        }
        assessment.merge(super::repair_web::assess(
            scope,
            official
                .iter()
                .filter_map(|result| result.repair_page())
                .chain(general.iter().filter_map(|lead| lead.repair_page())),
        ));
        if assessment.compatible_sources.is_empty()
            && assessment.conflicting_sources.is_empty()
            && assessment.option_claims.is_empty()
        {
            // Provider APIs already supply bodies. If a relevant result needs
            // more content, only an independently granted origin is eligible.
            let mut budget = super::dynamic_fetch::PageBudget::new(deadline, 1);
            'sources: for (provider, attempted_query, result) in &results {
                for mut source in research_assessment::repair_page_sources(
                    scope,
                    *provider,
                    attempted_query,
                    issue,
                    &result.report,
                    &facts,
                    result.cached,
                ) {
                    let Ok(url) = super::dynamic_fetch::PublicPageUrl::parse(&source.location)
                    else {
                        continue;
                    };
                    let Ok(access) = super::dynamic_fetch::PageBudget::authorize(&url) else {
                        continue;
                    };
                    if let Ok(page) = budget.fetch(&access) {
                        if let Ok(body) = std::str::from_utf8(&page.body) {
                            let document = super::dynamic_reason::extract_html(body);
                            source.location = page.url;
                            assessment.merge(super::repair_web::assess(
                                scope,
                                [super::repair_web::Page {
                                    document: &document,
                                    source: &source,
                                }],
                            ));
                        }
                    }
                    break 'sources;
                }
            }
        }
        if assessment.compatible_sources.is_empty()
            && assessment.conflicting_sources.is_empty()
            && assessment.option_claims.is_empty()
            && assessment.procedures.is_empty()
            && assessment.isolated_install_source.is_none()
            && !(official.is_some() && issue.and_then(super::resolution::for_issue).is_some())
        {
            terminal_capture::line(
                if results.is_empty() && official.is_none() && general.is_empty() {
                    "  Web research: no provider returned usable public evidence."
                } else {
                    "  Web research: returned content did not establish a compatible repair."
                },
            );
        }
        if assessment.conflicting_sources.is_empty() {
            for lead in general
                .iter()
                .filter(|lead| lead.content_verified || official.is_none())
                .take(2)
            {
                if let Some(check) = lead.check {
                    terminal_capture::human_line("  Source-backed manual check:", check, width);
                }
                let kind = if lead.content_verified {
                    "Compatible webpage"
                } else {
                    "Unverified web lead"
                };
                terminal_capture::line(&format!("  {kind}: {}", lead.url));
            }
        }
        if let Some(result) = &official {
            terminal_capture::line(&format!("  Official documentation: {}", result.doc.url));
            if assessment.conflicting_sources.is_empty()
                && !super::resolution::display(issue, result.doc, width)
            {
                terminal_capture::human_line("  Documented check:", result.doc.guidance, width);
            }
        }
        if std::env::var_os("TERMSENSE_RESEARCH_TIMINGS").as_deref()
            == Some(std::ffi::OsStr::new("1"))
        {
            let live = results
                .iter()
                .filter(|(_, _, result)| {
                    !result.cached && result.report["network_used"].as_bool() == Some(true)
                })
                .count();
            let cached = results
                .iter()
                .filter(|(_, _, result)| result.cached)
                .count();
            terminal_capture::line(&format!(
                "  Repair research timing (ms) total={:.3} live_reports={live} cache_hits={cached}",
                millis(started.elapsed())
            ));
        }
        return assessment;
    }

    let sync = Instant::now();
    let findings = results
        .iter()
        .filter_map(|(provider, attempted_query, result)| {
            research_assessment::synchronize(
                *provider,
                attempted_query,
                issue,
                &result.report,
                &facts,
                result.cached,
            )
        })
        .collect();
    let finding = research_assessment::merge_findings(findings);
    // A title match alone does not help resolve an already diagnosed issue.
    // Never present such links as a successful solution search.
    let finding = finding.filter(|finding| {
        issue.is_none()
            || finding.kind == research_assessment::FindingKind::Corroborating
            || finding.kind == research_assessment::FindingKind::Conflicting
    });
    let general = if finding
        .as_ref()
        .is_some_and(|finding| finding.kind == research_assessment::FindingKind::Conflicting)
    {
        Vec::new()
    } else {
        general
    };
    let synchronization = sync.elapsed();
    if let Some(result) = &official {
        let doc = result.doc;
        terminal_capture::line(&format!("  Official documentation: {}", doc.url));
        if !finding
            .as_ref()
            .is_some_and(|finding| finding.kind == research_assessment::FindingKind::Conflicting)
        {
            if let Some(tool) = super::command_lookup::public_tool(query) {
                terminal_capture::line(&format!("  Documented executable: {}", tool.name));
            } else if !super::resolution::display(issue, doc, width) {
                terminal_capture::human_line("  Documented check:", doc.guidance, width);
            }
            if doc.verification.is_some()
                && finding.as_ref().is_some_and(|finding| {
                    finding.kind == research_assessment::FindingKind::Corroborating
                        && finding.verification == doc.verification
                })
            {
                terminal_capture::line(
                    "  Official and community evidence support the same manual check.",
                );
            }
        }
    }
    for lead in general
        .iter()
        .filter(|lead| lead.content_verified || official.is_none())
        .take(2)
    {
        if let Some(check) = lead.check {
            terminal_capture::human_line("  Source-backed manual check:", check, width);
        }
        let label = if lead.content_verified {
            "Compatible webpage:"
        } else {
            "Unverified web lead:"
        };
        terminal_capture::line(&format!("  {label} {}", lead.url));
    }
    if let Some(finding) = finding {
        if finding.kind == research_assessment::FindingKind::Corroborating {
            terminal_capture::line("  Web research: supporting evidence found.");
        } else if finding.kind == research_assessment::FindingKind::Conflicting {
            terminal_capture::line(
                "  Web research: conflicting evidence; online recommendation withheld.",
            );
        } else {
            terminal_capture::line("  Web research: unverified lead only.");
        }
        render(
            &finding,
            results.iter().all(|(_, _, result)| result.cached),
            width,
            local_verification,
        );
    } else if official.is_some() && super::command_lookup::public_tool(query).is_some() {
        terminal_capture::line("  Web research: spelling supported by official documentation.");
    } else if official.is_some() && issue.and_then(super::resolution::for_issue).is_some() {
        terminal_capture::line(
            "  Web research: relevant documentation found. Confirm the local condition first.",
        );
    } else if official.is_none() && general.is_empty() {
        terminal_capture::line(
            "  Web research: no verified solution found; follow the local diagnostic steps above.",
        );
    } else {
        terminal_capture::line("  Web research: references only; local diagnosis retained.");
    }
    if let Some(local) = local_time {
        if results.is_empty() {
            terminal_capture::line(&format!(
                "  Research timing (ms) local={:.3} online_total={:.3} findings=unavailable",
                millis(local),
                millis(started.elapsed()),
            ));
        }
        for (provider, _, result) in &results {
            terminal_capture::line(&format!(
                "  Research timing (ms) local={:.3} connection={} provider={} normalization={:.3} synchronization={:.3} online_total={:.3} cache={} site={provider:?}",
                millis(local),
                phase(result.connection),
                phase(result.response),
                millis(result.normalization),
                millis(synchronization),
                millis(started.elapsed()),
                result.cached,
            ));
        }
    }
    super::repair_web::Assessment::default()
}

fn millis(value: Duration) -> f64 {
    value.as_secs_f64() * 1000.0
}

fn phase(value: Option<Duration>) -> String {
    value.map_or_else(
        || "unmeasured".into(),
        |value| format!("{:.3}", millis(value)),
    )
}

fn render(
    finding: &research_assessment::Finding<'_>,
    cached: bool,
    width: usize,
    local_verification: Option<&str>,
) {
    use research_assessment::FindingKind;
    let heading = match finding.kind {
        FindingKind::Corroborating => {
            "A related source supports this manual check. The local cause remains unverified."
        }
        FindingKind::Conflicting => "The source does not support a compatible recommendation.",
        FindingKind::Lead => {
            "Related source. The local evidence is insufficient to recommend a repair."
        }
    };
    terminal_capture::human_line("  Research:", heading, width);
    if let Some(cause) = finding.probable_cause {
        terminal_capture::human_line("  Possible cause:", cause, width);
    }
    if let Some(step) = finding.next_step {
        terminal_capture::human_line("  Next step:", step, width);
    }
    if let Some(check) = finding.verification {
        if let Some(check) = local_verification {
            terminal_capture::line(&format!("  Diagnostic command: {check}"));
        } else {
            terminal_capture::human_line("  Diagnostic command:", check, width);
        }
    }
    if let Some(repair) = finding.manual_repair {
        terminal_capture::human_line("  Proposed repair:", repair, width);
    }
    if let Some(check) = finding.post_repair {
        terminal_capture::human_line("  After repair:", check, width);
    }
    if finding.reviewed_local {
        terminal_capture::human_line(
            "  Local memory:",
            "A related reference was reviewed locally.",
            width,
        );
    }
    for source in &finding.sources {
        terminal_capture::line(&format!(
            "  {} {source}",
            if cached { "Cached source:" } else { "Source:" }
        ));
    }
}
