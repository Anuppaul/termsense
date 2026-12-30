//! Decisions involving files, services, configuration and user intent.
use super::{
    operand, simple, ErrorCategory::*, ErrorContext, Recovery, RepairSourceKind, ScopedPath,
};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

fn regular(root: &Path, name: &str) -> Option<()> {
    let file = ScopedPath::open(root, Path::new(name)).ok()?;
    let meta = file.metadata().ok()?;
    (meta.is_file() && meta.nlink() == 1 && file.effective_access(libc::R_OK).ok()?).then_some(())
}

fn cat_candidate(root: &Path, name: &str, directory: bool) -> Option<String> {
    let path = Path::new(name);
    let candidate = if directory {
        let dir = ScopedPath::open(root, path).ok()?;
        let names = dir.directory_names().ok()?;
        let [only] = names.as_slice() else {
            return None;
        };
        path.join(only).to_str()?.to_owned()
    } else {
        let parent = path.parent()?;
        regular(root, parent.to_str()?)?;
        parent
            .parent()?
            .join(path.file_name()?)
            .to_str()?
            .to_owned()
    };
    if !operand(&candidate) || candidate.len() > 256 {
        return None;
    }
    regular(root, &candidate)?;
    Some(candidate)
}

fn curl(args: &[String], code: i32, text: &str) -> Option<Recovery> {
    let mut urls = args.iter().filter_map(|arg| {
        arg.strip_prefix("http://")
            .or_else(|| arg.strip_prefix("https://"))
    });
    let authority = urls.next()?.split(['/', '?', '#']).next()?;
    if urls.next().is_some() || authority.contains('@') {
        return None;
    }
    let last = super::curl_diagnostic(text)?;
    match code {
        3 if matches!(last,
            "curl: (3) URL rejected: Port number was not a decimal number between 0 and 65535"
            | "curl: (3) URL using bad/illegal format or missing URL")
            && super::review::endpoint(args).is_some()
            && authority.rsplit_once(':')?.1.parse::<u16>().is_err() =>
        {
            Some(Recovery::new(
                "curl.port", InvalidInput, "Configured service port",
                "Read the listener port from the service configuration. Supply its decimal port or omit the explicit port only if the service uses the scheme default.",
                "Check the intended host, port, response status and response body.",
            ))
        }
        7 => {
            let (host, port) = if let Some((host, port)) = authority.rsplit_once(':') {
                (host, port.parse::<u16>().ok()?)
            } else {
                let url = args.iter().find(|arg| arg.starts_with("http://") || arg.starts_with("https://"))?;
                (authority, if url.starts_with("https://") { 443 } else { 80 })
            };
            let prefix = format!("curl: (7) Failed to connect to {host} port {port} after ");
            let message = last.strip_prefix(&prefix)?;
            let (elapsed, cause) = message.split_once(" ms: ")?;
            if !matches!(cause, "Could not connect to server" | "Couldn't connect to server" | "Connection refused") {
                return None;
            }
            elapsed.parse::<u64>().ok()?;
            Some(Recovery::new(
                "curl.connection", NetworkFailure, "Expected listener address, namespace and port",
                "Check that the intended service is running and bound to this address in the caller's network namespace. Compare the configured port with the request.",
                "Retry only the intended endpoint and confirm its application response.",
            ))
        }
        22 if last == "curl: (22) The requested URL returned error: 404"
            && args.iter().any(|s| matches!(s.as_str(), "-f" | "--fail" | "--fail-with-body")) =>
        {
            Some(Recovery::new(
                "curl.http_not_found", ServiceUnavailable, "Published route for the requested resource",
                "The server returned HTTP 404. Check the route, API version and path case with the service owner. Keep HTTP failure handling enabled.",
                "Confirm the requested resource returns the expected status and content. A working home page is insufficient.",
            ))
        }
        _ => None,
    }
}

fn certificate_error(text: &str, file: &str) -> bool {
    if text == format!("Could not find certificate from {file}") {
        return true;
    }
    let Some(rest) = text.strip_prefix(&format!("Could not read certificate from {file}\n")) else {
        return false;
    };
    let mut lines = rest.lines();
    while let Some(line) = lines.next() {
        if line == "Unable to load certificate" {
            return lines.next().is_none();
        }
        let Some((id, reason)) = line.split_once(":error:") else {
            return false;
        };
        if id.is_empty()
            || !id.bytes().all(|b| b.is_ascii_hexdigit())
            || !reason.contains(":STORE routines:")
            || !reason.contains(":unsupported:")
        {
            return false;
        }
    }
    false
}

