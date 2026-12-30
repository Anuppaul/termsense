//! Orchestration for evidence scoped to the actual executable and native error.
use super::dynamic_fetch::{PageBudget, PublicPageUrl};
use super::dynamic_knowledge::{self, ArgumentRequirement, CommandKnowledge};
use super::dynamic_reason::{
    self, Compatibility, ErrorCategory, ErrorContext, EvidenceKind, EvidenceRef, ExtractedPage,
    OptionClaim, SolutionDecision, SubcommandClaim,
};
use super::{active_investigation, active_repairs};
use super::{research, research_cache, terminal_capture, terminal_research};
use std::ffi::OsString;
use std::time::{Duration, Instant};

const DOC_BUCKET: &str = "dynamic-docs";
const PAGE_LIMIT: usize = 3;
const CACHE_ITEM_LIMIT: usize = 64 * 1024;

fn local_source(path: &std::path::Path) -> String {
    // Paths from local metadata can be displayed without turning terminal
    // control characters or invisible formatting into evidence.
    super::evidence_text::clean(&path.to_string_lossy(), 512, false)
}

fn local_claims(knowledge: &CommandKnowledge) -> Vec<OptionClaim> {
    let mut claims: Vec<_> = knowledge
        .options
        .iter()
        .filter_map(|(option, requirement)| {
            let source = knowledge.option_sources.get(option)?;
            let description = knowledge
                .option_descriptions
                .get(option)
                .cloned()
                .unwrap_or_default();
            Some(OptionClaim {
                option: option.clone(),
                takes_value: *requirement != ArgumentRequirement::None,
                safe: !description.is_empty() && dynamic_reason::safe_option(option, &description),
                description,
                source: EvidenceRef {
                    location: local_source(source),
                    section: None,
                    kind: EvidenceKind::LocalDocumentation,
                    compatibility: Compatibility::Installed,
                },
            })
        })
        .collect();
    if let Some((_, valued)) = super::repair_local::utility_input_contract(knowledge) {
        for &option in valued {
            let description = match option {
                "--lines" => "Print the specified number of lines.",
                "--bytes" => "Print the specified number of bytes.",
                "--width" => "Format the output using the specified number of columns.",
                "--head-count" => "Output at most the specified number of input lines.",
                _ => continue,
            };
            if !claims.iter().any(|claim| claim.option == option) {
                claims.push(OptionClaim {
                    option: option.into(),
                    takes_value: true,
                    safe: true,
                    description: description.into(),
                    source: EvidenceRef {
                        location: super::repair_local::utility_documentation(knowledge).into(),
                        section: None,
                        kind: EvidenceKind::LocalDocumentation,
                        compatibility: Compatibility::Installed,
                    },
                });
            }
        }
    }
    claims
}

fn resolve(
    context: &ErrorContext,
    knowledge: Option<&CommandKnowledge>,
    options: &[OptionClaim],
) -> SolutionDecision {
    if context.category != ErrorCategory::InvalidSubcommand {
        return dynamic_reason::reason(context, options);
    }
    let subcommands = knowledge
        .into_iter()
        .flat_map(|knowledge| {
            knowledge
                .subcommand_sources
                .iter()
                .map(|(name, source)| SubcommandClaim {
                    name: name.clone(),
                    description: knowledge
                        .subcommand_descriptions
                        .get(name)
                        .cloned()
                        .unwrap_or_default(),
                    source: EvidenceRef {
                        location: local_source(source),
                        section: Some("Commands".into()),
                        kind: EvidenceKind::LocalDocumentation,
                        compatibility: Compatibility::Installed,
                    },
                })
        })
        .collect::<Vec<_>>();
    dynamic_reason::reason_subcommand(context, &subcommands)
}

fn url_under_root(root: &PublicPageUrl, candidate: &PublicPageUrl) -> bool {
    let stem = root.as_str().trim_end_matches('/');
    candidate.as_str() == stem
        || candidate
            .as_str()
            .strip_prefix(stem)
            .is_some_and(|suffix| suffix.starts_with('/'))
}

fn documentation_url(
    root: &PublicPageUrl,
    current: &PublicPageUrl,
    href: &str,
) -> Option<PublicPageUrl> {
    let href = href.split('#').next()?;
    if href.is_empty()
        || href.len() > 512
        || href.starts_with("//")
        || href.contains(['%', '?', '\\'])
        || href.split('/').any(|part| part == "..")
    {
        return None;
    }
    let url = if href.starts_with("https://") {
        href.to_owned()
    } else if href.starts_with('/') {
        format!("https://{}{href}", current.host())
    } else if href.contains(':') {
        return None;
    } else {
        let (parent, _) = current.as_str().rsplit_once('/')?;
        let parent = if parent == "https:/" {
            current.as_str().trim_end_matches('/')
        } else {
            parent
        };
        format!("{parent}/{}", href.trim_start_matches("./"))
    };
    let candidate = PublicPageUrl::parse(&url).ok()?;
    url_under_root(root, &candidate).then_some(candidate)
}

struct LoadedPage {
    document: ExtractedPage,
    url: PublicPageUrl,
    cached: bool,
    repair_prose: bool,
}

