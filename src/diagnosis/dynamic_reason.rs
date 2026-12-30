//! Structured interpretation of native failures and conservative, attributed
//! recommendations. Retrieved code is retained as evidence and never executed.

use super::evidence_text;
use ring::digest;
use scraper::{ElementRef, Html, Node, Selector};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ErrorCategory {
    Success,
    ExpectedNonMatch,
    InvalidOption,
    InvalidSubcommand,
    UnsupportedOption,
    MissingResource,
    InvalidInput,
    PermissionDenied,
    ResourceConflict,
    DependencyUnavailable,
    VersionIncompatible,
    ConfigurationInvalid,
    MissingEnvironment,
    PackageConflict,
    ServiceUnavailable,
    NetworkFailure,
    ResourceExhausted,
    Unknown,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum NativeFinding {
    NumericArgument,
    TextEncoding,
    ObjectHeader,
    InputShape,
    XmlSyntax,
    EnvironmentKey,
    CompilerHeader,
    GitRepositoryMissing,
    NumericConfiguration,
    ChildExecutable,
    ExpectedDirectory,
    ServiceUnitMissing,
    EndpointRefused,
    EndpointNameUnresolved,
    EndpointTimedOut,
    PackageMetadataNotFound,
    PerlModuleNotVisible,
    LanguageStandardTooOld,
    ShellScriptSyntax,
    TomlSyntax,
}

impl NativeFinding {
    fn category(self) -> ErrorCategory {
        match self {
            Self::EnvironmentKey | Self::GitRepositoryMissing => ErrorCategory::MissingEnvironment,
            Self::ChildExecutable
            | Self::CompilerHeader
            | Self::PackageMetadataNotFound
            | Self::PerlModuleNotVisible => ErrorCategory::DependencyUnavailable,
            Self::NumericConfiguration | Self::TomlSyntax => ErrorCategory::ConfigurationInvalid,
            Self::LanguageStandardTooOld => ErrorCategory::VersionIncompatible,
            Self::ServiceUnitMissing => ErrorCategory::ServiceUnavailable,
            Self::EndpointRefused | Self::EndpointNameUnresolved | Self::EndpointTimedOut => {
                ErrorCategory::NetworkFailure
            }
            _ => ErrorCategory::InvalidInput,
        }
    }

    pub(super) fn description(self) -> &'static str {
        match self {
            Self::NumericArgument => "The command rejected the numeric argument in this invocation.",
            Self::TextEncoding => "The converter rejected an input sequence for the selected encoding.",
            Self::ObjectHeader => "The object reader could not read the input file header.",
            Self::InputShape => "The selected operation cannot iterate the type in this input.",
            Self::XmlSyntax => "The XML parser rejected the input structure at the reported location.",
            Self::EnvironmentKey => "The invoked Python process tried to read an environment key absent from its environment mapping.",
            Self::CompilerHeader => "The compiler could not resolve the named header in its include paths.",
            Self::GitRepositoryMissing => "Git could not find a repository in the selected working directory or its parents.",
            Self::NumericConfiguration => "Git rejected a configuration value when converting it to a number.",
            Self::ChildExecutable => "The child shell could not find the executable specified in the invocation.",
            Self::ExpectedDirectory => "The native operation required a directory at the referenced operand.",
            Self::ServiceUnitMissing => "The service manager could not find the unit explicitly selected by the invocation.",
            Self::EndpointRefused => "The client reported that its selected endpoint refused the connection.",
            Self::EndpointNameUnresolved => "The client could not resolve the host named by the original request.",
            Self::EndpointTimedOut => "The client's connection attempt to the requested endpoint timed out.",
            Self::PackageMetadataNotFound => "pkg-config could not resolve the requested package name in its current search paths.",
            Self::PerlModuleNotVisible => "Perl could not load the requested module from its interpreter include paths.",
            Self::LanguageStandardTooOld => "The compiler indicates that a construct in this source requires a newer language standard.",
            Self::ShellScriptSyntax => "The shell parser rejected the script before it could finish parsing the reported construct.",
            Self::TomlSyntax => "The TOML parser rejected the configuration syntax in the captured invocation.",
        }
    }

    pub(super) fn next_check(self) -> &'static str {
        match self {
            Self::NumericArgument => "Check the reported option's numeric range and confirm the intended count before changing it.",
            Self::TextEncoding => "Inspect the bytes at the reported position and confirm the source encoding before converting again.",
            Self::ObjectHeader => "Check whether the object file is complete and was generated for the requested format.",
            Self::InputShape => "Check the type selected by the expression at the reported input location and confirm the expected schema.",
            Self::XmlSyntax => "Compare the opening and closing XML elements at the reported line and column against the intended structure.",
            Self::EnvironmentKey => "Check the project launch configuration for the reported variable name. Confirm the intended value with the project without sharing secrets.",
            Self::CompilerHeader => "Find the header in the project or dependency manifest, then compare its directory with the include paths for the original invocation.",
            Self::GitRepositoryMissing => "Check the working directory and any explicit repository settings before retrying in the intended checkout.",
            Self::NumericConfiguration => "Inspect the key in the file reported by Git. Compare its value with the expected numeric setting and units before editing.",
            Self::ChildExecutable => "Check whether the expected executable is installed and visible on the child shell's PATH. Confirm its provenance before installing anything.",
            Self::ExpectedDirectory => "Confirm the operand is the intended directory. Preserve any existing non-directory entry.",
            Self::ServiceUnitMissing => "Compare the requested unit name with installed units for the same user or system manager. Confirm the intended service before taking any action.",
            Self::EndpointRefused => "Compare the endpoint and port in the original request with the intended service's configured listener and namespace.",
            Self::EndpointNameUnresolved => "Check the host spelling and the original process's resolver or proxy configuration.",
            Self::EndpointTimedOut => "Verify the intended endpoint and the route from the original process's network namespace before retrying.",
            Self::PackageMetadataNotFound => "Compare the requested package identity and the installed metadata's directory with pkg-config's effective search path in the original environment.",
            Self::PerlModuleNotVisible => "Compare the module declared by the project with the Perl installation and include paths used by this launch.",
            Self::LanguageStandardTooOld => "Compare the language standard selected by the original invocation with the compiler's stated minimum and the project's supported standard.",
            Self::ShellScriptSyntax => "Inspect the reported construct and verify that shell delimiters and opening and closing keywords match.",
            Self::TomlSyntax => "Check the reported line and column in the selected TOML file against the application's expected configuration syntax.",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct ErrorContext {
    pub(super) executable: String,
    pub(super) argv: Vec<String>,
    pub(super) status: i32,
    pub(super) version: Option<String>,
    pub(super) environment: Option<String>,
    pub(super) category: ErrorCategory,
    pub(super) rejected_argument: Option<String>,
    pub(super) parser_signature: Option<String>,
    pub(super) error_code: Option<String>,
    pub(super) resource: Option<String>,
    pub(super) hypothesis: Option<String>,
    pub(super) missing_evidence: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) native_finding: Option<NativeFinding>,
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub(super) native_guidance: Option<super::native_diagnostic::Guidance>,
}

const MISSING_VERSION: &str = "Installed version";
pub(super) const MISSING_SIGNATURE: &str = "A corroborated failure signature";

impl ErrorContext {
    pub(super) fn record_installed_environment(
        &mut self,
        version: Option<String>,
        environment: Option<String>,
    ) {
        self.version = version;
        self.environment = environment;
        if self.version.is_some() {
            self.missing_evidence.retain(|fact| fact != MISSING_VERSION);
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum EvidenceKind {
    NativeDiagnostic,
    LocalDocumentation,
    OfficialDocumentation,
    AcceptedAnswer,
    UpstreamIssue,
    Question,
    Comment,
    Other,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Compatibility {
    Installed,
    Exact,
    Generic,
    Incompatible,
    Unknown,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct EvidenceRef {
    pub(super) location: String,
    pub(super) section: Option<String>,
    pub(super) kind: EvidenceKind,
    pub(super) compatibility: Compatibility,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct OptionClaim {
    pub(super) option: String,
    pub(super) takes_value: bool,
    pub(super) safe: bool,
    pub(super) description: String,
    pub(super) source: EvidenceRef,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct SubcommandClaim {
    pub(super) name: String,
    pub(super) description: String,
    pub(super) source: EvidenceRef,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct ManualRepair {
    pub(super) argv: Vec<String>,
    pub(super) replacement: String,
    pub(super) root_cause: String,
    pub(super) verification: String,
    pub(super) expected_outcome: String,
    pub(super) sources: Vec<EvidenceRef>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Abstention {
    UnconfirmedParserRejection,
    MissingDocumentation,
    UnsupportedOption,
    UnsupportedSubcommand,
    Ambiguous,
    Conflicting,
    Unsafe,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SolutionDecision {
    Recommend(ManualRepair),
    Abstain(Abstention),
}

fn option_name(value: &str) -> bool {
    let Some(name) = value.strip_prefix("--") else {
        return false;
    };
    (1..=63).contains(&name.len())
        && name.as_bytes()[0].is_ascii_alphabetic()
        && name
            .as_bytes()
            .last()
            .is_some_and(u8::is_ascii_alphanumeric)
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn option_word_name(word: &str) -> &str {
    word.split_once('=')
        .filter(|(name, _)| option_name(name))
        .map_or(word, |(name, _)| name)
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum ArgumentKind {
    Option,
    Subcommand,
}

#[derive(Eq, PartialEq)]
struct ParserReport<'a> {
    kind: ArgumentKind,
    signature: &'static str,
    token: Cow<'a, str>,
}

fn subcommand_name(value: &str) -> bool {
    value.len() <= 64
        && value
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
        && value
            .as_bytes()
            .last()
            .is_some_and(u8::is_ascii_alphanumeric)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn parser_report(message: &str) -> Option<ParserReport<'_>> {
    use ArgumentKind::{Option as Flag, Subcommand};
    let message = message.strip_prefix("error: ").unwrap_or(message);
    for (signature, kind) in [
        ("unrecognized option", Flag),
        ("unrecognised option", Flag),
        ("unknown option", Flag),
        ("invalid option", Flag),
        ("illegal option", Flag),
        ("unsupported option", Flag),
        ("unknown flag", Flag),
        ("no such option", Flag),
        ("unexpected argument", Flag),
        ("unrecognized subcommand", Subcommand),
        ("unrecognised subcommand", Subcommand),
        ("unknown subcommand", Subcommand),
        ("invalid subcommand", Subcommand),
        ("no such subcommand", Subcommand),
        ("Invalid command", Subcommand),
    ] {
        let Some(argument) = message.strip_prefix(signature).and_then(|suffix| {
            suffix
                .strip_prefix(' ')
                .or_else(|| suffix.strip_prefix(": "))
        }) else {
            continue;
        };
        let argument = argument.trim_start();
        let (argument, separate_short_name) = if kind == Flag {
            argument
                .strip_prefix("-- ")
                .map_or((argument, false), |name| (name, true))
        } else {
            (argument, false)
        };
        let token = match argument.chars().next()? {
            '\'' => argument[1..].split_once('\'')?.0,
            '"' => argument[1..].split_once('"')?.0,
            '`' => argument[1..].split_once(['`', '\''])?.0,
            '‘' => argument['‘'.len_utf8()..].split_once('’')?.0,
            _ => argument.split_whitespace().next()?,
        };
        let token = match kind {
            Flag if separate_short_name
                && token.len() == 1
                && token.as_bytes()[0].is_ascii_alphanumeric() =>
            {
                Cow::Owned(format!("-{token}"))
            }
            Flag if option_name(option_word_name(token))
                || matches!(token.as_bytes(), [b'-', byte] if byte.is_ascii_alphanumeric()) =>
            {
                Cow::Borrowed(token)
            }
            Subcommand if subcommand_name(token) => Cow::Borrowed(token),
            _ => return None,
        };
        return Some(ParserReport {
            kind,
            signature,
            token,
        });
    }
    None
}

pub(super) fn has_literal(message: &str, value: &str) -> bool {
    fn delimiter(character: char) -> bool {
        character.is_whitespace()
            || matches!(
                character,
                '\'' | '"' | '`' | '‘' | '’' | ':' | '(' | ')' | ',' | '[' | ']'
            )
    }

    !value.is_empty()
        && message.match_indices(value).any(|(start, _)| {
            message[..start].chars().next_back().is_none_or(delimiter)
                && message[start + value.len()..]
                    .chars()
                    .next()
                    .is_none_or(delimiter)
        })
}

fn error_code(message: &str) -> Option<&str> {
    message
        .split(|character: char| !character.is_ascii_alphanumeric() && character != '_')
        .find(|word| {
            let Some(suffix) = word.strip_prefix('E') else {
                return false;
            };
            (suffix.len() == 4 && suffix.bytes().all(|byte| byte.is_ascii_digit()))
                || matches!(
                    *word,
                    "EACCES"
                        | "EADDRINUSE"
                        | "ECONNREFUSED"
                        | "ECONNRESET"
                        | "EHOSTUNREACH"
                        | "ENETUNREACH"
                        | "ENOSYS"
                        | "ENOSPC"
                        | "EDQUOT"
                        | "ENOMEM"
                        | "EMFILE"
                        | "ENFILE"
                        | "ENOEXEC"
                        | "EEXIST"
                        | "EINVAL"
                        | "EIO"
                        | "EISDIR"
                        | "ENOENT"
                        | "ENOTDIR"
                        | "EPERM"
                        | "EROFS"
                        | "ETIMEDOUT"
                )
                || suffix.starts_with("RR_")
        })
}

fn resource_category(message: &str) -> ErrorCategory {
    use ErrorCategory::*;

    // A single formatter may report the same POSIX outcome as a symbol,
    // an explicit Errno field, or prose. A category describes the failure,
    // while the local planner still has to bind it to the relevant resource.
    let lowercase = message.to_ascii_lowercase();
    let mentions = |patterns: &[&str]| patterns.iter().any(|pattern| lowercase.contains(pattern));
    let asserted_errno = if lowercase.contains("[errno ") {
        lowercase
            .split_once("[errno ")
            .and_then(|(_, suffix)| suffix.split_once(']'))
            .and_then(|(number, _)| number.parse::<i32>().ok())
    } else {
        None
    };
    if mentions(&[
        "error while loading shared libraries:",
        "no module named",
        "failed to load required dependency",
        "cannot locate required dependency",
        "required library not found",
        "can't locate ",
        "could not find a package configuration file",
    ]) {
        DependencyUnavailable
    } else if mentions(&[
        "unmet dependencies",
        "conflicting dependencies",
        "dependency conflict",
        "cannot satisfy dependencies",
        "dependency problems prevent",
        "held broken packages",
    ]) {
        PackageConflict
    } else if mentions(&[
        "incompatible version",
        "unsupported version",
        "version mismatch",
        "version too old",
        "requires a newer version",
        "requires at least version",
        "version is not supported",
    ]) {
        VersionIncompatible
    } else if mentions(&["environment variable"])
        && mentions(&["not set", "unset", "missing", "not defined", "must be set"])
    {
        MissingEnvironment
    } else if mentions(&[
        "configuration",
        "config file",
        "config:",
        "config parse",
        "settings file",
    ]) && mentions(&[
        "invalid",
        "malformed",
        "parse",
        "unexpected",
        "syntax error",
        "unknown directive",
    ]) {
        ConfigurationInvalid
    } else if mentions(&[
        "service is unavailable",
        "service unavailable",
        "service not running",
        "daemon is not running",
        "failed to connect to bus",
        "cannot connect to the daemon",
        "could not connect to server",
        "could not connect to daemon",
    ]) || (mentions(&["unit ", "service "])
        && mentions(&["could not be found", "not loaded", "not found"]))
    {
        ServiceUnavailable
    } else if mentions(&[
        "could not resolve host",
        "temporary failure in name resolution",
        "name or service not known",
        "connection refused",
        "connection reset",
        "connection timed out",
        "network is unreachable",
        "failed to connect",
        "couldn't connect",
        "no route to host",
        "certificate verification failed",
    ]) || matches!(
        error_code(message),
        Some("ECONNREFUSED" | "ECONNRESET" | "EHOSTUNREACH" | "ENETUNREACH" | "ETIMEDOUT")
    ) || asserted_errno.is_some_and(|code| {
        [
            libc::ECONNREFUSED,
            libc::ECONNRESET,
            libc::ETIMEDOUT,
            libc::ENETUNREACH,
            libc::EHOSTUNREACH,
        ]
        .contains(&code)
    }) {
        NetworkFailure
    } else if mentions(&[
        "no space left on device",
        "disk quota exceeded",
        "cannot allocate memory",
        "too many open files",
        "resource temporarily unavailable",
    ]) || matches!(
        error_code(message),
        Some("ENOSPC" | "EDQUOT" | "ENOMEM" | "EMFILE" | "ENFILE")
    ) || asserted_errno.is_some_and(|code| {
        [
            libc::ENOSPC,
            libc::EDQUOT,
            libc::ENOMEM,
            libc::EMFILE,
            libc::ENFILE,
        ]
        .contains(&code)
    }) {
        ResourceExhausted
    } else if mentions(&[
        "permission denied",
        "operation not permitted",
        "access denied",
        "read-only file system",
    ]) || matches!(error_code(message), Some("EACCES" | "EPERM" | "EROFS"))
        || asserted_errno
            .is_some_and(|code| [libc::EACCES, libc::EPERM, libc::EROFS].contains(&code))
    {
        PermissionDenied
    } else if mentions(&[
        "no such file or directory",
        "file not found",
        "path not found",
        "does not exist",
        "not a directory",
    ]) || matches!(error_code(message), Some("ENOENT" | "ENOTDIR"))
        || asserted_errno.is_some_and(|code| [libc::ENOENT, libc::ENOTDIR].contains(&code))
    {
        MissingResource
    } else if mentions(&[
        "already exists",
        "address already in use",
        "device or resource busy",
    ]) || matches!(error_code(message), Some("EADDRINUSE" | "EEXIST"))
    {
        ResourceConflict
    } else if mentions(&[
        "file format not recognized",
        "file format not recognised",
        "invalid input",
        "invalid data",
        "invalid format",
        "invalid argument",
        "invalid date",
        "invalid number",
        "not in gzip format",
        "not a valid",
        "not a tar archive",
        "not a bzip2 file",
        "file format not",
        "corrupt",
        "unexpected end of input",
        "unexpected end of file",
        "syntax error",
        "cannot parse",
        "parse error",
        "bad magic",
        "invalid byte",
        "inappropriate ioctl",
        "is a directory",
    ]) || matches!(error_code(message), Some("ENOEXEC" | "EINVAL" | "EISDIR"))
    {
        InvalidInput
    } else {
        Unknown
    }
}

fn runtime_evidence<'a>(line: &'a str, executable: &str, basename: &str) -> Option<&'a str> {
    let native = line
        .strip_prefix(basename)
        .or_else(|| line.strip_prefix(executable))
        .and_then(|suffix| suffix.strip_prefix(':'))
        .map(str::trim_start);
    if native.is_some() {
        return native;
    }
    if basename == "openssl" && line.starts_with("Invalid command '") {
        return Some(line);
    }
    // Runtime and compiler leaders can carry a structured failure without
    // repeating the executable name. Arbitrary prose does not enter here.
    [
        "error:",
        "fatal:",
        "Error:",
        "ERROR:",
        "FileNotFoundError:",
        "PermissionError:",
        "ModuleNotFoundError:",
        "ImportError:",
        "OSError:",
        "ConnectionError:",
        "TimeoutError:",
        "ValueError:",
        "SyntaxError:",
        "Unable to load ",
        "error while loading shared libraries:",
        "Failed to connect to bus:",
        "Failed to get properties:",
        "Unit ",
    ]
    .iter()
    .any(|prefix| line.starts_with(prefix))
    .then_some(line)
}

fn conventional_exit(program: &str, argv: &[String], stderr: &str, status: i32) -> bool {
    // These exit conventions include a native mismatch/non-match status.
    // A silent status from an unrelated tool does not establish success.
    if status != 1 || !stderr.trim().is_empty() {
        return false;
    }
    if program == "jq" {
        // Limit this to an explicit exit-status flag followed by an inline filter.
        return matches!(argv, [flag, filter, ..]
            if matches!(flag.as_str(), "-e" | "--exit-status")
                && !filter.is_empty() && !filter.starts_with('-'));
    }
    matches!(
        program,
        "grep" | "egrep" | "fgrep" | "rg" | "diff" | "cmp" | "test" | "["
    ) || program == "git"
        && argv.first().is_some_and(|arg| arg == "diff")
        && argv
            .iter()
            .any(|arg| matches!(arg.as_str(), "--quiet" | "--exit-code"))
}

fn curl_failure(argv: &[String], native: &[&str]) -> Option<NativeFinding> {
    let mut authorities = argv.iter().filter_map(|arg| {
        let (scheme, rest) = arg.split_once("://")?;
        let default = match scheme {
            "http" => 80,
            "https" => 443,
            _ => return None,
        };
        let authority = rest.split(['/', '?', '#']).next()?;
        if authority.is_empty() || authority.contains('@') {
            return None;
        }
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => (host, port.parse::<u16>().ok()?),
            None => (authority, default),
        };
        (!host.is_empty()
            && host
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b".-".contains(&byte)))
        .then_some((host, port))
    });
    let (host, port) = authorities.next()?;
    if authorities.next().is_some() || native.len() != 1 {
        return None;
    }
    let message = native[0];
    if message.strip_prefix("(6) Could not resolve host: ") == Some(host) {
        return Some(NativeFinding::EndpointNameUnresolved);
    }
    let named_endpoint = format!("{host} port {port}");
    if !has_literal(message, &named_endpoint) {
        return None;
    }
    if message.starts_with("(7) Failed to connect to ") && message.ends_with("Connection refused") {
        Some(NativeFinding::EndpointRefused)
    } else if message.starts_with("(28) Failed to connect to ")
        && message
            .to_ascii_lowercase()
            .ends_with("connection timed out")
    {
        Some(NativeFinding::EndpointTimedOut)
    } else {
        None
    }
}

fn bound_native_finding(
    program: &str,
    argv: &[String],
    stderr: &str,
    native: &[&str],
    status: i32,
) -> Option<NativeFinding> {
    use NativeFinding::*;
    if (!(1..128).contains(&status) && !(status == 128 && program == "git"))
        || argv.len() > 64
        || stderr.len() > 32 * 1024
    {
        return None;
    }
    let reports = |predicate: fn(&str) -> bool| {
        native
            .iter()
            .copied()
            .filter(|value| predicate(value))
            .count()
            == 1
    };
    let mentions_operand = |message: &str| {
        argv.iter()
            .any(|argument| !argument.starts_with('-') && has_literal(message, argument))
    };
    let binds = |predicate: fn(&str) -> bool| {
        native
            .iter()
            .filter(|value| predicate(value) && mentions_operand(value))
            .count()
            == 1
    };
    match program {
        "pkg-config" | "pkgconf"
            if stderr
                .lines()
                .take(48)
                .filter_map(|line| line.strip_prefix("Package '")?.strip_suffix("' not found"))
                .any(|package| {
                    argv.iter()
                        .any(|argument| argument == package && !argument.starts_with('-'))
                }) =>
        {
            Some(PackageMetadataNotFound)
        }
        "perl"
            if stderr
                .lines()
                .take(48)
                .filter_map(|line| {
                    line.strip_prefix("Can't locate ")?
                        .split_once(" in @INC")
                        .map(|(module, _)| module)
                })
                .any(|module| {
                    module.strip_suffix(".pm").is_some_and(|name| {
                        argv.iter().any(|argument| {
                            argument
                                .strip_prefix("-M")
                                .is_some_and(|requested| requested.replace("::", "/") == name)
                        })
                    })
                }) =>
        {
            Some(PerlModuleNotVisible)
        }
        "sh" | "dash" | "bash"
            if argv.iter().any(|arg| {
                !arg.starts_with('-')
                    && stderr.lines().take(48).any(|line| {
                        line.strip_prefix(arg.as_str()).is_some_and(|tail| {
                            tail.starts_with(": line ") && tail.contains(": syntax error:")
                        })
                    })
            }) =>
        {
            Some(ShellScriptSyntax)
        }
        "curl" => curl_failure(argv, native),
        "systemctl"
            if matches!(argv, [verb, unit] if matches!(verb.as_str(), "status" | "show" | "is-active")
            && unit.ends_with(".service") && unit.len() <= 128
            && unit.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_.@-".contains(&byte))
            && native.iter().any(|message| message.strip_prefix("Unit ").and_then(|tail| tail.strip_suffix(" could not be found.")) == Some(unit))) =>
        {
            Some(ServiceUnitMissing)
        }
        "head" | "tail" | "split"
            if reports(|m| {
                m.starts_with("invalid number of lines:")
                    || m.starts_with("invalid number of bytes:")
            }) =>
        {
            Some(NumericArgument)
        }
        "fmt" | "fold" | "pr" if reports(|m| m.starts_with("invalid width:")) => {
            Some(NumericArgument)
        }
        "iconv"
            if reports(|m| m.starts_with("illegal input sequence at position "))
                && argv.iter().any(|arg| {
                    matches!(arg.as_str(), "-f" | "--from-code") || arg.starts_with("--from-code=")
                }) =>
        {
            Some(TextEncoding)
        }
        "readelf" | "llvm-readelf" if binds(|m| m.ends_with("Failed to read file header")) => {
            Some(ObjectHeader)
        }
        "jq" if binds(|m| m.starts_with("error (at ") && m.contains("): Cannot iterate over ")) => {
            Some(InputShape)
        }
        "git" if status == 128 && stderr.trim().starts_with("fatal: not a git repository") => {
            let report = super::reasoning::evidence_report(program, status, stderr, true, false);
            (report.selected_issue.as_deref() == Some("git.repository_missing"))
                .then_some(GitRepositoryMissing)
        }
        "git"
            if argv.first().is_some_and(|arg| arg == "config")
                && native
                    .iter()
                    .filter(|m| {
                        m.starts_with("fatal: bad numeric config value ") && m.contains(" for ")
                    })
                    .count()
                    == 1 =>
        {
            Some(NumericConfiguration)
        }
        "rmdir"
            if binds(|m| {
                m.starts_with("failed to remove ") && m.ends_with(": Not a directory")
            }) =>
        {
            Some(ExpectedDirectory)
        }
        "sh" | "dash" | "bash"
            if status == 127
                && matches!(argv, [flag, script] if flag == "-c" && script.strip_prefix("exec ").is_some_and(|name| !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_-+.".contains(&byte)) && native.iter().any(|m| m.ends_with(": not found") || m.ends_with(": command not found")) && native.iter().any(|m| has_literal(m, name)))) =>
        {
            Some(ChildExecutable)
        }
        "cc" | "c++" | "gcc" | "g++" | "clang" | "clang++" => {
            if argv.iter().any(|argument| argument.starts_with("-std="))
                && stderr.lines().take(48).any(|line| {
                    line.split_once(": note: ")
                        .is_some_and(|(location, detail)| {
                            argv.iter().any(|argument| {
                                !argument.starts_with('-')
                                    && location
                                        .strip_prefix(argument.as_str())
                                        .is_some_and(|suffix| suffix.starts_with(':'))
                            }) && detail
                                .split_once(" is only available from C++")
                                .is_some_and(|(_, version)| {
                                    version.split_once(' ').is_some_and(|(version, suffix)| {
                                        version.len() == 2
                                            && version.bytes().all(|b| b.is_ascii_digit())
                                            && suffix == "onwards"
                                    })
                                })
                        })
                })
            {
                return Some(LanguageStandardTooOld);
            }
            let mut located = stderr.lines().take(48).filter(|line| {
                line.split_once(": fatal error: ")
                    .is_some_and(|(location, detail)| {
                        let Some((source, line_and_column)) = location.split_once(':') else {
                            return false;
                        };
                        let Some((line, column)) = line_and_column.split_once(':') else {
                            return false;
                        };
                        line.parse::<u32>().is_ok()
                            && column.parse::<u32>().is_ok()
                            && argv.iter().any(|arg| arg == source)
                            && (detail.ends_with(": No such file or directory")
                                || detail.ends_with(" file not found"))
                    })
            });
            located
                .next()
                .filter(|_| located.next().is_none())
                .map(|_| CompilerHeader)
        }
        python
            if python
                .strip_prefix("python")
                .is_some_and(|suffix| suffix.bytes().all(|b| b.is_ascii_digit() || b == b'.')) =>
        {
            let mut trace = stderr.lines().filter(|line| !line.trim().is_empty());
            if trace.next()? != "Traceback (most recent call last):" {
                return None;
            }
            let last = stderr.lines().rfind(|line| !line.trim().is_empty())?;
            if last.starts_with("tomllib.TOMLDecodeError: ")
                && trace.any(|line| line.contains("/tomllib/_parser.py\", line "))
            {
                return Some(TomlSyntax);
            }
            if last.starts_with("xml.etree.ElementTree.ParseError: ")
                && last.contains(": line ")
                && last.contains(", column ")
            {
                Some(XmlSyntax)
            } else if last
                .strip_prefix("KeyError: '")
                .and_then(|key| key.strip_suffix('\''))
                .is_some_and(|key| {
                    !key.is_empty()
                        && key.len() <= 128
                        && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                })
                && trace.any(|line| {
                    line.trim_start().starts_with("File \"<frozen os>\", line ")
                        && line.ends_with("in __getitem__")
                })
            {
                Some(EnvironmentKey)
            } else {
                None
            }
        }
        _ => None,
    }
}

pub(super) fn analyze(
    executable: &str,
    argv: &[String],
    stderr: &str,
    status: i32,
    version: Option<&str>,
    environment: Option<&str>,
) -> ErrorContext {
    let basename = Path::new(executable)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or(executable);
    let native: Vec<_> = stderr
        .lines()
        .take(48)
        .filter(|line| line.len() <= 2048 && super::assertion::eligible(line))
        .filter_map(|line| runtime_evidence(line.trim(), executable, basename))
        .collect();
    let mut reports = native.iter().filter_map(|message| parser_report(message));
    let report = reports
        .next()
        .filter(|first| reports.all(|next| next.kind == first.kind && next.token == first.token));
    let rejected_argument = report.as_ref().and_then(|report| match report.kind {
        ArgumentKind::Option => {
            let mut matches =
                argv.iter()
                    .take_while(|argument| *argument != "--")
                    .filter(|argument| {
                        argument.as_str() == report.token.as_ref()
                            || option_word_name(argument) == report.token.as_ref()
                    });
            matches.next().filter(|_| matches.next().is_none()).cloned()
        }
        ArgumentKind::Subcommand => argv
            .first()
            .filter(|argument| *argument == report.token.as_ref())
            .cloned(),
    });
    let mut problems = native.iter().filter_map(|message| {
        let category = resource_category(message);
        (category != ErrorCategory::Unknown).then_some(category)
    });
    let first_problem = problems.next();
    let problem = first_problem.filter(|first| problems.all(|next| next == *first));
    let native_finding = if report.is_none() && (first_problem.is_none() || problem.is_some()) {
        bound_native_finding(basename, argv, stderr, &native, status)
    } else {
        None
    };
    // Keep parser and argument-bound evidence authoritative. A new signature
    // must also survive the same competing-evidence checks as plain analyze.
    let native_guidance = if native_finding.is_none()
        && report.is_none()
        && first_problem.is_none()
        && super::native_diagnostic::detect(basename, status, stderr).is_some()
    {
        super::reasoning::evidence_report(basename, status, stderr, true, false).native_guidance
    } else {
        None
    };
    let (category, hypothesis) = if status == 0 {
        (ErrorCategory::Success, None)
    } else if status >= 128 && native_finding.is_none() {
        (ErrorCategory::Unknown, None)
    } else if conventional_exit(basename, argv, stderr, status) {
        (ErrorCategory::ExpectedNonMatch, None)
    } else if rejected_argument.is_some() {
        match report.as_ref().map(|report| report.kind) {
            Some(ArgumentKind::Option) => (
                ErrorCategory::InvalidOption,
                Some(
                    "The executable explicitly rejected an option present in the original command.",
                ),
            ),
            Some(ArgumentKind::Subcommand) => (
                ErrorCategory::InvalidSubcommand,
                Some("The executable explicitly rejected the original subcommand."),
            ),
            None => unreachable!(),
        }
    } else if report
        .as_ref()
        .is_some_and(|report| report.kind == ArgumentKind::Option)
    {
        (
            ErrorCategory::UnsupportedOption,
            Some("The executable reported an option rejection, but the argument could not be uniquely identified."),
        )
    } else if let Some(finding) = native_finding {
        (finding.category(), Some(finding.description()))
    } else if let Some(guide) = native_guidance {
        (guide.category, Some(guide.symptom))
    } else if let Some(category) = problem {
        let hypothesis = match category {
            ErrorCategory::MissingResource => "The executable reported a missing resource.",
            ErrorCategory::InvalidInput => {
                "The executable reported invalid or unreadable input data."
            }
            ErrorCategory::PermissionDenied => "The executable reported insufficient access.",
            ErrorCategory::ResourceConflict => "The executable reported a resource already in use.",
            ErrorCategory::DependencyUnavailable => {
                "The runtime could not resolve a required dependency."
            }
            ErrorCategory::VersionIncompatible => {
                "The executable reported a version compatibility failure."
            }
            ErrorCategory::ConfigurationInvalid => {
                "The executable reported a configuration validation failure."
            }
            ErrorCategory::MissingEnvironment => {
                "The executable reported an unmet environment requirement."
            }
            ErrorCategory::PackageConflict => {
                "The package resolver reported incompatible requirements."
            }
            ErrorCategory::ServiceUnavailable => {
                "The executable reported that a service was unavailable."
            }
            ErrorCategory::NetworkFailure => {
                "The executable reported a failure in a network operation."
            }
            ErrorCategory::ResourceExhausted => {
                "The executable reported an exhausted resource or limit."
            }
            _ => unreachable!(),
        };
        (category, Some(hypothesis))
    } else {
        (ErrorCategory::Unknown, None)
    };

    // Absence of a known category does not remove the original operand from
    // the investigation. A conflict or parser-specific rejection still withholds
    // resource binding, as do multiple equally plausible argv operands.
    let resource = (status > 0
        && (status < 128 || native_finding.is_some())
        && report.is_none()
        && (first_problem.is_none() || problem.is_some())
        && argv.len() <= 64)
        .then(|| {
            let resources: BTreeSet<_> = argv
                .iter()
                .filter(|argument| {
                    !argument.is_empty()
                        && argument.len() <= 512
                        && !argument.starts_with('-')
                        && native.iter().any(|message| {
                            problem.is_none_or(|category| resource_category(message) == category)
                                && has_literal(message, argument)
                        })
                })
                .collect();
            (resources.len() == 1)
                .then(|| resources.first().map(|value| (*value).clone()))
                .flatten()
        })
        .flatten();
    let mut missing_evidence = Vec::new();
    if version.is_none()
        && !matches!(
            category,
            ErrorCategory::Success | ErrorCategory::ExpectedNonMatch
        )
    {
        missing_evidence.push(MISSING_VERSION.to_owned());
    }
    match category {
        ErrorCategory::InvalidOption | ErrorCategory::InvalidSubcommand => {
            missing_evidence.push("A unique, compatible documented replacement".to_owned());
        }
        ErrorCategory::Unknown => missing_evidence.push(MISSING_SIGNATURE.to_owned()),
        _ => {}
    }
    ErrorContext {
        executable: executable.to_owned(),
        argv: argv.to_vec(),
        status,
        version: version.map(str::to_owned),
        environment: environment.map(str::to_owned),
        category,
        rejected_argument,
        parser_signature: report.map(|report| report.signature.to_owned()),
        error_code: native
            .iter()
            .find_map(|message| error_code(message))
            .map(str::to_owned),
        resource,
        hypothesis: hypothesis.map(str::to_owned),
        missing_evidence,
        native_finding,
        native_guidance,
    }
}

pub(super) fn one_edit(left: &str, right: &str) -> bool {
    let (left, right) = (left.as_bytes(), right.as_bytes());
    if left.len().abs_diff(right.len()) > 1 || left == right {
        return false;
    }
    let prefix = left.iter().zip(right).take_while(|(a, b)| a == b).count();
    let (left, right) = (&left[prefix..], &right[prefix..]);
    match left.len().cmp(&right.len()) {
        std::cmp::Ordering::Less => left == &right[1..],
        std::cmp::Ordering::Greater => &left[1..] == right,
        std::cmp::Ordering::Equal => {
            left[1..] == right[1..]
                || (left.len() >= 2
                    && left[0] == right[1]
                    && left[1] == right[0]
                    && left[2..] == right[2..])
        }
    }
}

pub(super) fn safe_option(option: &str, description: &str) -> bool {
    if !option_name(option) || matches!(option, "--help" | "--version" | "--usage") {
        return false;
    }
    let option = option.to_ascii_lowercase();
    let description = description.to_ascii_lowercase();
    if option.split(['-', '_']).any(|word| {
        matches!(
            word,
            "allow"
                | "apply"
                | "bypass"
                | "chmod"
                | "chown"
                | "create"
                | "delete"
                | "destroy"
                | "disable"
                | "erase"
                | "execute"
                | "force"
                | "format"
                | "ignore"
                | "insecure"
                | "install"
                | "kill"
                | "overwrite"
                | "purge"
                | "reboot"
                | "remove"
                | "reset"
                | "run"
                | "shutdown"
                | "uninstall"
                | "update"
                | "upload"
                | "wipe"
                | "write"
        )
    }) || option.contains("in-place")
    {
        return false;
    }
    let first = description.trim_start_matches(|character: char| !character.is_ascii_alphabetic());
    ![
        "allow ",
        "apply ",
        "bypass ",
        "change permission",
        "create ",
        "delete ",
        "destroy ",
        "disable ",
        "edit ",
        "erase ",
        "execute ",
        "install ",
        "modify ",
        "overwrite ",
        "remove ",
        "run ",
        "skip verification",
        "write ",
    ]
    .iter()
    .any(|action| first.starts_with(action))
        && ![
            "bypass authentication",
            "disable verification",
            "without verification",
            "ignore certificate",
            "ignore errors",
            "ignore warnings",
            "and create ",
            "and delete ",
            "and destroy ",
            "and disable ",
            "and erase ",
            "and execute ",
            "and install ",
            "and modify ",
            "and overwrite ",
            "and remove ",
            "and write ",
        ]
        .iter()
        .any(|phrase| description.contains(phrase))
}

fn authoritative(source: &EvidenceRef) -> bool {
    matches!(
        (source.kind, source.compatibility),
        (EvidenceKind::LocalDocumentation, Compatibility::Installed)
            | (EvidenceKind::OfficialDocumentation, Compatibility::Exact)
    ) && !source.location.is_empty()
}

fn considered(source: &EvidenceRef) -> bool {
    authoritative(source)
        || (source.kind == EvidenceKind::OfficialDocumentation
            && source.compatibility == Compatibility::Generic)
}

struct Candidate<'a> {
    name: &'a str,
    takes_value: bool,
    numeric_value: bool,
    safe: bool,
    source: &'a EvidenceRef,
}

pub(super) fn reason(context: &ErrorContext, claims: &[OptionClaim]) -> SolutionDecision {
    let Some(rejected) = context.rejected_argument.as_deref().filter(|rejected| {
        context.category == ErrorCategory::InvalidOption && option_name(option_word_name(rejected))
    }) else {
        return SolutionDecision::Abstain(Abstention::UnconfirmedParserRejection);
    };
    let matching_indices: Vec<_> = context
        .argv
        .iter()
        .enumerate()
        .take_while(|(_, argument)| *argument != "--")
        .filter_map(|(index, argument)| (argument == rejected).then_some(index))
        .collect();
    let [index] = matching_indices.as_slice() else {
        return SolutionDecision::Abstain(Abstention::UnconfirmedParserRejection);
    };
    let candidates = claims
        .iter()
        .filter(|claim| option_name(&claim.option))
        .map(|claim| Candidate {
            name: &claim.option,
            takes_value: claim.takes_value,
            numeric_value: [
                "number of ",
                "numeric ",
                "line count",
                "byte count",
                "specified number",
            ]
            .iter()
            .any(|phrase| claim.description.to_ascii_lowercase().contains(phrase)),
            safe: claim.safe
                && claim.option.len() >= 6
                && safe_option(&claim.option, &claim.description),
            source: &claim.source,
        });
    reason_replacement(context, *index, candidates, ArgumentKind::Option)
}

pub(super) fn reason_subcommand(
    context: &ErrorContext,
    claims: &[SubcommandClaim],
) -> SolutionDecision {
    if context.category != ErrorCategory::InvalidSubcommand
        || !context
            .argv
            .first()
            .zip(context.rejected_argument.as_ref())
            .is_some_and(|(original, rejected)| original == rejected && subcommand_name(rejected))
    {
        return SolutionDecision::Abstain(Abstention::UnconfirmedParserRejection);
    }
    let candidates = claims
        .iter()
        .filter(|claim| subcommand_name(&claim.name))
        .map(|claim| {
            let action = claim.name.split(['-', '_']).next().unwrap_or_default();
            Candidate {
                name: &claim.name,
                takes_value: false,
                numeric_value: false,
                safe: matches!(
                    action,
                    "check"
                        | "describe"
                        | "display"
                        | "inspect"
                        | "list"
                        | "print"
                        | "report"
                        | "show"
                        | "status"
                        | "verify"
                        | "view"
                ) && !claim.description.trim().is_empty()
                    && safe_option(&format!("--{}", claim.name), &claim.description),
                source: &claim.source,
            }
        });
    reason_replacement(context, 0, candidates, ArgumentKind::Subcommand)
}

fn reason_replacement<'a>(
    context: &ErrorContext,
    index: usize,
    candidates: impl Iterator<Item = Candidate<'a>>,
    kind: ArgumentKind,
) -> SolutionDecision {
    use SolutionDecision::Abstain;
    let original = &context.argv[index];
    let rejected = if kind == ArgumentKind::Option {
        option_word_name(original)
    } else {
        original
    };
    let attached = original
        .strip_prefix(rejected)
        .and_then(|suffix| suffix.strip_prefix('='));
    let mut has_authoritative_documentation = false;
    let plausible: Vec<_> = candidates
        .filter(|candidate| {
            has_authoritative_documentation |= authoritative(candidate.source);
            considered(candidate.source)
                && (candidate.name == rejected || one_edit(rejected, candidate.name))
        })
        .collect();
    if plausible.iter().any(|candidate| candidate.name == rejected) {
        return Abstain(Abstention::Conflicting);
    }
    let names: BTreeSet<_> = plausible.iter().map(|candidate| candidate.name).collect();
    if names.len() > 1 {
        return Abstain(Abstention::Ambiguous);
    }
    let Some(first) = plausible
        .iter()
        .find(|candidate| authoritative(candidate.source))
    else {
        return Abstain(
            match (names.is_empty(), has_authoritative_documentation, kind) {
                (true, true, ArgumentKind::Option) => Abstention::UnsupportedOption,
                (true, true, ArgumentKind::Subcommand) => Abstention::UnsupportedSubcommand,
                _ => Abstention::MissingDocumentation,
            },
        );
    };
    if plausible.iter().any(|candidate| {
        candidate.takes_value != first.takes_value
            || candidate.safe != first.safe
            || (attached.is_some() && candidate.numeric_value != first.numeric_value)
    }) {
        return Abstain(Abstention::Conflicting);
    }
    let replacement = first.name;
    if !first.safe
        || match attached {
            None => first.takes_value,
            Some(value) => {
                !first.takes_value || !first.numeric_value || value.parse::<u64>().is_err()
            }
        }
        || (kind == ArgumentKind::Option
            && context
                .argv
                .iter()
                .take_while(|argument| *argument != "--")
                .any(|argument| option_word_name(argument) == replacement))
    {
        return Abstain(Abstention::Unsafe);
    }
    let mut argv = context.argv.clone();
    argv[index] = attached.map_or_else(
        || replacement.to_owned(),
        |value| format!("{replacement}={value}"),
    );
    let mut sources = Vec::new();
    for candidate in plausible {
        if authoritative(candidate.source) && !sources.contains(candidate.source) {
            sources.push(candidate.source.clone());
        }
    }
    let argument = match kind {
        ArgumentKind::Option => "option",
        ArgumentKind::Subcommand => "subcommand",
    };
    SolutionDecision::Recommend(ManualRepair {
        argv,
        replacement: replacement.to_owned(),
        root_cause: format!("The executable rejected {rejected}. The installed {argument} spelling is likely {replacement}."),
        verification: "Review the original operation before rerunning it manually. Check that it completes with its expected result and exits successfully.".to_owned(),
        expected_outcome: format!("The parser accepts the replacement {argument} and proceeds with the original operands."),
        sources,
    })
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct ExtractedSection {
    pub(super) heading: String,
    pub(super) id: Option<String>,
    pub(super) text: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct ExtractedLink {
    pub(super) href: String,
    pub(super) label: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct OptionDefinition {
    option: String,
    takes_value: bool,
    description: String,
    section: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct ExtractedPage {
    pub(super) title: String,
    #[serde(default)]
    pub(super) ubuntu_package: Option<String>,
    pub(super) text: String,
    pub(super) sections: Vec<ExtractedSection>,
    pub(super) code_blocks: Vec<String>,
    pub(super) accepted_answer: bool,
    pub(super) fingerprint: String,
    pub(super) links: Vec<ExtractedLink>,
    definitions: Vec<OptionDefinition>,
}

const MAX_HTML_BYTES: usize = 512 * 1024;
const MAX_TEXT_BYTES: usize = 32 * 1024;
const MAX_NODES: usize = 16 * 1024;
const MAX_DEPTH: usize = 80;

fn excluded(element: ElementRef<'_>) -> bool {
    let element = element.value();
    matches!(
        element.name(),
        "aside"
            | "button"
            | "canvas"
            | "details"
            | "dialog"
            | "footer"
            | "form"
            | "iframe"
            | "input"
            | "math"
            | "nav"
            | "noscript"
            | "object"
            | "script"
            | "select"
            | "style"
            | "svg"
            | "template"
            | "textarea"
    ) || element.attr("hidden").is_some()
        || element.attr("inert").is_some()
        || element
            .classes()
            .any(|class| matches!(class, "hidden" | "d-none" | "visually-hidden" | "sr-only"))
        || element
            .attr("aria-hidden")
            .is_some_and(|value| value.trim().eq_ignore_ascii_case("true"))
        || element.attr("style").is_some_and(|value| {
            if value.len() > 4096 || value.contains("/*") || value.contains('\\') {
                return true;
            }
            let normalized: String = value
                .chars()
                .filter(|character| !character.is_ascii_whitespace())
                .flat_map(char::to_lowercase)
                .collect();
            normalized.contains("display:none") || normalized.contains("visibility:hidden")
        })
}

fn visible_within(element: ElementRef<'_>, root: ElementRef<'_>) -> bool {
    std::iter::once(element)
        .chain(element.ancestors().filter_map(ElementRef::wrap))
        .take(MAX_DEPTH)
        .find(|ancestor| *ancestor == root || excluded(*ancestor))
        .is_some_and(|ancestor| ancestor == root && !excluded(ancestor))
}

fn normalize(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn append(output: &mut String, text: &str, maximum: usize) {
    let text = evidence_text::clean(text, maximum.saturating_sub(output.len()), true);
    let mut end = maximum.saturating_sub(output.len()).min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    output.push_str(&text[..end]);
}

fn content(element: ElementRef<'_>, maximum: usize) -> String {
    let mut output = String::new();
    for node in element.descendants().take(MAX_NODES) {
        if output.len() >= maximum {
            break;
        }
        if let Node::Text(text) = node.value() {
            if node
                .parent()
                .and_then(ElementRef::wrap)
                .is_some_and(|parent| visible_within(parent, element))
            {
                append(&mut output, text, maximum);
            }
        }
    }
    output
}

fn safe_href(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty()
        && value.len() <= 2048
        && !value.starts_with(['#', '\\'])
        && !value.starts_with("//")
        && !value.contains(['\\', '\u{0}'])
        && !value
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
        && (value.starts_with("https://") || !value.contains(':'))
}

fn definition_terms(term: &str) -> impl Iterator<Item = (&str, bool)> {
    term.split(',').filter_map(|part| {
        let part = part.trim();
        let end = part
            .char_indices()
            .find(|(_, character)| {
                !character.is_ascii_alphanumeric() && !matches!(*character, '-' | '_')
            })
            .map_or(part.len(), |(index, _)| index);
        let option = &part[..end];
        option_name(option).then_some((option, !part[end..].trim().is_empty()))
    })
}

fn version_label(value: &str) -> Option<&str> {
    let value = value.trim().strip_prefix('v').unwrap_or(value.trim());
    let (major, rest) = value.split_once('.')?;
    if major.is_empty()
        || rest.is_empty()
        || !major.bytes().all(|byte| byte.is_ascii_digit())
        || !rest.as_bytes()[0].is_ascii_digit()
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+'))
        || !value
            .as_bytes()
            .last()
            .is_some_and(u8::is_ascii_alphanumeric)
    {
        return None;
    }
    Some(value)
}

/// Interpret explicit software versions in the title and first heading. The
/// caller separately establishes the document's upstream identity.
pub(super) fn page_version_compatibility(
    program: &str,
    installed: Option<&str>,
    page: &ExtractedPage,
) -> Compatibility {
    let Some(installed) = installed.and_then(version_label) else {
        return Compatibility::Unknown;
    };
    if program.is_empty() {
        return Compatibility::Unknown;
    }
    let program = program.to_ascii_lowercase();
    let mut explicit = BTreeSet::new();
    for heading in std::iter::once(page.title.as_str()).chain(
        page.sections
            .first()
            .map(|section| section.heading.as_str()),
    ) {
        let heading = heading.to_ascii_lowercase();
        for (start, _) in heading.match_indices(&program) {
            let before = heading[..start].chars().next_back();
            let suffix = &heading[start + program.len()..];
            if before.is_some_and(|character| character.is_ascii_alphanumeric())
                || !suffix.starts_with([' ', ','])
            {
                continue;
            }
            let mut words = suffix.trim_start_matches([',', ' ']).split_whitespace();
            let Some(marker) = words.next() else { continue };
            let version = if matches!(marker, "version" | "release") {
                words.next().unwrap_or_default()
            } else {
                marker
            };
            if let Some(version) = version_label(version.trim_end_matches([',', ':', ';', ')'])) {
                explicit.insert(version.to_owned());
            }
        }
    }
    let introduction =
        normalize(&page.text.chars().take(1400).collect::<String>()).to_ascii_lowercase();
    if let Some((_, release)) = introduction.split_once("documents version ") {
        if let Some((version, subject)) = release.split_once(" of ") {
            let subject = subject.trim_start_matches("gnu ");
            if subject.starts_with(&program)
                && subject[program.len()..]
                    .chars()
                    .next()
                    .is_none_or(|character| !character.is_ascii_alphanumeric())
            {
                if let Some(version) = version_label(version.trim()) {
                    explicit.insert(version.to_owned());
                }
            }
        }
    }
    match (
        explicit.len(),
        explicit.contains(&installed.to_ascii_lowercase()),
    ) {
        (0, _) => Compatibility::Generic,
        (1, true) => Compatibility::Exact,
        (1, false) => Compatibility::Incompatible,
        _ => Compatibility::Unknown,
    }
}

// Some upstream manuals are semantic web pages rendered inside a single
// preformatted block. Require the manual structure before treating it as
// prose, and read only option declarations and their adjacent descriptions.
fn extract_preformatted_manual(block: &str, page: &mut ExtractedPage) -> bool {
    if !page.title.ends_with("(1)") && !page.title.ends_with("(8)") {
        return false;
    }
    let mut headings = block.lines().map(str::trim);
    if !headings.any(|line| line == "NAME")
        || !headings.any(|line| line == "SYNOPSIS")
        || !headings.any(|line| line == "OPTIONS")
    {
        return false;
    }
    let mut options = false;
    let mut terms = Vec::new();
    for line in block.lines() {
        let trimmed = line.trim();
        if line == "OPTIONS" {
            options = true;
            continue;
        }
        if !options || trimmed.is_empty() {
            continue;
        }
        if line == trimmed && trimmed.bytes().all(|b| b.is_ascii_uppercase() || b == b' ') {
            break;
        }
        if trimmed.starts_with('-') && line.len() - line.trim_start().len() <= 12 {
            terms = definition_terms(trimmed)
                .take(8)
                .map(|(name, value)| (name.to_owned(), value))
                .collect();
            continue;
        }
        if line.len() - line.trim_start().len() > 12 {
            let description = normalize(trimmed);
            for (option, takes_value) in terms.drain(..) {
                if page.definitions.len() < 128 {
                    page.definitions.push(OptionDefinition {
                        option,
                        takes_value,
                        description: description.clone(),
                        section: Some("OPTIONS".into()),
                    });
                }
            }
        } else {
            terms.clear();
        }
    }
    append(&mut page.text, block, MAX_TEXT_BYTES);
    true
}

// Ubuntu's published manpage title metadata is outside its manual body.
// Read the provider from the visible, structured page-title list, not prose
// inside the manual. See canonical/ubuntu-manpages-operator manpage.html.
fn ubuntu_package(document: &Html) -> Option<String> {
    let selector = "#main-content ul.p-inline-list--middot li.p-inline-list__item";
    let selector = Selector::parse(selector).expect("static selector");
    let mut providers = BTreeSet::new();
    for element in document.select(&selector).take(MAX_NODES) {
        if !visible_within(element, document.root_element()) {
            continue;
        }
        let label = normalize(&content(element, 512));
        if let Some(rest) = label.strip_prefix("Provided by:") {
            let name = rest.split_whitespace().next()?;
            let package_byte = |b: u8| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || b"+.-".contains(&b)
            };
            if name.len() > 64
                || !name.as_bytes()[0].is_ascii_alphanumeric()
                || !name.bytes().all(package_byte)
            {
                return None;
            }
            providers.insert(name.to_owned());
        }
    }
    if providers.len() == 1 {
        providers.into_iter().next()
    } else {
        None
    }
}

pub(super) fn extract_html(html: &str) -> ExtractedPage {
    let mut page = ExtractedPage::default();
    if html.len() > MAX_HTML_BYTES {
        return page;
    }
    let document = Html::parse_document(html);
    let select = |value| Selector::parse(value).expect("static HTML selector");
    if let Some(title) = document.select(&select("title")).next() {
        page.title = normalize(&content(title, 512));
    }
    if page.title.starts_with("Ubuntu Manpage:") {
        page.ubuntu_package = ubuntu_package(&document);
    }
    let root = ["main", "[role=main]", "article", "body"]
        .iter()
        .find_map(|selector| {
            document
                .select(&select(selector))
                .take(MAX_NODES)
                .find(|element| visible_within(*element, document.root_element()))
        });
    let Some(root) = root else { return page };
    let mut section_start = 0;
    let mut section = None::<ExtractedSection>;
    let mut last_terms = Vec::new();
    let mut definition_parent = None;

    for node in root.descendants().take(MAX_NODES) {
        match node.value() {
            Node::Element(_) => {
                let Some(element) =
                    ElementRef::wrap(node).filter(|element| visible_within(*element, root))
                else {
                    continue;
                };
                let attributes = element.value();
                let name = attributes.name();
                let in_pre = element
                    .ancestors()
                    .filter_map(ElementRef::wrap)
                    .take(MAX_DEPTH)
                    .any(|ancestor| ancestor.value().name() == "pre");
                if in_pre {
                    continue;
                }
                if (attributes.has_class(
                    "accepted-answer",
                    scraper::CaseSensitivity::AsciiCaseInsensitive,
                ) || attributes.attr("itemprop") == Some("acceptedAnswer")
                    || attributes.attr("data-accepted-answer") == Some("true"))
                    && !matches!(name, "a" | "pre" | "code")
                {
                    page.accepted_answer = true;
                }
                match name {
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" if page.sections.len() < 64 => {
                        if let Some(mut previous) = section.take() {
                            previous.text = normalize(&page.text[section_start..]);
                            page.sections.push(previous);
                        }
                        section_start = page.text.len();
                        let heading = normalize(&content(element, 256));
                        let id = attributes
                            .id()
                            .filter(|id| {
                                id.len() <= 128
                                    && !id.is_empty()
                                    && id.bytes().all(|byte| {
                                        byte.is_ascii_alphanumeric()
                                            || matches!(byte, b'-' | b'_' | b'.' | b':')
                                    })
                            })
                            .map(str::to_owned);
                        section = Some(ExtractedSection {
                            heading,
                            id,
                            text: String::new(),
                        });
                    }
                    "pre" if page.code_blocks.len() < 16 => {
                        let looks_like_manual =
                            page.title.ends_with("(1)") || page.title.ends_with("(8)");
                        let block = content(
                            element,
                            if looks_like_manual {
                                MAX_TEXT_BYTES
                            } else {
                                2048
                            },
                        );
                        if !block.trim().is_empty()
                            && !extract_preformatted_manual(&block, &mut page)
                        {
                            page.code_blocks
                                .push(block.trim().chars().take(2048).collect());
                        }
                    }
                    "a" if page.links.len() < 64 => {
                        if let Some(href) = attributes.attr("href").filter(|href| safe_href(href)) {
                            let label = normalize(&content(element, 256));
                            if !label.is_empty() && !page.links.iter().any(|link| link.href == href)
                            {
                                page.links.push(ExtractedLink {
                                    href: href.to_owned(),
                                    label,
                                });
                            }
                        }
                    }
                    "dt" => {
                        let parent = element.parent().map(|parent| parent.id());
                        if parent != definition_parent {
                            last_terms.clear();
                            definition_parent = parent;
                        }
                        let term = normalize(&content(element, 1024));
                        last_terms.extend(
                            definition_terms(&term)
                                .take(8)
                                .map(|(option, takes_value)| (option.to_owned(), takes_value)),
                        );
                        last_terms.truncate(16);
                    }
                    "dd" if element.parent().map(|parent| parent.id()) == definition_parent => {
                        let description = normalize(&content(element, 1024));
                        if !description.is_empty() {
                            let section = section.as_ref().and_then(|section| {
                                section.id.clone().or_else(|| Some(section.heading.clone()))
                            });
                            for (option, takes_value) in last_terms.drain(..) {
                                if page.definitions.len() >= 128 {
                                    break;
                                }
                                page.definitions.push(OptionDefinition {
                                    option,
                                    takes_value,
                                    description: description.clone(),
                                    section: section.clone(),
                                });
                            }
                        }
                        last_terms.clear();
                        definition_parent = None;
                    }
                    _ => {}
                }
                if matches!(
                    name,
                    "p" | "br"
                        | "div"
                        | "section"
                        | "li"
                        | "dt"
                        | "dd"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                ) && !page.text.ends_with('\n')
                    && page.text.len() < MAX_TEXT_BYTES
                {
                    page.text.push('\n');
                }
            }
            Node::Text(text) => {
                let Some(parent) = node.parent().and_then(ElementRef::wrap) else {
                    continue;
                };
                if visible_within(parent, root)
                    && !std::iter::once(parent)
                        .chain(parent.ancestors().filter_map(ElementRef::wrap))
                        .take(MAX_DEPTH)
                        .any(|element| element.value().name() == "pre")
                {
                    append(&mut page.text, text, MAX_TEXT_BYTES);
                }
            }
            _ => {}
        }
    }
    if let Some(mut section) = section {
        section.text = normalize(&page.text[section_start..]);
        page.sections.push(section);
    }
    page.text = page.text.trim().to_owned();
    let mut fingerprint = digest::Context::new(&digest::SHA256);
    fingerprint.update(normalize(&page.text).as_bytes());
    for code in &page.code_blocks {
        fingerprint.update(b"\0");
        fingerprint.update(normalize(code).as_bytes());
    }
    for byte in fingerprint.finish().as_ref() {
        use std::fmt::Write;
        write!(&mut page.fingerprint, "{byte:02x}").expect("writing to a String");
    }
    page
}

/// Pair visible, bounded paragraphs with an immediately following code block.
/// An unrelated example, hidden node, heading, or intervening paragraph cannot
/// supply a directive. Callers separately validate topic and exact command shape.
pub(super) fn manual_directives(html: &str) -> Vec<(String, String, Option<String>)> {
    if html.len() > MAX_HTML_BYTES {
        return Vec::new();
    }
    let document = Html::parse_document(html);
    let root = ["main", "[role=main]", "article", "body"]
        .iter()
        .find_map(|selector| {
            document
                .select(&Selector::parse(selector).expect("static selector"))
                .take(MAX_NODES)
                .find(|element| visible_within(*element, document.root_element()))
        });
    let Some(root) = root else { return Vec::new() };
    let selector = Selector::parse("p,li,pre,h1,h2,h3,h4,h5,h6").expect("static selector");
    let mut heading = String::new();
    let mut pending = None::<String>;
    let mut result = Vec::new();
    for element in root.select(&selector).take(MAX_NODES) {
        if !visible_within(element, root)
            || element
                .ancestors()
                .filter_map(ElementRef::wrap)
                .any(|ancestor| ancestor != element && ancestor.value().name() == "pre")
        {
            continue;
        }
        let name = element.value().name();
        match name {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                heading = normalize(&content(element, 256));
                pending = None;
            }
            "pre" => {
                if let Some(before) = pending.take() {
                    let code = content(element, 513);
                    if code.len() <= 512 && code.trim().lines().count() == 1 {
                        result.push((heading.clone(), before, Some(code.trim().to_owned())));
                    }
                }
            }
            _ => {
                let paragraph = normalize(&content(element, 1025));
                pending = None;
                if paragraph.len() <= 1024 && !paragraph.is_empty() {
                    result.push((heading.clone(), paragraph.clone(), None));
                    let lower = paragraph.to_ascii_lowercase();
                    if lower.ends_with(':')
                        && ["run ", "use ", "enter ", "execute "]
                            .iter()
                            .any(|word| lower.contains(word))
                    {
                        pending = Some(paragraph);
                    }
                }
            }
        }
        if result.len() >= 256 {
            break;
        }
    }
    result
}

pub(super) fn documented_options(page: &ExtractedPage, evidence: &EvidenceRef) -> Vec<OptionClaim> {
    page.definitions
        .iter()
        .map(|definition| {
            let mut source = evidence.clone();
            source.section = definition.section.clone().or(source.section);
            let description = definition.description.to_ascii_lowercase();
            let observational = [
                "check ",
                "display ",
                "list ",
                "print ",
                "read ",
                "report ",
                "show ",
                "suppress ",
                "test ",
                "verify ",
                "do not print ",
                "don't print ",
            ]
            .iter()
            .any(|verb| description.starts_with(verb));
            OptionClaim {
                option: definition.option.clone(),
                takes_value: definition.takes_value,
                safe: observational && safe_option(&definition.option, &definition.description),
                description: definition.description.clone(),
                source,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed(option: &str) -> ErrorContext {
        let argv = vec![option.to_owned(), "/tmp/original operand".to_owned()];
        analyze(
            "unknown-tool",
            &argv,
            &format!("unknown-tool: unrecognized option '{option}'"),
            2,
            Some("1.2.3"),
            Some("linux"),
        )
    }

    fn claim(option: &str) -> OptionClaim {
        OptionClaim {
            option: option.to_owned(),
            takes_value: false,
            safe: true,
            description: "List input names.".to_owned(),
            source: EvidenceRef {
                location: "/usr/share/man/man1/unknown-tool.1".to_owned(),
                section: Some("OPTIONS".to_owned()),
                kind: EvidenceKind::LocalDocumentation,
                compatibility: Compatibility::Installed,
            },
        }
    }

    #[test]
    fn repairs_only_a_uniquely_documented_parser_rejection() {
        let context = failed("--lsit");
        assert_eq!(context.category, ErrorCategory::InvalidOption);
        assert_eq!(context.rejected_argument.as_deref(), Some("--lsit"));
        let SolutionDecision::Recommend(repair) = reason(&context, &[claim("--list")]) else {
            panic!("expected a manual repair");
        };
        assert_eq!(repair.argv, ["--list", "/tmp/original operand"]);
        assert_eq!(repair.sources, [claim("--list").source]);
    }

    #[test]
    fn abstains_on_ambiguous_conflicting_and_unsupported_claims() {
        let context = failed("--listt");
        assert_eq!(
            reason(&context, &[claim("--list"), claim("--lists")]),
            SolutionDecision::Abstain(Abstention::Ambiguous)
        );
        let mut conflict = claim("--list");
        conflict.takes_value = true;
        assert_eq!(
            reason(&context, &[claim("--list"), conflict]),
            SolutionDecision::Abstain(Abstention::Conflicting)
        );
        assert!(matches!(
            reason(&failed("--unknown-option"), &[claim("--list")]),
            SolutionDecision::Abstain(_)
        ));
    }

    #[test]
    fn unsafe_or_community_claims_cannot_authorize_a_repair() {
        let mut unsafe_definition = claim("--list");
        unsafe_definition.description = "List and delete files.".to_owned();
        assert_eq!(
            reason(&failed("--lsit"), &[unsafe_definition]),
            SolutionDecision::Abstain(Abstention::Unsafe),
        );

        let mut community = claim("--list");
        community.source.kind = EvidenceKind::AcceptedAnswer;
        community.source.compatibility = Compatibility::Exact;
        assert_eq!(
            reason(&failed("--lsit"), &[community]),
            SolutionDecision::Abstain(Abstention::MissingDocumentation),
        );
    }

    #[test]
    fn an_accepted_marker_and_normalized_content_fingerprint_are_extracted() {
        let one = extract_html(
            "<main><article itemprop=acceptedAnswer><p>Read the docs.</p></article></main>",
        );
        let duplicate = extract_html(
            "<main><article class=accepted-answer><p>Read   the docs.</p></article></main>",
        );
        assert!(one.accepted_answer && duplicate.accepted_answer);
        assert_eq!(one.fingerprint, duplicate.fingerprint);
        let different = extract_html("<main><p>Read other docs.</p></main>");
        assert_ne!(one.fingerprint, different.fingerprint);
    }

    #[test]
    fn confirms_dispatch_role_only_at_the_first_argument() {
        let argv = vec!["lsit".to_owned(), "operand".to_owned()];
        let source = claim("--list").source;
        let candidates = [SubcommandClaim {
            name: "list".to_owned(),
            description: "List input names.".to_owned(),
            source,
        }];
        let stderr = "unknown-tool: unrecognized subcommand 'lsit'";
        let context = analyze("unknown-tool", &argv, stderr, 2, None, None);
        assert_eq!(context.category, ErrorCategory::InvalidSubcommand);
        assert_eq!(
            context.parser_signature.as_deref(),
            Some("unrecognized subcommand")
        );
        let SolutionDecision::Recommend(repair) = reason_subcommand(&context, &candidates) else {
            panic!("expected a manual repair");
        };
        assert_eq!(repair.argv, ["list", "operand"]);

        let mut undocumented = candidates[0].clone();
        undocumented.description.clear();
        assert_eq!(
            reason_subcommand(&context, &[undocumented]),
            SolutionDecision::Abstain(Abstention::Unsafe)
        );

        let argv = vec!["--mode".to_owned(), "lsit".to_owned()];
        let context = analyze("unknown-tool", &argv, stderr, 2, None, None);
        assert!(matches!(
            reason_subcommand(&context, &candidates),
            SolutionDecision::Abstain(_)
        ));
    }

    #[test]
    fn recognizes_exact_resources_and_native_short_option_errors() {
        let stderr = "unknown-tool: 'private file': No such file or directory (ENOENT)";
        let argv = vec!["private file".to_owned()];
        let context = analyze("/usr/bin/unknown-tool", &argv, stderr, 2, None, None);
        assert_eq!(context.category, ErrorCategory::MissingResource);
        assert_eq!(context.error_code.as_deref(), Some("ENOENT"));
        assert_eq!(context.resource.as_deref(), Some("private file"));

        let argv = vec!["-Z".to_owned()];
        let context = analyze(
            "unknown-tool",
            &argv,
            "unknown-tool: invalid option -- 'Z'",
            2,
            None,
            None,
        );
        assert_eq!(context.category, ErrorCategory::InvalidOption);
        assert_eq!(context.rejected_argument.as_deref(), Some("-Z"));
        assert!(matches!(
            reason(&context, &[claim("--list")]),
            SolutionDecision::Abstain(_)
        ));
    }

    #[test]
    fn differentiates_wrong_generic_and_exact_document_versions() {
        let wrong = extract_html("<title>Unfamiliar-tool version 1.3.0</title><h1>Manual</h1>");
        assert_eq!(
            page_version_compatibility("unfamiliar-tool", Some("1.2.3"), &wrong),
            Compatibility::Incompatible
        );
        let exact = extract_html("<title>Unfamiliar-tool version 1.2.3</title><h1>Manual</h1>");
        assert_eq!(
            page_version_compatibility("unfamiliar-tool", Some("1.2.3"), &exact),
            Compatibility::Exact
        );
        let generic = extract_html("<title>Unfamiliar-tool manual</title><p>This example uses unfamiliar-tool version 1.2.3</p>");
        assert_eq!(
            page_version_compatibility("unfamiliar-tool", Some("1.2.3"), &generic),
            Compatibility::Generic
        );
        let mut older = claim("--list");
        older.source.kind = EvidenceKind::OfficialDocumentation;
        older.source.compatibility = Compatibility::Incompatible;
        assert_eq!(
            reason(&failed("--lsit"), &[older]),
            SolutionDecision::Abstain(Abstention::MissingDocumentation)
        );
    }

    #[test]
    fn document_extraction_keeps_code_and_hidden_content_out_of_claims() {
        let page = extract_html(
            r#"<title>Tool reference</title><nav>Outside</nav><main>
            <h2 id="switches">Options</h2><dl><dt><code>--list</code></dt><dd>List file names.</dd></dl>
            <div hidden>hidden command</div>
            <script>dangerous code</script><pre><code>sh -c 'bad'</code></pre>
            <a href="/docs/1.2.3/">User manual</a>
            <a href="javascript:alert(1)">not a link</a>
            </main>"#,
        );
        assert_eq!(page.title, "Tool reference");
        assert!(page.text.contains("List file names."));
        for banned in ["Outside", "sh -c", "hidden command", "dangerous code"] {
            assert!(!page.text.contains(banned));
        }
        assert_eq!(page.code_blocks, ["sh -c 'bad'"]);
        assert_eq!(page.links[0].href, "/docs/1.2.3/");
        assert_eq!(page.links.len(), 1);
        let mut source = claim("--list").source;
        source.kind = EvidenceKind::OfficialDocumentation;
        source.compatibility = Compatibility::Exact;
        let claims = documented_options(&page, &source);
        assert_eq!(claims.len(), 1);
        assert_eq!(claims[0].option, "--list");
        assert_eq!(claims[0].source.section.as_deref(), Some("switches"));
    }
    #[test]
    fn preformatted_manpages_yield_documented_options_but_code_examples_do_not() {
        let page = extract_html("<title>DEMO(1)</title><main><pre>TABLE OF CONTENTS\n       NAME\n       SYNOPSIS\n       OPTIONS\nNAME\n       demo\nSYNOPSIS\n       demo file\nOPTIONS\n       -t, --test\n              Test input integrity.\nEXAMPLES\n       demo --dangerous\n</pre></main>");
        let claims = documented_options(
            &page,
            &EvidenceRef {
                location: "https://docs.example.com/demo/manual".into(),
                section: None,
                kind: EvidenceKind::OfficialDocumentation,
                compatibility: Compatibility::Exact,
            },
        );
        assert_eq!(claims.len(), 1);
        assert_eq!(claims[0].option, "--test");
        assert!(claims[0].safe);
        assert!(page.code_blocks.is_empty());
    }
    #[test]
    fn failure_reasoning_keeps_different_resources_unbound() {
        let args = vec!["input-a.dat".to_owned(), "input-b.dat".to_owned()];
        let both_missing = analyze("reader", &args,
            "reader: cannot read input-a.dat: No such file or directory\nreader: cannot read input-b.dat: No such file or directory",
            1, None, None);
        assert_eq!(both_missing.category, ErrorCategory::MissingResource);
        assert!(both_missing.resource.is_none());
        let conflicting = analyze("reader", &args,
            "reader: cannot read input-a.dat: No such file or directory\nreader: cannot read input-b.dat: Permission denied",
            1, None, None);
        assert_eq!(conflicting.category, ErrorCategory::Unknown);
        assert!(conflicting.resource.is_none());
    }

    #[test]
    fn binds_client_findings_to_the_original_endpoint_and_never_to_credentials() {
        let refused =
            "curl: (7) Failed to connect to localhost port 8092 after 0 ms: Connection refused";
        let observed =
            |url: &str| analyze("curl", &[url.into()], refused, 7, None, None).native_finding;
        assert_eq!(
            observed("http://localhost:8092/v1"),
            Some(NativeFinding::EndpointRefused)
        );
        assert_eq!(observed("http://localhost:8093/v1"), None);
        assert_eq!(observed("http://name:secret@localhost:8092/v1"), None);
        let service = analyze(
            "systemctl",
            &["status".into(), "notes.service".into()],
            "Unit notes.service could not be found.",
            4,
            None,
            None,
        );
        assert_eq!(
            service.native_finding,
            Some(NativeFinding::ServiceUnitMissing)
        );
    }

    #[test]
    fn recognizes_repository_failure_without_package_metadata() {
        let args = ["status".into(), "--short".into()];
        let text = "fatal: not a git repository (or any of the parent directories): .git";
        let result = analyze("git", &args, text, 128, None, None);
        assert_eq!(result.category, ErrorCategory::MissingEnvironment);
        assert_eq!(
            result.native_finding,
            Some(NativeFinding::GitRepositoryMissing)
        );
        let conflict = format!("{text}\nfatal: authentication failed");
        for (tool, code, message) in [
            ("git", 130, text),
            ("other", 128, text),
            ("git", 128, conflict.as_str()),
        ] {
            let result = analyze(tool, &args, message, code, None, None);
            assert_eq!(result.native_finding, None);
        }
    }

    #[test]
    fn jq_requires_an_explicit_predicate_and_silent_exit_one() {
        for flag in ["-e", "--exit-status"] {
            let args = [flag.into(), ".approved".into(), "record".into()];
            assert!(conventional_exit("jq", &args, "", 1));
            assert!(!conventional_exit("jq", &args, "jq: parse error", 1));
            assert!(!conventional_exit("jq", &args, "", 4));
            assert!(!conventional_exit("jq", &args[1..], "", 1));
            assert!(!conventional_exit("jq", &args[..1], "", 1));
        }
    }

    #[test]
    fn distinguishes_git_fatal_exit_from_a_signal_for_bound_configuration_errors() {
        let argv = [
            "config".into(),
            "--type=int".into(),
            "--get".into(),
            "test.value".into(),
        ];
        let stderr = "fatal: bad numeric config value 'unexpected' for 'test.value': invalid unit";
        assert_eq!(
            analyze("git", &argv, stderr, 128, None, None).category,
            ErrorCategory::ConfigurationInvalid
        );
        assert_eq!(
            analyze("git", &argv, stderr, 130, None, None).category,
            ErrorCategory::Unknown
        );
    }

    #[test]
    fn preserves_an_attached_numeric_option_value_after_a_spelling_repair() {
        let context = analyze(
            "head",
            &["--linesx=4".into(), "document".into()],
            "error: unexpected argument '--linesx' found",
            1,
            None,
            None,
        );
        assert_eq!(context.category, ErrorCategory::InvalidOption);
        let documented = OptionClaim {
            option: "--lines".into(),
            takes_value: true,
            safe: true,
            description: "Print the specified number of lines.".into(),
            source: EvidenceRef {
                location: "/usr/share/man/man1/head.1.gz".into(),
                section: None,
                kind: EvidenceKind::LocalDocumentation,
                compatibility: Compatibility::Installed,
            },
        };
        let SolutionDecision::Recommend(repair) = reason(&context, &[documented]) else {
            panic!("no repair")
        };
        assert_eq!(repair.argv, ["--lines=4", "document"]);
    }

    #[test]
    fn runtime_reports_and_documented_exit_conventions_remain_distinct() {
        for (stderr, category) in [
            (
                "error while loading shared libraries: libtest.so: No such file or directory",
                ErrorCategory::DependencyUnavailable,
            ),
            (
                "Failed to connect to bus: No such file or directory",
                ErrorCategory::ServiceUnavailable,
            ),
            (
                "reader: write output.dat: [Errno 28] No space left on device",
                ErrorCategory::ResourceExhausted,
            ),
        ] {
            assert_eq!(
                analyze("reader", &[], stderr, 1, None, None).category,
                category
            );
        }
        assert_eq!(
            analyze("diff", &[], "", 1, None, None).category,
            ErrorCategory::ExpectedNonMatch
        );
        assert_eq!(
            analyze("reader", &[], "", 1, None, None).category,
            ErrorCategory::Unknown
        );
        assert_eq!(
            analyze("reader", &[], "reader: permission denied", 0, None, None).category,
            ErrorCategory::Success
        );
    }
    #[test]
    fn unknown_native_failures_can_bind_one_literal_without_asserting_a_cause() {
        let report = analyze(
            "reader",
            &["project.data".into(), "other.data".into()],
            "reader: project.data: the index signature did not agree",
            1,
            None,
            None,
        );
        assert_eq!(report.category, ErrorCategory::Unknown);
        assert_eq!(report.resource.as_deref(), Some("project.data"));
        assert!(report.hypothesis.is_none());
    }
}

#[cfg(test)]
mod ubuntu_metadata_tests {
    use super::*;

    #[test]
    fn reads_title_metadata_outside_manual_body_and_rejects_conflicting_providers() {
        let head = "<title>Ubuntu Manpage: sample - manual</title>";
        let title = "<div id='main-content'><ul class='p-inline-list--middot'><li class='p-inline-list__item'>Provided by: <a>sample-utils</a> (Version: 1.2)</li></ul></div>";
        let manual = "<main><p>Provided by: wrong-package</p><dl><dt>--check</dt><dd>Check the input.</dd></dl></main>";
        let page = extract_html(&format!("{head}{title}{manual}"));
        assert_eq!(page.ubuntu_package.as_deref(), Some("sample-utils"));
        assert_eq!(page.definitions.len(), 1);
        let second = title.replace("sample-utils", "other-utils");
        let conflicting = extract_html(&format!("{head}{title}{second}{manual}"));
        assert!(conflicting.ubuntu_package.is_none());
        let absent = extract_html(&format!("{head}{manual}"));
        assert!(absent.ubuntu_package.is_none());
        let hidden = title.replace("<div ", "<div hidden ");
        let hidden = extract_html(&format!("{head}{hidden}{manual}"));
        assert!(hidden.ubuntu_package.is_none());
    }
}
