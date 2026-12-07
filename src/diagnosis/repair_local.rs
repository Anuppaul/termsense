//! Local post-failure reasoning. Observations and proposed operand changes are
//! clearly distinguished from the historical failure and are never executed.
pub(super) mod filesystem;

use super::dynamic_knowledge::{ArgumentRequirement, CommandKnowledge};
use super::dynamic_reason::{self, Compatibility, ErrorCategory, ErrorContext};
use super::evidence_text;
use filesystem::{ObservationError, ScopedPath};
use serde::Serialize;
use std::path::Path;

#[derive(Serialize)]
pub(super) struct RepairReport {
    pub(super) category: ErrorCategory,
    pub(super) observed_failure: ObservedFailure,
    pub(super) confirmed_facts: Vec<ConfirmedFact>,
    pub(super) hypotheses: Vec<String>,
    pub(super) missing_evidence: Vec<String>,
    pub(super) required_diagnostic_checks: Vec<DiagnosticCheck>,
    pub(super) manual_repair: Option<ManualRepair>,
    pub(super) expected_outcome: Option<&'static str>,
    pub(super) post_repair_verification: Option<&'static str>,
    pub(super) supporting_sources: Vec<RepairSource>,
    pub(super) safety: SafetyAssessment,
    pub(super) abstention: Option<RepairAbstention>,
}

