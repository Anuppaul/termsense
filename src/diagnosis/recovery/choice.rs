//! Bind non-secret, operator-provided choices to recognized invocations.
//! Never append arbitrary arguments or evaluate input as shell syntax.
use super::{operand, simple, Edit, ErrorContext, Recovery};

pub(super) fn keys(plan: &Recovery, args: &[String]) -> &'static [&'static str] {
    if plan.edit.is_some() {
        return &[];
    }
    match (plan.issue, args) {
        ("find.depth", [root, flag, _])
            if (root == "." || operand(root))
                && matches!(flag.as_str(), "-maxdepth" | "-mindepth") =>
        {
            &["depth"]
        }
        ("find.file_type", [root, _, _]) if root == "." || operand(root) => &["type"],
        ("diff.context_length", [_, _, a, b]) if operand(a) && operand(b) => &["context"],
        ("tr.empty_destination", [set, _]) if simple(set) => &["replacement"],
        ("stat.format_value", [option]) if matches!(option.as_str(), "--printf" | "--format") => {
            &["field", "file"]
        }
        ("date.calendar", _) => &["date"],
        ("archive.member", _) => &["member"],
        ("xz.memory_limit", [limit, _, _]) if mib(limit).is_some() => &["memory-mib"],
        ("jq.variable", [filter, file]) if operand(file) && variable(filter) => &["string"],
        ("openssl.certificate", _) => &["certificate"],
        _ => super::review::keys(plan.issue, args),
    }
}

fn variable(filter: &str) -> bool {
    filter.strip_prefix('$').is_some_and(|name| {
        simple(name) && !name.as_bytes()[0].is_ascii_digit() && !matches!(name, "ENV" | "ARGS")
    })
}

fn decimal(value: &str) -> Option<u32> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

pub(super) fn mib(flag: &str) -> Option<u32> {
    decimal(
        flag.strip_prefix("--memlimit-decompress=")?
            .strip_suffix("MiB")?,
    )
}

fn calendar(value: &str) -> bool {
    let mut fields = value.split('-');
    let (Some(y), Some(m), Some(d), None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return false;
    };
    if y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return false;
    }
    let (Some(year), Some(month), Some(day)) = (decimal(y), decimal(m), decimal(d)) else {
        return false;
    };
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let last = match month {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return false,
    };
    year > 0 && (1..=last).contains(&day)
}

fn build(
    plan: &Recovery,
    original: &[String],
    values: &[&str],
    root: Option<&std::path::Path>,
) -> Option<Edit> {
    let mut argv = original.to_vec();
    let value = *values.first()?;
    let effect = match plan.issue {
        "find.depth" if decimal(value)? <= i32::MAX as u32 => {
            argv[2] = value.into();
            "Apply the confirmed search depth to the original starting point."
        }
        "find.file_type" if matches!(value, "b" | "c" | "d" | "f" | "l" | "p" | "s") => {
            argv[2] = value.into();
            "Select the requested filesystem entry type."
        }
        "diff.context_length" if decimal(value)? <= i32::MAX as u32 => {
            argv[1] = value.into();
            "Compare the same files with the requested number of surrounding lines."
        }
        "tr.empty_destination" if simple(value) && value.len() == argv[0].len() => {
            argv[1] = value.into();
            "Translate each source character to its corresponding replacement."
        }
        "stat.format_value" if operand(values.get(1)?) => {
            let format = match value {
                "size" => "%s",
                "name" => "%n",
                "mode" => "%a",
                "type" => "%F",
                _ => return None,
            };
            argv[0].push('=');
            argv[0].push_str(format);
            argv.push(values[1].into());
            "Print only the selected metadata field for the supplied file."
        }
        "date.calendar" if calendar(value) => {
            argv[1] = value.into();
            "Display the supplied calendar date in the current timezone."
        }
        "archive.member" if operand(value) => {
            argv[2] = value.into();
            "List or test the specified archive member without extracting data."
        }
        "xz.memory_limit" if decimal(value)? > mib(&argv[0])? => {
            if decimal(value)? < plan.required_mib? {
                return None;
            }
            argv[0] = format!("--memlimit-decompress={value}MiB");
            "Test the same stream with the explicitly increased memory ceiling."
        }
        "jq.variable" if simple(value) => {
            let name = argv[0].strip_prefix('$')?.to_owned();
            argv.splice(0..0, ["--arg".into(), name, value.into()]);
            "Bind the supplied public string to the variable before evaluating the filter."
        }
        "openssl.certificate" if operand(value) => {
            argv[2] = value.into();
            "Parse the selected public certificate without changing the trust store."
        }
        _ => super::review::edit(plan, &mut argv, values, root)?,
    };
    if argv == original {
        return None;
    }
    let replacement = argv.iter().zip(original).find(|(a, b)| a != b)?.0.clone();
    Some(Edit {
        argv,
        replacement,
        effect,
        observation: None,
    })
}

pub(in crate::diagnosis) fn supply(
    context: &ErrorContext,
    recovery: Option<&mut Recovery>,
    inputs: &[String],
    root: Option<&std::path::Path>,
) -> Result<(), String> {
    if inputs.is_empty() {
        return Ok(());
    }
    let plan = recovery.ok_or("No matching recovery for --repair-input")?;
    let keys = plan.repair_input_keys;
    if keys.is_empty() || keys.len() != inputs.len() {
        return Err("Unsupported or incomplete --repair-input fields for this failure".into());
    }
    if plan.repair_input_requires_scope && root.is_none() {
        return Err(
            "Use --observe-root with an absolute directory to check the selected paths".into(),
        );
    }
    let mut values = Vec::new();
    for key in keys {
        let value = inputs
            .iter()
            .filter_map(|input| input.split_once('='))
            .find_map(|(name, value)| (name == *key).then_some(value))
            .filter(|s| !s.is_empty() && s.len() <= 128 && s.is_ascii())
            .ok_or("Missing, duplicate or invalid --repair-input field")?;
        values.push(value);
    }
    let edit = build(plan, &context.argv, &values, root)
        .ok_or("Invalid or unchanged --repair-input value for this operation")?;
    plan.edit = Some(edit);
    plan.operator_supplied = true;
    Ok(())
}