fn load_page(
    budget: &mut PageBudget,
    root: &PublicPageUrl,
    url: &PublicPageUrl,
    network_attempted: &mut bool,
    failures: &mut Vec<String>,
) -> Option<LoadedPage> {
    // Both the cache and HTTP paths require a current destination grant.
    let access = PageBudget::authorize(url).ok()?;
    let url = access.url();
    let mut cache = research_cache::location()
        .and_then(|directory| research_cache::Cache::open(&directory, DOC_BUCKET));
    let now = research::timestamp().ok()?;
    if let Some(cache) = &cache {
        match cache.lookup(DOC_BUCKET, url.as_str(), now) {
            research_cache::Lookup::Hit(report) => {
                let final_url = PublicPageUrl::parse(report["final_url"].as_str()?).ok()?;
                if !url_under_root(root, &final_url) {
                    return None;
                }
                let document = serde_json::from_value(report["results"][0].clone()).ok()?;
                return Some(LoadedPage {
                    document,
                    url: final_url,
                    cached: true,
                    repair_prose: report["repair_prose"].as_bool() == Some(true),
                });
            }
            research_cache::Lookup::Suppressed => return None,
            research_cache::Lookup::Miss => (),
        }
    }
    *network_attempted = true;
    let fetched =
        match budget.fetch_with_redirect_scope(&access, |target| url_under_root(root, target)) {
            Ok(page) => page,
            Err(error) => {
                failures.push(error.to_string());
                if !matches!(
                    error,
                    super::dynamic_fetch::FetchError::Budget
                        | super::dynamic_fetch::FetchError::Deadline
                        | super::dynamic_fetch::FetchError::Unauthorized
                ) {
                    if let Some(cache) = &mut cache {
                        let _ = cache.store(DOC_BUCKET, url.as_str(), now, None, 0);
                    }
                }
                return None;
            }
        };
    let final_url = PublicPageUrl::parse(&fetched.url).ok()?;
    if !url_under_root(root, &final_url) {
        return None;
    }
    let page = dynamic_reason::extract_html(std::str::from_utf8(&fetched.body).ok()?);
    if page.text.is_empty() {
        failures.push("No visible text in public webpage.".into());
        return None;
    }
    // Only let complete normalized prose contribute to repair reasoning.
    // Smaller syntax-only projections remain usable for their original purpose.
    let full = serde_json::to_value(&page).ok()?;
    let repair_prose =
        serde_json::to_vec(&full).ok()?.len() <= CACHE_ITEM_LIMIT && page.text.len() < 30 * 1024;
    if let Some(cache) = &mut cache {
        let retrieved = research::timestamp().ok()?;
        let results = if repair_prose {
            full
        } else {
            let mut reusable = page.clone();
            reusable.text = reusable.text.chars().take(8192).collect();
            reusable.code_blocks.clear();
            reusable.sections.truncate(1);
            for section in &mut reusable.sections {
                section.text.clear();
            }
            serde_json::to_value(&reusable).ok()?
        };
        if serde_json::to_vec(&results).ok()?.len() <= CACHE_ITEM_LIMIT {
            let report = serde_json::json!({
                "provider": DOC_BUCKET,
                "retrieved_at_unix": retrieved,
                "network_used": true,
                "final_url": final_url.as_str(),
                "repair_prose": repair_prose,
                "results": [results],
            });
            let _ = cache.store(DOC_BUCKET, url.as_str(), retrieved, Some(&report), 0);
        }
    }
    Some(LoadedPage {
        document: page,
        url: final_url,
        cached: false,
        repair_prose,
    })
}

#[derive(serde::Serialize)]
struct Document {
    location: String,
    compatibility: Compatibility,
    cached: bool,
    option_count: usize,
}

#[derive(Default, serde::Serialize)]
struct OfficialEvidence {
    documents: Vec<Document>,
    network_attempted: bool,
    failures: Vec<String>,
    #[serde(skip)]
    claims: Vec<OptionClaim>,
    #[serde(skip)]
    repair_pages: Vec<(ExtractedPage, EvidenceRef)>,
}

fn documentation_rank(href: &str, label: &str, executable: &str) -> u8 {
    let text = format!("{href} {label}").to_ascii_lowercase();
    if [
        "advisory",
        "vulnerability",
        "injection",
        "mailman",
        "security-issues",
    ]
    .iter()
    .any(|marker| text.contains(marker))
    {
        return 0;
    }
    if href.ends_with(".pdf") || href.ends_with(".txt") || href.ends_with(".tar.gz") {
        return 0;
    }
    if !executable.is_empty()
        && (label
            .trim()
            .eq_ignore_ascii_case(&format!("{executable}(1)"))
            || href
                .rsplit('/')
                .next()
                .is_some_and(|file| file.eq_ignore_ascii_case(&format!("{executable}.1.html"))))
    {
        return 6;
    }
    if let Some(kilobytes) = label
        .trim()
        .strip_prefix("HTML (")
        .and_then(|size| size.split_once('K')?.0.parse::<usize>().ok())
    {
        return if (1..=480).contains(&kilobytes) { 5 } else { 0 };
    }
    if href.ends_with("index.html") && label.trim().eq_ignore_ascii_case("html") {
        return 3;
    }
    if text.contains("one web page") || text.contains("single html") {
        return 4;
    }
    if [
        "command-line",
        "command line",
        "invocation",
        "invoking",
        "options",
        "man page",
    ]
    .iter()
    .any(|word| text.contains(word))
    {
        3
    } else if ["manual", "documentation", "user guide", "/docs/", "/man/"]
        .iter()
        .any(|word| text.contains(word))
    {
        2
    } else {
        0
    }
}