#[derive(Serialize)]
pub(super) struct ObservedFailure {
    pub(super) executable: String,
    pub(super) status: i32,
    pub(super) category: ErrorCategory,
    pub(super) resource: Option<String>,
    pub(super) error_code: Option<String>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum ConfirmedFact {
    InstalledPackage {
        package: String,
        version: String,
    },
    OperandAbsent {
        path: String,
    },
    AccessDeniedDuringObservation {
        path: String,
    },
    ReadableRegularAlternative {
        path: String,
    },
    FormatMismatch {
        path: String,
        actual: FileFormat,
        required: FileFormat,
    },
    FilesystemCapacity {
        path_or_parent: String,
        available_bytes: u64,
        available_inodes: u64,
    },
}

#[derive(Serialize)]
pub(super) struct DiagnosticCheck {
    pub(super) kind: CheckKind,
    pub(super) resource: Option<String>,
    pub(super) instruction: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum CheckKind {
    NativeDiagnostic,
    InputPath,
    FileFormat,
    DependencyMetadata,
    VersionRange,
    Configuration,
    EnvironmentPresence,
    PackageConstraints,
    ServiceStatus,
    NetworkPhase,
    FilesystemCapacity,
    Access,
    ResourceOwnership,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum ManualRepair {
    UseExistingInput {
        argument_index: usize,
        original: String,
        replacement: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum RepairAbstention {
    ObservationNotAuthorized,
    OperandUnbound,
    EvidenceInsufficient,
    ConflictingEvidence,
    Ambiguous,
}

#[derive(Serialize)]
pub(super) struct RepairSource {
    pub(super) kind: RepairSourceKind,
    pub(super) location: String,
    pub(super) compatibility: Compatibility,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum RepairSourceKind {
    NativeStderr,
    InstalledPackageMetadata,
    InstalledSynopsis,
    ScopedFilesystemMetadata,
    ScopedFileHeader,
    ScopedFilesystemCapacity,
}

#[derive(Serialize)]
pub(super) struct SafetyAssessment {
    pub(super) repair_executed: bool,
    pub(super) observation_authorized: bool,
    pub(super) observations_are_post_failure: bool,
    pub(super) original_command_effects_require_review: bool,
    pub(super) suggested_privilege_escalation: bool,
}

fn diagnostic(category: ErrorCategory) -> (CheckKind, &'static str) {
    use CheckKind as Check;
    match category {
        ErrorCategory::MissingResource => (
            Check::InputPath,
            "Verify the exact resource path relative to the original working directory and confirm where the intended input is produced.",
        ),
        ErrorCategory::InvalidInput => (
            Check::FileFormat,
            "Identify the format of the exact input and compare it with what the installed command mode accepts.",
        ),
        ErrorCategory::PermissionDenied => (
            Check::Access,
            "Inspect ownership and access on the affected resource and its parent directories for the account that ran the original command.",
        ),
        ErrorCategory::ResourceConflict => (
            Check::ResourceOwnership,
            "Identify which process or prior operation owns the affected resource before deciding how to resolve the conflict.",
        ),
        ErrorCategory::DependencyUnavailable => (
            Check::DependencyMetadata,
            "Identify the exact missing executable, module or library and compare it with installed metadata in the original runtime.",
        ),
        ErrorCategory::VersionIncompatible => (
            Check::VersionRange,
            "Compare the actual versions in the original runtime with the supported versions documented for the failing operation.",
        ),
        ErrorCategory::ConfigurationInvalid => (
            Check::Configuration,
            "Locate the effective configuration and reported entry, then check the installed version's documented schema or validation mode.",
        ),
        ErrorCategory::MissingEnvironment => (
            Check::EnvironmentPresence,
            "Check whether the named requirement is present in the original process environment without displaying its value.",
        ),
        ErrorCategory::PackageConflict => (
            Check::PackageConstraints,
            "Inspect installed and candidate package versions and locate the first unsatisfied dependency constraint.",
        ),
        ErrorCategory::ServiceUnavailable => (
            Check::ServiceStatus,
            "Verify the identity and status of the expected service and inspect its existing startup or health records.",
        ),
        ErrorCategory::NetworkFailure => (
            Check::NetworkPhase,
            "Verify the intended endpoint and determine whether the reported failure occurred during name resolution, connection or TLS negotiation.",
        ),
        ErrorCategory::ResourceExhausted => (
            Check::FilesystemCapacity,
            "Check available blocks, inodes, quotas or process limits for the resource the operation actually used.",
        ),
        _ => (
            Check::NativeDiagnostic,
            "Collect the first complete native failure message and the installed version for the exact operation.",
        ),
    }
}

pub(super) fn safe_resource(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 512
        && !value.starts_with('-')
        && !value.contains([':', '\\'])
        && evidence_text::clean(value, 512, false) == value
}

pub(super) fn safe_operand_name(path: &Path) -> bool {
    !path.as_os_str().as_encoded_bytes().ends_with(b"/")
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                safe_resource(name)
                    && !name.starts_with('.')
                    && !name.chars().any(|c| matches!(c, '\'' | '"' | '`' | '$'))
            })
}

pub(super) fn native_messages<'a>(context: &ErrorContext, stderr: &'a str) -> Vec<&'a str> {
    let name = Path::new(&context.executable)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or(&context.executable);
    stderr
        .lines()
        .take(24)
        .filter(|line| line.len() <= 2048 && super::assertion::eligible(line))
        .filter_map(|line| {
            line.strip_prefix(name)
                .and_then(|line| line.strip_prefix(':'))
                .or_else(|| {
                    line.strip_prefix(&context.executable)
                        .and_then(|line| line.strip_prefix(':'))
                })
                .map(str::trim)
        })
        .collect()
}

pub(super) fn resource_report(
    messages: &[&str],
    resource: &str,
    matches: impl Fn(&str) -> bool,
) -> Option<String> {
    let mut bound = messages.iter().filter_map(|message| {
        let (before, after) = message.split_once(resource)?;
        if after.contains(resource) || !dynamic_reason::has_literal(message, resource) {
            return None;
        }
        // A path can itself contain text that looks like "for reading" or
        // an errno. Only the accompanying diagnostic can assert a relation.
        let diagnostic = format!("{before}<operand>{after}");
        matches(&diagnostic).then_some(diagnostic)
    });
    let first = bound.next()?;
    bound.all(|other| other == first).then_some(first)
}

pub(super) fn missing_path_message(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    [
        "no such file or directory",
        "file not found",
        "path not found",
    ]
    .iter()
    .any(|signature| {
        lower.ends_with(signature)
            || lower
                .split_once(signature)
                .is_some_and(|(_, suffix)| suffix.starts_with(':'))
    }) || dynamic_reason::has_literal(message, "ENOENT")
}

pub(super) fn mutating_words(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "in place",
        "in-place",
        "append",
        "overwrite",
        "remove",
        "delete",
        "truncate",
        "for writing",
        "output file",
        "uninstall",
        "destroy",
        "write to",
        "install",
        "extract",
    ]
    .iter()
    .any(|word| lower.contains(word))
}

pub(super) fn explicitly_reads(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    [
        "for reading",
        "cannot read ",
        "can't read ",
        "failed to read ",
        "error reading ",
        "unable to read ",
        "cannot open input ",
        "failed to open input ",
    ]
    .iter()
    .any(|kind| lower.contains(kind))
}

pub(super) struct Operand {
    index: usize,
    documented_input: bool,
}

pub(super) fn input_operand(
    context: &ErrorContext,
    resource: &str,
    knowledge: Option<&CommandKnowledge>,
) -> Option<Operand> {
    if context.argv.len() > 64 || context.argv.iter().filter(|word| *word == resource).count() != 1
    {
        return None;
    }
    let mut options = true;
    let mut positional = 0;
    let mut found = None;
    let mut argv = context.argv.iter().enumerate();
    while let Some((index, word)) = argv.next() {
        if options && word == "--" {
            options = false;
            continue;
        }
        if options && word.starts_with('-') {
            let knowledge = knowledge?;
            let (name, attached) = word
                .split_once('=')
                .map_or((word.as_str(), None), |(name, value)| (name, Some(value)));
            let description = knowledge.option_descriptions.get(name)?;
            if mutating_words(description) || description.is_empty() {
                return None;
            }
            match (knowledge.options.get(name)?, attached) {
                (ArgumentRequirement::None, None) | (ArgumentRequirement::Required, Some(_)) => {}
                (ArgumentRequirement::Required, None) => {
                    let (value_index, value) = argv.next()?;
                    if value == "--" {
                        return None;
                    }
                    if value == resource && description.to_ascii_lowercase().contains("input file")
                    {
                        found = Some(Operand {
                            index: value_index,
                            documented_input: true,
                        });
                    }
                }
                _ => return None,
            }
            continue;
        }
        if knowledge.is_some_and(|knowledge| knowledge.subcommands.contains(word)) {
            return None;
        }
        positional += 1;
        if word == resource {
            found = Some(Operand {
                index,
                documented_input: false,
            });
        }
    }
    let mut operand = found?;
    if !operand.documented_input && positional == 1 {
        operand.documented_input = knowledge.is_some_and(|knowledge| {
            knowledge.package.is_some()
                && knowledge.version.is_some()
                && knowledge.synopsis.iter().any(|line| {
                    let lower = line.to_ascii_lowercase();
                    (lower.contains("input-file")
                        || lower.contains("input_file")
                        || lower.contains("input file")
                        || lower.contains("infile"))
                        && !mutating_words(&lower)
                })
        });
    }
    Some(operand)
}

fn similar_input(original: &Path, candidate: &Path) -> bool {
    if original.extension() != candidate.extension() {
        return false;
    }
    let Some((original, candidate)) = original
        .file_stem()
        .and_then(|stem| stem.to_str())
        .zip(candidate.file_stem().and_then(|stem| stem.to_str()))
    else {
        return false;
    };
    if original == candidate
        || original.len() < 4
        || candidate.len() < 4
        || !(original.is_ascii() && candidate.is_ascii())
    {
        return false;
    }
    original.eq_ignore_ascii_case(candidate) || dynamic_reason::one_edit(original, candidate)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum FileFormat {
    Gzip,
    Bzip2,
    Xz,
    Zstd,
    Zip,
    Tar,
    Png,
    Jpeg,
    Gif,
    Pdf,
    Sqlite,
    Elf,
}

impl FileFormat {
    const FORMATS: &[(Self, &'static str, &'static [u8])] = &[
        (Self::Gzip, "gzip", b"\x1f\x8b\x08"),
        (Self::Bzip2, "bzip2", b"BZh"),
        (Self::Xz, "xz", b"\xfd7zXZ\x00"),
        (Self::Zstd, "zstd", b"\x28\xb5\x2f\xfd"),
        (Self::Zip, "zip", b"PK\x03\x04"),
        (Self::Png, "png", b"\x89PNG\r\n\x1a\n"),
        (Self::Jpeg, "jpeg", b"\xff\xd8\xff"),
        (Self::Gif, "gif", b"GIF87a"),
        (Self::Pdf, "pdf", b"%PDF-"),
        (Self::Sqlite, "sqlite", b"SQLite format 3\x00"),
        (Self::Elf, "elf", b"\x7fELF"),
        (Self::Tar, "tar", b"ustar\0"),
    ];

    pub(super) fn detect(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [b'P', b'K', 5, 6, ..] => return Some(Self::Zip),
            [b'G', b'I', b'F', b'8', b'9', b'a', ..] => return Some(Self::Gif),
            _ => {}
        }
        Self::FORMATS.iter().find_map(|&(format, _, magic)| {
            let start = if format == Self::Tar { 257 } else { 0 };
            bytes
                .get(start..)
                .is_some_and(|prefix| prefix.starts_with(magic))
                .then_some(format)
        })
    }

    pub(super) fn expected(message: &str) -> Option<Self> {
        let lowercase = message.to_ascii_lowercase();
        let mut required = None;
        for (prefix, kind) in [
            ("not in ", "format"),
            ("not a valid ", "file"),
            ("not a ", "file"),
            ("not a ", "archive"),
            ("not an ", "file"),
            ("expected ", "format"),
            ("expected a ", "file"),
            ("does not look like a ", "archive"),
        ] {
            for (index, prefix) in lowercase.match_indices(prefix) {
                if lowercase[..index]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric)
                {
                    continue;
                }
                let tail = &lowercase[index + prefix.len()..];
                let Some((name, suffix)) = tail.split_once(' ') else {
                    continue;
                };
                if !suffix.strip_prefix(kind).is_some_and(|rest| {
                    rest.chars()
                        .next()
                        .is_none_or(|c| !c.is_ascii_alphanumeric())
                }) {
                    continue;
                }
                if let Some(&(format, _, _)) = Self::FORMATS.iter().find(|entry| entry.1 == name) {
                    if required.is_some_and(|previous| previous != format) {
                        return None;
                    }
                    required = Some(format);
                }
            }
        }
        required
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Gzip => "gz",
            Self::Bzip2 => "bz2",
            Self::Zstd => "zst",
            Self::Xz => "xz",
            Self::Zip => "zip",
            Self::Tar => "tar",
            Self::Png => "png",
            Self::Jpeg => "jpeg",
            Self::Gif => "gif",
            Self::Pdf => "pdf",
            Self::Sqlite => "sqlite",
            Self::Elf => "elf",
        }
    }

    fn minimum_size(self) -> usize {
        match self {
            Self::Gzip => 20,
            Self::Bzip2 => 14,
            Self::Zstd => 9,
            Self::Xz => 32,
            Self::Zip => 22,
            Self::Tar => 512,
            Self::Png => 45,
            Self::Jpeg => 4,
            Self::Gif => 14,
            Self::Pdf => 10,
            Self::Sqlite => 100,
            Self::Elf => 52,
        }
    }
}

