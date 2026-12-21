//! Program-owned diagnostics that can be interpreted without installed manuals.
//! Only return fixed guidance. Captured operands never become instructions.
use super::dynamic_reason::ErrorCategory;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(super) struct Guidance {
    pub id: &'static str,
    pub category: ErrorCategory,
    pub symptom: &'static str,
    pub check: &'static str,
}

fn digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn quoted(value: &str) -> bool {
    value
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .is_some_and(|s| !s.is_empty() && !s.contains('\''))
}

fn sed_error(message: &str) -> Option<&str> {
    let (expression, rest) = message
        .strip_prefix("-e expression #")?
        .split_once(", char ")?;
    let (column, reason) = rest.split_once(": ")?;
    (digits(expression) && digits(column)).then_some(reason)
}

fn trailer(program: &str, line: &str) -> bool {
    let help = format!("Try '{program} --help' for more information.");
    line == help
        || (program == "diff" && line.strip_prefix("diff: ") == Some(help.as_str()))
        || (program == "tar" && line == "tar: Exiting with failure status due to previous errors")
        || (program == "jq" && line == "jq: 1 compile error")
}

pub(super) fn detect(program: &str, status: i32, text: &str) -> Option<Guidance> {
    use ErrorCategory::*;
    if !(1..=125).contains(&status)
        || text.len() > 4096
        || !text.is_ascii()
        || text
            .bytes()
            .any(|b| b.is_ascii_control() && !matches!(b, b'\n' | b'\t'))
    {
        return None;
    }
    let mut lines = text.lines().filter(|line| !line.is_empty());
    let first = lines.next()?;
    if !super::assertion::eligible(first) || !lines.all(|line| trailer(program, line)) {
        return None;
    }
    let message = first.strip_prefix(program)?.strip_prefix(": ")?;
    let (id, category, symptom, check) = match (program, status, message) {
        ("cut", 1, "fields are numbered from 1" | "byte/character positions are numbered from 1") => (
            "cut.position_origin", InvalidInput,
            "The requested position is outside the one-based selection range.",
            "Count from 1 and check both ends of each range against the intended column.",
        ),
        ("cut", 1, "invalid decreasing range") => (
            "cut.decreasing_range", InvalidInput,
            "A selection range ends before it starts.",
            "Check the lower and upper bounds. Use ascending bounds to select an interval.",
        ),
        ("cut", 1, "an input delimiter may be specified only when operating on fields") => (
            "cut.delimiter_mode", InvalidInput,
            "The delimiter conflicts with the selected byte or character mode.",
            "Use field mode for delimited columns or omit the delimiter for byte and character positions.",
        ),
        ("sort", 2, s) if s.strip_prefix("multi-character tab ").is_some_and(quoted) => (
            "sort.separator", InvalidInput,
            "The field separator contains more than one character.",
            "Check the separator after shell quoting. Select one character for the field delimiter.",
        ),
        ("sort", 1, s) if s.split_once(": disorder: ").is_some_and(|(location, _)| {
            location.rsplit_once(':').is_some_and(|(name, line)| !name.is_empty() && digits(line))
        }) => (
            "sort.disorder", InvalidInput,
            "The input failed the requested ordering check.",
            "Compare the reported row with its predecessor using the same locale and sort keys.",
        ),
        ("tr", 1, s) if s.strip_prefix("invalid character class ").is_some_and(quoted) => (
            "tr.character_class", InvalidInput,
            "The translation expression names an unsupported character class.",
            "Check the class spelling and bracket syntax, for example [:upper:] or [:lower:].",
        ),
        ("tr", 1, s) if s.strip_prefix("range-endpoints of ")
            .and_then(|s| s.strip_suffix(" are in reverse collating sequence order")).is_some_and(quoted) => (
            "tr.reversed_range", InvalidInput,
            "The character range runs backwards in the current collation order.",
            "Verify the locale and use an ascending character range or list the characters explicitly.",
        ),
        ("tr", 1, "when not truncating set1, string2 must be non-empty") => (
            "tr.empty_destination", InvalidInput,
            "Translation requires a non-empty destination set.",
            "Check whether quoting or an empty variable removed the destination characters.",
        ),
        ("grep", 2, "Unmatched [, [^, [:, [., or [=") => (
            "grep.bracket", InvalidInput,
            "The pattern contains an incomplete bracket expression.",
            "Close the character class. If the pattern is literal text, check whether fixed-string mode fits.",
        ),
        ("grep", 2, "Invalid back reference") => (
            "grep.back_reference", InvalidInput,
            "A back reference does not resolve in the current pattern.",
            "Check capture numbering, escaping and the selected regular expression dialect.",
        ),
        ("grep", 2, "conflicting matchers specified") => (
            "grep.matcher_conflict", InvalidInput,
            "The invocation selects incompatible matching modes.",
            "Choose one mode among basic, extended, Perl-compatible and fixed-string matching.",
        ),
        ("sed", 1, s) => match sed_error(s)? {
            "unterminated `s' command" => (
                "sed.substitution", InvalidInput,
                "The substitution expression is incomplete.",
                "Check the delimiter after the pattern and replacement, including escaped delimiters.",
            ),
            "extra characters after command" => (
                "sed.command_suffix", InvalidInput,
                "An expression has unexpected characters after a command.",
                "Inspect the indicated character position and check how adjacent commands are separated.",
            ),
            "invalid usage of line address 0" => (
                "sed.line_address", InvalidInput,
                "The command rejects zero as a line address here.",
                "Check whether the intended address is the first line, numbered 1.",
            ),
            _ => return None,
        },
        ("diff", 2, "conflicting output style options") => (
            "diff.output_style", InvalidInput,
            "The requested output formats conflict.",
            "Select one output style and review any custom line or group format options.",
        ),
        ("diff", 2, s) if s.strip_prefix("invalid context length ").is_some_and(quoted) => (
            "diff.context_length", InvalidInput,
            "The context length is invalid.",
            "Supply a non-negative integer for the number of surrounding lines.",
        ),
        ("find", 1, s) if s.strip_prefix("Unknown argument to -type: ").is_some_and(|v| v.len() == 1) => (
            "find.file_type", InvalidInput,
            "The requested file type is unsupported.",
            "Check the type code, for example f for regular files or d for directories.",
        ),
        ("find", 1, s) if s.strip_prefix("Expected a positive decimal integer argument to ")
            .and_then(|s| s.split_once(", but got "))
            .is_some_and(|(key, value)| matches!(key, "-mindepth" | "-maxdepth") && quoted(value)) => (
            "find.depth", InvalidInput,
            "The traversal depth is invalid.",
            "Check that the depth argument is a decimal integer and was not replaced by a path.",
        ),
        ("stat", 1, "option '--printf' requires an argument" | "option '--format' requires an argument") => (
            "stat.format_value", InvalidInput,
            "The format option needs a value.",
            "Provide a quoted format before the file operand and check the intended format directives.",
        ),
        ("tar", 2, "This does not look like a tar archive") => (
            "tar.archive_format", InvalidInput,
            "The input did not parse as a tar archive.",
            "Verify the source, actual format and completeness before attempting extraction.",
        ),
        ("tar", 2, s) if s.strip_suffix(": Not found in archive").is_some_and(|name| !name.is_empty()) => (
            "tar.member_missing", InvalidInput,
            "A requested member was absent from the archive.",
            "Compare its full relative path, leading directory and case with the archive listing.",
        ),
        ("jq", 3, s) if s.strip_prefix("error: module not found: ").is_some_and(|name| !name.is_empty()) => (
            "jq.module_missing", DependencyUnavailable,
            "The filter refers to a module that jq could not locate.",
            "Check the import name, module search paths and the intended project directory.",
        ),
        ("jq", 5, s) if s.starts_with("error (at ") && s.contains("): Cannot index ") => (
            "jq.index_type", InvalidInput,
            "The filter tried to index an incompatible JSON value.",
            "Check the type at each step of the filter against a representative input record.",
        ),
        ("curl", 3, "(3) URL rejected: Port number was not a decimal number between 0 and 65535") => (
            "curl.port", InvalidInput,
            "The URL parser rejected the port number.",
            "Inspect the URL locally for a missing separator or invalid decimal port. Keep credentials private.",
        ),
        ("patch", 2, "**** Only garbage was found in the patch input.") => (
            "patch.input_format", InvalidInput,
            "The input lacks a recognizable patch structure.",
            "Inspect the headers and hunks. Check that the download contains a diff rather than a web page.",
        ),
        _ => return None,
    };
    Some(Guidance {
        id,
        category,
        symptom,
        check,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnosis::{dynamic_reason, interpretation, reasoning, repair_local};

    #[test]
    fn agrees_without_installed_metadata() {
        let inputs = [
            ("grep", 2, "grep: Invalid back reference"),
            ("cut", 1, "cut: invalid decreasing range"),
            ("sort", 2, "sort: multi-character tab 'abc'"),
            (
                "sed",
                1,
                "sed: -e expression #3, char 8: extra characters after command",
            ),
            ("find", 1, "find: Unknown argument to -type: w"),
            ("tar", 2, "tar: data/file: Not found in archive"),
            ("diff", 2, "diff: invalid context length 'many'"),
            ("tr", 1, "tr: invalid character class 'alphabetic'"),
            ("jq", 3, "jq: error: module not found: private_name"),
        ];
        for (program, status, text) in inputs {
            let guide = detect(program, status, text).unwrap();
            let core = reasoning::analyze(program, status, text, true, &[], false);
            assert_eq!(core.selected_issue.as_deref(), Some(guide.id), "{program}");
            assert_eq!(core.conditional_advice, Some(guide.check));
            assert!(!core.confirmed_cause && !core.repair_executed && !core.network_used);
            let context = dynamic_reason::analyze(program, &[], text, status, None, None);
            assert_eq!(context.native_guidance, Some(guide), "{program}");
            let plan = repair_local::assess(&context, text, None, None).unwrap();
            assert_eq!(plan.required_diagnostic_checks[0].instruction, guide.check);
            assert!(plan.manual_repair.is_none());
            let automatic = interpretation::analyze(program, status, text, true, &[]);
            assert_eq!(automatic.diagnostic.as_deref(), Some(guide.id), "{program}");
            assert_eq!(automatic.verification_requirement, Some(guide.check));
            assert!(!guide.check.contains("private_name"));
        }
    }

    #[test]
    fn refuses_unbound_untrusted_or_competing_output() {
        let text = "grep: Invalid back reference";
        for status in [0, 1, 126, 127, 128, 130, 255] {
            assert!(detect("grep", status, text).is_none());
        }
        assert!(detect("other", 2, text).is_none());
        for input in [
            "example: grep: Invalid back reference",
            "grep: Invalid back reference was resolved",
            "grep: Invalid back reference\nother: permission denied",
            "grep: Invalid back reference\ngrep: conflicting matchers specified",
            "grep: Invalid back reference\x1b[0m",
        ] {
            assert!(detect("grep", 2, input).is_none());
        }
        let partial = reasoning::analyze("grep", 2, text, false, &[], false);
        assert_eq!(partial.outcome, reasoning::Outcome::Incomplete);
        assert!(partial.native_guidance.is_none());
    }
}