fn trust_error(text: &str, file: &str) -> bool {
    let mut lines = text.lines();
    if lines.next() != Some(format!("Error loading file {file}").as_str()) {
        return false;
    }
    let mut found = false;
    for line in lines {
        let Some((id, reason)) = line.split_once(":error:") else {
            return false;
        };
        if id.is_empty()
            || !id.bytes().all(|b| b.is_ascii_hexdigit())
            || !(reason.contains(":asn1 encoding routines:")
                || reason.contains(":x509 certificate routines:"))
        {
            return false;
        }
        found |= reason.contains(":no certificate found:")
            || reason.contains(":no certificate or crl found:");
    }
    found
}

fn iso_precision(option: &str, text: &str) -> Option<Recovery> {
    let value = option.strip_prefix("--iso-8601=")?;
    let first = format!("date: invalid argument '{value}' for '--iso-8601'");
    let mut lines = text.lines();
    if !simple(value) || lines.next()? != first || lines.next()? != "Valid arguments are:" {
        return None;
    }
    let mut offered = false;
    for line in lines {
        if line == "Try 'date --help' for more information." {
            continue;
        }
        let choice = line.strip_prefix("  - '")?.strip_suffix('\'')?;
        if !simple(choice) || choice == value {
            return None;
        }
        offered |= choice == "date";
    }
    offered.then(|| Recovery::new(
        "date.precision", InvalidInput, "Required time precision",
        "Choose an advertised ISO precision. The date-only form omits the time of day.",
        "Check that the output contains exactly the date and time components the receiver expects.",
    ).replace(&[option.into()], 0, "--iso-8601=date", "Print the calendar date only, if that precision is sufficient."))
}

