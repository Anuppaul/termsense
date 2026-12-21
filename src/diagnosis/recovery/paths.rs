//! Bind native path failures to the operation that consumes the operand.
use super::super::repair_local::filesystem::ObservationError;
use super::{operand, ErrorCategory::*, ErrorContext, Recovery, ScopedPath};
use std::path::Path;

fn missing(issue: &'static str, role: &'static str) -> Recovery {
    Recovery::new(issue, MissingResource, role,
        "Resolve the named input from the original working directory. Check parent directories and link targets before restoring it from the expected source.",
        "Check that the same account can read the intended file and confirm its identity before retrying.").detail("missing_file")
}

fn directory(issue: &'static str) -> Recovery {
    Recovery::new(issue, MissingResource, "Intended parent directory and filesystem",
        "Check the destination parent and mount before creating anything. Preserve any existing output.",
        "Verify that the intended parent exists and is writable, then check that the output name is unused.").detail("missing_directory")
}

fn patch(root: &Path, src: &str, diff: &str) -> Option<Recovery> {
    if !operand(src) || !operand(diff) || src == diff {
        return None;
    }
    let input = ScopedPath::open(root, Path::new(src)).ok()?;
    let changes = ScopedPath::open(root, Path::new(diff)).ok()?;
    if !changes.metadata().ok()?.is_file() || !changes.effective_access(libc::R_OK).ok()? {
        return None;
    }
    match input.metadata() {
        Err(ObservationError::Missing) => Some(missing("patch.original", "Original file and revision expected by the patch")),
        Ok(meta) if meta.is_file() && input.effective_access(libc::R_OK).ok()? => Some(Recovery::new(
            "patch.rejected", InvalidInput, "Dry-run output and original source revision",
            "The dry run rejected changes. Check standard output for failed hunks, offsets or a reversed patch. Compare the base revision before editing.",
            "Repeat the dry run against the expected source and check every hunk before applying changes.")),
        _ => None,
    }
}

pub(super) fn recognize(ctx: &ErrorContext, text: &str, root: Option<&Path>) -> Option<Recovery> {
    const ABSENT: &str = "No such file or directory";
    match (ctx.executable.as_str(), ctx.status, ctx.argv.as_slice()) {
        ("awk", 2, [mode, script, input]) if mode == "-f" && operand(script) && operand(input)
            && text == format!("awk: cannot open \"{script}\" ({ABSENT})") =>
            Some(missing("awk.program", "AWK program supplied to -f")),
        ("awk", 2, [script, input]) if !script.starts_with('-') && operand(input)
            && text == format!("awk: cannot open \"{input}\" ({ABSENT})") =>
            Some(missing("awk.records", "AWK input records")),
        ("cat", 1, [file]) if operand(file) && text == format!("cat: {file}: {ABSENT}") => {
            let path = ScopedPath::open(root?, Path::new(file)).ok()?;
            path.link_target().ok()?;
            Some(missing("cat.link", "Intended target of the symbolic link"))
        }
        ("stat", 1, [flags @ .., file]) if operand(file)
            && (flags.is_empty() || matches!(flags, [s] if s == "-L" || s == "--dereference"))
            && (text == format!("stat: cannot statx '{file}': {ABSENT}") || text == format!("stat: cannot stat '{file}': {ABSENT}")) =>
            Some(missing("stat.path", "Metadata target and link dereference mode")),
        ("find", 1, [base, flag, kind]) if operand(base) && flag == "-type" && kind.len() == 1
            && text == format!("find: '{base}': {ABSENT}") =>
            Some(Recovery::new("find.root", MissingResource, "Search root",
                "Resolve the starting path before changing the search expression. Confirm whether a directory or single entry was intended.",
                "Check the search root and compare the results with a known entry.").detail("missing_directory")),
        ("diff", 2, [a,b]) if operand(a) && operand(b) => {
            let name = text.strip_prefix("diff: ")?.strip_suffix(": No such file or directory")?;
            if name == a || name == b {
                return Some(missing("diff.input", "Named comparison input"));
            }
            for (dir, other) in [(a,b),(b,a)] {
                if Path::new(dir).join(Path::new(other).file_name()?) == Path::new(name)
                    && ScopedPath::open(root?, Path::new(dir)).ok()?.metadata().ok()?.is_dir() {
                    return Some(missing("diff.counterpart", "Matching filename inside the comparison directory"));
                }
            }
            None
        }
        ("date", 1, [arg, file]) if matches!(arg.as_str(), "-r" | "--reference")
            && operand(file) && text == format!("date: {file}: {ABSENT}") =>
            Some(missing("date.reference", "Timestamp reference file")),
        ("dd", 1, [input, output, tail @ ..]) if tail.is_empty() || matches!(tail, [s] if s == "status=none") => {
            let src = input.strip_prefix("if=")?;
            let dest = output.strip_prefix("of=")?;
            if src == dest || !operand(src) || !operand(dest) { return None; }
            if text == format!("dd: failed to open '{src}': {ABSENT}") {
                Some(missing("dd.source", "Source named by if="))
            } else if dest.contains('/') && text == format!("dd: failed to open '{dest}': {ABSENT}") {
                Some(directory("dd.parent"))
            } else { None }
        }
        ("ln", 1, [src, dest]) if operand(src) && operand(dest) => {
            if text == format!("ln: failed to access '{src}': {ABSENT}") {
                Some(missing("ln.source", "Hard-link source"))
            } else if dest.contains('/') && text == format!("ln: failed to create hard link '{dest}' => '{src}': {ABSENT}") {
                Some(directory("ln.parent"))
            } else if text == format!("ln: {src}: hard link not allowed for directory") {
                Some(Recovery::new("ln.directory", InvalidInput, "Required link semantics",
                    "An ordinary hard link cannot reference this directory. Review whether a symbolic link is appropriate and how relative paths will resolve.",
                    "Check the link target from its destination directory and confirm the original tree is unchanged."))
            } else { None }
        }
        ("sha256sum", 1, [mode, manifest]) if mode == "-c" && operand(manifest) => {
            if text == "sha256sum: WARNING: 1 computed checksum did NOT match" {
                return Some(Recovery::new("sha256sum.mismatch", InvalidInput, "Trusted release and matching payload",
                    "Keep the failed payload out of use. Confirm the release and obtain an authentic manifest and fresh file independently.",
                    "Repeat verification against the trusted manifest. Do not regenerate the expected digest from the rejected file."));
            }
            let payload = text.strip_prefix("sha256sum: ")?.strip_suffix(": No such file or directory\nsha256sum: WARNING: 1 listed file could not be read")?;
            (operand(payload) && payload != manifest).then(|| missing("sha256sum.payload", "Payload listed inside the checksum manifest"))
        }
        ("patch", 1, [mode, dry, src, diff]) if mode == "--batch" && dry == "--dry-run" && text.is_empty() =>
            patch(root?,src,diff),
        ("curl", 37, [flag, url]) if flag == "--fail" => {
            let file = url.strip_prefix("file://")?;
            if !file.starts_with('/') || text != format!("curl: (37) Couldn't open file {file}") { return None; }
            let scoped = ScopedPath::open(root?,Path::new(file)).ok()?;
            matches!(scoped.metadata(),Err(ObservationError::Missing)).then(|| missing("curl.local_file", "Local file named by the file URL"))
        }
        _ => None,
    }
}
