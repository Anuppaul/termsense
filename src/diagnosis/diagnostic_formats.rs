//! Program-owned diagnostic headers. These mappings describe reported symptoms.
use serde::Serialize;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Format {
    RustCompiler,
    PythonException,
    NodeError,
    CurlCode,
    GitDiagnostic,
    OsFailure,
    PackageDiagnostic,
    ShellDiagnostic,
    NetworkDiagnostic,
    ContainerDiagnostic,
    SystemdDiagnostic,
    StorageDiagnostic,
    DeviceDiagnostic,
}

#[derive(Serialize)]
pub(super) struct Observation {
    pub(super) line: usize,
    pub(super) format: Format,
    pub(super) identifier: String,
    pub(super) diagnostic: Option<&'static str>,
}

type Parsed<'a> = (Format, &'a str, Option<&'static str>);

fn known<'a>(format: Format, identifier: &'a str, diagnostic: &'static str) -> Parsed<'a> {
    (format, identifier, Some(diagnostic))
}

fn token(s: &str) -> bool {
    !s.is_empty() && s.len() <= 48 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn rust(line: &str) -> Option<Parsed<'_>> {
    use Format::RustCompiler;
    if let Some((code, _)) = line.strip_prefix("error[").and_then(|s| s.split_once("]:")) {
        if code.len() != 5
            || !code.starts_with('E')
            || !code[1..].bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let diagnostic = match code {
            "E0308" | "E0271" => Some("rust.type_mismatch"),
            "E0432" | "E0433" => Some("rust.unresolved_import"),
            "E0499" | "E0502" | "E0503" | "E0505" | "E0506" | "E0507" | "E0515" | "E0596"
            | "E0597" | "E0716" => Some("rust.borrow_conflict"),
            _ => None,
        };
        return Some((RustCompiler, code, diagnostic));
    }
    let error = line.strip_prefix("error: ")?;
    if error.starts_with("failed to parse manifest") {
        return Some(known(
            RustCompiler,
            "manifest_parse",
            "rust.manifest_invalid",
        ));
    }
    if error.starts_with("linking with ") && error.contains(" failed:") {
        return Some(known(RustCompiler, "linker_exit", "rust.linker_failure"));
    }
    if error.starts_with("could not compile ") || error.starts_with("aborting due to ") {
        return None; // Wrapper summaries are not independent failure assertions.
    }
    Some((RustCompiler, "uncoded_error", None))
}

fn python(line: &str, traceback: bool) -> Option<Parsed<'_>> {
    use Format::PythonException;
    let (name, message) = line.split_once(':').unwrap_or((line, ""));
    if !token(name)
        || !(name.ends_with("Error") || name.ends_with("Exception") || name == "KeyboardInterrupt")
    {
        return None;
    }
    let diagnostic = match name {
        "ModuleNotFoundError" if message.contains("partially initialized module") => {
            Some("python.circular_import")
        }
        "ModuleNotFoundError" => Some("python.module_missing"),
        "ImportError"
            if message.contains("partially initialized module")
                && message.contains("circular import") =>
        {
            Some("python.circular_import")
        }
        "ImportError" if message.trim_start().starts_with("cannot import name ") => {
            Some("python.import_symbol_missing")
        }
        "SyntaxError" | "IndentationError" | "TabError" => Some("python.syntax_error"),
        "TypeError" => Some("python.type_error"),
        "ValueError" => Some("python.value_error"),
        "FileNotFoundError" => Some("filesystem.path_missing"),
        "NotADirectoryError" => Some("filesystem.not_directory"),
        "IsADirectoryError" => Some("filesystem.is_directory"),
        "FileExistsError" => Some("filesystem.already_exists"),
        "PermissionError" => Some("system.permission_denied"),
        "BrokenPipeError" => Some("network.broken_pipe"),
        "MemoryError" => Some("system.memory_allocation"),
        "OSError" => match message
            .trim_start()
            .strip_prefix("[Errno ")
            .and_then(|s| s.split_once(']'))
            .map(|(code, _)| code)
        {
            Some("5") => Some("storage.io_error"),
            Some("12") => Some("system.memory_allocation"),
            Some("28") => Some("storage.allocation_failed"),
            Some("30") => Some("filesystem.read_only"),
            Some("122") => Some("storage.quota_exceeded"),
            _ => None,
        },
        _ if traceback
            || matches!(
                name,
                "RuntimeError"
                    | "ZeroDivisionError"
                    | "OverflowError"
                    | "AttributeError"
                    | "NameError"
                    | "IndexError"
                    | "KeyError"
                    | "AssertionError"
                    | "StopIteration"
            ) =>
        {
            None
        }
        _ => return None,
    };
    Some((PythonException, name, diagnostic))
}

