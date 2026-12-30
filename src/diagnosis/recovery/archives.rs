//! Only inspect local, bounded headers. A different stream is a candidate
//! for a read-only test, never a substitute for restoring damaged data.
use super::{operand, ErrorCategory::*, ErrorContext, Recovery, RepairSourceKind, ScopedPath};
use crate::diagnosis::repair_local::{filesystem::ObservationError, FileFormat};
use std::path::Path;

fn zip_member(bytes: &[u8]) -> Option<&str> {
    // Only the simple, single-member ZIP layout with no archive comment.
    let end = bytes.len().checked_sub(22)?;
    let footer = bytes.get(end..)?;
    if !bytes.starts_with(b"PK\x03\x04")
        || !footer.starts_with(b"PK\x05\x06\0\0\0\0\x01\0\x01\0")
        || footer[20..] != [0, 0]
    {
        return None;
    }
    let size = u32::from_le_bytes(footer[12..16].try_into().ok()?) as usize;
    let offset = u32::from_le_bytes(footer[16..20].try_into().ok()?) as usize;
    let directory = bytes.get(offset..end)?;
    if size != directory.len() || size < 46 || !directory.starts_with(b"PK\x01\x02") {
        return None;
    }
    let length = u16::from_le_bytes(directory[28..30].try_into().ok()?) as usize;
    let name = directory.get(46..46 + length)?;
    if offset < 30 + length
        || directory[42..46] != [0; 4]
        || directory[28..30] != bytes[26..28]
        || bytes.get(30..30 + length)? != name
    {
        return None;
    }
    let name = std::str::from_utf8(name).ok()?;
    (name.len() <= 128 && operand(name)).then_some(name)
}

fn format(program: &str) -> Option<(FileFormat, &'static str)> {
    Some(match program {
        "tar" => (FileFormat::Tar, "tar"),
        "unzip" => (FileFormat::Zip, "zip"),
        "gzip" => (FileFormat::Gzip, "gz"),
        "bzip2" => (FileFormat::Bzip2, "bz2"),
        "xz" => (FileFormat::Xz, "xz"),
        _ => return None,
    })
}

// Consider two small streams together only when every byte of one is
// present at the beginning of the other. A shared magic number is insufficient.
// The result is only a candidate for an integrity test, never for extraction.
fn longer_copy(
    root: &Path,
    input: &Path,
    kind: FileFormat,
    first: &str,
    second: &str,
) -> Option<String> {
    if !matches!(kind, FileFormat::Gzip | FileFormat::Bzip2 | FileFormat::Xz) {
        return None;
    }
    let sample = |name: &str| {
        if !operand(name) {
            return None;
        }
        let path = input.with_file_name(name);
        let file = ScopedPath::open(root, &path).ok()?;
        let (bytes, len) = file.read_small_file().ok()?;
        if len < kind.minimum_size() || FileFormat::detect(&bytes[..len]) != Some(kind) {
            return None;
        }
        Some((path.to_str()?.to_owned(), bytes, len))
    };
    let (a, a_bytes, a_len) = sample(first)?;
    let (b, b_bytes, b_len) = sample(second)?;
    let a_data = &a_bytes[..a_len];
    let b_data = &b_bytes[..b_len];
    let candidate = if a_len > b_len && a_data.starts_with(b_data) {
        a
    } else if b_len > a_len && b_data.starts_with(a_data) {
        b
    } else {
        return None;
    };
    (candidate.len() <= 256).then_some(candidate)
}

fn alternative(root: &Path, program: &str, name: &str, missing: bool) -> Option<String> {
    let (kind, ext) = format(program)?;
    let path = Path::new(name);
    if path.extension()?.to_str()? != ext {
        return None;
    }
    let original = ScopedPath::open(root, path).ok()?;
    let absent = matches!(original.metadata(), Err(ObservationError::Missing));
    if absent != missing || (!missing && original.read_header().is_err()) {
        return None;
    }
    let parent = original.parent_path().ok()?;
    let entries = parent.directory_names().ok()?;
    let mut choices = entries.iter().filter(|item| {
        Path::new(item).extension().and_then(|s| s.to_str()) == Some(ext)
            && Some(item.as_str()) != path.file_name().and_then(|s| s.to_str())
    });
    let other = choices.next()?;
    if let Some(second) = choices.next() {
        if choices.next().is_some() {
            return None;
        }
        return longer_copy(root, path, kind, other, second);
    }
    if !operand(other) {
        return None;
    }
    let candidate = path.with_file_name(other);
    let file = ScopedPath::open(root, &candidate).ok()?;
    let (bytes, len) = file.read_header().ok()?;
    if len < kind.minimum_size() || FileFormat::detect(&bytes[..len]) != Some(kind) {
        return None;
    }
    let candidate = candidate.to_str()?;
    (candidate.len() <= 256).then(|| candidate.to_owned())
}