fn official_evidence(knowledge: &CommandKnowledge, root: &PublicPageUrl) -> OfficialEvidence {
    let timeout = std::env::var("TERMSENSE_WEBPAGE_TIMEOUT_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| (250..=5_000).contains(value))
        .map_or(Duration::from_secs(5), Duration::from_millis);
    let deadline = Instant::now() + timeout;
    let mut budget = PageBudget::new(deadline, PAGE_LIMIT);
    let mut queue = vec![root.clone()];
    let mut visited = std::collections::BTreeSet::new();
    let mut content = std::collections::BTreeSet::new();
    let mut evidence = OfficialEvidence::default();
    let name = std::path::Path::new(&knowledge.requested)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    while let Some(url) = queue.pop() {
        if visited.len() >= PAGE_LIMIT || Instant::now() >= deadline {
            break;
        }
        if !visited.insert(url.as_str().to_owned()) {
            continue;
        }
        let Some(loaded) = load_page(
            &mut budget,
            root,
            &url,
            &mut evidence.network_attempted,
            &mut evidence.failures,
        ) else {
            continue;
        };
        let LoadedPage {
            document: page,
            url: final_url,
            cached,
            repair_prose,
        } = loaded;
        if !content.insert(page.fingerprint.clone()) {
            continue;
        }
        if final_url.host() == "manpages.ubuntu.com" {
            // The Ubuntu URL is command-specific, not package-specific. Reject
            // an alternative implementation's manual (e.g. GNU versus uutils).
            let provider = page
                .text
                .split_once("Provided by:")
                .and_then(|(_, rest)| rest.split_whitespace().next());
            let package = knowledge
                .package
                .as_deref()
                .and_then(|value| value.split(':').next());
            if provider.is_none() || provider != package {
                evidence.failures.push(
                    "Ubuntu manual package identity did not match installed ownership.".into(),
                );
                continue;
            }
        }
        let compatibility = dynamic_reason::page_version_compatibility(
            name,
            knowledge.upstream_version.as_deref(),
            &page,
        );
        let source = EvidenceRef {
            location: final_url.as_str().to_owned(),
            section: None,
            kind: EvidenceKind::OfficialDocumentation,
            compatibility,
        };
        let claims = dynamic_reason::documented_options(&page, &source);
        evidence.documents.push(Document {
            location: source.location.clone(),
            compatibility,
            cached,
            option_count: claims.len(),
        });
        evidence.claims.extend(claims);
        let mut links: Vec<_> = page
            .links
            .iter()
            .filter_map(|link| {
                let rank = documentation_rank(&link.href, &link.label, name);
                (rank > 0).then_some(rank).and_then(|rank| {
                    documentation_url(root, &final_url, &link.href)
                        .map(|candidate| (rank, candidate))
                })
            })
            .collect();
        links.sort_by_key(|(rank, _)| *rank);
        // Stack order prefers an invocation/options section over a generic index.
        queue.extend(links.into_iter().map(|(_, url)| url));
        if repair_prose {
            evidence.repair_pages.push((page, source));
        }
    }
    evidence
}

fn repair_scope<'a>(
    context: &'a ErrorContext,
    knowledge: Option<&'a CommandKnowledge>,
    stderr: &str,
) -> Option<super::repair_web::Scope<'a>> {
    use super::repair_web::CheckKind;
    let family = match context.category {
        ErrorCategory::MissingResource => CheckKind::Path,
        ErrorCategory::InvalidInput => {
            let message = stderr.to_ascii_lowercase();
            if ["format", "encoding", "magic bytes", "file signature"]
                .iter()
                .any(|marker| message.contains(marker))
            {
                CheckKind::Format
            } else {
                CheckKind::Input
            }
        }
        ErrorCategory::ResourceConflict => CheckKind::Input,
        ErrorCategory::PermissionDenied => CheckKind::Permission,
        ErrorCategory::DependencyUnavailable => CheckKind::Dependency,
        ErrorCategory::VersionIncompatible => CheckKind::Version,
        ErrorCategory::ConfigurationInvalid => CheckKind::Configuration,
        ErrorCategory::MissingEnvironment => CheckKind::Environment,
        ErrorCategory::PackageConflict => CheckKind::PackageConflict,
        ErrorCategory::ServiceUnavailable => CheckKind::Service,
        ErrorCategory::NetworkFailure => CheckKind::Network,
        ErrorCategory::ResourceExhausted => CheckKind::Capacity,
        ErrorCategory::Unknown
        | ErrorCategory::InvalidOption
        | ErrorCategory::UnsupportedOption
        | ErrorCategory::InvalidSubcommand => CheckKind::Input,
        _ => return None,
    };
    Some(super::repair_web::Scope {
        executable: &context.executable,
        version: knowledge
            .and_then(|knowledge| knowledge.upstream_version.as_deref())
            .or(context.version.as_deref()),
        environment: context.environment.as_deref(),
        resource: context.resource.as_deref(),
        family,
    })
}

fn assess_official_repair(
    scope: &super::repair_web::Scope<'_>,
    web: &OfficialEvidence,
) -> super::repair_web::Assessment {
    super::repair_web::assess(
        scope,
        web.repair_pages
            .iter()
            .map(|(document, source)| super::repair_web::Page { document, source }),
    )
}

fn installed_environment() -> Option<String> {
    let context = super::system_context::local().ok()?;
    let os = context.os?;
    Some(
        context
            .os_version
            .map_or_else(|| os.clone(), |version| format!("{os} {version}")),
    )
}

// Derive a public distribution manual from trusted installed package metadata,
/// never from operands, arbitrary stderr, or an executable-provided URL.
fn distribution_manual(knowledge: &CommandKnowledge) -> Option<PublicPageUrl> {
    let system = super::system_context::local().ok()?;
    distribution_manual_for(
        knowledge,
        system.os.as_deref()?,
        system.os_version.as_deref()?,
    )
}

fn distribution_manual_for(
    knowledge: &CommandKnowledge,
    os: &str,
    version: &str,
) -> Option<PublicPageUrl> {
    let suite = match (os, version) {
        ("debian", version) if version.split('.').next() == Some("12") => "bookworm",
        ("debian", version) if version.split('.').next() == Some("13") => "trixie",
        ("ubuntu", "20.04") => "focal",
        ("ubuntu", "22.04") => "jammy",
        ("ubuntu", "24.04") => "noble",
        ("ubuntu", "26.04") => "resolute",
        _ => return None,
    };
    let package = knowledge.package.as_deref()?.split(':').next()?;
    let name = std::path::Path::new(&knowledge.requested)
        .file_name()?
        .to_str()?;
    let valid = |word: &str| {
        !word.is_empty()
            && word.len() <= 64
            && word.as_bytes()[0].is_ascii_alphanumeric()
            && word
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"+.-_".contains(&byte))
    };
    if !valid(package)
        || !valid(name)
        || knowledge.version.is_none()
        || !knowledge.documentation.iter().any(|path| {
            path.file_name()
                .and_then(|file| file.to_str())
                .is_some_and(|file| file == format!("{name}.1.gz") || file == format!("{name}.1"))
        })
    {
        return None;
    }
    let url = if os == "ubuntu" {
        format!("https://manpages.ubuntu.com/manpages/{suite}/man1/{name}.1.html")
    } else {
        format!("https://manpages.debian.org/{suite}/{package}/{name}.1.en.html")
    };
    PublicPageUrl::parse(&url).ok()
}

fn available_root(knowledge: &CommandKnowledge) -> Option<PublicPageUrl> {
    knowledge
        .official_root
        .as_deref()
        .and_then(|url| PublicPageUrl::parse(url).ok())
        .filter(PageBudget::authorized)
        .or_else(|| distribution_manual(knowledge).filter(PageBudget::authorized))
}

fn authorized_root(knowledge: &CommandKnowledge) -> Result<PublicPageUrl, String> {
    available_root(knowledge).ok_or_else(|| {
        "No active webpage-session grant for a package-verified documentation origin.".into()
    })
}

pub fn inspect(executable: &str, official: bool) -> Result<serde_json::Value, String> {
    let knowledge = dynamic_knowledge::discover(executable).ok_or("executable was not resolved")?;
    let mut output = serde_json::to_value(&knowledge).map_err(|e| e.to_string())?;
    if official {
        let root = authorized_root(&knowledge)?;
        output["official_evidence"] = serde_json::to_value(official_evidence(&knowledge, &root))
            .map_err(|e| e.to_string())?;
    }
    Ok(output)
}

const INVESTIGATION_BUDGET: Duration = Duration::from_millis(350);

struct ActiveOutcome {
    investigation: Option<active_investigation::InvestigationReport>,
    action: Option<active_repairs::ManualAction>,
    runtime: Option<super::runtime_evidence::RuntimeEvidence>,
}