fn node(line: &str, node_trace: bool) -> Option<Parsed<'_>> {
    use Format::NodeError;
    if node_trace {
        if let Some(code) = line
            .trim_start()
            .strip_prefix("code: '")
            .and_then(|s| s.split_once('\''))
            .map(|(code, _)| code)
        {
            if let Some(found) = node_code(code) {
                return Some(found);
            }
        }
    }
    for prefix in ["Error [", "TypeError [", "SyntaxError ["] {
        if let Some((code, _)) = line.strip_prefix(prefix).and_then(|s| s.split_once("]:")) {
            return node_code(code).or(Some((NodeError, "structured_error", None)));
        }
    }
    let (name, message) = line.split_once(": ")?;
    if name == "Error" {
        if message.starts_with("Cannot find module ") {
            return Some(known(
                NodeError,
                "module_lookup_error",
                "node.module_missing",
            ));
        }
        if let Some(found) = message.split_ascii_whitespace().next().and_then(node_code) {
            return Some(found);
        }
    }
    if message.starts_with("Error parsing ") && message.contains("/package.json:") {
        return Some(known(
            NodeError,
            "package_metadata_parse",
            "node.invalid_package_json",
        ));
    }
    match name {
        "TypeError" => Some(known(NodeError, "TypeError", "node.type_error")),
        "Error" | "RangeError" | "ReferenceError" | "SyntaxError" | "URIError" | "EvalError"
        | "AggregateError" => Some((NodeError, name, None)),
        _ => None,
    }
}

fn node_code(code: &str) -> Option<Parsed<'_>> {
    use Format::NodeError;
    let diagnostic = match code {
        "MODULE_NOT_FOUND" | "ERR_MODULE_NOT_FOUND" => Some("node.module_missing"),
        "ERR_REQUIRE_ESM" | "ERR_REQUIRE_ASYNC_MODULE" => Some("node.esm_incompatible"),
        "ERR_INVALID_PACKAGE_CONFIG" => Some("node.invalid_package_json"),
        "ERR_INVALID_ARG_TYPE" => Some("node.type_error"),
        "EADDRINUSE" => Some("node.port_in_use"),
        "EADDRNOTAVAIL" => Some("network.address_unavailable"),
        "ECONNRESET" => Some("network.connection_reset"),
        "EPIPE" => Some("network.broken_pipe"),
        "ENOENT" => Some("filesystem.path_missing"),
        "ENOTDIR" => Some("filesystem.not_directory"),
        "EISDIR" => Some("filesystem.is_directory"),
        "EEXIST" => Some("filesystem.already_exists"),
        _ if code.starts_with("ERR_") && token(code) => None,
        _ => return None,
    };
    Some((NodeError, code, diagnostic))
}

fn curl(status: i32, line: &str) -> Option<Parsed<'_>> {
    let (code, message) = line.strip_prefix("curl: (")?.split_once(')')?;
    let numeric = code.parse::<u8>().ok().filter(|n| *n != 0)?;
    if !code.bytes().all(|b| b.is_ascii_digit()) || code.len() > 3 {
        return None;
    }
    let diagnostic = if i32::from(numeric) == status {
        match numeric {
            5 => Some("network.proxy_failure"),
            6 => Some("network.dns_resolution"),
            7 if message.to_ascii_lowercase().contains("connection refused") => {
                Some("network.connection_refused")
            }
            7 if message
                .to_ascii_lowercase()
                .contains("network is unreachable") =>
            {
                Some("network.network_unreachable")
            }
            22 => Some("network.http_error"),
            28 if message.to_ascii_lowercase().contains("connect") => {
                Some("network.connection_timeout")
            }
            35 => Some("network.tls_handshake"),
            60 => Some("network.tls_certificate"),
            _ => None,
        }
    } else {
        None
    };
    Some((Format::CurlCode, code, diagnostic))
}