fn archive_failure(
    context: &ErrorContext,
    root: Option<&Path>,
    name: &str,
    missing: bool,
    truncated: bool,
) -> Recovery {
    let plan = if missing {
        Recovery::new(
            "archive.missing", MissingResource, "Intended archive location",
            "Check the input path and working directory. Restore the requested stream or identify the intended archive before testing it.",
            "Test or list the intended file without extracting it. Confirm the expected contents.",
        ).detail("missing_file")
    } else if truncated {
        Recovery::new(
            "archive.truncated", InvalidInput, "Complete copy from the original source",
            "The decoder reached the end too early. Keep the partial copy and obtain the full stream or remaining parts.",
            "Check the source size and run the format's integrity test on the complete copy.",
        ).detail("invalid_format")
    } else {
        Recovery::new(
            "archive.format", InvalidInput, "Expected archive format or original download",
            "Check the file signature against the requested format. Retrieve a complete archive if the input is a text response or an incomplete download.",
            "Use a read-only listing or integrity test and confirm the expected archive before extraction.",
        ).detail("invalid_format")
    };
    let Some(candidate) = root.and_then(|dir| alternative(dir, &context.executable, name, missing))
    else {
        return plan;
    };
    plan.replace(&context.argv, 1, &candidate,
        "Confirm the candidate first. Test or list the matching sibling, using the longer stream when one small copy is an exact prefix. The original file remains unchanged.")
        .observed(RepairSourceKind::ScopedFileHeader)
}

fn member(context: &ErrorContext, root: Option<&Path>, name: &str, requested: &str) -> Recovery {
    let plan = Recovery::new(
        "archive.member", InvalidInput, "Exact member path including directories and case",
        "List the archive first. Use tar -tf or unzip -Z1 with the archive path and compare full member names before selecting one.",
        "Check that the read-only listing or test selects the intended member without a missing-name warning.",
    );
    if context.executable == "tar" {
        if let Some(found) = root
            .and_then(|dir| super::tar::candidate(dir, name))
            .filter(|s| s != requested)
        {
            return plan
                .replace(
                    &context.argv,
                    2,
                    &found,
                    "List the sole regular TAR member only if intended. No data is extracted.",
                )
                .observed(RepairSourceKind::ScopedFileHeader);
        }
    }
    if context.executable == "unzip" {
        if let Some((bytes, len)) = root
            .and_then(|dir| ScopedPath::open(dir, Path::new(name)).ok())
            .and_then(|file| file.read_small_file().ok())
        {
            if let Some(found) = zip_member(&bytes[..len]).filter(|s| *s != requested) {
                return plan.replace(&context.argv, 2, found,
                    "Test the sole ZIP member only if it is the intended entry. No data is extracted.")
                    .observed(RepairSourceKind::ScopedFileHeader);
            }
        }
    }
    plan
}

fn bzip_failure(text: &str, file: &str) -> Option<bool> {
    let first = text.strip_suffix("\n\nYou can use the `bzip2recover' program to attempt to recover\ndata from undamaged sections of corrupted files.\n")
        .unwrap_or(text);
    if first == format!("bzip2: {file}: file ends unexpectedly") {
        Some(true)
    } else if first == format!("bzip2: {file}: bad magic number (file not created by bzip2)") {
        Some(false)
    } else {
        None
    }
}

fn memory_limit(text: &str, name: &str, flag: &str) -> Option<u32> {
    let prefix = format!("xz: {name}: Memory usage limit reached\nxz: ");
    let line = text.strip_prefix(&prefix)?;
    let (required, limit) = line.split_once(" MiB of memory is required. The limit is ")?;
    let limit = limit.strip_suffix(" MiB.")?.parse::<u32>().ok()?;
    if super::choice::mib(flag).is_some_and(|value| value != limit) {
        return None;
    }
    required.parse().ok()
}

