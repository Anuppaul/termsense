//! Narrow, review-only edits for native argument errors. The diagnostic selects
//! a grammar. Only the original argv supplies values for the new invocation.
use super::dynamic_knowledge::CommandKnowledge;
use super::dynamic_reason::{
    Abstention, Compatibility, ErrorCategory, ErrorContext, EvidenceKind, EvidenceRef,
    ManualRepair, SolutionDecision,
};
use super::repair_local::{
    self, filesystem::ScopedPath, FileFormat, RepairAbstention, RepairReport, RepairSourceKind,
};
use std::path::Path;

fn literal(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

// At most one ordinary input, preserved verbatim. Do not pass through options,
// special files specified by absolute paths, or traversal components.
fn input(tail: &[String]) -> bool {
    match tail {
        [] => true,
        [name] => {
            !name.starts_with('-')
                && name.split('/').all(|part| {
                    !matches!(part, "" | "." | "..")
                        && part
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"._- ".contains(&b))
                })
        }
        _ => false,
    }
}

fn position(value: &str) -> Option<u32> {
    if value.starts_with('0') || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

fn cut(id: &str, line: &str, mode: &str, value: &str) -> Option<String> {
    let fields = match mode {
        "-f" | "--fields" => true,
        "-c" | "--characters" | "-b" | "--bytes" => false,
        _ => return None,
    };
    if id == "cut.position_origin" {
        let expected = if fields {
            "cut: fields are numbered from 1"
        } else {
            "cut: byte/character positions are numbered from 1"
        };
        return (line == expected && value == "0").then(|| "1".into());
    }
    let (high, low) = value.split_once('-')?;
    (position(high)? > position(low)?).then(|| format!("{low}-{high}"))
}

fn range(s: &str) -> Option<(u8, u8)> {
    let &[a, b'-', b] = s.as_bytes() else {
        return None;
    };
    ((a.is_ascii_lowercase() && b.is_ascii_lowercase())
        || (a.is_ascii_uppercase() && b.is_ascii_uppercase())
        || (a.is_ascii_digit() && b.is_ascii_digit()))
    .then_some((a, b))
}

fn substitution(line: &str, script: &str) -> Option<String> {
    let body = script.strip_prefix('s')?;
    let delimiter = body.chars().next()?;
    if !matches!(delimiter, '/' | '#' | ':' | '|') {
        return None;
    }
    let (from, to) = body[1..].split_once(delimiter)?;
    let prefix = format!("sed: -e expression #1, char {}: ", script.len());
    (line.starts_with(&prefix) && literal(from) && literal(to))
        .then(|| format!("{script}{delimiter}"))
}

fn edit(id: &str, line: &str, args: &[String]) -> Option<(usize, String)> {
    match (id, args) {
        ("cut.position_origin" | "cut.decreasing_range", [mode, value, tail @ ..])
            if input(tail) =>
        {
            Some((1, cut(id, line, mode, value)?))
        }
        ("sort.separator", [mode, value, tail @ ..])
            if matches!(mode.as_str(), "-t" | "--field-separator") && input(tail) =>
        {
            let first = *value.as_bytes().first()?;
            (b":,;|".contains(&first)
                && value.len() > 1
                && value.bytes().all(|b| b == first)
                && line == format!("sort: multi-character tab '{value}'"))
            .then(|| (1, char::from(first).to_string()))
        }
        ("tr.reversed_range", [source, target]) => {
            let (high, low) = range(source)?;
            let (start, end) = range(target)?;
            (high > low
                && end > start
                && high - low == end - start
                && line.starts_with(&format!("tr: range-endpoints of '{source}' ")))
            .then(|| (0, format!("{}-{}", char::from(low), char::from(high))))
        }
        ("grep.bracket", [mode, pattern, tail @ ..])
            if matches!(mode.as_str(), "-E" | "-G") && input(tail) =>
        {
            literal(pattern.strip_prefix('[')?).then(|| (1, format!("{pattern}]")))
        }
        ("grep.matcher_conflict", [first, second, pattern, tail @ ..])
            if matches!(
                (first.as_str(), second.as_str()),
                ("-F", "-E") | ("-E", "-F")
            ) && literal(pattern)
                && input(tail) =>
        {
            Some((usize::from(first == "-F"), "-F".into()))
        }
        ("sed.line_address", [script, tail @ ..])
            if script == "0p"
                && input(tail)
                && line.starts_with("sed: -e expression #1, char 2: ") =>
        {
            Some((0, "1p".into()))
        }
        ("sed.substitution", [mode, script, tail @ ..]) if mode == "-e" && input(tail) => {
            Some((1, substitution(line, script)?))
        }
        ("sed.substitution", [script, tail @ ..]) if input(tail) => {
            Some((0, substitution(line, script)?))
        }
        _ => None,
    }
}

fn guidance(id: &str) -> Option<(&'static str, &'static str)> {
    Some(match id {
        "cut.position_origin" => (
            "Select the first field or position, if that was intended.",
            "Compare the first value on each sample line with the result.",
        ),
        "cut.decreasing_range" => (
            "Select the interval between the same endpoints in input order.",
            "Check that both endpoints are included and surrounding values are absent.",
        ),
        "sort.separator" => (
            "Treat each occurrence of the repeated character as one field separator.",
            "Confirm that single separators are intended and check the row order on a sample.",
        ),
        "tr.reversed_range" => (
            "Map the ascending source range to the destination range in order.",
            "Check both endpoint translations and an unchanged character outside the range.",
        ),
        "grep.bracket" => (
            "Match lines containing any one of the characters inside the brackets.",
            "Confirm that a character set is intended and compare matching and nonmatching lines.",
        ),
        "grep.matcher_conflict" => (
            "Search for the plain text using fixed-string matching only.",
            "Check that the selected lines contain the intended literal text.",
        ),
        "sed.substitution" => (
            "Replace the first occurrence of the pattern on each line and print the result.",
            "Compare the output with a sample containing repeated and missing matches.",
        ),
        "sed.line_address" => (
            "Print the first line twice because normal output is also enabled.",
            "Use this only if a duplicate first line is intended. Check the remaining lines.",
        ),
        "stat.trailing_slash" => (
            "Display metadata for the regular file without requiring a directory.",
            "Confirm the file is intended and compare its name, type and size.",
        ),
        "xz.format" => (
            "Test the same stream as XZ without extracting or overwriting it.",
            "Check the test result. The stream header alone cannot prove integrity.",
        ),
        _ => return None,
    })
}

struct Edit {
    id: &'static str,
    cause: &'static str,
    index: usize,
    replacement: String,
    observation: Option<RepairSourceKind>,
}

// An operand and a parser error alone cannot establish a file type. Only use
// descriptor-bound observations within the caller's authorized directory.
fn scoped(context: &ErrorContext, stderr: &str, root: &Path) -> Option<Edit> {
    let resource = context.resource.as_deref()?;
    let line = stderr.strip_suffix('\n').unwrap_or(stderr);
    if context.status != 1 || resource.is_empty() {
        return None;
    }
    match (context.executable.as_str(), context.argv.as_slice()) {
        ("stat", [arg]) if arg == resource => {
            let name = resource.strip_suffix('/')?.to_owned();
            if !input(std::slice::from_ref(&name))
                || !(line == format!("stat: cannot statx '{resource}': Not a directory")
                    || line == format!("stat: cannot stat '{resource}': Not a directory"))
            {
                return None;
            }
            let file = ScopedPath::open(root, Path::new(&name)).ok()?;
            file.metadata().ok()?.is_file().then_some(Edit {
                id: "stat.trailing_slash",
                cause: "A trailing slash requires a directory. The entry is a regular file.",
                index: 0,
                replacement: name,
                observation: Some(RepairSourceKind::ScopedFilesystemMetadata),
            })
        }
        ("xz", [format, test, name])
            if format == "--format=lzma"
                && matches!(test.as_str(), "-t" | "--test")
                && name == resource
                && input(std::slice::from_ref(name))
                && line == format!("xz: {name}: File format not recognized") =>
        {
            let file = ScopedPath::open(root, Path::new(name)).ok()?;
            let (header, len) = file.read_header().ok()?;
            if len < FileFormat::Xz.minimum_size()
                || FileFormat::detect(&header[..len]) != Some(FileFormat::Xz)
            {
                return None;
            }
            Some(Edit {
                id: "xz.format",
                cause: "The selected LZMA format conflicts with the observed XZ stream header.",
                index: 0,
                replacement: "--format=xz".into(),
                observation: Some(RepairSourceKind::ScopedFileHeader),
            })
        }
        _ => None,
    }
}

fn candidate(
    context: &ErrorContext,
    stderr: &str,
    knowledge: Option<&CommandKnowledge>,
    root: Option<&Path>,
) -> Option<Edit> {
    let known = knowledge?;
    let program = context.executable.as_str();
    if known.requested != program
        || program.contains('/')
        || !["/usr/bin", "/bin"]
            .iter()
            .any(|dir| known.executable == Path::new(dir).join(program))
        || context.argv.len() > 4
        || context.argv.iter().any(|arg| arg.len() > 128)
    {
        return None;
    }
    let Some(guide) = context.native_guidance else {
        return scoped(context, stderr, root?);
    };
    if context.category != ErrorCategory::InvalidInput {
        return None;
    }
    let line = stderr.lines().find(|s| !s.is_empty())?;
    let (index, replacement) = edit(guide.id, line, &context.argv)?;
    Some(Edit {
        id: guide.id,
        cause: guide.symptom,
        index,
        replacement,
        observation: None,
    })
}

pub(super) fn refine(
    decision: &mut SolutionDecision,
    context: &ErrorContext,
    stderr: &str,
    knowledge: Option<&CommandKnowledge>,
    root: Option<&Path>,
    plan: Option<&mut RepairReport>,
) {
    let Some(report) = plan else {
        return;
    };
    if !matches!(
        decision,
        SolutionDecision::Abstain(Abstention::UnconfirmedParserRejection)
    ) || report.manual_repair.is_some()
        || matches!(
            report.abstention,
            Some(RepairAbstention::ConflictingEvidence | RepairAbstention::Ambiguous)
        )
    {
        return;
    }
    let authorized_root = root.filter(|_| report.safety.observation_authorized);
    let Some(change) = candidate(context, stderr, knowledge, authorized_root) else {
        return;
    };
    let Some((expected, verify)) = guidance(change.id) else {
        return;
    };
    let mut argv = context.argv.clone();
    if change.id == "grep.matcher_conflict" {
        argv.remove(change.index);
    } else {
        argv[change.index] = change.replacement.clone();
    }
    let mut source = "original arguments and native diagnostic";
    if let Some(kind) = change.observation {
        let Some(resource) = context.resource.as_deref() else {
            return;
        };
        source = "native diagnostic and authorized local file observation";
        repair_local::local_evidence(report, kind, resource);
        if let Some(check) = report.required_diagnostic_checks.first_mut() {
            check.instruction = verify;
        }
    }
    match change.id {
        "stat.trailing_slash" => {
            report.category = super::repair_local::ReportCategory::Detail("invalid_input")
        }
        "xz.format" => {
            report.category = super::repair_local::ReportCategory::Detail("invalid_format")
        }
        _ => {}
    }
    report.expected_outcome = Some(expected);
    report.post_repair_verification = Some(verify);
    report.abstention = None;
    report.safety.original_command_effects_require_review = true;
    *decision = SolutionDecision::Recommend(ManualRepair {
        argv,
        replacement: change.replacement,
        root_cause: change.cause.into(),
        verification: verify.into(),
        expected_outcome: expected.into(),
        sources: vec![EvidenceRef {
            location: source.into(),
            section: Some(change.id.into()),
            kind: EvidenceKind::NativeDiagnostic,
            compatibility: Compatibility::Installed,
        }],
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnosis::dynamic_reason::analyze;

    #[test]
    fn requires_matching_identity_and_complete_parser_evidence() {
        let args = ["-b".into(), "93-12".into(), "records today".into()];
        let line = "cut: invalid decreasing range";
        let known = CommandKnowledge::identity("cut", "/usr/bin/cut".into());
        let context = analyze("cut", &args, line, 1, None, None);
        let repair = candidate(&context, line, Some(&known), None).unwrap();
        assert_eq!(repair.replacement, "12-93");
        assert!(candidate(&context, line, None, None).is_none());
        let shadow = CommandKnowledge::identity("cut", "/tmp/cut".into());
        assert!(candidate(&context, line, Some(&shadow), None).is_none());
        for status in [0, 2, 130] {
            let other = analyze("cut", &args, line, status, None, None);
            assert!(candidate(&other, line, Some(&known), None).is_none());
        }
    }

    #[test]
    fn rejects_unbound_values_and_unsafe_argument_shapes() {
        let cut = "cut.decreasing_range";
        let sed = "sed.substitution";
        let grep = "grep.matcher_conflict";
        let fields = "cut: fields are numbered from 1";
        let tab = "sort: multi-character tab '::'";
        let tr = "tr: range-endpoints of 'z-a' ";
        for (id, line, words) in [
            (cut, "", vec!["-b", "1-4"]),
            (cut, "", vec!["-f", "4-0"]),
            (cut, "", vec!["-f", "5-1,2"]),
            (cut, "", vec!["-f", "5-1", "--help"]),
            (cut, "", vec!["-f", "5-1", "../x"]),
            (cut, "", vec!["-f", "5-1", "x;id"]),
            ("cut.position_origin", fields, vec!["-b", "0"]),
            ("sort.separator", tab, vec!["-t", "||"]),
            ("tr.reversed_range", tr, vec!["y-b", "B-Y"]),
            ("grep.bracket", "", vec!["-E", "[^abc"]),
            (grep, "", vec!["-E", "-F", "a.*"]),
            (grep, "", vec!["-F", "-E", "-r"]),
            (sed, "", vec!["-i", "s/a/b", "file"]),
            (sed, "sed: -e expression #1, char 9: ", vec!["s/a/b/e;x"]),
            (sed, "sed: -e expression #2, char 5: ", vec!["s/a/b"]),
        ] {
            let args = words.into_iter().map(String::from).collect::<Vec<_>>();
            assert!(edit(id, line, &args).is_none(), "{args:?}");
        }
    }
}