fn git(line: &str) -> Option<Parsed<'_>> {
    if line.starts_with("CONFLICT (") && line.contains("): ") {
        return Some(known(
            Format::GitDiagnostic,
            "merge_conflict",
            "git.merge_conflict",
        ));
    }
    let (severity, message) = line.split_once(": ")?;
    let object_name = message.to_ascii_lowercase();
    let diagnostic = match severity {
        "fatal"
            if object_name.starts_with("not a valid object name ")
                || object_name.starts_with("not a valid object name: ")
                || object_name.starts_with("invalid object name ") =>
        {
            Some("git.reference_missing")
        }
        "fatal" if message.starts_with("not a git repository") => Some("git.repository_missing"),
        "fatal" if message.starts_with("Authentication failed for ") => {
            Some("git.authentication_failure")
        }
        "fatal"
            if message.starts_with("reference is not a tree: ")
                || message.starts_with("invalid reference: ")
                || message.starts_with("bad revision ")
                || message.starts_with("ambiguous argument ")
                    && message.contains("unknown revision") =>
        {
            Some("git.reference_missing")
        }
        "fatal"
            if message.starts_with("The current branch ")
                && message.ends_with(" has no upstream branch.") =>
        {
            Some("git.upstream_missing")
        }
        "fatal" if message.starts_with("refusing to merge unrelated histories") => {
            Some("git.unrelated_histories")
        }
        "error"
            if message.starts_with("pathspec ")
                && message.ends_with(" did not match any file(s) known to git") =>
        {
            Some("git.reference_missing")
        }
        "error"
            if message
                .starts_with("Your local changes to the following files would be overwritten") =>
        {
            Some("git.dirty_worktree")
        }
        "fatal" => None,
        _ => return None,
    };
    Some((Format::GitDiagnostic, severity, diagnostic))
}

fn errno_suffix(line: &str, format: Format) -> Option<Parsed<'_>> {
    let (_, message) = line.rsplit_once(": ")?;
    let (code, diagnostic) = match message.trim_end_matches('.') {
        "No such file or directory" => ("ENOENT", "filesystem.path_missing"),
        "Not a directory" => ("ENOTDIR", "filesystem.not_directory"),
        "Is a directory" => ("EISDIR", "filesystem.is_directory"),
        "File exists" => ("EEXIST", "filesystem.already_exists"),
        "Too many levels of symbolic links" => ("ELOOP", "filesystem.symlink_loop"),
        "File name too long" => ("ENAMETOOLONG", "filesystem.name_too_long"),
        "Permission denied" => ("EACCES", "system.permission_denied"),
        "Input/output error" => ("EIO", "storage.io_error"),
        "Disk quota exceeded" => ("EDQUOT", "storage.quota_exceeded"),
        "No space left on device" => ("ENOSPC", "storage.allocation_failed"),
        "Read-only file system" => ("EROFS", "filesystem.read_only"),
        "Invalid cross-device link" => ("EXDEV", "filesystem.cross_device_link"),
        "Device or resource busy" => ("EBUSY", "filesystem.file_busy"),
        _ => return None,
    };
    Some(known(format, code, diagnostic))
}

pub(super) fn filesystem_reader(program: &str) -> bool {
    matches!(program, "ls" | "cat" | "stat" | "head" | "tail")
}

fn filesystem<'a>(program: &str, status: i32, line: &'a str) -> Option<Parsed<'a>> {
    use Format::OsFailure;
    if !matches!((program, status), ("ls", 1 | 2) | (_, 1)) {
        return None;
    }
    let (source, owned) = line.split_once(": ")?;
    let source_name = if source.starts_with('/') {
        std::path::Path::new(source).file_name()?.to_str()?
    } else {
        source
    };
    if source_name != program {
        return None;
    }
    if program == "ls" {
        if let Some(error) = owned.strip_prefix("unknown io error: ") {
            return Some(ls_io_error(error));
        }
    }
    if let Some(parsed) = filesystem_errno(program, owned) {
        return Some(parsed);
    }
    (owned == "missing operand"
        || [
            "extra operand ",
            "invalid argument ",
            "invalid option ",
            "unrecognized option ",
            "invalid number of lines: ",
            "invalid number of bytes: ",
        ]
        .iter()
        .any(|prefix| owned.starts_with(prefix)))
    .then_some((OsFailure, "invalid_filesystem_argument", None))
}