fn local_evidence(report: &mut RepairReport, kind: RepairSourceKind, resource: &str) {
    report.supporting_sources.push(RepairSource {
        kind,
        location: resource.to_owned(),
        compatibility: Compatibility::Installed,
    });
}

fn missing_input(
    report: &mut RepairReport,
    scoped: &ScopedPath,
    context: &ErrorContext,
    knowledge: Option<&CommandKnowledge>,
    message: &str,
    resource: &str,
) {
    match scoped.metadata() {
        Err(ObservationError::Missing) => {}
        Err(ObservationError::Permission) => {
            report
                .confirmed_facts
                .push(ConfirmedFact::AccessDeniedDuringObservation {
                    path: resource.to_owned(),
                });
            local_evidence(report, RepairSourceKind::ScopedFilesystemMetadata, resource);
            return;
        }
        _ => return,
    }
    report.confirmed_facts.push(ConfirmedFact::OperandAbsent {
        path: resource.to_owned(),
    });
    report.hypotheses.push(
        "The input may be misnamed, or its parent directory or producing step may be missing."
            .into(),
    );
    local_evidence(report, RepairSourceKind::ScopedFilesystemMetadata, resource);
    let Some(operand) = input_operand(context, resource, knowledge) else {
        report.abstention = Some(RepairAbstention::OperandUnbound);
        return;
    };
    if mutating_words(message) || !(operand.documented_input || explicitly_reads(message)) {
        report.abstention = Some(RepairAbstention::OperandUnbound);
        report
            .missing_evidence
            .push("Whether the operand is a read input for this invocation.".into());
        return;
    }
    let path = Path::new(resource);
    if !safe_operand_name(path) {
        return;
    }
    let candidate = scoped.alternative(|name| {
        let candidate = Path::new(name);
        safe_operand_name(candidate) && similar_input(path, candidate)
    });
    let candidate = match candidate {
        Ok(candidate) => candidate,
        Err(ObservationError::Ambiguous) => {
            report.abstention = Some(RepairAbstention::Ambiguous);
            report
                .missing_evidence
                .push("The intended input among multiple nearby names.".into());
            return;
        }
        Err(_) => return,
    };
    let Some(replacement) = path.with_file_name(candidate).to_str().map(str::to_owned) else {
        return;
    };
    if !safe_resource(&replacement) {
        return;
    }
    local_evidence(
        report,
        RepairSourceKind::ScopedFilesystemMetadata,
        &replacement,
    );
    if !explicitly_reads(message) {
        if let Some(manual) = knowledge.and_then(|knowledge| knowledge.documentation.first()) {
            local_evidence(
                report,
                RepairSourceKind::InstalledSynopsis,
                &evidence_text::clean(&manual.to_string_lossy(), 512, false),
            );
        }
    }
    recommend_input(report, operand, resource, replacement);
    report.expected_outcome = Some(
        "The corrected operand resolves to the observed existing input if it has not changed.",
    );
    report.post_repair_verification = Some("After a reviewed manual attempt, check that the program opened the intended file and the missing-input error no longer occurs.");
}

