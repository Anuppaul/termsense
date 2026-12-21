//! Native parser and build diagnostics. These produce checks, never edits.
use super::{operand, simple, ErrorCategory::*, ErrorContext, Recovery};

fn number(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn version(s: &str) -> bool {
    s.contains('.') && s.split('.').all(number)
}

fn json_error(ctx: &ErrorContext, text: &str) -> Option<Recovery> {
    match (ctx.executable.as_str(), ctx.status, ctx.argv.as_slice()) {
        ("python3", 1, [m, tool, file]) if m == "-m" && tool == "json.tool" && operand(file) => {
            let (reason, at) = text.split_once(": line ")?;
            let (line, at) = at.split_once(" column ")?;
            let (column, offset) = at.strip_suffix(')')?.split_once(" (char ")?;
            if !matches!(
                reason,
                "Illegal trailing comma before end of object"
                    | "Illegal trailing comma before end of array"
                    | "Expecting property name enclosed in double quotes"
                    | "Expecting value"
                    | "Expecting ',' delimiter"
                    | "Extra data"
            ) || ![line, column, offset].into_iter().all(number)
            {
                return None;
            }
        }
        ("jq", 5, [_, file]) if operand(file) => {
            let (reason, at) = text
                .strip_prefix("jq: parse error: ")?
                .rsplit_once(" at line ")?;
            let (line, column) = at.split_once(", column ")?;
            if reason.is_empty() || reason.contains('\n') || !number(line) || !number(column) {
                return None;
            }
        }
        _ => return None,
    }
    Some(Recovery::new("json.syntax", InvalidInput, "Original JSON document at the reported line and column",
        "Inspect delimiters, quotes and the end of the document near the reported position. Check for incomplete input before editing a copy.",
        "Parse the corrected copy with a strict JSON parser and check that the required keys and values survived.").detail("invalid_format"))
}

fn python(file: &str, text: &str) -> Option<Recovery> {
    let lines: Vec<_> = text.split('\n').collect();
    let ["Traceback (most recent call last):", frame, source, error] = lines.as_slice() else {
        return None;
    };
    let (path, line) = frame
        .strip_prefix("  File \"")?
        .strip_suffix(", in <module>")?
        .split_once("\", line ")?;
    let message = error.strip_prefix("RuntimeError: ")?;
    if !number(line)
        || !(path == file || path.ends_with(&format!("/{file}")))
        || !source.trim_start().starts_with("raise RuntimeError(")
        || message.is_empty()
    {
        return None;
    }
    if message
        .rsplit_once("requires Python >=")
        .is_some_and(|(_, v)| version(v.trim()))
    {
        return Some(Recovery::new("python.version", VersionIncompatible, "Python version required by the application",
            "Compare the requirement declared by the application with the interpreter selected by this environment. Check the project metadata before switching interpreters.",
            "Confirm the selected environment satisfies the version range and rerun the application checks."));
    }
    Some(Recovery::new("python.application", Unknown, "Application error contract and input record",
        "The program raised its own RuntimeError. Review the failing condition and the application documentation before changing the environment.",
        "Reproduce with a known valid record and check the application result.").detail("unsupported"))
}

fn perl(args: &[String], code: i32, text: &str) -> Option<Recovery> {
    let [options @ .., file] = args else {
        return None;
    };
    if !operand(file) {
        return None;
    }
    if code == 2
        && options.is_empty()
        && text == format!("Can't open perl script \"{file}\": No such file or directory")
    {
        return Some(Recovery::new("perl.script", MissingResource, "Perl source path",
            "Check the script location relative to the original working directory and restore the expected source.",
            "Confirm the path resolves to the intended script before running it.").detail("missing_file"));
    }
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    let (problem, line) = first
        .strip_suffix('.')?
        .rsplit_once(&format!(" at {file} line "))?;
    if !number(line) {
        return None;
    }
    if code == 255
        && matches!(options, [s] if s == "-c")
        && rest.is_empty()
        && problem.starts_with("Can't find string terminator ")
        && problem.ends_with(" anywhere before EOF")
    {
        return Some(Recovery::new("perl.terminator", InvalidInput, "Unclosed string or here-document",
            "Find the opening delimiter near the reported line and check its matching terminator and escapes.",
            "Review the source before a syntax check because Perl can run BEGIN blocks during compilation.").detail("invalid_format"));
    }
    if rest != format!("BEGIN failed--compilation aborted at {file} line {line}.") {
        return None;
    }
    if code == 2
        && (options.is_empty() || matches!(options, [s] if s == "-I."))
        && problem.starts_with("Can't locate ")
        && problem.contains(".pm in @INC ")
    {
        return Some(Recovery::new("perl.module", DependencyUnavailable, "Module location and selected Perl environment",
            "Check the module namespace, case and declared dependency against the configured library paths. Avoid adding untrusted directories.",
            "Check the dependency in the same interpreter environment before running the project tests."));
    }
    let (required, actual) = problem
        .strip_prefix("Perl v")?
        .strip_suffix(", stopped")?
        .split_once(" required--this is only v")?;
    (code == 255 && options.is_empty() && version(required) && version(actual)).then(|| Recovery::new(
        "perl.version", VersionIncompatible, "Declared Perl version and installed interpreter",
        "Compare the required and reported versions. Select a compatible interpreter without weakening the declared requirement.",
        "Confirm the active interpreter version and test the script in its intended environment."))
}

fn make(target: &str, text: &str) -> Option<Recovery> {
    if text.contains('\n') {
        return None;
    }
    if let Some(name) = text
        .strip_prefix("make: *** No rule to make target '")
        .and_then(|s| s.strip_suffix(&format!("', needed by '{target}'.  Stop.")))
    {
        return operand(name).then(|| Recovery::new("make.prerequisite", DependencyUnavailable, "Prerequisite and producing rule",
            "Locate the required input or its generating rule. Check relative paths and included makefiles before rebuilding.",
            "Confirm the prerequisite is available before the target runs and inspect the resulting artifact."));
    }
    if text
        .strip_prefix("Makefile:")
        .and_then(|s| s.strip_suffix(": *** missing separator.  Stop."))
        .is_some_and(number)
    {
        return Some(Recovery::new("make.separator", ConfigurationInvalid, "Makefile syntax at the reported line",
            "Inspect the rule separator and recipe indentation. Check the configured recipe prefix before replacing leading spaces with a tab.",
            "Review the build file and confirm it parses in a trusted project environment."));
    }
    let (line, status) = text
        .strip_prefix("make: *** [Makefile:")?
        .split_once(&format!(": {target}] Error "))?;
    (number(line) && number(status)).then(|| Recovery::new("make.recipe", Unknown, "First failing command in the recipe",
        "The recipe reported a nonzero status. Inspect its earlier output, tool versions and working directory before deciding on a fix.",
        "Check the failing step separately in a trusted environment and verify its output.").detail("ambiguous"))
}

fn digest(flag: &str, file: &str, text: &str) -> Option<Recovery> {
    let name = flag.strip_prefix('-')?;
    if !operand(name) || !operand(file) {
        return None;
    }
    let mut lines = text.split('\n');
    let first = lines.next()?;
    if first == format!("dgst: Unknown option or message digest: {name}")
        && lines.next()? == "dgst: Use -help for summary."
        && lines.all(|s| {
            s.contains(":error:")
                && s.contains(":unsupported:")
                && s.contains(&format!("Algorithm ({name} :"))
        })
    {
        return Some(Recovery::new("openssl.digest", InvalidInput, "Required digest and configured provider",
            "Check the digest name against the installed provider and the application requirements. Do not silently substitute a different algorithm.",
            "Use the specified algorithm and compare against an independently trusted expected value."));
    }
    if first != format!("{file}: No such file or directory")
        || !lines.all(|s| {
            s.contains(":error:")
                && (s.ends_with(&format!("calling fopen({file}, r)"))
                    || s.contains(":BIO routines:file_ctrl:system lib:"))
        })
    {
        return None;
    }
    Some(Recovery::new("openssl.input", MissingResource, "Input file for the digest",
        "Check the original input path and restore the intended file before calculating the digest.",
        "Check the file identity and the digest against the approved reference.").detail("missing_file"))
}

pub(super) fn recognize(ctx: &ErrorContext, text: &str) -> Option<Recovery> {
    match (ctx.executable.as_str(), ctx.status, ctx.argv.as_slice()) {
        ("python3", 1, [file]) if operand(file) => python(file, text),
        ("python3" | "jq", _, _) => json_error(ctx, text),
        ("perl", code, args) => perl(args, code, text),
        ("make", 2, [target]) if operand(target) => make(target, text),
        ("openssl", 1, [mode, flag, file]) if mode == "dgst" => digest(flag, file, text),
        ("cc", 1, [file, lib, output, dest])
            if operand(file)
                && operand(dest)
                && output == "-o"
                && operand(lib.strip_prefix("-l")?) =>
        {
            let (linker, error) = text.split_once(": cannot find ")?;
            (matches!(linker, "ld" | "/bin/ld" | "/usr/bin/ld") && error == format!("{lib}: No such file or directory\ncollect2: error: ld returned 1 exit status")).then(|| Recovery::new(
                "cc.link_library", DependencyUnavailable, "Required library and linker search path",
                "Check the development library for the selected architecture, its linker name and the configured search directories. Keep required dependencies in the link step.",
                "Verify that the intended library resolves and the built program passes its tests."))
        }
        ("cc", 1, [flag, file]) if flag == "-fsyntax-only" && operand(file) => {
            let lines: Vec<_> = text.split('\n').collect();
            let [function, error, source, marker, note] = lines.as_slice() else {
                return None;
            };
            let (at, ident) = error
                .strip_prefix(file)?
                .strip_prefix(':')?
                .split_once(": error: '")?;
            let ident = ident.strip_suffix("' undeclared (first use in this function)")?;
            let (line, col) = at.split_once(':')?;
            (number(line) && number(col) && simple(ident) && function.starts_with(&format!("{file}: In function '"))
                && source.trim().starts_with(&format!("{line} | ")) && source.contains(ident)
                && marker.trim_start().starts_with('|') && marker.contains('^')
                && *note == format!("{file}:{at}: note: each undeclared identifier is reported only once for each function it appears in")).then(|| Recovery::new(
                "cc.undeclared", InvalidInput, "Identifier declaration, spelling and scope",
                "Locate the declaration, required header or feature guard. Check where the name is visible instead of inventing a value.",
                "Repeat the syntax check with the original include paths and compile flags."))
        }
        _ => None,
    }
}