fn quoted_ls_operand(operand: &str) -> bool {
    if let Some(path) = operand
        .strip_prefix('\'')
        .and_then(|text| text.strip_suffix('\''))
    {
        return !path.is_empty() && path.split("'\\''").all(|part| !part.contains('\''));
    }
    operand
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .is_some_and(|path| !path.is_empty() && !path.contains('"'))
}

fn ls_io_error(error: &str) -> Parsed<'static> {
    use Format::OsFailure;
    let record = error
        .rsplit_once(", '")
        .filter(|(operand, _)| quoted_ls_operand(operand))
        .map(|(_, record)| record);
    // uutils prints a Rust OS error record for these failures. The Linux
    // errno, Rust kind and native message must agree before it is classified.
    match record {
        Some(
            r#"Os { code: 40, kind: FilesystemLoop, message: "Too many levels of symbolic links" }'"#,
        ) => known(OsFailure, "ELOOP", "filesystem.symlink_loop"),
        Some(r#"Os { code: 36, kind: InvalidFilename, message: "File name too long" }'"#) => {
            known(OsFailure, "ENAMETOOLONG", "filesystem.name_too_long")
        }
        _ => (OsFailure, "unmapped_ls_io_error", None),
    }
}

fn filesystem_errno<'a>(program: &str, owned: &'a str) -> Option<Parsed<'a>> {
    use Format::OsFailure;
    let (operation, message) = owned.rsplit_once(": ")?;
    let operand = match program {
        "ls" => operation
            .strip_prefix("cannot access ")
            .or_else(|| operation.strip_prefix("cannot open directory "))
            .or_else(|| {
                operation
                    .strip_prefix("cannot open file ")
                    .filter(|operand| quoted_ls_operand(operand))
            })?,
        "stat" => operation
            .strip_prefix("cannot stat ")
            .or_else(|| operation.strip_prefix("cannot statx "))?,
        "head" | "tail" => operation
            .strip_prefix("cannot open ")
            .and_then(|part| part.strip_suffix(" for reading"))
            .or_else(|| operation.strip_prefix("error reading from "))
            .or_else(|| operation.strip_prefix("error reading "))?,
        "cat" => operation,
        _ => return None,
    };
    if operand.is_empty() {
        return None;
    }
    match message {
        "Invalid argument" => Some((OsFailure, "EINVAL", None)),
        "Operation not supported" => Some((OsFailure, "EOPNOTSUPP", None)),
        _ => errno_suffix(owned, OsFailure),
    }
}

pub(super) fn severed_unit_name(line: &str) -> Option<&str> {
    let command = line.strip_prefix("Failed to ")?;
    let (verb, tail) = command.split_once(" unit, file ")?;
    if !matches!(verb, "enable" | "disable" | "reenable" | "preset") {
        return None;
    }
    let name = tail.strip_suffix(": Link has been severed")?;
    name.strip_prefix('"')?.strip_suffix('"')
}

pub(super) fn non_block_operand(line: &str) -> Option<&str> {
    line.strip_prefix("lsblk: ")?
        .strip_suffix(": not a block device")
}

