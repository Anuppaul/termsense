//! Check the entire argument shape before proposing a parser edit.
use super::{operand, simple, Edit, ErrorCategory::*, ErrorContext, Recovery};

fn tail(args: &[String]) -> bool {
    matches!(args, []) || matches!(args, [name] if operand(name))
}

fn positive(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u32>().is_ok_and(|n| n > 0)
}

// Unambiguous English cardinal literals only. Never guess quantities such
// as "few", or rewrite an unrelated argument.
fn cardinal(value: &str) -> Option<u32> {
    const UNITS: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 8] = [
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    let lower = value.to_ascii_lowercase();
    if let Some(n) = UNITS.iter().position(|s| *s == lower.as_str()) {
        return Some(n as u32);
    }
    let (tens, unit) = lower.split_once('-').unwrap_or((&lower, ""));
    let tens = (TENS.iter().position(|s| *s == tens)? as u32 + 2) * 10;
    if unit.is_empty() && !lower.ends_with('-') {
        return Some(tens);
    }
    let unit = UNITS[1..10].iter().position(|s| *s == unit)? as u32 + 1;
    Some(tens + unit)
}

fn awk(script: &str, status: i32, text: &str) -> Option<Recovery> {
    if status != 2 {
        return None;
    }
    if let Some(index) = text
        .strip_prefix("awk: run time error: negative field index $-")
        .and_then(|s| s.strip_suffix("\n\tFILENAME=\"\" FNR=0 NR=0"))
    {
        if positive(index) && script.contains(&format!("-{index};")) && script.contains('$') {
            return Some(Recovery::new(
                "awk.negative_index", InvalidInput, "Intended field and counting direction",
                "Use a positive field number for a column from the left. For a column counted from the right, check NF first and use $(NF - offset).",
                "Test with a short record and a normal record. Confirm that neither selects $0 by accident.",
            ));
        }
    }
    let (line, rest) = text.strip_prefix("awk: line ")?.split_once(": function ")?;
    let name = rest.strip_suffix(" never defined")?;
    (positive(line) && simple(name) && script.contains(&format!(" {name}("))).then(|| {
        Recovery::new(
            "awk.undefined_function", InvalidInput, "Definition and contract of the missing function",
            "Check the function spelling and load the AWK source that defines it with -f alongside the main program.",
            "Use an input with a known result to check the function arguments and return value.",
        )
    })
}

fn compiler(args: &[String], text: &str) -> Option<Recovery> {
    let [standard, strict, syntax, file] = args else {
        return None;
    };
    if standard != "-std=c99"
        || strict != "-pedantic-errors"
        || syntax != "-fsyntax-only"
        || !operand(file)
        || !file.ends_with(".c")
    {
        return None;
    }
    let mut lines = text.lines();
    let first = lines.next()?.strip_prefix(file)?.strip_prefix(':')?;
    let (location, feature) = first.split_once(": error: ISO C99 does not support '")?;
    let (row, col) = location.split_once(':')?;
    let feature = feature.strip_suffix("' [-Wpedantic]")?;
    if !positive(row)
        || !positive(col)
        || !matches!(
            feature,
            "_Static_assert" | "_Atomic" | "_Generic" | "_Alignas" | "_Alignof"
        )
    {
        return None;
    }
    if let Some(source) = lines.next() {
        let marker = lines.next()?.trim().strip_prefix('|')?.trim();
        if !source.trim().starts_with(&format!("{row} | "))
            || !source.contains(feature)
            || !marker.starts_with('^')
            || !marker.bytes().all(|b| matches!(b, b'^' | b'~' | b' '))
            || lines.next().is_some()
        {
            return None;
        }
    }
    Some(Recovery::new(
        "cc.c11_feature", VersionIncompatible, "Whether the project permits C11",
        "The selected C99 language mode rejects a C11 construct. Keep the strict syntax check and confirm the minimum supported standard.",
        "Check the same source with strict diagnostics. If C99 is mandatory, replace the construct instead.",
    ).replace(args, 0, "-std=c11", "Check the C11 construct without producing an object or executable."))
}