fn investigate_failure(
    context: &ErrorContext,
    stderr: &str,
    knowledge: Option<&CommandKnowledge>,
    observation_root: Option<&std::path::Path>,
    plan: Option<&mut super::repair_local::RepairReport>,
    syntax: &SolutionDecision,
) -> ActiveOutcome {
    if (!(1..128).contains(&context.status)
        && !(context.status == 128 && context.native_finding.is_some()))
        || context.category == ErrorCategory::ExpectedNonMatch
    {
        return ActiveOutcome {
            investigation: None,
            action: None,
            runtime: None,
        };
    }
    if let SolutionDecision::Recommend(repair) = syntax {
        return ActiveOutcome {
            investigation: None,
            action: Some(active_repairs::from_command_repair(context, repair)),
            runtime: None,
        };
    }
    if let Some(action) = plan.as_deref().and_then(active_repairs::from_local_repair) {
        return ActiveOutcome {
            investigation: None,
            action: Some(action),
            runtime: None,
        };
    }

    let deadline = Instant::now() + INVESTIGATION_BUDGET;
    let runtime = super::runtime_evidence::observe(
        context,
        stderr,
        knowledge.map(|known| known.executable.as_path()),
        observation_root,
        deadline,
    );
    let investigation = active_investigation::investigate(
        context,
        stderr,
        knowledge,
        observation_root,
        deadline,
        runtime.as_ref(),
    );
    let action = (Instant::now() < deadline)
        .then(|| {
            runtime
                .as_ref()
                .and_then(active_repairs::from_runtime_evidence)
                .or_else(|| {
                    active_repairs::for_failure(context, stderr, knowledge, observation_root)
                })
        })
        .flatten()
        .filter(|action| action.corroborated_by(&investigation));
    let scoped = plan.filter(|plan| plan.safety.observation_authorized && plan.recovery.is_none());
    if let Some(plan) = scoped {
        if let Some(detail) = investigation.missing_kind(context) {
            plan.category = super::repair_local::ReportCategory::Detail(detail);
        }
        let follow_up = investigation.filesystem_follow_up();
        if let Some((instruction, verify)) = follow_up.filter(|_| action.is_none()) {
            if let Some(check) = plan.required_diagnostic_checks.first_mut() {
                check.instruction = instruction;
                plan.post_repair_verification = Some(verify);
            }
        }
    }
    ActiveOutcome {
        investigation: Some(investigation),
        action,
        runtime,
    }
}

pub fn inspect_failure(
    status: u8,
    command: &[OsString],
    official: bool,
    observation_root: Option<&std::path::Path>,
    repair_input: &[String],
) -> Result<serde_json::Value, String> {
    use std::io::Read;
    let (executable, arguments) = command.split_first().ok_or("executable is required")?;
    let executable = executable.to_str().ok_or("executable is not UTF-8")?;
    let arguments = arguments
        .iter()
        .map(|word| word.to_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .ok_or("arguments are not UTF-8")?;
    const LIMIT: u64 = 32 * 1024;
    let mut stderr = String::new();
    std::io::stdin()
        .lock()
        .take(LIMIT + 1)
        .read_to_string(&mut stderr)
        .map_err(|_| "stderr is unreadable or not UTF-8")?;
    if stderr.len() as u64 > LIMIT {
        return Err("stderr exceeds 32 KiB".into());
    }
    let knowledge = dynamic_knowledge::discover(executable);
    let mut local = knowledge.as_ref().map(local_claims).unwrap_or_default();
    let mut context = dynamic_reason::analyze(
        executable,
        &arguments,
        &stderr,
        status.into(),
        knowledge
            .as_ref()
            .and_then(|knowledge| knowledge.version.as_deref()),
        installed_environment().as_deref(),
    );
    let mut recovery =
        super::recovery::recognize(&mut context, &stderr, knowledge.as_ref(), observation_root);
    super::recovery::supply(&context, recovery.as_mut(), repair_input, observation_root)?;
    let web = if official
        && !matches!(
            context.category,
            ErrorCategory::Success | ErrorCategory::ExpectedNonMatch
        ) {
        let knowledge = knowledge.as_ref().ok_or("executable was not resolved")?;
        let root = authorized_root(knowledge)?;
        let mut evidence = official_evidence(knowledge, &root);
        local.append(&mut evidence.claims);
        Some(evidence)
    } else {
        None
    };
    let mut decision = resolve(&context, knowledge.as_ref(), &local);
    let mut plan =
        super::repair_local::assess(&context, &stderr, knowledge.as_ref(), observation_root);
    let web_repair = web.as_ref().and_then(|web| {
        let scope = repair_scope(&context, knowledge.as_ref(), &stderr)?;
        Some(assess_official_repair(&scope, web))
    });
    if let (Some(report), Some(assessment)) = (&mut plan, &web_repair) {
        apply_web_conflict(report, assessment);
    }
    if let Some(assessment) = web_repair
        .as_ref()
        .filter(|item| item.conflicting_sources.is_empty())
    {
        if matches!(decision, SolutionDecision::Abstain(_)) {
            let installed = knowledge.as_ref().map(local_claims).unwrap_or_default();
            if let Some(repair) = super::repair_web::confirmed_option_candidate(
                &context,
                &installed,
                &assessment.option_claims,
            ) {
                decision = SolutionDecision::Recommend(repair);
            }
        }
    }
    if web_repair.as_ref().is_some_and(authoritative_web_conflict) {
        decision = SolutionDecision::Abstain(dynamic_reason::Abstention::Conflicting);
    }
    super::native_repair::refine(
        &mut decision,
        &context,
        &stderr,
        knowledge.as_ref(),
        observation_root,
        plan.as_mut(),
    );
    super::recovery::apply(recovery, &mut decision, plan.as_mut());
    if !repair_input.is_empty() && !matches!(decision, SolutionDecision::Recommend(_)) {
        return Err("The proposed edit could not be supported by the evidence".into());
    }
    if matches!(decision, SolutionDecision::Recommend(_)) {
        context.missing_evidence.clear();
    }
    let mut active = investigate_failure(
        &context,
        &stderr,
        knowledge.as_ref(),
        observation_root,
        plan.as_mut(),
        &decision,
    );
    if web_repair.as_ref().is_some_and(authoritative_web_conflict) {
        active.action = None;
    }
    let network_used = web
        .as_ref()
        .is_some_and(|evidence| evidence.network_attempted);
    let diagnostic_command = active
        .action
        .is_none()
        .then(|| super::repair_local::diagnostic_command(&context, &stderr))
        .flatten();
    Ok(serde_json::json!({
        "context": context,
        "knowledge": knowledge,
        "decision": decision,
        "repair_reasoning": plan,
        "investigation": active.investigation,
        "manual_action": active.action,
        "runtime_evidence": active.runtime,
        "command_lookup": super::command_lookup::from_failure(status,command,&stderr),
        "diagnostic_command": diagnostic_command,
        "official_evidence": web,
        "web_repair_evidence": web_repair,
        "network_used": network_used,
        "repair_executed": false
    }))
}

fn label(context: &ErrorContext) -> &'static str {
    match context.category {
        ErrorCategory::Success => "the command succeeded",
        ErrorCategory::ExpectedNonMatch => "the command returned its expected non-match status",
        ErrorCategory::InvalidOption | ErrorCategory::UnsupportedOption => {
            "the native parser rejected an argument"
        }
        ErrorCategory::InvalidSubcommand => "the native parser rejected a subcommand",
        ErrorCategory::MissingResource => "the program reported a missing resource",
        ErrorCategory::InvalidInput => "the program reported invalid input",
        ErrorCategory::PermissionDenied => "the program reported a permission failure",
        ErrorCategory::ResourceConflict => "the program reported a resource conflict",
        ErrorCategory::DependencyUnavailable => "the runtime reported an unresolved dependency",
        ErrorCategory::VersionIncompatible => "the executable reported a version incompatibility",
        ErrorCategory::ConfigurationInvalid => "the executable reported a configuration error",
        ErrorCategory::MissingEnvironment => {
            "the executable reported an unmet environment requirement"
        }
        ErrorCategory::PackageConflict => "the package resolver reported incompatible requirements",
        ErrorCategory::ServiceUnavailable => "the executable reported an unavailable service",
        ErrorCategory::NetworkFailure => "the executable reported a network failure",
        ErrorCategory::ResourceExhausted => {
            "the executable reported an exhausted resource or limit"
        }
        ErrorCategory::Unknown => "insufficient evidence to determine the cause",
    }
}