fn systemd(line: &str) -> Option<Parsed<'_>> {
    use Format::SystemdDiagnostic;
    if severed_unit_name(line).is_some() {
        return Some((SystemdDiagnostic, "severed_unit_link", None));
    }
    if line.starts_with("Failed to get unit file state for ")
        && line.ends_with(": No such file or directory")
    {
        return Some(known(
            SystemdDiagnostic,
            "unit_lookup",
            "systemd.unit_missing",
        ));
    }
    if line.starts_with("Failed to ")
        && (line.ends_with("Bad message") || line.ends_with("Invalid argument"))
    {
        return Some((SystemdDiagnostic, "invalid_unit_metadata_or_request", None));
    }
    if line.starts_with("Failed to ")
        && line.contains("unit")
        && line.ends_with(": Permission denied")
    {
        return Some((SystemdDiagnostic, "unit_permission_denied", None));
    }
    if line.starts_with("Failed to connect to bus: ")
        || line.starts_with("System has not been booted with systemd as init system")
    {
        return Some(known(
            SystemdDiagnostic,
            "manager_bus",
            "systemd.bus_unavailable",
        ));
    }
    if (line.starts_with("Failed to enable unit, unit ") && line.ends_with(" does not exist."))
        || (line.starts_with("Unit ")
            && (line.ends_with(" could not be found.") || line.ends_with(" not found.")))
    {
        return Some(known(
            SystemdDiagnostic,
            "unit_lookup",
            "systemd.unit_missing",
        ));
    }
    if line.starts_with("Failed to ") && line.contains("unit ") && line.ends_with(" is masked.") {
        return Some(known(
            SystemdDiagnostic,
            "masked_unit",
            "systemd.unit_masked",
        ));
    }
    if line.starts_with("Job for ") && line.contains(" failed because the control process exited") {
        return Some(known(
            SystemdDiagnostic,
            "control_process_exit",
            "systemd.service_failed",
        ));
    }
    if line.starts_with("Unit ") && line.ends_with(" has a bad unit file setting.") {
        return Some((SystemdDiagnostic, "invalid_unit_metadata_or_request", None));
    }
    if line.starts_with("Failed to resolve unit ") {
        return Some((SystemdDiagnostic, "ambiguous_unit_reference", None));
    }
    if line.starts_with("A dependency job for ") && line.contains(" failed.") {
        return Some(known(
            SystemdDiagnostic,
            "dependency_job",
            "systemd.dependency_failure",
        ));
    }
    None
}

fn apt(line: &str) -> Option<Parsed<'_>> {
    use Format::PackageDiagnostic;
    let message = line.strip_prefix("E: ")?;
    let (identifier, diagnostic) = if message.starts_with("Unable to locate package ") {
        ("package_lookup", "apt.package_unavailable")
    } else if message.starts_with("Could not get lock ") {
        ("package_lock", "apt.lock_busy")
    } else if message.starts_with("The repository ")
        && message.contains("does not have a Release file")
    {
        ("release_metadata", "apt.repository_metadata")
    } else if message.starts_with("Hash Sum mismatch") {
        ("hash_mismatch", "apt.hash_mismatch")
    } else if message.starts_with("Unable to correct problems, you have held broken packages") {
        ("dependency_resolution", "apt.dependency_conflict")
    } else {
        return Some((PackageDiagnostic, "unmapped_error", None));
    };
    Some(known(PackageDiagnostic, identifier, diagnostic))
}

fn shell_location(line: &str) -> Option<((&str, &str), &str)> {
    let (script, remainder) = line.split_once(": line ")?;
    let (number, message) = remainder.split_once(": ")?;
    number.parse::<u32>().ok()?;
    Some(((script, number), message))
}

fn shell_syntax(message: &str) -> bool {
    message.starts_with("syntax error ") || message.starts_with("unexpected EOF ")
}

fn builtin_option(message: &str) -> Option<&'static str> {
    let (builtin, rest) = message.split_once(": ")?;
    if !matches!(
        builtin,
        "read"
            | "readarray"
            | "mapfile"
            | "printf"
            | "declare"
            | "typeset"
            | "local"
            | "export"
            | "readonly"
            | "unset"
            | "set"
            | "shift"
            | "shopt"
            | "getopts"
            | "cd"
            | "pwd"
            | "history"
            | "trap"
            | "ulimit"
            | "enable"
            | "hash"
            | "type"
            | "help"
            | "source"
            | "wait"
            | "test"
    ) {
        return None;
    }
    let (option, failure) = rest.split_once(": ")?;
    let flag = option
        .strip_prefix('-')
        .or_else(|| option.strip_prefix('+'))?;
    if flag.is_empty()
        || flag.len() > 64
        || !flag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return None;
    }
    match failure {
        "invalid option" => Some("invalid_builtin_option"),
        "option requires an argument" => Some("missing_builtin_option_argument"),
        _ => None,
    }
}