fn recommend_input(
    report: &mut RepairReport,
    operand: Operand,
    original: &str,
    replacement: String,
) {
    report
        .confirmed_facts
        .push(ConfirmedFact::ReadableRegularAlternative {
            path: replacement.clone(),
        });
    report
        .missing_evidence
        .push("User confirmation that the existing file is the intended input.".into());
    report.manual_repair = Some(ManualRepair::UseExistingInput {
        argument_index: operand.index,
        original: original.to_owned(),
        replacement,
    });
    report.required_diagnostic_checks[0].instruction =
        "Confirm the observed file is the intended input and review the original operation's effects before changing the operand.";
    report.safety.original_command_effects_require_review = true;
    report.abstention = None;
}

fn invalid_format(
    report: &mut RepairReport,
    scoped: &ScopedPath,
    required: FileFormat,
    resource: &str,
    operand: Operand,
) {
    let Ok((bytes, length)) = scoped.read_header() else {
        return;
    };
    let Some(actual) = FileFormat::detect(&bytes[..length]).filter(|actual| *actual != required)
    else {
        return;
    };
    report.confirmed_facts.push(ConfirmedFact::FormatMismatch {
        path: resource.to_owned(),
        actual,
        required,
    });
    local_evidence(report, RepairSourceKind::ScopedFileHeader, resource);
    report.required_diagnostic_checks[0].instruction =
        "Compare the observed file signature with the required input format. Locate the intended input in that format or check a documented read-only mode for the observed format.";
    if let Some(replacement) = format_alternative(scoped, resource, required) {
        local_evidence(report, RepairSourceKind::ScopedFileHeader, &replacement);
        recommend_input(report, operand, resource, replacement);
        report.expected_outcome =
            Some("The replacement input has the header the failing mode expects.");
        report.post_repair_verification = Some("After a reviewed manual attempt, check that the program accepts the intended input and the format error no longer occurs.");
        return;
    }
    report.missing_evidence.push(
        "The intended compatible input or a documented read-only mode for the observed format."
            .into(),
    );
}