fn report_identity(knowledge: &CommandKnowledge, context: &ErrorContext, recognized: bool) {
    if let Some(guide) = context.native_guidance {
        terminal_capture::line(&format!("TermSense: {}", guide.symptom));
    } else {
        terminal_capture::line(&format!("TermSense: {}.", label(context)));
    }
    if let (Some(package), Some(version)) = (&knowledge.package, &knowledge.version) {
        let path = local_source(&knowledge.executable);
        terminal_capture::line(&format!(
            "  Installed executable: {path} ({package} {version}, local package metadata)"
        ));
    }
    if let Some(environment) = &context.environment {
        terminal_capture::line(&format!("  Operating environment: {environment}"));
    }
    if let Some(token) = &context.rejected_argument {
        terminal_capture::line(&format!(
            "  Rejected argument: {}",
            super::evidence_text::clean(token, 160, false)
        ));
    }
    if let Some(code) = &context.error_code {
        terminal_capture::line(&format!(
            "  Error identifier: {}",
            super::evidence_text::clean(code, 32, false)
        ));
    }
    if !recognized && context.native_guidance.is_none() {
        if let Some(cause) = &context.hypothesis {
            terminal_capture::line(&format!("  Possible cause: {cause}"));
        }
    }
}

fn portable_command(executable: &str, args: &[String]) -> Option<String> {
    std::iter::once(executable)
        .chain(args.iter().map(String::as_str))
        .map(|word| {
            // Permit only a generated literal capture followed by one back reference.
            let capture = executable == "grep"
                && word
                    .strip_prefix('(')
                    .and_then(|s| s.strip_suffix(r")\1"))
                    .is_some_and(|s| {
                        !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    });
            if (word.contains('\\') && !capture) || word.is_empty() {
                return None;
            }
            let quoted = terminal_capture::shell_word(word)?;
            if word
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-._/+".contains(&c))
            {
                Some(word.to_owned())
            } else {
                Some(quoted)
            }
        })
        .collect::<Option<Vec<_>>>()
        .map(|words| words.join(" "))
}

fn authoritative_web_conflict(assessment: &super::repair_web::Assessment) -> bool {
    assessment.conflicting_sources.iter().any(|source| {
        matches!(
            source.kind,
            EvidenceKind::OfficialDocumentation
                | EvidenceKind::UpstreamIssue
                | EvidenceKind::AcceptedAnswer
        ) && matches!(
            source.compatibility,
            Compatibility::Exact | Compatibility::Installed
        )
    })
}

fn apply_web_conflict(
    report: &mut super::repair_local::RepairReport,
    assessment: &super::repair_web::Assessment,
) {
    if authoritative_web_conflict(assessment) && report.manual_repair.take().is_some() {
        report.expected_outcome = None;
        report.post_repair_verification = None;
        report.abstention = Some(super::repair_local::RepairAbstention::ConflictingEvidence);
    }
}