fn shell(line: &str) -> Option<Parsed<'_>> {
    use Format::ShellDiagnostic;
    // Require the interpreter's line-number field rather than an arbitrary
    // command's message echoed through the shell.
    let (_, message) = shell_location(line)?;
    if let Some(identifier) = builtin_option(message) {
        return Some(known(ShellDiagnostic, identifier, "shell.argument_error"));
    }
    let expansion = message
        .rsplit_once(": ")
        .and_then(|(_, failure)| match failure {
            "unbound variable" | "parameter null or not set" => Some("unset_variable"),
            "invalid indirect expansion" => Some("invalid_indirect_expansion"),
            "invalid variable name" | "invalid variable reference" => {
                Some("invalid_variable_reference")
            }
            "bad substitution" => Some("invalid_substitution"),
            _ => None,
        });
    if let Some(identifier) = expansion {
        return Some(known(ShellDiagnostic, identifier, "shell.expansion_error"));
    }
    let diagnostic = if shell_syntax(message) {
        Some("shell.syntax_error")
    } else if message.ends_with(": command not found") {
        Some("shell.command_not_found")
    } else if message.ends_with(": not a valid identifier") {
        Some("shell.invalid_identifier")
    } else {
        return errno_suffix(message, ShellDiagnostic).or(Some((
            ShellDiagnostic,
            "unmapped_shell_error",
            None,
        )));
    };
    Some((ShellDiagnostic, "interpreter_line_error", diagnostic))
}

fn tool<'a>(program: &str, line: &'a str) -> Option<Parsed<'a>> {
    use Format::*;
    let owned = line.strip_prefix(program)?.strip_prefix(": ")?;
    match program {
        "docker" if owned.starts_with("Cannot connect to the Docker daemon at ") => Some(known(
            ContainerDiagnostic,
            "daemon_socket",
            "docker.daemon_unavailable",
        )),
        "dpkg" | "dpkg-deb"
            if owned.contains("not a Debian format archive")
                || owned.contains("unexpected end of file in archive") =>
        {
            Some(known(
                PackageDiagnostic,
                "invalid_deb_archive",
                "dpkg.package_corrupt",
            ))
        }
        "mount"
            if owned.ends_with("special device does not exist.")
                || owned.contains(" special device ") && owned.ends_with(" does not exist.") =>
        {
            Some(known(
                StorageDiagnostic,
                "mount_device_lookup",
                "storage.device_missing",
            ))
        }
        "lsblk" if non_block_operand(line).is_some() => {
            Some((StorageDiagnostic, "not_block_device", None))
        }
        "modprobe"
            if owned.starts_with("FATAL: Module ")
                && owned.contains(" not found in directory ") =>
        {
            Some(known(
                DeviceDiagnostic,
                "module_inventory_lookup",
                "hardware.kernel_module_missing",
            ))
        }
        "lsblk" | "blkid" if owned.ends_with(": Permission denied") => {
            Some((StorageDiagnostic, "device_permission_denied", None))
        }
        "lsblk" | "blkid" if owned.ends_with(": Operation not supported") => {
            Some((StorageDiagnostic, "device_operation_unsupported", None))
        }
        "lsblk" | "blkid" if owned.ends_with(": Invalid argument") => {
            Some((StorageDiagnostic, "invalid_device_reference", None))
        }
        "blkid" if owned.ends_with(": no filesystem signature detected") => {
            Some((StorageDiagnostic, "no_filesystem_signature", None))
        }
        "mkdir" | "ln" | "cp" | "dd" | "mv" | "mount" | "umount" => errno_suffix(line, OsFailure),
        _ => None,
    }
}

fn wget(status: i32, line: &str) -> Option<Parsed<'_>> {
    use Format::NetworkDiagnostic;
    if line.starts_with("ERROR: The certificate of ") || line.starts_with("ERROR: cannot verify ") {
        return Some(known(
            NetworkDiagnostic,
            "certificate_check",
            "network.tls_certificate",
        ));
    }
    if line.starts_with("Connecting to ") && line.ends_with("failed: Connection refused.") {
        return Some(known(
            NetworkDiagnostic,
            "connect_refused",
            "network.connection_refused",
        ));
    }
    let (code, _) = line.strip_prefix("ERROR ")?.split_once(": ")?;
    let number = code.parse::<u16>().ok()?;
    if code.len() == 3 && code.bytes().all(|b| b.is_ascii_digit()) && (400..600).contains(&number) {
        let permitted =
            status == 8 || (number == 401 && status == 6) || (number == 504 && status == 4);
        return Some((
            NetworkDiagnostic,
            code,
            permitted.then_some("network.http_error"),
        ));
    }
    None
}

