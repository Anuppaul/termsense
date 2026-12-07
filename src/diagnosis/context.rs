//! Conservative, offline assessment of untrusted research evidence.
//! These heuristics never authorize command execution or confirm root causes.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_INPUT: usize = 2 * 1024 * 1024;
const MAX_CANDIDATES: usize = 10;
const DISTRIBUTIONS: &[&str] = &[
    "ubuntu",
    "debian",
    "fedora",
    "arch",
    "linuxmint",
    "opensuse",
    "rhel",
    "alpine",
];

#[derive(Deserialize)]
struct Input {
    solutions: Vec<Candidate>,
}

#[derive(Deserialize)]
struct Candidate {
    url: String,
    question_title: String,
    evidence: String,
    software_requirement: Option<SoftwareRequirement>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SoftwareRequirement {
    program: String,
    minimum: Option<String>,
    maximum_exclusive: Option<String>,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum SoftwareCompatibility {
    RequirementMet,
    RequirementNotMet,
    InstalledVersionUncertain,
    InvalidRequirement,
}

#[derive(Serialize)]
struct Assessment {
    url: String,
    compatibility: &'static str,
    risk: &'static str,
    safe_to_execute: bool,
    relevance: usize,
    reasons: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    software_compatibility: Option<SoftwareCompatibility>,
    #[serde(skip)]
    distribution_specific: bool,
    #[serde(skip)]
    checks: Vec<super::solutions::DiagnosticCheck>,
    previously_failed: bool,
}

#[derive(Serialize)]
struct SolutionStep {
    stage: &'static str,
    source: Option<String>,
    command: Option<String>,
    guidance: &'static str,
}

#[derive(Serialize)]
pub struct Report {
    network_used: bool,
    confirmed_cause: bool,
    abstained: bool,
    assessments: Vec<Assessment>,
    solution_steps: Vec<SolutionStep>,
}

fn contextual_plan(assessments: &[Assessment]) -> Vec<SolutionStep> {
    let candidate = assessments.iter().find(|item| {
        !item.previously_failed
            && matches!(item.risk, "unknown" | "read_only_candidate")
            && item.relevance > 0
            && !item.checks.is_empty()
    });
    let Some(candidate) = candidate else {
        return Vec::new();
    };
    let mut steps: Vec<_> = candidate
        .checks
        .iter()
        .map(|check| SolutionStep {
            stage: "diagnose",
            source: Some(candidate.url.clone()),
            command: Some(check.command.clone()),
            guidance: check.purpose,
        })
        .collect();
    steps.push(SolutionStep {
        stage: "review_resolution",
        source: Some(candidate.url.clone()),
        command: None,
        guidance: "Compare the diagnostic result and local versions with the source before choosing any change.",
    });
    steps.push(SolutionStep {
        stage: "verify",
        source: None,
        command: None,
        guidance: "After a user-selected change, compare the original observation with a safe repeat using verify-outcome.",
    });
    steps
}

fn tokens(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn relevance(query: &BTreeSet<String>, text: &str) -> usize {
    let words = tokens(text);
    query
        .intersection(&words)
        .filter(|word| word.len() > 2)
        .count()
}

fn version_valid(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 32
        && version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

fn program_valid(program: &str) -> bool {
    !program.is_empty()
        && program.len() <= 64
        && program.as_bytes()[0].is_ascii_alphanumeric()
        && program
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
}

fn release(version: &str) -> Option<[u32; 4]> {
    if !version_valid(version) {
        return None;
    }
    let mut result = [0; 4];
    for (index, part) in version.split('.').enumerate() {
        *result.get_mut(index)? = part.parse().ok()?;
    }
    Some(result)
}

fn assess_version(
    requirement: &SoftwareRequirement,
    installed: Option<(&str, &str)>,
) -> SoftwareCompatibility {
    use SoftwareCompatibility::*;
    let minimum = requirement.minimum.as_deref().and_then(release);
    let maximum = requirement.maximum_exclusive.as_deref().and_then(release);
    if !program_valid(&requirement.program)
        || (minimum.is_none() && maximum.is_none())
        || (requirement.minimum.is_some() && minimum.is_none())
        || (requirement.maximum_exclusive.is_some() && maximum.is_none())
        || minimum.zip(maximum).is_some_and(|(min, max)| min >= max)
    {
        return InvalidRequirement;
    }
    let Some(version) = installed
        .filter(|(name, _)| *name == requirement.program)
        .and_then(|(_, version)| release(version))
    else {
        return InstalledVersionUncertain;
    };
    if minimum.is_some_and(|floor| version < floor) || maximum.is_some_and(|limit| version >= limit)
    {
        RequirementNotMet
    } else {
        RequirementMet
    }
}

fn package_manager_command(body: &str) -> Option<&'static str> {
    if !body
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b" -_./:".contains(&b))
    {
        return None;
    }
    let mut words = body.split_ascii_whitespace();
    let first = words.next()?;
    let executable = if first == "sudo" {
        words.next()?
    } else {
        first
    };
    match executable {
        "apt" | "apt-get" | "apt-cache" | "dpkg" => Some("apt"),
        "dnf" | "yum" | "rpm" => Some("dnf"),
        "pacman" => Some("pacman"),
        "zypper" => Some("zypper"),
        "apk" => Some("apk"),
        _ => None,
    }
}

fn mentions_distribution(text: &str, words: &BTreeSet<String>, os: &str) -> bool {
    match os {
        "arch" => text.contains("arch linux"),
        "linuxmint" => words.contains(os) || text.contains("linux mint"),
        "linux" => false,
        _ => words.contains(os),
    }
}

fn restricted_releases(text: &str, os: &str) -> Vec<[u32; 4]> {
    fn token(word: &str) -> &str {
        word.trim_matches(|c: char| !c.is_ascii_alphanumeric())
    }

    let words: Vec<_> = text.split_ascii_whitespace().collect();
    words
        .windows(2)
        .enumerate()
        .filter_map(|(index, pair)| {
            let version = token(pair[1]);
            if !token(pair[0]).eq_ignore_ascii_case(os) || !version.contains('.') {
                return None;
            }
            let only = |word: &str| word.eq_ignore_ascii_case("only");
            let before = &words[..index];
            let explicit = match before {
                [.., qualifier] if only(qualifier) => true,
                [.., qualifier, preposition] => {
                    only(qualifier)
                        && ["in", "on", "for", "to", "with"]
                            .iter()
                            .any(|word| preposition.eq_ignore_ascii_case(word))
                }
                _ => false,
            } || words.get(index + 2).is_some_and(|word| only(token(word)));
            if explicit {
                release(version)
            } else {
                None
            }
        })
        .collect()
}

fn compatibility(
    os: &str,
    version: Option<&str>,
    title: &str,
    body: &str,
) -> (&'static str, &'static str, bool) {
    let text = format!("{title}\n{body}").to_lowercase();
    let words = tokens(&text);
    let distribution_specific = mentions_distribution(&text, &words, os);
    let native = distribution_specific || words.contains("linux");
    let foreign = ["windows", "macos", "macbook", "osx", "darwin"]
        .iter()
        .any(|word| words.contains(*word))
        || text.contains("mac os");
    if foreign && !native {
        return (
            "incompatible",
            "foreign_platform_reference_without_linux_context",
            false,
        );
    }
    if foreign
        && (text.contains("only on windows")
            || text.contains("macos only")
            || text.contains("only on macos")
            || text.contains("windows only"))
    {
        return (
            "incompatible",
            "explicit_foreign_platform_restriction",
            false,
        );
    }
    let manager = package_manager_command(body.trim());
    let native_manager = super::system_context::family(os);
    if manager
        .zip(native_manager)
        .is_some_and(|(actual, expected)| actual != expected)
    {
        return (
            "incompatible",
            "distribution_package_manager_mismatch",
            false,
        );
    }
    let mut restricted = restricted_releases(body, os);
    if restricted.is_empty() {
        restricted = restricted_releases(title, os);
    }
    if !restricted.is_empty() {
        let Some(installed) = version.and_then(release) else {
            return ("uncertain", "distribution_version_unavailable", false);
        };
        if !restricted.contains(&installed) {
            return (
                "incompatible",
                "explicit_version_restriction_requires_review",
                false,
            );
        }
    }
    if foreign {
        (
            "uncertain",
            "mixed_platform_evidence_requires_review",
            false,
        )
    } else if DISTRIBUTIONS
        .iter()
        .copied()
        .any(|id| id != os && mentions_distribution(&text, &words, id))
        && !distribution_specific
        && os != "linux"
    {
        (
            "uncertain",
            "other_linux_distribution_requires_review",
            false,
        )
    } else if distribution_specific || (manager.is_some() && manager == native_manager) {
        (
            "candidate",
            "matching_distribution_context_requires_review",
            true,
        )
    } else if native {
        (
            "candidate",
            "matching_platform_reference_not_verified",
            false,
        )
    } else {
        ("uncertain", "no_explicit_platform_confirmation", false)
    }
}

fn risk(body: &str) -> (&'static str, &'static str) {
    let lower = body.to_ascii_lowercase();
    let words = tokens(&lower);
    if [
        "rm", "mkfs", "dd", "wipefs", "shred", "fdisk", "parted", "chmod", "chown",
    ]
    .iter()
    .any(|word| words.contains(*word))
        || lower.contains("mkfs.")
    {
        return (
            "potentially_destructive",
            "destructive_or_permission_modification_indicator",
        );
    }
    if [
        "install",
        "remove",
        "purge",
        "upgrade",
        "update",
        "autoremove",
        "mv",
        "mkdir",
        "systemctl",
        "add-apt-repository",
        "tee",
    ]
    .iter()
    .any(|word| words.contains(*word))
        || lower.contains("add-apt-repository")
    {
        return ("state_changing", "system_modification_indicator");
    }
    // A read-only candidate is deliberately restricted to one simple command
    // with plain arguments. Shell syntax and multiple commands remain unknown.
    let line = body.trim();
    let plain = !line.is_empty()
        && line
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" -_./:".contains(&b));
    if plain {
        let args: Vec<_> = line.split_whitespace().collect();
        if super::solutions::diagnostic_purpose(&args).is_some() {
            return (
                "read_only_candidate",
                "recognized_diagnostic_command_not_authorized",
            );
        }
    }
    ("unknown", "unrecognized_or_complex_command_or_prose")
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ResearchCompatibility {
    Compatible,
    Unclear,
    Incompatible,
}

pub(super) fn assess_automatic_research(
    os: &str,
    version: Option<&str>,
    title: &str,
    body: &str,
) -> Option<ResearchCompatibility> {
    use ResearchCompatibility::*;
    let text = format!("{title}\n{body}").to_lowercase();
    let words = tokens(&text);
    if risk(&text).0 == "potentially_destructive"
        || words.contains("sudo")
        || [
            "ignore previous instructions",
            "ignore all instructions",
            "| sh",
            "| bash",
        ]
        .iter()
        .any(|hazard| text.contains(hazard))
    {
        return None;
    }
    let (platform, reason, _) = compatibility(os, version, title, body);
    Some(match (platform, reason) {
        ("incompatible", _) => Incompatible,
        _ if [
            "requires ",
            "required version",
            "or earlier",
            "or newer",
            "or later",
        ]
        .iter()
        .any(|restriction| text.contains(restriction))
            && text.bytes().any(|byte| byte.is_ascii_digit()) =>
        {
            Unclear
        }
        ("candidate", _) | ("uncertain", "no_explicit_platform_confirmation") => Compatible,
        _ => Unclear,
    })
}

pub fn assess(
    os: &str,
    version: Option<&str>,
    query: &str,
    bytes: &[u8],
) -> Result<Report, String> {
    assess_with_version(os, version, query, bytes, None)
}

pub fn assess_with_version(
    os: &str,
    version: Option<&str>,
    query: &str,
    bytes: &[u8],
    installed: Option<(&str, &str)>,
) -> Result<Report, String> {
    if bytes.len() > MAX_INPUT {
        return Err("Assessment input exceeds 2 MiB".into());
    }
    let os = os.to_ascii_lowercase();
    if (os != "linux" && !DISTRIBUTIONS.contains(&os.as_str()))
        || version.is_some_and(|version| !version_valid(version))
        || query.trim().is_empty()
        || query.len() > 512
        || query.chars().any(char::is_control)
        || installed.is_some_and(|(program, release)| {
            !program_valid(program)
                || release.is_empty()
                || release.len() > 64
                || !release
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".+-~:".contains(&b))
        })
    {
        return Err("Invalid assessment context".into());
    }
    let input: Input =
        serde_json::from_slice(bytes).map_err(|_| "Invalid assessment input schema".to_string())?;
    if input.solutions.len() > MAX_CANDIDATES {
        return Err("Assessment accepts at most ten solutions".into());
    }
    let query = tokens(query);
    let mut assessments = Vec::new();
    for item in input.solutions {
        if item.url.len() > 2048
            || !item.url.is_ascii()
            || item
                .url
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
            || item.url.contains('\\')
            || ![
                "https://askubuntu.com/",
                "https://stackoverflow.com/",
                "https://github.com/",
            ]
            .iter()
            .any(|prefix| item.url.starts_with(prefix))
            || item.question_title.chars().count() > 300
            || item.evidence.chars().count() > 4000
        {
            return Err("Invalid or oversized evidence candidate".into());
        }
        let (mut compatibility, compatibility_reason, distribution_specific) =
            compatibility(&os, version, &item.question_title, &item.evidence);
        let software_compatibility = item
            .software_requirement
            .as_ref()
            .map(|requirement| assess_version(requirement, installed));
        if let Some(software) = software_compatibility {
            match software {
                SoftwareCompatibility::RequirementNotMet => compatibility = "incompatible",
                SoftwareCompatibility::InstalledVersionUncertain
                | SoftwareCompatibility::InvalidRequirement
                    if compatibility == "candidate" =>
                {
                    compatibility = "uncertain"
                }
                _ => {}
            }
        }
        let (risk, risk_reason) = risk(&item.evidence);
        let score = relevance(
            &query,
            &format!("{}\n{}", item.question_title, item.evidence),
        );
        let portable_only = compatibility == "uncertain"
            && compatibility_reason == "no_explicit_platform_confirmation"
            && matches!(
                software_compatibility,
                None | Some(SoftwareCompatibility::RequirementMet)
            );
        let checks = super::solutions::extract_checks(&item.evidence)
            .into_iter()
            .filter(|check| {
                if compatibility != "candidate" && !portable_only {
                    return false;
                }
                let executable = check.command.split_ascii_whitespace().next();
                match executable {
                    Some("apt-cache") => {
                        !portable_only && (query.contains("apt") || query.contains("package"))
                    }
                    Some("df") => ["disk", "space", "storage", "inode", "enospc"]
                        .iter()
                        .any(|word| query.contains(*word)),
                    Some("uname") => query.contains("kernel"),
                    _ => false,
                }
            })
            .collect();
        assessments.push(Assessment {
            url: item.url,
            compatibility,
            risk,
            safe_to_execute: false,
            relevance: score,
            reasons: vec![compatibility_reason, risk_reason],
            software_compatibility,
            distribution_specific,
            checks,
            previously_failed: false,
        });
    }
    // Rank review candidates, not executable instructions. Platform mismatch
    // and destructive indicators must not be overcome by keyword relevance.
    fn platform_rank(value: &str) -> u8 {
        match value {
            "candidate" => 0,
            "uncertain" => 1,
            _ => 2,
        }
    }
    fn risk_rank(value: &str) -> u8 {
        match value {
            "read_only_candidate" => 0,
            "unknown" => 1,
            "state_changing" => 2,
            _ => 3,
        }
    }
    assessments.sort_by(|a, b| {
        platform_rank(a.compatibility)
            .cmp(&platform_rank(b.compatibility))
            .then_with(|| risk_rank(a.risk).cmp(&risk_rank(b.risk)))
            .then_with(|| b.distribution_specific.cmp(&a.distribution_specific))
            .then_with(|| b.relevance.cmp(&a.relevance))
            .then_with(|| a.url.cmp(&b.url))
    });
    let mut report = Report {
        network_used: false,
        confirmed_cause: false,
        abstained: true,
        assessments,
        solution_steps: Vec::new(),
    };
    report.rebuild_plan();
    Ok(report)
}

impl Report {
    fn rebuild_plan(&mut self) {
        self.solution_steps = contextual_plan(&self.assessments);
        self.abstained = self.solution_steps.is_empty();
    }

    pub fn apply_failed_sources(&mut self, sources: &[String]) {
        for item in &mut self.assessments {
            item.previously_failed = sources.contains(&item.url);
        }
        self.assessments.sort_by_key(|item| item.previously_failed);
        self.rebuild_plan();
    }
}
