//! Pure, conservative classification of explicitly supplied command outcomes.
//! No subprocesses, persistence, network access or repair execution.

mod active_investigation;
mod active_repairs;
mod assertion;
pub mod command_lookup;
mod command_syntax;
mod command_typo;
pub mod context;
mod diagnostic_formats;
pub mod doctor;
pub mod draft_knowledge;
pub mod dynamic_engine;
pub mod dynamic_fetch;
mod dynamic_knowledge;
mod dynamic_reason;
pub mod evidence;
pub mod evidence_analysis;
mod evidence_text;
pub mod expanded_gate;
mod external_probe;
mod feature_hash;
pub mod hybrid;
pub mod interpretation;
mod investigation;
mod knowledge;
pub mod local_snapshot;
pub mod memory;
mod model_discovery;
pub mod model_registry;
mod native_diagnostic;
mod native_repair;
pub mod neural;
pub mod neural_ood;
pub mod package_context;
mod probes;
pub mod reasoning;
mod recovery;
mod repair_local;
mod repair_web;
pub mod research;
mod research_assessment;
mod research_cache;
pub mod research_policy;
mod resolution;
pub mod retrieval;
pub mod runtime_context;
mod runtime_evidence;
pub mod software_context;
pub mod solutions;
mod syntax_capture;
pub mod system_context;
pub mod terminal_capture;
mod terminal_research;
mod terminal_rules;
pub mod troubleshoot;
pub mod verification;
mod web_discovery;
pub mod web_query;
pub mod web_search;

use serde::Serialize;

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Success,
    ExpectedNonMatch,
    CommandNotFound,
    GitUpstreamMissing,
    AptPackageUnavailable,
    PermissionDenied,
    DiskFull,
    Unknown,
}

#[derive(Debug, Serialize)]
pub struct Diagnosis {
    pub kind: Kind,
    pub explanation: &'static str,
    pub confirmed_cause: bool,
    pub knowledge: Vec<knowledge::Knowledge>,
}

fn make_diagnosis(kind: Kind, explanation: &'static str) -> Diagnosis {
    let knowledge = knowledge::lookup(&kind);
    Diagnosis {
        kind,
        explanation,
        confirmed_cause: false,
        knowledge,
    }
}

pub fn incomplete() -> Diagnosis {
    make_diagnosis(
        Kind::Unknown,
        "Incomplete command output; additional evidence is required.",
    )
}

pub fn classify(program: &str, status: i32, output: &str) -> Diagnosis {
    let result = make_diagnosis;

    if status == 0 {
        return result(Kind::Success, "The supplied exit status indicates success.");
    }
    // A shell status above 128 can denote signal termination, but an
    // application can also return it explicitly. Do not infer either cause.
    if !(1..=128).contains(&status) {
        return result(Kind::Unknown, "Ambiguous or invalid command exit status.");
    }
    if program == "grep" && status == 1 && output.trim().is_empty() {
        return result(Kind::ExpectedNonMatch, "grep found no matching lines.");
    }

    let filtered = assertion::filtered(output);
    let output = filtered.as_str();
    let candidates = [
        (
            status == 127 && output.contains("command not found"),
            Kind::CommandNotFound,
            "The shell reported a missing command; check command spelling, PATH and installation.",
        ),
        (
            program == "git" && output.contains("has no upstream branch"),
            Kind::GitUpstreamMissing,
            "Git reported an absent upstream; inspect the current branch and configured remotes.",
        ),
        (
            matches!(program, "apt" | "apt-get") && output.contains("Unable to locate package"),
            Kind::AptPackageUnavailable,
            "APT could not locate a package; inspect spelling, configured repositories and local indexes.",
        ),
        (
            output.contains("Permission denied"),
            Kind::PermissionDenied,
            "A permission error was reported; inspect the relevant resource and effective permissions.",
        ),
        (
            output.contains("No space left on device"),
            Kind::DiskFull,
            "A storage allocation failed; inspect available blocks, inodes and quotas.",
        ),
    ];
    let mut matches = candidates.into_iter().filter(|candidate| candidate.0);
    match (matches.next(), matches.next()) {
        (Some((_, kind, explanation)), None) => result(kind, explanation),
        (Some(_), Some(_)) => result(
            Kind::Unknown,
            "Multiple error signatures were found; additional evidence is required.",
        ),
        _ => result(
            Kind::Unknown,
            "Insufficient evidence to classify this outcome.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn success_does_not_trigger_repair() {
        assert_eq!(classify("git", 0, "Permission denied").kind, Kind::Success);
    }

    #[test]
    fn grep_nonmatch_is_expected() {
        assert_eq!(classify("grep", 1, "").kind, Kind::ExpectedNonMatch);
    }

    #[test]
    fn package_error_is_not_a_confirmed_root_cause() {
        let result = classify("apt", 100, "E: Unable to locate package foo");
        assert_eq!(result.kind, Kind::AptPackageUnavailable);
        assert!(!result.confirmed_cause);
    }

    #[test]
    fn unrelated_program_does_not_match_git_rule() {
        assert_eq!(
            classify("echo", 1, "has no upstream branch").kind,
            Kind::Unknown
        );
    }

    #[test]
    fn unknown_stays_unknown() {
        assert_eq!(classify("custom", 1, "unexpected").kind, Kind::Unknown);
    }
}
