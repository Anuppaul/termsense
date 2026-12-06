//! Optional research inside the captured command's foreground lifetime.
use super::{
    interpretation, memory, research, research_assessment, research_policy, terminal_capture,
    web_query,
};
use std::io::{self, IsTerminal, Read};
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

fn prompt(provider: research::Provider, query: &str, width: usize) -> bool {
    let Ok(mut tty) = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK)
        .open("/dev/tty")
    else {
        return false;
    };
    let fd = tty.as_raw_fd();
    // SAFETY: tcgetattr writes this record on success.
    let canonical = unsafe {
        let mut mode = std::mem::zeroed::<libc::termios>();
        libc::tcgetattr(fd, &mut mode) == 0 && mode.c_lflag & libc::ICANON != 0
    };
    if !canonical {
        return false;
    }
    let name = match provider {
        research::Provider::AskUbuntu => "Ask Ubuntu via Stack Exchange",
        research::Provider::StackOverflow => "Stack Overflow via Stack Exchange",
        research::Provider::Github => "GitHub Issues",
    };
    terminal_capture::human_line(
        "  Research consent:",
        &format!("Send only \"{query}\" to {name}?"),
        width,
    );
    terminal_capture::line("  Type yes within 10 seconds to allow this lookup.");
    let mut input = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: poll has one initialized descriptor and does not retain it.
    let ready = unsafe { libc::poll(&mut input, 1, 10_000) } > 0;
    if !ready || input.revents & libc::POLLIN == 0 || INTERRUPTED.load(Ordering::Relaxed) {
        return false;
    }

    // Read one canonical input line from the controlling terminal. A Linux
    // canonical line is at most 4096 bytes, including its newline.
    let mut answer = [0_u8; 4096];
    tty.read(&mut answer).is_ok_and(|read| {
        let line = &answer[..read];
        line.ends_with(b"\n") && std::str::from_utf8(line).is_ok_and(|s| s.trim() == "yes")
    })
}

pub(super) fn run(
    program: &str,
    text: &str,
    local: &interpretation::Report,
    width: usize,
    local_time: Option<Duration>,
) {
    let Some(query) = web_query::query_for_automatic(program, text, local) else {
        return;
    };
    if !is_foreground_terminal() {
        return;
    }
    let Some(_interrupt) = InterruptGuard::install() else {
        return;
    };
    let Some(grant) =
        research_policy::authorize(query, |provider, query| prompt(provider, query, width))
    else {
        return;
    };
    if INTERRUPTED.load(Ordering::Relaxed) {
        return;
    }

    // Only a code-owned public phrase and an approved provider reach the
    // worker. Metadata and optionally reviewed memory are read locally while
    // that worker is in flight. Its lifetime ends before the prompt returns.
    let started = Instant::now();
    let provider = grant.provider();
    let issue = local.diagnostic.as_deref();
    let (result, facts) = std::thread::scope(|scope| {
        let worker = std::thread::Builder::new()
            .name("termsense-research".into())
            .spawn_scoped(scope, move || research::automatic(provider, query));
        let memory = memory::configured_path();
        let facts = research_assessment::LocalEvidence::collect(issue, memory.as_deref());
        (
            worker.ok().and_then(|worker| worker.join().ok().flatten()),
            facts,
        )
    });
    if INTERRUPTED.load(Ordering::Relaxed) {
        return;
    }

    let sync = Instant::now();
    if let Some(result) = result {
        let finding = research_assessment::synchronize(
            provider,
            query,
            issue,
            &result.report,
            &facts,
            result.cached,
        );
        let synchronization = sync.elapsed();
        if let Some(finding) = finding {
            render(&finding, result.cached, width);
        }
        if let Some(local) = local_time {
            terminal_capture::line(&format!(
                "  Research timing (ms) local={:.3} connection={} provider={} normalization={:.3} synchronization={:.3} online_total={:.3} cache={}",
                millis(local),
                phase(result.connection),
                phase(result.response),
                millis(result.normalization),
                millis(synchronization),
                millis(started.elapsed()),
                result.cached,
            ));
        }
    } else if let Some(local) = local_time {
        terminal_capture::line(&format!(
            "  Research timing (ms) local={:.3} online_total={:.3} findings=unavailable",
            millis(local),
            millis(started.elapsed()),
        ));
    }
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

fn render(finding: &research_assessment::Finding<'_>, cached: bool, width: usize) {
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
    if let Some(step) = finding.next_step {
        terminal_capture::human_line("  Next step:", step, width);
    }
    if let Some(check) = finding.verification {
        terminal_capture::human_line("  Verify:", check, width);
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