fn render_repair_plan(
    plan: &super::repair_local::RepairReport,
    web: &super::repair_web::Assessment,
    has_active_action: bool,
    has_conditional_solution: bool,
) {
    use super::repair_local::{
        ConfirmedFact, ManualRepair, RepairSourceKind, GENERIC_NATIVE_CHECK,
    };
    let display = |value: &str| super::evidence_text::clean(value, 512, false);
    for fact in &plan.confirmed_facts {
        let summary = match fact {
            // The installed identity is already shown in the local report.
            ConfirmedFact::InstalledPackage { .. } => continue,
            ConfirmedFact::OperandAbsent { path } => format!("{} is absent in the authorized scope.", display(path)),
            ConfirmedFact::AccessDeniedDuringObservation { path } => format!("The read-only observation could not access {}.", display(path)),
            ConfirmedFact::ReadableRegularAlternative { path } => format!("{} is a readable regular file.", display(path)),
            ConfirmedFact::FormatMismatch { path, actual, required } => format!("The header of {} indicates {actual:?}; the native error identifies {required:?}.", display(path)),
            ConfirmedFact::FilesystemCapacity { path_or_parent, available_bytes, available_inodes } =>
                format!("{} currently has {available_bytes} available bytes and {available_inodes} available inodes.", display(path_or_parent)),
        };
        terminal_capture::line(&format!("  Observed after failure: {summary}"));
    }
    if let Some(recovery) = &plan.recovery {
        if let Some(path) = &recovery.occupied_output {
            terminal_capture::line(&format!(
                "  Observed after failure: {} is already a regular file. Keep it intact.",
                display(path)
            ));
        }
        terminal_capture::line(&format!("  Confirm first: {}", recovery.required_input));
        if !recovery.repair_input_keys.is_empty() {
            let fields = recovery.repair_input_keys.join(", ");
            let scope = if recovery.repair_input_requires_scope {
                " --observe-root DIR"
            } else {
                ""
            };
            terminal_capture::line(&format!(
                "  For saved stderr, use dynamic-diagnose{scope} with --repair-input KEY=VALUE for {fields}."
            ));
        }
    }
    for check in &plan.required_diagnostic_checks {
        if has_conditional_solution && check.instruction == GENERIC_NATIVE_CHECK {
            continue;
        }
        terminal_capture::line(&format!("  Diagnostic check: {}", check.instruction));
    }
    for missing in &plan.missing_evidence {
        if has_conditional_solution && missing == dynamic_reason::MISSING_SIGNATURE {
            continue;
        }
        terminal_capture::line(&format!("  Missing evidence: {}", display(missing)));
    }
    if let Some(ManualRepair::UseExistingInput {
        argument_index,
        original,
        replacement,
    }) = &plan.manual_repair
    {
        terminal_capture::line(&format!(
            "  Proposed manual repair: If this is your intended input, replace argument {} ({}) with {}.",
            argument_index + 1,
            display(original),
            display(replacement),
        ));
    }
    if let Some(outcome) = plan.expected_outcome {
        terminal_capture::line(&format!("  Expected outcome: {outcome}"));
    }
    if let Some(verification) = plan.post_repair_verification {
        terminal_capture::line(&format!("  Verify after repair: {verification}"));
    }
    for source in &plan.supporting_sources {
        let kind = match source.kind {
            RepairSourceKind::NativeStderr => "native error",
            RepairSourceKind::InstalledPackageMetadata => "package metadata",
            RepairSourceKind::InstalledSynopsis => "installed documentation",
            RepairSourceKind::ScopedFilesystemMetadata => "scoped file evidence",
            RepairSourceKind::ScopedFileHeader => "scoped header evidence",
            RepairSourceKind::ScopedFilesystemCapacity => "scoped filesystem capacity",
        };
        terminal_capture::line(&format!(
            "  Evidence ({kind}): {}",
            display(&source.location)
        ));
    }
    if web.conflicting_sources.is_empty() {
        use super::repair_web::ProcedureKind;
        let mut displayed_checks = std::collections::BTreeSet::new();
        for procedure in &web.procedures {
            if let Some(instruction) = procedure.instruction() {
                if displayed_checks.len() == 3 {
                    break;
                }
                if displayed_checks.insert(instruction) {
                    terminal_capture::line(&format!(
                        "  {}: {instruction}",
                        if procedure.check().is_some() {
                            "Version-matched diagnostic check"
                        } else {
                            "Documented diagnostic check"
                        }
                    ));
                    terminal_capture::line(&format!(
                        "  Source: {}",
                        display(&procedure.source.location)
                    ));
                }
            }
        }
        for procedure in web
            .procedures
            .iter()
            .filter(|item| {
                matches!(
                    item.kind,
                    ProcedureKind::PrerequisiteToVerify
                        | ProcedureKind::ProcedureReference
                        | ProcedureKind::Verification
                )
            })
            .take(3)
        {
            let role = match procedure.kind {
                ProcedureKind::PrerequisiteToVerify => "prerequisite to check",
                ProcedureKind::ProcedureReference => "procedure reference",
                ProcedureKind::Verification => "verification reference",
                _ => continue,
            };
            terminal_capture::line(&format!(
                "  Source ({role}): {}",
                display(&procedure.source.location)
            ));
        }
        for source in &web.compatible_sources {
            terminal_capture::line(&format!(
                "  Compatible source for a diagnostic check: {}",
                display(&source.location)
            ));
        }
    } else {
        for source in &web.conflicting_sources {
            terminal_capture::line(&format!(
                "  Conflicting source: {}",
                display(&source.location)
            ));
        }
    }
    if plan.recovery.is_none()
        && plan.manual_repair.is_none()
        && !has_active_action
        && !has_conditional_solution
    {
        terminal_capture::line("  Insufficient compatible evidence for a manual repair.");
    }
}

fn render_isolated_install(
    context: &ErrorContext,
    knowledge: &CommandKnowledge,
    stderr: &str,
    web: &super::repair_web::Assessment,
) -> bool {
    let Some(source) = web
        .isolated_install_source
        .filter(|_| web.conflicting_sources.is_empty())
    else {
        return false;
    };
    let package = knowledge
        .package
        .as_deref()
        .and_then(|name| name.split(':').next())
        .unwrap_or_default();
    let packaged_python = package
        .strip_prefix("python3.")
        .map(|name| name.strip_suffix("-minimal").unwrap_or(name))
        .is_some_and(|minor| !minor.is_empty() && minor.bytes().all(|byte| byte.is_ascii_digit()));
    if !packaged_python
        || !super::repair_web::externally_managed(
            &context.executable,
            &context.argv,
            context.status as u8,
            stderr,
        )
    {
        return false;
    }
    let Some(args) = super::repair_web::isolated_install_arguments(&context.argv) else {
        return false;
    };
    let Some(executable) = knowledge.executable.to_str() else {
        return false;
    };
    let folder = "./.termsense-venv";
    let setup = ["-m", "venv", folder].map(str::to_owned);
    let mut retry = [
        "PIP_CONFIG_FILE=/dev/null",
        "./.termsense-venv/bin/python",
        "-m",
        "pip",
        "--isolated",
        "--require-virtualenv",
        "install",
    ]
    .map(str::to_owned)
    .to_vec();
    retry.extend_from_slice(args);
    let [Some(setup), Some(retry)] = [
        portable_command(executable, &setup),
        portable_command("env", &retry),
    ] else {
        return false;
    };
    terminal_capture::line(
        "  Conditional solution (manual): Install into a project virtual environment.",
    );
    terminal_capture::line(
        "  Why: pip reported that the current Python installation is managed by the distribution.",
    );
    terminal_capture::line("  Prerequisites: Use your normal project account, confirm the interpreter provides venv, and choose a new directory. If ./.termsense-venv already exists, substitute an unused path in all three commands.");
    terminal_capture::line(if args.len() == 1 {
        "  Confirm this package should come from public PyPI. This retry ignores pip configuration and may download and run package build code."
    } else {
        "  Review the local wheel and confirm it is the intended package. This retry uses no package index and installs no dependencies."
    });
    terminal_capture::line(&format!("    {setup}"));
    terminal_capture::line(&format!("    {retry}"));
    terminal_capture::line("  Verify: Confirm the install exits successfully, then check for broken dependencies in the new environment:");
    terminal_capture::line(
        "    ./.termsense-venv/bin/python -m pip --isolated --require-virtualenv check",
    );
    terminal_capture::line(&format!("  Source: {source}"));
    true
}

