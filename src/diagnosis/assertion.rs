//! Conservative assertion filtering shared by diagnostic channels.
//! This is a heuristic, not general natural-language understanding.
pub(super) fn eligible(line: &str) -> bool {
    let lower = line.trim().to_ascii_lowercase();
    if lower.is_empty() || lower.starts_with(['"', '\'', '>']) {
        return false;
    }
    let prefixes = [
        "example:",
        "note:",
        "documentation:",
        "not experiencing ",
        "no evidence of ",
        "without ",
        "never ",
        "did not ",
        "previously ",
        "historical error:",
        "resolved error:",
    ];
    if prefixes.iter().any(|p| lower.starts_with(*p)) {
        return false;
    }
    let contextual = [
        " was not observed",
        " were not observed",
        " did not occur",
        " has been resolved",
        " was resolved",
        " is no longer present",
        " from documentation only",
        " for illustration only",
        " is an example",
        " was not encountered",
        " has not occurred",
        " is not occurring",
    ];
    !contextual.iter().any(|p| lower.contains(*p))
}

pub(super) fn filtered(output: &str) -> String {
    output
        .lines()
        .filter(|line| eligible(line))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contextual_negation_and_examples_are_rejected() {
        for line in [
            "authentication failed was not observed",
            "TypeError: example from documentation only",
            "Permission denied was resolved",
            "Note: No space left on device",
            "No evidence of Permission denied",
            "previously Permission denied",
        ] {
            assert!(!eligible(line), "{line}");
        }
    }
    #[test]
    fn genuine_negative_worded_errors_survive() {
        for line in [
            "No such file or directory",
            "No space left on device",
            "fatal: not a git repository",
            "Permission denied",
            "TypeError: unsupported operand",
        ] {
            assert!(eligible(line), "{line}");
        }
    }
}