pub(super) fn recognize(ctx: &ErrorContext, text: &str, root: Option<&Path>) -> Option<Recovery> {
    let args = ctx.argv.as_slice();
    match (ctx.executable.as_str(), ctx.status, args) {
        ("cat", 1, [name]) if operand(name) => {
            let directory = text == format!("cat: {name}: Is a directory");
            if !directory && text != format!("cat: {name}: Not a directory") {
                return None;
            }
            let plan = if directory {
                Recovery::new(
                    "cat.directory", InvalidInput, "Intended readable file inside the directory",
                    "Choose the file whose contents you need. The specified path identifies a directory.",
                    "Confirm the selected entry is a readable regular file and its contents are expected.",
                )
            } else {
                Recovery::new(
                    "cat.path_component", MissingResource, "Correct directory path to the file",
                    "Check which path component is a file and correct the path before trying to read its child.",
                    "Confirm all parent components are directories and the final entry is the intended file.",
                ).detail("missing_directory")
            };
            if let Some(file) = root.and_then(|dir| cat_candidate(dir, name, directory)) {
                return Some(plan.replace(args, 0, &file,
                    "Read a different, currently readable file. Confirm its identity and that its contents are safe to display first.")
                    .observed(RepairSourceKind::ScopedFilesystemMetadata));
            }
            Some(plan)
        }
        ("jq", 3, [filter, ..]) if filter.starts_with('$') && simple(&filter[1..])
            && text.lines().map(str::trim_end).eq([
                format!("jq: error: {filter} is not defined at <top-level>, line 1:").as_str(),
                filter.as_str(), "jq: 1 compile error"
            ]) =>
        {
            Some(Recovery::new(
                "jq.variable", InvalidInput, "Variable value and JSON type",
                "Bind the name without its dollar sign before the quoted filter. Use --arg for a string or --argjson for a JSON value.",
                "Check the value and type on a small record. Keep secrets out of command arguments.",
            ))
        }
        ("openssl", 1, [mode, flag, file, output]) if mode == "x509" && flag == "-in"
            && output == "-noout" && operand(file)
            && certificate_error(text, file) =>
        {
            Some(Recovery::new(
                "openssl.certificate", InvalidInput, "Intended public certificate and encoding",
                "Confirm this is the expected certificate and check whether its source supplies PEM or DER. Select the matching input format.",
                "Inspect the expected public certificate's identity and validity dates. Parsing alone does not confirm trust.",
            ).detail("invalid_format"))
        }
        ("openssl", 1, [mode, flag, bundle, _]) if mode == "verify" && flag == "-CAfile"
            && operand(bundle) && trust_error(text, bundle) =>
        {
            Some(Recovery::new(
                "openssl.trust_file", InvalidInput, "Approved CA bundle from the configured trust source",
                "Restore the designated CA bundle from its trusted source. Never substitute the certificate being checked or bypass verification.",
                "Verify the expected chain against the approved CA bundle and ensure an unrelated chain still fails.",
            ).detail("invalid_format"))
        }
        ("make", 2, [target]) if operand(target)
            && text == format!("make: *** No rule to make target '{target}'.  Stop.") =>
        {
            Some(Recovery::new(
                "make.target", InvalidInput, "Intended target and project directory",
                "Check the selected Makefile and included files for the exact target name. Restore a missing rule or correct the working directory before building.",
                "Review the recipe and confirm it produces the expected artifact. Makefiles can execute commands even during inspection.",
            ))
        }
        ("date", 1, [mode, date]) if mode == "-d" && text == format!("date: invalid date '{date}'") => {
            let parts = date.split('-').collect::<Vec<_>>();
            let [year, month, day] = parts.as_slice() else {
                return None;
            };
            if year.len() != 4 || month.len() != 2 || day.len() != 2
                || !date.bytes().all(|b| b.is_ascii_digit() || b == b'-')
            {
                return None;
            }
            Some(Recovery::new(
                "date.calendar", InvalidInput, "Calendar date and source date order",
                "Check the original year, month and day. Use YYYY-MM-DD with a month from 01 to 12 and a day valid for that month and year.",
                "Format the corrected value back to a calendar date and compare all three fields with the original source.",
            ))
        }
        ("date", 1, [option]) => iso_precision(option, text),
        ("dd", 1, _) if text.starts_with("dd: invalid number: ") => {
            let token = text.strip_prefix("dd: invalid number: '")?.strip_suffix('\'')?;
            if !simple(token) || !args.iter().any(|s| s.strip_prefix("bs=") == Some(token)) {
                return None;
            }
            Some(Recovery::new(
                "dd.block_size", InvalidInput, "Positive block size in bytes and a safe output destination",
                "Replace the bs value with a positive decimal byte count or a supported size suffix. Review if= and of= before any copy because the output may be truncated.",
                "Test using disposable files. Check copied byte counts and confirm the source was unchanged.",
            ))
        }
        ("dd", 1, _) if args.iter().any(|s| s == "conv=excl")
            && args.iter().filter_map(|s| s.strip_prefix("of=")).any(|name| operand(name) && text == format!("dd: failed to open '{name}': File exists")) =>
        {
            Some(Recovery::new(
                "dd.output_exists", ResourceConflict, "A new, unused output path",
                "Keep conv=excl. Choose an unused path on the intended filesystem and verify the input and output roles before writing.",
                "Compare byte counts and confirm the existing destination was preserved.",
            ))
        }
        ("sha256sum", 1, [flags @ .., file]) if operand(file)
            && flags.iter().any(|s| s == "-c" || s == "--check")
            && text == format!("sha256sum: {file}: no properly formatted checksum lines found") =>
        {
            Some(Recovery::new(
                "sha256sum.manifest", InvalidInput, "Authentic checksum manifest and matching data files",
                "Retrieve the matching manifest from its approved publisher. Check its line format and filename paths. Do not generate a new expected value from the file under test.",
                "Run strict verification using the trusted manifest and confirm all expected files pass.",
            ).detail("invalid_format"))
        }
        ("ln", 1, [source, destination]) if operand(source) && operand(destination)
            && text == format!("ln: failed to create hard link '{destination}': File exists") =>
        {
            Some(Recovery::new(
                "ln.destination", ResourceConflict, "An unused link name on the same filesystem",
                "Inspect the existing name and keep it intact. Choose a new name on the source filesystem without forcing replacement.",
                "Check that the source and the new link share device and inode and that the old destination is unchanged.",
            ))
        }
        ("patch", 2, [mode, source, diff]) if mode == "--batch" && operand(source) && operand(diff) => {
            if ctx.native_guidance.is_some_and(|g| g.id == "patch.input_format") {
                Some(Recovery::new(
                    "patch.format", InvalidInput, "Reviewed patch for the target revision",
                    "Obtain a unified diff with file headers and change hunks. Inspect paths and changes before running a dry run against the intended revision.",
                    "Check the dry run has no failed hunks or unexpected offsets before considering any write.",
                ).detail("invalid_format"))
            } else if text == format!("patch: **** Can't open patch file {diff} : No such file or directory") {
                Some(Recovery::new(
                    "patch.missing", MissingResource, "Path to the reviewed patch file",
                    "Resolve the patch path relative to the original working directory. Restore the reviewed diff from its source and check the target path.",
                    "Use --dry-run with the intended target and check that every hunk applies cleanly.",
                ).detail("missing_file"))
            } else {
                None
            }
        }
        ("curl", status, _) => curl(args, status, text),
        _ => None,
    }
}
