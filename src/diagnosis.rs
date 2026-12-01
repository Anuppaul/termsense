//! Pure, conservative classification of explicitly supplied command outcomes.
//! No subprocesses, persistence, network access or repair execution.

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
}

pub fn classify(program: &str, status: i32, output: &str) -> Diagnosis {
    let (kind, explanation) = if status == 0 {
        (Kind::Success, "The supplied exit status indicates success.")
    } else if program == "grep" && status == 1 && output.trim().is_empty() {
        (Kind::ExpectedNonMatch, "grep found no matching lines.")
    } else if status == 127 && output.contains("command not found") {
        (
            Kind::CommandNotFound,
            "The shell reported a missing command; check command spelling, PATH and installation.",
        )
    } else if program == "git" && output.contains("has no upstream branch") {
        (
            Kind::GitUpstreamMissing,
            "Git reported an absent upstream; inspect the current branch and configured remotes.",
        )
    } else if matches!(program, "apt" | "apt-get") && output.contains("Unable to locate package") {
        (Kind::AptPackageUnavailable, "APT could not locate a package; inspect spelling, configured repositories and local indexes.")
    } else if output.contains("Permission denied") {
        (Kind::PermissionDenied, "A permission error was reported; inspect the relevant resource and effective permissions.")
    } else if output.contains("No space left on device") {
        (
            Kind::DiskFull,
            "A storage allocation failed; inspect available blocks, inodes and quotas.",
        )
    } else {
        (
            Kind::Unknown,
            "Insufficient evidence to classify this outcome.",
        )
    };
    Diagnosis {
        kind,
        explanation,
        confirmed_cause: false,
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