fn render_active_action(action: &active_repairs::ManualAction) {
    let display = |value: &str| super::evidence_text::clean(value, 512, false);
    terminal_capture::line(&format!(
        "  Recommended solution (manual): {}",
        display(&action.description())
    ));
    for requirement in action.prerequisites {
        terminal_capture::line(&format!("  Before making the change: {requirement}"));
    }
    for evidence in &action.supporting_evidence {
        terminal_capture::line(&format!(
            "  Why this solution: {} [{}]",
            display(&evidence.observation),
            display(&evidence.source)
        ));
    }
    terminal_capture::line(&format!(
        "  Expected effect: {}",
        display(&action.expected_effect)
    ));
    for effect in action.possible_side_effects {
        terminal_capture::line(&format!("  Possible side effect: {effect}"));
    }
    terminal_capture::line(&format!(
        "  Verification: {}",
        display(&action.verification)
    ));
}

fn elapsed(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

fn timing(active: bool, stage: &str, duration: Duration) {
    if active {
        terminal_capture::line(&format!(
            "  Dynamic timing (ms) {stage}={:.3}",
            duration.as_secs_f64() * 1000.0
        ));
    }
}

pub(super) fn render(
    executable: &str,
    arguments: &[OsString],
    status: u8,
    stderr: &str,
    observation_root: Option<&std::path::Path>,
    recovery_only: bool,
) -> bool {
    let started = Instant::now();
    let timing_enabled = std::env::var_os("TERMSENSE_RESEARCH_TIMINGS").as_deref()
        == Some(std::ffi::OsStr::new("1"));
    let Some(argv) = arguments
        .iter()
        .map(|arg| arg.to_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    let mut context = dynamic_reason::analyze(executable, &argv, stderr, status.into(), None, None);
    if matches!(
        context.category,
        ErrorCategory::Success | ErrorCategory::ExpectedNonMatch
    ) || (context.category == ErrorCategory::Unknown
        && ((stderr.is_empty() && !matches!(executable, "unzip" | "patch"))
            || (status >= 128 && !(status == 255 && executable == "perl"))))
    {
        return false;
    }
    timing(timing_enabled, "local_context", started.elapsed());
    let discovery = Instant::now();
    let Some(knowledge) = dynamic_knowledge::discover(executable) else {
        return false;
    };
    let recovery =
        super::recovery::recognize(&mut context, stderr, Some(&knowledge), observation_root);
    let recognized = recovery.is_some();
    if recovery_only && !recognized {
        return false;
    }
    let public_query = super::web_query::repair_route(&context, Some(&knowledge), stderr);
    if context.category == ErrorCategory::Unknown
        && !recognized
        && public_query.is_none()
        && (observation_root.is_none() || context.resource.is_none())
    {
        return false;
    }
    let discovery_stage = if knowledge.cache_hit {
        "knowledge_cached"
    } else {
        "knowledge_discovery"
    };
    timing(timing_enabled, discovery_stage, discovery.elapsed());
    context.record_installed_environment(knowledge.version.clone(), installed_environment());
    let mut claims = local_claims(&knowledge);
    let mut decision = resolve(&context, Some(&knowledge), &claims);
    let mut plan =
        super::repair_local::assess(&context, stderr, Some(&knowledge), observation_root);
    super::native_repair::refine(
        &mut decision,
        &context,
        stderr,
        Some(&knowledge),
        observation_root,
        plan.as_mut(),
    );
    super::recovery::apply(recovery, &mut decision, plan.as_mut());
    // Preserve the existing unscoped guidance path for ambiguous arguments.
    if !recognized
        && context.native_guidance.is_some()
        && observation_root.is_none()
        && matches!(decision, SolutionDecision::Abstain(_))
    {
        return false;
    }
    if super::repair_web::externally_managed(executable, arguments, status, stderr) {
        terminal_capture::line(
            "TermSense: pip refused to install into an externally managed Python environment.",
        );
    } else {
        report_identity(&knowledge, &context, recognized);
    }
    let active_start = Instant::now();
    let mut active = investigate_failure(
        &context,
        stderr,
        Some(&knowledge),
        observation_root,
        plan.as_mut(),
        &decision,
    );
    let supported_cause = active
        .action
        .as_ref()
        .and_then(active_repairs::ManualAction::root_cause)
        .or_else(|| {
            active
                .investigation
                .as_ref()
                .and_then(active_investigation::InvestigationReport::supported_cause)
        })
        .or_else(|| context.native_finding.map(|finding| finding.description()));
    if let Some(cause) = supported_cause {
        terminal_capture::line(&format!("  Root cause: {cause}"));
    }
    if let Some(runtime) = &active.runtime {
        for item in &runtime.missing_evidence {
            terminal_capture::line(&format!("  Evidence needed: {item}"));
        }
    }
    if active.investigation.is_some() {
        timing(
            timing_enabled,
            "active_investigation",
            active_start.elapsed(),
        );
    }
    let mut web_repair = super::repair_web::Assessment::default();
    let repair_scope = repair_scope(&context, Some(&knowledge), stderr);

    if matches!(decision, SolutionDecision::Abstain(_))
        && active.action.is_none()
        && !recognized
        && terminal_research::is_foreground_terminal()
    {
        if let Some(root) = available_root(&knowledge) {
            let research_start = Instant::now();
            if let Some(evidence) =
                terminal_research::with_page_progress(|| official_evidence(&knowledge, &root))
            {
                if let Some(scope) = &repair_scope {
                    web_repair.merge(assess_official_repair(scope, &evidence));
                }
                let all_cached = !evidence.documents.is_empty()
                    && evidence.documents.iter().all(|doc| doc.cached);
                let stage = if all_cached {
                    "web_cached"
                } else {
                    "web_discovery"
                };
                timing(timing_enabled, stage, research_start.elapsed());
                for doc in evidence.documents {
                    let compatibility = match doc.compatibility {
                        Compatibility::Exact | Compatibility::Installed => {
                            "installed version matched"
                        }
                        Compatibility::Incompatible => "different version",
                        _ => "version not confirmed",
                    };
                    terminal_capture::line(&format!(
                        "  Official documentation ({compatibility}): {}",
                        doc.location
                    ));
                }
                claims.extend(evidence.claims);
                decision = resolve(&context, Some(&knowledge), &claims);
            }
        } else {
            if let Some(root) = knowledge.official_root.as_deref() {
                terminal_capture::line(&format!("  Documentation from package metadata: {root}"));
            }
        }
        if matches!(decision, SolutionDecision::Abstain(_))
            && !authoritative_web_conflict(&web_repair)
        {
            if let (Some(scope), Some((query, issue))) = (&repair_scope, public_query.as_ref()) {
                let research_start = Instant::now();
                web_repair.merge(terminal_research::collect_for_repair(
                    query.as_ref(),
                    *issue,
                    terminal_capture::terminal_width(),
                    scope,
                ));
                timing(timing_enabled, "web_public", research_start.elapsed());
            } else if let Some((query, issue)) = public_query.as_ref() {
                terminal_research::run_query(
                    query.as_ref(),
                    *issue,
                    terminal_capture::terminal_width(),
                    None,
                );
            }
        }
    }
    if let Some(plan) = &mut plan {
        apply_web_conflict(plan, &web_repair);
    }
    if authoritative_web_conflict(&web_repair) {
        decision = SolutionDecision::Abstain(dynamic_reason::Abstention::Conflicting);
        active.action = None;
    }
    if active.action.is_none()
        && matches!(decision, SolutionDecision::Abstain(_))
        && web_repair.conflicting_sources.is_empty()
    {
        if let Some(repair) = super::repair_web::confirmed_option_candidate(
            &context,
            &claims,
            &web_repair.option_claims,
        ) {
            decision = SolutionDecision::Recommend(repair);
        }
    }
    match decision {
        SolutionDecision::Recommend(repair) => {
            if let Some(command) = portable_command(executable, &repair.argv) {
                if recognized || context.native_guidance.is_none() {
                    terminal_capture::line(&format!("  Interpretation: {}", repair.root_cause));
                }
                terminal_capture::line("  Suggested solution (manual):");
                terminal_capture::line(&format!("    {command}"));
                for source in repair.sources {
                    let section = source
                        .section
                        .as_ref()
                        .map(|section| {
                            format!(" · {}", super::evidence_text::clean(section, 96, false))
                        })
                        .unwrap_or_default();
                    terminal_capture::line(&format!(
                        "  Evidence source: {}{section}",
                        source.location
                    ));
                }
                terminal_capture::line(&format!("  Expected outcome: {}", repair.expected_outcome));
                terminal_capture::line(&format!("  Verify after repair: {}", repair.verification));
            } else {
                terminal_capture::line("  Recommendation withheld because the arguments could not be represented safely.");
            }
        }
        SolutionDecision::Abstain(reason) => {
            let conditional = active.action.is_none()
                && render_isolated_install(&context, &knowledge, stderr, &web_repair);
            if active.action.is_none() && matches!(reason, dynamic_reason::Abstention::Unsafe) {
                terminal_capture::line("  Candidate withheld because its effects or argument changes could not be verified safely.");
            }
            if let Some(plan) = &plan {
                if plan.manual_repair.is_none() {
                    if let Some(action) = &active.action {
                        render_active_action(action);
                    }
                }
                render_repair_plan(plan, &web_repair, active.action.is_some(), conditional);
            } else if !conditional {
                terminal_capture::line("  Insufficient compatible evidence for a manual repair.");
            }
            if active.action.is_none() && !conditional {
                if let Some(check) = super::repair_local::diagnostic_command(&context, stderr) {
                    terminal_capture::line(&format!(
                        "  Diagnostic command (manual): {}",
                        check.display()
                    ));
                    terminal_capture::line(&format!("  Purpose: {}", check.purpose));
                    for instruction in check.prerequisites {
                        terminal_capture::line(&format!("  Before running it: {instruction}"));
                    }
                }
            }
        }
    }
    if timing_enabled {
        terminal_capture::line(&format!(
            "  Dynamic timing (ms) full_solution={:.3}",
            elapsed(started)
        ));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distribution_manual_requires_package_owned_section_one_and_known_release() {
        let mut knowledge = CommandKnowledge::identity("wc", "/usr/bin/coreutils".into());
        knowledge.package = Some("rust-coreutils".into());
        knowledge.version = Some("0.10.0".into());
        assert!(distribution_manual_for(&knowledge, "ubuntu", "26.04").is_none());
        knowledge
            .documentation
            .push("/usr/share/man/man1/wc.1.gz".into());
        assert_eq!(
            distribution_manual_for(&knowledge, "ubuntu", "26.04")
                .unwrap()
                .as_str(),
            "https://manpages.ubuntu.com/manpages/resolute/man1/wc.1.html"
        );
        assert_eq!(
            distribution_manual_for(&knowledge, "ubuntu", "24.04")
                .unwrap()
                .as_str(),
            "https://manpages.ubuntu.com/manpages/noble/man1/wc.1.html"
        );
        assert!(distribution_manual_for(&knowledge, "ubuntu", "99.99").is_none());
        assert!(distribution_manual_for(&knowledge, "fedora", "43").is_none());
    }

    #[test]
    fn official_links_stay_under_the_installed_metadata_project() {
        let root = PublicPageUrl::parse("https://docs.example.com/project/").unwrap();
        let page = PublicPageUrl::parse("https://docs.example.com/project/index.html").unwrap();
        assert_eq!(
            documentation_url(&root, &page, "manual/options.html#usage")
                .unwrap()
                .as_str(),
            "https://docs.example.com/project/manual/options.html"
        );
        for unrelated in [
            "//other.example.com/project/options",
            "https://other.example.com/project/options",
            "/project-other/options",
            "../options",
            "/project/%2e%2e/options",
            "/project/options?token=value",
        ] {
            assert!(
                documentation_url(&root, &page, unrelated).is_none(),
                "{unrelated}"
            );
        }
    }

    #[test]
    fn native_manual_ranks_above_generic_api_documentation() {
        assert!(
            documentation_rank("man/demo.1.html", "demo(1)", "demo")
                > documentation_rank("api/files.html", "API documentation", "demo")
        );
        assert_eq!(documentation_rank("manual.pdf", "Manual", "demo"), 0);
    }

    #[test]
    fn portable_repair_preserves_local_operands_without_adding_shell_syntax() {
        assert_eq!(
            portable_command("demo", &["--list".into(), "path with spaces".into()]).as_deref(),
            Some("demo --list 'path with spaces'")
        );
        assert!(portable_command("demo", &["path\\with".into()]).is_none());
    }
}