fn format_alternative(scoped: &ScopedPath, resource: &str, required: FileFormat) -> Option<String> {
    let original = Path::new(resource);
    let candidate = original.with_extension(required.extension());
    if candidate == original || !safe_operand_name(original) || !safe_operand_name(&candidate) {
        return None;
    }
    let replacement = candidate.to_str().filter(|path| safe_resource(path))?;
    let sibling = scoped.sibling(Path::new(candidate.file_name()?)).ok()?;
    let (header, length) = sibling.read_header().ok()?;
    (length >= required.minimum_size() && FileFormat::detect(&header[..length]) == Some(required))
        .then(|| replacement.to_owned())
}

pub(super) fn assess(
    context: &ErrorContext,
    stderr: &str,
    knowledge: Option<&CommandKnowledge>,
    observation_root: Option<&Path>,
) -> Option<RepairReport> {
    if !(1..128).contains(&context.status)
        || matches!(
            context.category,
            ErrorCategory::Success
                | ErrorCategory::ExpectedNonMatch
                | ErrorCategory::InvalidOption
                | ErrorCategory::InvalidSubcommand
                | ErrorCategory::UnsupportedOption
        )
    {
        return None;
    }
    let messages = native_messages(context, stderr);
    let resource = context
        .resource
        .as_deref()
        .filter(|value| safe_resource(value));
    let format_resource = if resource.is_none()
        && matches!(
            context.category,
            ErrorCategory::Unknown | ErrorCategory::InvalidInput
        )
        && context.argv.len() <= 64
        && messages
            .iter()
            .any(|message| FileFormat::expected(message).is_some())
    {
        let mut resources = context.argv.iter().filter(|resource| {
            safe_resource(resource)
                && resource_report(&messages, resource, |message| {
                    FileFormat::expected(message).is_some()
                })
                .is_some()
        });
        resources
            .next()
            .filter(|_| resources.next().is_none())
            .map(String::as_str)
    } else {
        None
    };
    let category = if format_resource.is_some() {
        ErrorCategory::InvalidInput
    } else {
        context.category
    };
    let resource = resource.or(format_resource);
    let (kind, instruction) = diagnostic(category);
    let mut report = RepairReport {
        category,
        observed_failure: ObservedFailure {
            executable: evidence_text::clean(&context.executable, 255, false),
            status: context.status,
            category,
            resource: resource.map(str::to_owned),
            error_code: context
                .error_code
                .as_deref()
                .map(|code| evidence_text::clean(code, 32, false)),
        },
        confirmed_facts: Vec::new(),
        hypotheses: context.hypothesis.iter().cloned().collect(),
        missing_evidence: context.missing_evidence.clone(),
        required_diagnostic_checks: vec![DiagnosticCheck {
            kind,
            resource: resource.map(str::to_owned),
            instruction,
        }],
        manual_repair: None,
        expected_outcome: None,
        post_repair_verification: None,
        supporting_sources: Vec::new(),
        safety: SafetyAssessment {
            repair_executed: false,
            observation_authorized: observation_root.is_some(),
            observations_are_post_failure: true,
            original_command_effects_require_review: false,
            suggested_privilege_escalation: false,
        },
        abstention: Some(RepairAbstention::EvidenceInsufficient),
    };
    if !messages.is_empty() || (context.hypothesis.is_some() && category != ErrorCategory::Unknown)
    {
        report.supporting_sources.push(RepairSource {
            kind: RepairSourceKind::NativeStderr,
            location: "captured stderr from the failed invocation".into(),
            compatibility: Compatibility::Installed,
        });
    }
    if let Some((knowledge, package, version)) = knowledge.and_then(|knowledge| {
        Some((
            knowledge,
            knowledge.package.as_ref()?,
            knowledge.version.as_ref()?,
        ))
    }) {
        report
            .confirmed_facts
            .push(ConfirmedFact::InstalledPackage {
                package: package.clone(),
                version: version.clone(),
            });
        local_evidence(
            &mut report,
            RepairSourceKind::InstalledPackageMetadata,
            &evidence_text::clean(&knowledge.executable.to_string_lossy(), 512, false),
        );
    }

    let Some(resource) = resource else {
        if matches!(
            category,
            ErrorCategory::MissingResource | ErrorCategory::InvalidInput
        ) {
            report.abstention = Some(RepairAbstention::OperandUnbound);
        }
        return Some(report);
    };
    let missing = (category == ErrorCategory::MissingResource)
        .then(|| resource_report(&messages, resource, missing_path_message))
        .flatten();
    let required = (category == ErrorCategory::InvalidInput)
        .then(|| {
            resource_report(&messages, resource, |message| {
                FileFormat::expected(message).is_some()
            })
        })
        .flatten()
        .and_then(|message| {
            if mutating_words(&message) {
                return None;
            }
            FileFormat::expected(&message).zip(input_operand(context, resource, knowledge))
        });
    let exhausted = category == ErrorCategory::ResourceExhausted
        && resource_report(&messages, resource, |message| {
            dynamic_reason::has_literal(message, "ENOSPC")
                || message
                    .to_ascii_lowercase()
                    .ends_with("no space left on device")
        })
        .is_some();
    if missing.is_none() && required.is_none() && !exhausted {
        return Some(report);
    }

    let Some(root) = observation_root else {
        report.abstention = Some(RepairAbstention::ObservationNotAuthorized);
        return Some(report);
    };
    let scoped = match ScopedPath::open(root, Path::new(resource)) {
        Ok(scoped) => scoped,
        Err(ObservationError::Unauthorized) => {
            report.safety.observation_authorized = false;
            report.abstention = Some(RepairAbstention::ObservationNotAuthorized);
            return Some(report);
        }
        Err(_) => return Some(report),
    };
    if let Some(message) = missing {
        missing_input(&mut report, &scoped, context, knowledge, &message, resource);
    } else if let Some((required, operand)) = required {
        invalid_format(&mut report, &scoped, required, resource, operand);
    } else if let Ok((available_bytes, available_inodes)) = scoped.capacity() {
        report
            .confirmed_facts
            .push(ConfirmedFact::FilesystemCapacity {
                path_or_parent: resource.to_owned(),
                available_bytes,
                available_inodes,
            });
        local_evidence(
            &mut report,
            RepairSourceKind::ScopedFilesystemCapacity,
            resource,
        );
    }
    Some(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnosis::dynamic_reason::analyze;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Workspace(PathBuf);

    impl Workspace {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            loop {
                let path = std::env::temp_dir().join(format!(
                    "termsense-repair-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("create temporary workspace: {error}"),
                }
            }
        }

        fn observe(&self, input: &str, failure: &str, scope: Option<&Path>) -> RepairReport {
            let path = self.0.join(input).display().to_string();
            let stderr = format!("data-reader: cannot read '{path}': {failure}");
            let context = analyze("data-reader", &[path], &stderr, 2, None, None);
            assess(&context, &stderr, None, scope).expect("recognized failure")
        }
    }

    impl Drop for Workspace {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn authenticates_a_unique_same_directory_input_replacement() {
        let workspace = Workspace::new();
        let intended = workspace.0.join("measurements.dat");
        fs::write(&intended, b"original").unwrap();
        let report = workspace.observe(
            "measuremetns.dat",
            "No such file or directory",
            Some(&workspace.0),
        );
        let Some(ManualRepair::UseExistingInput {
            argument_index,
            replacement,
            ..
        }) = report.manual_repair
        else {
            panic!("missing replacement: {:?}", report.abstention);
        };
        assert_eq!(argument_index, 0);
        assert_eq!(replacement, intended.display().to_string());
        assert_eq!(fs::read(intended).unwrap(), b"original");
        assert!(!workspace.0.join("measuremetns.dat").exists());
    }

    #[test]
    fn withholds_the_same_replacement_without_scope_or_if_it_is_a_symlink() {
        let workspace = Workspace::new();
        let candidate = workspace.0.join("recordings.dat");
        fs::write(&candidate, b"data").unwrap();
        assert!(workspace
            .observe("recrodings.dat", "No such file or directory", None)
            .manual_repair
            .is_none());
        fs::remove_file(&candidate).unwrap();
        symlink("/etc/passwd", candidate).unwrap();
        assert!(workspace
            .observe(
                "recrodings.dat",
                "No such file or directory",
                Some(&workspace.0),
            )
            .manual_repair
            .is_none());
    }

    #[test]
    fn records_authenticated_mismatched_file_format_without_changing_the_input() {
        let workspace = Workspace::new();
        let input = workspace.0.join("bundle.gz");
        let bytes = b"PK\x03\x04archive";
        fs::write(&input, bytes).unwrap();
        let report = workspace.observe("bundle.gz", "not in gzip format", Some(&workspace.0));
        assert!(report.confirmed_facts.iter().any(|fact| matches!(
            fact,
            ConfirmedFact::FormatMismatch {
                actual: FileFormat::Zip,
                required: FileFormat::Gzip,
                ..
            }
        )));
        assert!(report.manual_repair.is_none());
        assert_eq!(fs::read(input).unwrap(), bytes);
    }

    #[test]
    fn withholds_an_ambiguous_input_replacement() {
        let workspace = Workspace::new();
        for name in ["reading.dat", "readyng.dat"] {
            fs::write(workspace.0.join(name), b"data").unwrap();
        }
        let report = workspace.observe(
            "readxng.dat",
            "No such file or directory",
            Some(&workspace.0),
        );
        assert!(report.manual_repair.is_none());
        assert_eq!(report.abstention, Some(RepairAbstention::Ambiguous));
    }

    #[test]
    fn ignores_read_intent_embedded_in_an_operand_name() {
        let workspace = Workspace::new();
        fs::write(workspace.0.join("sample for reading.txt"), b"data").unwrap();
        let path = workspace
            .0
            .join("samplx for reading.txt")
            .display()
            .to_string();
        let stderr = format!("data-reader: '{path}': No such file or directory");
        let context = analyze("data-reader", &[path], &stderr, 2, None, None);
        let report = assess(&context, &stderr, None, Some(&workspace.0)).unwrap();
        assert!(report.manual_repair.is_none());
        assert_eq!(report.abstention, Some(RepairAbstention::OperandUnbound));
    }

    #[test]
    fn format_probe_withholds_a_hard_link() {
        let workspace = Workspace::new();
        let original = workspace.0.join("original.zip");
        fs::write(&original, b"PK\x03\x04archive").unwrap();
        fs::hard_link(original, workspace.0.join("bundle.gz")).unwrap();
        let report = workspace.observe("bundle.gz", "not in gzip format", Some(&workspace.0));
        assert!(report
            .confirmed_facts
            .iter()
            .all(|fact| !matches!(fact, ConfirmedFact::FormatMismatch { .. })));
    }

    #[test]
    fn proposes_a_same_stem_input_with_the_required_format_signature() {
        let workspace = Workspace::new();
        fs::write(workspace.0.join("bundle.zip"), b"PK\x03\x04archive").unwrap();
        let sibling = workspace.0.join("bundle.gz");
        fs::write(&sibling, b"wrong header").unwrap();
        let observe = || workspace.observe("bundle.zip", "not in gzip format", Some(&workspace.0));
        assert!(observe().manual_repair.is_none());

        fs::write(
            &sibling,
            b"\x1f\x8b\x08\x00\x00\x00\x00\x00\x00\x03\x03\x00\x00\x00\x00\x00\x00\x00\x00\x00",
        )
        .unwrap();
        let Some(ManualRepair::UseExistingInput { replacement, .. }) = observe().manual_repair
        else {
            panic!("missing format replacement");
        };
        assert_eq!(replacement, sibling.display().to_string());
    }

    #[test]
    fn refuses_an_input_outside_the_authorized_root() {
        let workspace = Workspace::new();
        let authorization = workspace.0.join("authorized");
        fs::create_dir(&authorization).unwrap();
        fs::write(workspace.0.join("recordings.dat"), b"data").unwrap();
        let report = workspace.observe(
            "recrodings.dat",
            "No such file or directory",
            Some(&authorization),
        );
        assert!(report.manual_repair.is_none());
        assert_eq!(
            report.abstention,
            Some(RepairAbstention::ObservationNotAuthorized)
        );
    }

    #[test]
    fn refuses_a_replacement_after_the_parent_directory_is_swapped() {
        let workspace = Workspace::new();
        let input_parent = workspace.0.join("input");
        fs::create_dir(&input_parent).unwrap();
        fs::write(input_parent.join("report.dat"), b"original").unwrap();
        let input = input_parent.join("repot.dat");
        let scoped = ScopedPath::open(&workspace.0, &input).unwrap();
        let result = scoped.alternative(|candidate| {
            if candidate != "report.dat" {
                return false;
            }
            fs::rename(&input_parent, workspace.0.join("old-input")).unwrap();
            fs::create_dir(&input_parent).unwrap();
            fs::write(input_parent.join("report.dat"), b"substituted").unwrap();
            true
        });
        assert_eq!(result, Err(ObservationError::Unavailable));
    }
}
