//! Narrow, review-only edits for native argument errors. The diagnostic selects
//! a grammar. Only the original argv supplies values for the new invocation.
use super::dynamic_knowledge::CommandKnowledge;
use super::dynamic_reason::{
    Compatibility, ErrorCategory, ErrorContext, EvidenceKind, EvidenceRef, ManualRepair,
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
        ("sed.substitution", [mode, script, tail @ ..]) if mode == "-e" && input(tail) => {
            Some((1, substitution(line, script)?))
        }
        ("sed.substitution", [script, tail @ ..]) if input(tail) => {
            Some((0, substitution(line, script)?))
        }
        _ => None,
    }
}

pub(super) fn verification(id: &str) -> Option<&'static str> {
    Some(match id {
        "cut.position_origin" => "Confirm that the first field or position is the intended one and compare it with a sample input.",
        "cut.decreasing_range" => "Check that both endpoints are included and the selected values appear in input order.",
        "sort.separator" => "Confirm that one separator byte is intended and check the row order against a sample.",
        "tr.reversed_range" => "Check both endpoint translations and an unchanged character outside the range.",
        "grep.bracket" => "Confirm that a character set is intended and compare matching and nonmatching lines.",
        "grep.matcher_conflict" => "Check that the selected lines contain the intended literal text.",
        "sed.substitution" => "Compare the output with a sample where only the first occurrence on each line should change.",
        _ => return None,
    })
}

pub(super) fn propose(
    context: &ErrorContext,
    stderr: &str,
    knowledge: Option<&CommandKnowledge>,
) -> Option<ManualRepair> {
    let guide = context.native_guidance?;
    let known = knowledge?;
    let program = context.executable.as_str();
    if context.category != ErrorCategory::InvalidInput
        || known.requested != program
        || program.contains('/')
        || !["/usr/bin", "/bin"]
            .iter()
            .any(|dir| known.executable == Path::new(dir).join(program))
        || context.argv.len() > 4
        || context.argv.iter().any(|arg| arg.len() > 128)
    {
        return None;
    }
    let line = stderr.lines().find(|s| !s.is_empty())?;
    let (index, replacement) = edit(guide.id, line, &context.argv)?;
    let mut argv = context.argv.clone();
    if guide.id == "grep.matcher_conflict" {
        argv.remove(index);
    } else {
        argv[index] = replacement.clone();
    }
    Some(ManualRepair {
        argv,
        replacement,
        root_cause: guide.symptom.into(),
        verification: verification(guide.id)?.into(),
        expected_outcome: "The parser should accept this edit. Confirm the intended output on a sample before using it.".into(),
        sources: vec![EvidenceRef {
            location: "original arguments and native diagnostic".into(),
            section: Some(guide.id.into()),
            kind: EvidenceKind::NativeDiagnostic,
            compatibility: Compatibility::Installed,
        }],
    })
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
        let repair = propose(&context, line, Some(&known)).unwrap();
        assert_eq!(repair.argv, ["-b", "12-93", "records today"]);
        assert!(propose(&context, line, None).is_none());
        let shadow = CommandKnowledge::identity("cut", "/tmp/cut".into());
        assert!(propose(&context, line, Some(&shadow)).is_none());
        for status in [0, 2, 130] {
            let other = analyze("cut", &args, line, status, None, None);
            assert!(propose(&other, line, Some(&known)).is_none());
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
