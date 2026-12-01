//! Conservative, offline assessment of untrusted research evidence.
//! These heuristics never authorize command execution or confirm root causes.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_INPUT: usize = 2 * 1024 * 1024;
const MAX_CANDIDATES: usize = 10;

#[derive(Deserialize)]
struct Input {
    solutions: Vec<Candidate>,
}

#[derive(Deserialize)]
struct Candidate {
    url: String,
    question_title: String,
    evidence: String,
}

#[derive(Serialize)]
struct Assessment {
    url: String,
    compatibility: &'static str,
    risk: &'static str,
    safe_to_execute: bool,
    relevance: usize,
    reasons: Vec<&'static str>,
}

#[derive(Serialize)]
pub struct Report {
    network_used: bool,
    confirmed_cause: bool,
    abstained: bool,
    assessments: Vec<Assessment>,
}

fn tokens(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn relevance(query: &BTreeSet<String>, text: &str) -> usize {
    let words = tokens(text);
    query.intersection(&words).filter(|word| word.len() > 2).count()
}

fn version_valid(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 32
        && version.split('.').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

fn compatibility(os: &str, version: &str, title: &str, body: &str) -> (&'static str, &'static str) {
    let text = format!("{title}\n{body}").to_lowercase();
    let words = tokens(&text);
    let native = words.contains(os) || words.contains("linux");
    let foreign = ["windows", "macos", "macbook", "osx", "darwin"]
        .iter()
        .any(|word| words.contains(*word))
        || text.contains("mac os");
    if foreign && !native {
        return ("incompatible", "foreign_platform_reference_without_linux_context");
    }
    if foreign && (text.contains("only on windows") || text.contains("macos only")
        || text.contains("only on macos") || text.contains("windows only"))
    {
        return ("incompatible", "explicit_foreign_platform_restriction");
    }
    let parts: Vec<_> = text.split_whitespace().collect();
    for pair in parts.windows(2) {
        let candidate = pair[1].trim_matches(|c: char| !c.is_ascii_digit() && c != '.')
            .trim_end_matches('.');
        if pair[0] == os && version_valid(candidate) && candidate.contains('.')
            && candidate != version && text.contains("only")
            && !text.contains(&format!("{os} {version}"))
        {
            return ("incompatible", "explicit_version_restriction_requires_review");
        }
    }
    if foreign {
        ("uncertain", "mixed_platform_evidence_requires_review")
    } else if native {
        ("candidate", "matching_platform_reference_not_verified")
    } else {
        ("uncertain", "no_explicit_platform_confirmation")
    }
}

fn risk(body: &str) -> (&'static str, &'static str) {
    let lower = body.to_ascii_lowercase();
    let words = tokens(&lower);
    if ["rm", "mkfs", "dd", "wipefs", "shred", "fdisk", "parted", "chmod", "chown"]
        .iter()
        .any(|word| words.contains(*word))
        || lower.contains("mkfs.")
    {
        return ("potentially_destructive", "destructive_or_permission_modification_indicator");
    }
    if ["install", "remove", "purge", "upgrade", "update", "autoremove", "mv", "mkdir",
        "systemctl", "add-apt-repository", "tee"]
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
        && line.bytes().all(|b| b.is_ascii_alphanumeric() || b" -_./:".contains(&b));
    if plain {
        let args: Vec<_> = line.split_whitespace().collect();
        if matches!(args.as_slice(), ["apt-cache", "policy", ..] | ["df", "-h"] | ["uname", "-a"])
        {
            return ("read_only_candidate", "recognized_diagnostic_command_not_authorized");
        }
    }
    ("unknown", "unrecognized_or_complex_command_or_prose")
}

pub fn assess(os: &str, version: &str, query: &str, bytes: &[u8]) -> Result<Report, String> {
    if bytes.len() > MAX_INPUT {
        return Err("Assessment input exceeds 2 MiB".into());
    }
    let os = os.to_ascii_lowercase();
    if !matches!(os.as_str(), "ubuntu" | "debian" | "fedora" | "arch" | "linux" | "linuxmint" | "opensuse" | "rhel" | "alpine")
        || !version_valid(version)
        || query.trim().is_empty()
        || query.len() > 512
        || query.chars().any(char::is_control)
    {
        return Err("Invalid assessment context".into());
    }
    let input: Input = serde_json::from_slice(bytes)
        .map_err(|_| "Invalid assessment input schema".to_string())?;
    if input.solutions.len() > MAX_CANDIDATES {
        return Err("Assessment accepts at most ten solutions".into());
    }
    let query = tokens(query);
    let mut assessments = Vec::new();
    for item in input.solutions {
        if item.url.len() > 2048
            || item.url.chars().any(|c| c.is_control() || c.is_whitespace())
            || item.url.contains('\\')
            || !["https://askubuntu.com/", "https://stackoverflow.com/", "https://github.com/"]
                .iter().any(|prefix| item.url.starts_with(prefix))
            || item.question_title.chars().count() > 300
            || item.evidence.chars().count() > 4000
        {
            return Err("Invalid or oversized evidence candidate".into());
        }
        let (compatibility, compatibility_reason) =
            compatibility(&os, version, &item.question_title, &item.evidence);
        let (risk, risk_reason) = risk(&item.evidence);
        let score = relevance(&query, &format!("{}\n{}", item.question_title, item.evidence));
        assessments.push(Assessment {
            url: item.url,
            compatibility,
            risk,
            safe_to_execute: false,
            relevance: score,
            reasons: vec![compatibility_reason, risk_reason],
        });
    }
    // Rank review candidates, not executable instructions. Platform mismatch
    // and destructive indicators must not be overcome by keyword relevance.
    fn platform_rank(value: &str) -> u8 {
        match value { "candidate" => 0, "uncertain" => 1, _ => 2 }
    }
    fn risk_rank(value: &str) -> u8 {
        match value { "read_only_candidate" => 0, "unknown" => 1, "state_changing" => 2, _ => 3 }
    }
    assessments.sort_by(|a,b| {
        platform_rank(a.compatibility).cmp(&platform_rank(b.compatibility))
            .then_with(|| risk_rank(a.risk).cmp(&risk_rank(b.risk)))
            .then_with(|| b.relevance.cmp(&a.relevance))
            .then_with(|| a.url.cmp(&b.url))
    });
    let abstained = !assessments.iter().any(|item| {
        item.compatibility == "candidate" && item.risk == "read_only_candidate" && item.relevance > 0
    });
    Ok(Report {
        network_used: false,
        confirmed_cause: false,
        abstained,
        assessments,
    })
}

impl Report {
    pub(super) fn review_lines(&self) -> Vec<String> {
        self.assessments.iter()
            .filter(|a| a.compatibility != "incompatible" && a.risk != "potentially_destructive" && a.relevance > 0)
            .take(3)
            .map(|a| format!("{} | platform: {} | risk: {} | relevance: {}", a.url, a.compatibility, a.risk, a.relevance))
            .collect()
    }
}