pub(super) fn recognize(ctx: &ErrorContext, text: &str, root: Option<&Path>) -> Option<Recovery> {
    let program = ctx.executable.as_str();
    let args = ctx.argv.as_slice();
    let failure =
        |file: &str, missing, short| Some(archive_failure(ctx, root, file, missing, short));
    match (program, ctx.status, args) {
        ("tar", 2, [mode, name]) if mode == "-tf" && operand(name) => {
            if text == format!("tar: {name}: Cannot open: No such file or directory\ntar: Error is not recoverable: exiting now") {
                failure(name, true, false)
            } else if ctx.native_guidance?.id == "tar.archive_format" {
                failure(name, false, false)
            } else {
                None
            }
        }
        ("tar", 2, [mode, name, entry]) if mode == "-tf" && operand(name) && operand(entry)
            && text.lines().next()? == format!("tar: {entry}: Not found in archive")
            && ctx.native_guidance?.id == "tar.member_missing" =>
        {
            Some(member(ctx, root, name, entry))
        }
        ("unzip", 9, [mode, name]) if mode == "-t" && operand(name) && text.is_empty() => {
            // Info-ZIP writes these diagnostics on stdout. Status 9 alone is ambiguous.
            if let Some(file) = root.and_then(|dir| ScopedPath::open(dir, Path::new(name)).ok()) {
                match file.metadata() {
                    Err(ObservationError::Missing) => return failure(name, true, false),
                    Ok(meta) if meta.is_file() => {
                        if let Ok((bytes, len)) = file.read_small_file() {
                            if !bytes[..len].windows(4).any(|w| w == b"PK\x05\x06") {
                                return failure(name, false, false);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Some(Recovery::new(
                "unzip.open", InvalidInput, "Archive location and readable ZIP directory",
                "Check the archive path and the integrity of the last part. The exit status alone cannot distinguish a missing file from a damaged ZIP.",
                "Confirm unzip -t finds the file and completes the integrity test.",
            ))
        }
        ("unzip", 11, [mode, name, entry]) if mode == "-t" && text.is_empty()
            && operand(name) && operand(entry) => Some(member(ctx, root, name, entry)),
        ("unzip", 2, [archive, mode, name]) if mode == "-d" && operand(archive) && operand(name)
            && text == format!("checkdir:  cannot create extraction directory: {name}\n           File exists") =>
        {
            Some(Recovery::new(
                "unzip.destination", InvalidInput, "New empty extraction directory",
                "The destination cannot be created as a directory. Keep the existing entry and select a separate empty directory after inspecting the member paths.",
                "Check that extracted files stay under the intended directory and the previous entry is unchanged.",
            ))
        }
        ("gzip" | "bzip2" | "xz", status, [mode, name])
            if matches!(mode.as_str(), "-t" | "--test") && operand(name) =>
        {
            match (program, status) {
                ("gzip" | "xz", 1) if text == format!("{program}: {name}: No such file or directory") => failure(name, true, false),
                ("bzip2", 1) if text == format!("bzip2: Can't open input {name}: No such file or directory.") => failure(name, true, false),
                ("bzip2", 2) => failure(name, false, bzip_failure(text, name)?),
                ("gzip", 1) if text.trim_start_matches('\n') == format!("gzip: {name}: unexpected end of file") => failure(name, false, true),
                ("gzip", 1) if text.trim_start_matches('\n') == format!("gzip: {name}: not in gzip format") => failure(name, false, false),
                ("xz", 1) if text == format!("xz: {name}: File format not recognized") => failure(name, false, false),
                _ => None,
            }
        }
        ("gzip", 2, [mode, name]) | ("bzip2", 1, [mode, name])
            if mode == "-k" && operand(name)
                && ((program == "gzip" && text == format!("gzip: {name}.gz already exists;\tnot overwritten"))
                    || (program == "bzip2" && text == format!("bzip2: Output file {name}.bz2 already exists."))) =>
        {
            Some(Recovery::new(
                "archive.output_exists", ResourceConflict, "Unused destination for compressed data",
                "Keep the existing output. Use -c only with a binary-safe consumer or a newly created destination protected against overwrite. Never force replacement.",
                "Test the newly written stream and confirm both the original input and prior output are unchanged.",
            ))
        }
        ("xz", 1, [limit, mode, name]) if limit.starts_with("--memlimit-decompress=")
            && mode == "-t" && operand(name) =>
        {
            let required = memory_limit(text, name, limit)?;
            let mut plan = Recovery::new(
                "xz.memory_limit", ResourceExhausted, "Available memory budget for the decoder",
                "Inspect the stream's decoder requirement with xz --list --verbose. Choose an explicit limit within the available budget and allow for rounding.",
                "Repeat the integrity test under the approved limit and check that decoding completes without a memory error.",
            );
            plan.required_mib = Some(required);
            Some(plan)
        }
        _ => None,
    }
}