fn parse<'a>(
    program: &str,
    status: i32,
    line: &'a str,
    traceback: bool,
    node_trace: bool,
) -> Option<Parsed<'a>> {
    if program == "node" && node_trace && line.trim_start().starts_with("code: '") {
        return node(line, node_trace);
    }
    // Indented source lines, stack frames, hints and snippets are context.
    if line.starts_with([' ', '\t']) {
        return None;
    }
    match program {
        "rustc" | "cargo" => rust(line),
        "python" | "python3" | "pytest" => python(line, traceback),
        "node" => node(line, node_trace),
        "curl" => curl(status, line),
        "git" => git(line),
        "systemctl" => systemd(line),
        "apt" | "apt-get" => apt(line),
        "bash" => shell(line),
        reader if filesystem_reader(reader) => filesystem(reader, status, line),
        "docker" if line.starts_with("Cannot connect to the Docker daemon at ") => Some(known(
            Format::ContainerDiagnostic,
            "daemon_socket",
            "docker.daemon_unavailable",
        )),
        "docker"
            if line.starts_with("invalid argument ")
                && line.contains(" for \"--mount\" flag: ") =>
        {
            Some(known(
                Format::ContainerDiagnostic,
                "mount_option",
                "docker.mount_invalid",
            ))
        }
        "fsck"
            if line.starts_with("Superblock invalid")
                || line.starts_with("fsck.ext4: Bad magic number in super-block") =>
        {
            Some(known(
                Format::StorageDiagnostic,
                "invalid_superblock",
                "storage.filesystem_corrupt",
            ))
        }
        "wget" => wget(status, line),
        "openssl" if line.starts_with("verify error:num=") => Some(known(
            Format::NetworkDiagnostic,
            "certificate_verification",
            "network.tls_certificate",
        )),
        _ => tool(program, line),
    }
}

pub(super) struct Extraction {
    pub(super) observations: Vec<Observation>,
    pub(super) text: String,
    pub(super) exception_chain: bool,
    pub(super) overflow: bool,
}

pub(super) fn extract(program: &str, status: i32, text: &str) -> Extraction {
    const MAX_OBSERVATIONS: usize = 32;
    let mut result = Extraction {
        observations: Vec::new(),
        text: String::with_capacity(text.len()),
        exception_chain: false,
        overflow: false,
    };
    let mut fence = false;
    let mut traceback = false;
    let mut node_trace = false;
    let mut previous_shell_syntax = None;
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        let shell_location = (program == "bash").then(|| shell_location(line)).flatten();
        let related_shell_echo = shell_location.is_some_and(|(location, message)| {
            previous_shell_syntax == Some(location)
                && message.starts_with('`')
                && message.ends_with('\'')
        });
        previous_shell_syntax = None;
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = !fence;
        } else if !fence
            && !related_shell_echo
            && super::assertion::eligible(line)
            && !context_line(program, line, trimmed)
        {
            let chain_separator = matches!(
                line,
                "During handling of the above exception, another exception occurred:"
                    | "The above exception was the direct cause of the following exception:"
            );
            if matches!(program, "python" | "python3" | "pytest") {
                traceback |= line == "Traceback (most recent call last):";
                result.exception_chain |= chain_separator;
            }
            if program == "node" {
                node_trace |= line.starts_with("node:internal/")
                    || line.starts_with("Error [")
                    || line.starts_with("Error:")
                    || line.starts_with("TypeError")
                    || trimmed.starts_with("at ") && line.contains("node:internal/");
            }
            previous_shell_syntax = shell_location
                .filter(|(_, message)| shell_syntax(message))
                .map(|(location, _)| location);
            if let Some((format, identifier, diagnostic)) =
                parse(program, status, line, traceback, node_trace)
            {
                if result.observations.len() < MAX_OBSERVATIONS {
                    result.observations.push(Observation {
                        line: index + 1,
                        format,
                        identifier: identifier.into(),
                        diagnostic,
                    });
                } else {
                    result.overflow = true;
                }
            }
            result.text.push_str(line);
        }
        result.text.push('\n');
    }
    result
}

fn context_line(program: &str, line: &str, trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    ["warning:", "hint:", "help:", "usage:", "example "]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
        || lower.starts_with(&format!("{program}: warning:"))
        || trimmed.starts_with(['|', '^'])
        || trimmed
            .split_once(" |")
            .is_some_and(|(n, _)| n.trim().bytes().all(|b| b.is_ascii_digit()))
        || (line.starts_with([' ', '\t'])
            && matches!(program, "python" | "python3" | "pytest")
            && !trimmed.starts_with("File "))
}