pub(super) fn recognize(context: &ErrorContext, text: &str) -> Option<Recovery> {
    let args = context.argv.as_slice();
    let guide = context.native_guidance.map(|item| item.id);
    let line = text.lines().next()?;
    let program = context.executable.as_str();
    match (program, context.status, args) {
        ("cut", 1, [flag, delimiter, mode, field, rest @ ..])
            if guide == Some("cut.delimiter_mode") && flag == "-d"
                && matches!(mode.as_str(), "-b" | "-c")
                && matches!(delimiter.as_str(), ":" | "," | ";" | "|")
                && positive(field) && tail(rest) =>
        {
            Some(Recovery::new(
                "cut.delimiter_mode", InvalidInput, "Fields or byte positions",
                "A delimiter applies to fields. For byte or character offsets, omit the delimiter instead.",
                "Compare a row with several delimited fields against the selected column.",
            ).replace(args, 2, "-f", "Use the existing delimiter and position to select a field."))
        }
        ("tr", 1, [class, destination]) if guide == Some("tr.character_class") => {
            let (replacement, opposite) = match class.as_str() {
                "[:caps:]" | "[:uppercase:]" => ("[:upper:]", "a-z"),
                "[:lowercase:]" => ("[:lower:]", "A-Z"),
                _ => return None,
            };
            let name = class.strip_prefix("[:")?.strip_suffix(":]")?;
            if destination != opposite || line != format!("tr: invalid character class '{name}'") {
                return None;
            }
            Some(Recovery::new(
                "tr.case_class", InvalidInput, "Locale and intended source character class",
                "Use the standard case class for the source set. Confirm that the target range is appropriate for this locale.",
                "Check both cases and a digit in the active locale.",
            ).replace(args, 0, replacement, "Translate the selected case class into the supplied letter range."))
        }
        ("tr", 1, [source, empty]) if !source.is_empty() && empty.is_empty()
            && guide == Some("tr.empty_destination") =>
        {
            Some(Recovery::new(
                "tr.empty_destination", InvalidInput, "Replacement set or confirmation of deletion",
                "Supply a nonempty second set to translate characters. To remove them, explicitly choose -d and pass only the first set.",
                "Check a sample containing a matched and an unmatched character before processing a stream.",
            ))
        }
        ("tr", 1, [mode, source, extra]) if mode == "-d" && simple(source) && simple(extra)
            && text == format!("tr: extra operand '{extra}'\nOnly one string may be given when deleting without squeezing repeats.\nTry 'tr --help' for more information.") =>
        {
            let mut plan = Recovery::new(
                "tr.delete_sets", InvalidInput, "Which characters should be removed",
                "Delete mode takes one set. To translate between sets, omit -d instead.",
                "Confirm that only characters in the first set disappear from a sample.",
            );
            plan.edit = Some(Edit {
                argv: args[..2].to_vec(),
                replacement: source.clone(),
                effect: "Delete only the first set from standard input, keeping the second set unchanged unless it overlaps.",
                observation: None,
            });
            Some(plan)
        }
        ("grep", 2, [mode, pattern, rest @ ..]) if mode == "-E"
            && guide == Some("grep.back_reference") && tail(rest) =>
        {
            let word = pattern.strip_suffix(r"\1")?;
            if !simple(word) {
                return None;
            }
            Some(Recovery::new(
                "grep.back_reference", InvalidInput, "Whether the preceding literal should repeat",
                "The back reference has no first capture group. Group the preceding literal only if it should occur twice consecutively.",
                "Test lines with one and two adjacent copies of the literal.",
            ).replace(args, 1, &format!(r"({word})\1"), "Match two adjacent copies of the same text."))
        }
        ("sed", 1, [script, rest @ ..]) if guide == Some("sed.command_suffix")
            && matches!(script.as_str(), "Qw" | "qw") && tail(rest)
            && line.starts_with("sed: -e expression #1, char 2: ") =>
        {
            Some(Recovery::new(
                "sed.quit_suffix", InvalidInput, "Whether to quit or write output",
                "The quit instruction cannot take a write command as its suffix. Remove the suffix only if immediate exit is intended.",
                "Confirm the intended exit status and whether the last line should appear.",
            ).replace(args, 0, &script[..1], "Quit on the first input line. Uppercase Q suppresses its output."))
        }
        ("awk", status, [script]) => awk(script, status, text),
        ("find", 1, [root, option, value]) if guide == Some("find.depth")
            && (root == "." || operand(root)) && matches!(option.as_str(), "-mindepth" | "-maxdepth")
            && line == format!("find: Expected a positive decimal integer argument to {option}, but got '{value}'") =>
        {
            let plan = Recovery::new(
                "find.depth", InvalidInput, "Intended search depth",
                "Supply a decimal depth. The starting point is depth 0 and its immediate children are at depth 1.",
                "Check one item at the boundary and one item just outside the intended search depth.",
            );
            Some(if let Some(n) = cardinal(value) {
                plan.replace(args, 2, &n.to_string(), "Use the literal cardinal value as a decimal search depth.")
            } else {
                plan
            })
        }
        ("find", 1, [_, option, value]) if guide == Some("find.file_type")
            && option == "-type" && line == format!("find: Unknown argument to -type: {value}") =>
        {
            Some(Recovery::new(
                "find.file_type", InvalidInput, "Intended kind of filesystem entry",
                "Choose f for regular files, d for directories or l for symbolic links. Keep the original search root.",
                "Check the type of a representative result before adding any action to the search.",
            ))
        }
        ("stat", 1, [option]) if guide == Some("stat.format_value")
            && line == format!("stat: option '{option}' requires an argument") =>
        {
            Some(Recovery::new(
                "stat.format_value", InvalidInput, "File path and metadata to print",
                "Provide a format and a file. Use %s for size in bytes or %n for the filename. --printf needs an explicit newline if desired.",
                "Compare the chosen field with the ordinary stat output for that same path.",
            ))
        }
        ("diff", 2, [flag, count, left, right]) if flag == "-U" && guide == Some("diff.context_length")
            && operand(left) && operand(right)
            && line == format!("diff: invalid context length '{count}'") =>
        {
            let plan = Recovery::new(
                "diff.context_length", InvalidInput, "Number of surrounding lines",
                "Use a nonnegative integer after -U. Plain -u uses the default context length.",
                "Check the lines on each side of a change. Exit 1 means differences were found and exit 2 indicates trouble.",
            );
            Some(if let Some(n) = cardinal(count) {
                plan.replace(args, 1, &n.to_string(), "Compare the original files with the literal cardinal number of context lines.")
            } else {
                plan
            })
        }
        ("diff", 2, [style, format, left, right]) if guide == Some("diff.output_style")
            && style == "-u" && format == "--line-format=%L" && operand(left) && operand(right) =>
        {
            let mut plan = Recovery::new(
                "diff.output_style", InvalidInput, "Custom line output or a unified patch",
                "Custom line output conflicts with unified format. To produce a patch, keep -u alone instead.",
                "Check that line output is intended. Status 1 can mean the files differ.",
            );
            plan.edit = Some(Edit {
                argv: args[1..].to_vec(),
                replacement: format.clone(),
                effect: "Keep the explicit line format and omit the unified patch headers.",
                observation: None,
            });
            Some(plan)
        }
        ("cc", 1, _) => compiler(args, text),
        _ => None,
    }
}
