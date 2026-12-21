//! Construct manual actions from a bound native failure and corroborating
//! evidence. These actions describe changes for the operator to review.

use super::dynamic_knowledge::CommandKnowledge;
use super::dynamic_reason::{self, ErrorCategory, ErrorContext};
use super::repair_local::filesystem::{ObservationError, ScopedPath};
use super::repair_local::{self, RepairReport};
use serde::Serialize;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

#[derive(Serialize)]
pub(super) struct ManualAction {
    #[serde(flatten)]
    action: Action,
    target: String,
    pub(super) prerequisites: &'static [&'static str],
    pub(super) supporting_evidence: Vec<SupportingEvidence>,
    pub(super) expected_effect: String,
    pub(super) possible_side_effects: &'static [&'static str],
    pub(super) verification: String,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Action {
    UseExistingInput {
        argument_index: usize,
        replacement: String,
    },
    CreateOutputParent {
        output: String,
        argv: Vec<String>,
    },
    RestoreOwnerRead,
    RestoreOwnerTraversal,
    UseVerifiedInterpreter {
        interpreter: String,
        argv: Vec<String>,
    },
    RemoveJsonTrailingComma {
        line: usize,
        column: usize,
    },
    CorrectInvocation {
        argv: Vec<String>,
        replacement: String,
    },
}

#[derive(Serialize)]
pub(super) struct SupportingEvidence {
    pub(super) source: String,
    pub(super) observation: String,
}

impl ManualAction {
    pub(super) fn corroborated_by(
        &self,
        investigation: &super::active_investigation::InvestigationReport,
    ) -> bool {
        use super::active_investigation::Cause;
        let cause = match self.action {
            Action::CreateOutputParent { .. } => Cause::MissingParent,
            Action::RestoreOwnerRead => Cause::TargetAccessDenied,
            Action::RestoreOwnerTraversal => Cause::DirectoryTraversalDenied,
            Action::UseVerifiedInterpreter { .. } => Cause::DependencyOutsideRuntime,
            Action::RemoveJsonTrailingComma { .. } => Cause::InvalidJsonConfiguration,
            Action::UseExistingInput { .. } | Action::CorrectInvocation { .. } => return false,
        };
        investigation.uniquely_supports(cause)
    }

    pub(super) fn description(&self) -> String {
        match &self.action {
            Action::UseExistingInput {
                argument_index,
                replacement,
            } => format!(
                "If it is the intended input, replace argument {} ({}) with {replacement}.",
                argument_index + 1,
                self.target,
            ),
            Action::CreateOutputParent { output, .. } => format!(
                "If {output} is the intended output, create the directory {} with your normal project permissions.",
                self.target,
            ),
            Action::RestoreOwnerRead => format!(
                "If this account should read the input, add only the owner's read permission to {}.",
                self.target,
            ),
            Action::RestoreOwnerTraversal => format!("If this account should traverse {}, add only the owner's directory search permission.", self.target),
            Action::UseVerifiedInterpreter { interpreter, .. } => format!("If this is the intended project environment, use {interpreter} as the interpreter and keep the original arguments."),
            Action::RemoveJsonTrailingComma { line, column } => format!("If this is the intended configuration, remove the trailing comma in {} at line {line}, byte column {column}.", self.target),
            Action::CorrectInvocation { replacement, .. } => format!(
                "Review the corrected invocation of {} using {replacement}.",
                self.target,
            ),
        }
    }

    pub(super) fn root_cause(&self) -> Option<&'static str> {
        match &self.action {
            Action::CreateOutputParent { .. } => Some("The parent directory for the output named by the failed invocation is missing."),
            Action::RestoreOwnerRead => Some("The account owns the named input but its owner read permission is absent and effective read access is denied."),
            Action::RestoreOwnerTraversal => Some("An owned parent directory lacks owner search permission, blocking traversal to the named input."),
            Action::UseVerifiedInterpreter { .. } => Some("The invoked interpreter could not import the dependency, and the scoped project interpreter has the required distribution."),
            Action::RemoveJsonTrailingComma { .. } => Some("Strict JSON rejected the configuration's trailing comma. Removing that one byte makes the observed document parse."),
            Action::UseExistingInput { .. } | Action::CorrectInvocation { .. } => None,
        }
    }
}

pub(super) fn from_runtime_evidence(
    report: &super::runtime_evidence::RuntimeEvidence,
) -> Option<ManualAction> {
    let repair = report.repair.as_ref()?;
    let mut supporting_evidence: Vec<_> = report
        .evidence
        .iter()
        .map(|fact| SupportingEvidence {
            source: fact.source.clone(),
            observation: fact.observation.clone(),
        })
        .collect();
    supporting_evidence.push(SupportingEvidence {
        source: repair.documentation.into(),
        observation: "Project interpreter and isolated environment documentation.".into(),
    });
    Some(ManualAction {
        action: Action::UseVerifiedInterpreter {
            interpreter: repair.interpreter.clone(),
            argv: repair.argv.clone(),
        },
        target: report.module.clone(),
        prerequisites: repair.prerequisites,
        supporting_evidence,
        expected_effect: repair.expected_effect.clone(),
        possible_side_effects: repair.possible_side_effects,
        verification: repair.verification.clone(),
    })
}

pub(super) fn from_local_repair(report: &RepairReport) -> Option<ManualAction> {
    let repair_local::ManualRepair::UseExistingInput {
        argument_index,
        original,
        replacement,
    } = report.manual_repair.as_ref()?;
    Some(ManualAction {
        target: original.clone(),
        action: Action::UseExistingInput {
            argument_index: *argument_index,
            replacement: replacement.clone(),
        },
        prerequisites: &[
            "Confirm the replacement is the intended input.",
            "Review the effects of the original operation before retrying.",
        ],
        supporting_evidence: report
            .supporting_sources
            .iter()
            .map(|source| SupportingEvidence {
                source: source.location.clone(),
                observation: match source.kind {
                    repair_local::RepairSourceKind::NativeStderr => {
                        "Native failure from the invocation."
                    }
                    repair_local::RepairSourceKind::InstalledPackageMetadata => {
                        "Installed package identity."
                    }
                    repair_local::RepairSourceKind::InstalledSynopsis => {
                        "Input role identified in the installed manual."
                    }
                    repair_local::RepairSourceKind::ScopedFilesystemMetadata => {
                        "Observed file existence or accessibility within the authorized scope."
                    }
                    repair_local::RepairSourceKind::ScopedFileHeader => {
                        "Observed file format within the authorized scope."
                    }
                    repair_local::RepairSourceKind::ScopedFilesystemCapacity => {
                        "Observed capacity within the authorized scope."
                    }
                }
                .into(),
            })
            .collect(),
        expected_effect: report.expected_outcome?.into(),
        possible_side_effects: &[
            "The operation will read a different input and may produce different results.",
        ],
        verification: report.post_repair_verification?.into(),
    })
}

pub(super) fn from_command_repair(
    context: &ErrorContext,
    repair: &dynamic_reason::ManualRepair,
) -> ManualAction {
    ManualAction {
        target: context.executable.clone(),
        action: Action::CorrectInvocation {
            argv: std::iter::once(context.executable.clone()).chain(repair.argv.iter().cloned()).collect(),
            replacement: repair.replacement.clone(),
        },
        prerequisites: &["Confirm the replacement matches the intended operation."],
        supporting_evidence: std::iter::once(SupportingEvidence {
            source: "exit status and diagnostic evidence from the failed invocation".into(),
            observation: repair.root_cause.clone(),
        }).chain(repair.sources.iter().map(|source| SupportingEvidence {
            source: source.location.clone(),
            observation: if source.kind == dynamic_reason::EvidenceKind::NativeDiagnostic {
                "The supplied arguments match the reported failure.".into()
            } else {
                "Compatible documentation for the argument accepted by the parser.".into()
            },
        })).collect(),
        expected_effect: repair.expected_outcome.clone(),
        possible_side_effects: &["The corrected invocation may proceed beyond argument parsing and perform the requested operation."],
        verification: repair.verification.clone(),
    }
}

pub(super) fn for_failure(
    context: &ErrorContext,
    stderr: &str,
    knowledge: Option<&CommandKnowledge>,
    observation_root: Option<&Path>,
) -> Option<ManualAction> {
    let root = observation_root?;
    let knowledge = knowledge.filter(|item| {
        item.requested == context.executable && item.package.is_some() && item.version.is_some()
    })?;
    if !(1..128).contains(&context.status)
        || !matches!(
            context.category,
            ErrorCategory::MissingResource
                | ErrorCategory::PermissionDenied
                | ErrorCategory::ConfigurationInvalid
        )
        || context.argv.len() > 64
    {
        return None;
    }
    let resource = context
        .resource
        .as_deref()
        .filter(|operand| repair_local::safe_resource(operand))?;
    if context
        .argv
        .iter()
        .filter(|argument| *argument == resource)
        .count()
        != 1
    {
        return None;
    }
    let path = Path::new(resource);
    if !repair_local::safe_operand_name(path) {
        return None;
    }

    let messages = repair_local::native_messages(context, stderr);
    let mut action = match context.category {
        ErrorCategory::MissingResource => {
            let install = knowledge
                .executable
                .file_name()
                .is_some_and(|name| name == "install");
            let source = if install {
                Some(verified_install_source(
                    &context.argv,
                    knowledge,
                    root,
                    resource,
                )?)
            } else {
                let operands = if context.argv.first().is_some_and(|arg| arg == "--") {
                    &context.argv[1..]
                } else {
                    &context.argv
                };
                if operands.iter().any(|argument| argument.starts_with('-')) {
                    return None;
                }
                None
            };
            bound_failure(&messages, resource, |diagnostic| {
                missing_output(diagnostic, install)
            })?;
            let scoped = ScopedPath::open(root, path).ok()?;
            let mut action = create_output_parent(&scoped, path, context)?;
            if let Some(source) = source {
                action.supporting_evidence.extend([
                    SupportingEvidence {
                        source: source.into(),
                        observation: "The sole source operand is a regular, readable file in the authorized scope.".into(),
                    },
                    SupportingEvidence {
                        source: repair_local::utility_documentation(knowledge).into(),
                        observation: "The documented install options used here retain the single-source and destination operand roles.".into(),
                    },
                ]);
            }
            action
        }
        ErrorCategory::PermissionDenied => {
            repair_local::input_operand(context, resource, Some(knowledge))?;
            let scoped = ScopedPath::open(root, path).ok()?;
            if bound_failure(&messages, resource, denied_read).is_some() {
                restore_owner_read(&scoped, resource)
                    .or_else(|| restore_owner_traversal(&scoped, path))?
            } else {
                // Bare errno diagnostics establish a read attempt only when
                // the installed utility's entire invocation is a read mode.
                repair_local::documented_utility_input(context, resource, knowledge)?;
                bound_failure(&messages, resource, |line| {
                    line.strip_suffix(": Permission denied")
                        .is_some_and(operand_marker)
                })?;
                restore_owner_read(&scoped, resource)
                    .or_else(|| restore_owner_traversal(&scoped, path))?
            }
        }
        ErrorCategory::ConfigurationInvalid => {
            bound_failure(&messages, resource, repair_local::json_config_error)?;
            let scoped = ScopedPath::open(root, path).ok()?;
            remove_json_trailing_comma(&scoped, resource)?
        }
        _ => return None,
    };
    action.supporting_evidence.insert(
        0,
        SupportingEvidence {
            source: "captured stderr from the failed invocation".into(),
            observation: match action.action {
                Action::CreateOutputParent { .. } => {
                    "The native error identifies the missing path as an output."
                }
                Action::RestoreOwnerRead => {
                    "The native error identifies a read failure on the input."
                }
                Action::RestoreOwnerTraversal => {
                    "The native failure reports denied access to a bound read operand."
                }
                Action::RemoveJsonTrailingComma { .. } => {
                    "The original diagnostic names this operand as the failed JSON configuration."
                }
                _ => unreachable!(),
            }
            .into(),
        },
    );
    action.supporting_evidence.push(SupportingEvidence {
        source: knowledge.executable.to_str()?.to_owned(),
        observation: format!(
            "Packaged executable {} {}.",
            knowledge.package.as_ref()?,
            knowledge.version.as_ref()?,
        ),
    });
    Some(action)
}

fn remove_json_trailing_comma(scoped: &ScopedPath, resource: &str) -> Option<ManualAction> {
    let before = scoped.metadata().ok()?;
    if before.uid() != current_owner()? || before.nlink() != 1 {
        return None;
    }
    let (bytes, length) = scoped.read_small_file().ok()?;
    let content = &bytes[..length];
    if !content.is_ascii() || !same_metadata(&before, &scoped.metadata().ok()?) {
        return None;
    }
    let error = serde_json::from_slice::<serde_json::Value>(content).err()?;
    if !error.to_string().starts_with("trailing comma at line ") {
        return None;
    }
    let start = content
        .split_inclusive(|byte| *byte == b'\n')
        .take(error.line().checked_sub(1)?)
        .map(<[u8]>::len)
        .sum::<usize>();
    let close = start.checked_add(error.column().checked_sub(1)?)?;
    if !matches!(content.get(close), Some(b'}' | b']')) {
        return None;
    }
    let comma = content[..close]
        .iter()
        .rposition(|byte| !byte.is_ascii_whitespace())?;
    if content[comma] != b',' {
        return None;
    }
    let mut repaired = content.to_vec();
    repaired.remove(comma);
    let value = serde_json::from_slice::<serde_json::Value>(&repaired).ok()?;
    if !value.is_object() && !value.is_array() {
        return None;
    }
    let prefix = &content[..comma];
    let line = 1 + prefix.iter().filter(|byte| **byte == b'\n').count();
    let column = prefix
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(comma + 1, |previous| comma - previous);
    Some(ManualAction {
        action: Action::RemoveJsonTrailingComma { line, column },
        target: resource.into(),
        prerequisites: &["Confirm this is the original configuration, it is yours and the file has not changed since diagnosis."],
        supporting_evidence: vec![
            SupportingEvidence { source: resource.into(), observation: "A bounded, read-only copy failed strict parsing. The same bytes parsed after removing exactly this delimiter.".into() },
            SupportingEvidence { source: "https://www.rfc-editor.org/rfc/rfc8259#section-2".into(), observation: "JSON grammar for array and object separators.".into() },
        ],
        expected_effect: "A strict JSON parser accepts the document without changing any values.".into(),
        possible_side_effects: &["A consumer reloading this configuration can proceed past JSON parsing and apply the existing settings."],
        verification: "Validate the edited file with the application's configuration check and confirm it accepts the intended settings before proceeding.".into(),
    })
}

fn bound_failure(
    messages: &[&str],
    resource: &str,
    corroborates: impl Fn(&str) -> bool,
) -> Option<()> {
    // Do not disregard conflicting native statements about the same operand.
    let diagnostic = repair_local::resource_report(messages, resource, |_| true)?;
    corroborates(&diagnostic).then_some(())
}

fn verified_install_source<'a>(
    mut argv: &'a [String],
    knowledge: &CommandKnowledge,
    root: &Path,
    resource: &str,
) -> Option<&'a str> {
    let package = knowledge.package.as_deref()?.split(':').next()?;
    if !matches!(
        package,
        "coreutils" | "rust-coreutils" | "coreutils-from-uutils"
    ) {
        return None;
    }
    // These documented install modes preserve an ordinary SOURCE DEST copy.
    // Ownership, directory creation, alternate destination and strip modes are
    // outside this contract. Do not interpret combined short options.
    while let Some((word, tail)) = argv.split_first() {
        if !word.starts_with('-') {
            break;
        }
        argv = tail;
        match word.as_str() {
            "--" => break,
            "-c"
            | "-C"
            | "--compare"
            | "-p"
            | "--preserve-timestamps"
            | "-T"
            | "--no-target-directory"
            | "-v"
            | "--verbose" => continue,
            "-m" | "--mode" => {
                let (mode, rest) = argv.split_first()?;
                if !safe_install_mode(mode) {
                    return None;
                }
                argv = rest;
            }
            option => {
                let mode = option
                    .strip_prefix("--mode=")
                    .or_else(|| option.strip_prefix("-m"))?;
                if !safe_install_mode(mode) {
                    return None;
                }
            }
        }
    }
    let [source, destination] = argv else {
        return None;
    };
    if destination != resource || source == destination || !repair_local::safe_resource(source) {
        return None;
    }
    let path = Path::new(source);
    if !repair_local::safe_operand_name(path) {
        return None;
    }
    let scoped = ScopedPath::open(root, path).ok()?;
    let before = scoped.metadata().ok()?;
    (before.is_file()
        && before.nlink() == 1
        && scoped.effective_access(libc::R_OK).ok()?
        && same_metadata(&before, &scoped.metadata().ok()?))
    .then_some(source)
}

fn safe_install_mode(mode: &str) -> bool {
    let octal = (1..=4).contains(&mode.len())
        && (mode.len() < 4 || mode.starts_with('0'))
        && mode.bytes().all(|byte| (b'0'..=b'7').contains(&byte));
    octal
        || (mode.len() <= 64
            && mode.split(',').all(|clause| {
                let Some(operator) = clause.find(['=', '+', '-']) else {
                    return false;
                };
                clause[..operator]
                    .bytes()
                    .all(|byte| b"ugoa".contains(&byte))
                    && clause[operator + 1..]
                        .bytes()
                        .all(|byte| b"rwxXugo".contains(&byte))
            }))
}

fn missing_output(diagnostic: &str, install: bool) -> bool {
    let Some(operation) = diagnostic.strip_suffix(": No such file or directory") else {
        return false;
    };
    let Some((prefix, name)) = operation.rsplit_once(' ') else {
        return false;
    };
    operand_marker(name)
        && match prefix {
            "cannot create regular file" => true,
            "invalid target" => install,
            "cannot create directory" | "cannot open output file" => !install,
            _ => false,
        }
}

fn denied_read(diagnostic: &str) -> bool {
    let Some(operation) = diagnostic.strip_suffix(": Permission denied") else {
        return false;
    };
    operation
        .strip_prefix("cannot read ")
        .or_else(|| operation.strip_prefix("cannot open input "))
        .or_else(|| {
            operation
                .strip_prefix("cannot open ")?
                .strip_suffix(" for reading")
        })
        .is_some_and(operand_marker)
}

fn operand_marker(name: &str) -> bool {
    matches!(
        name,
        "<operand>" | "'<operand>'" | "\"<operand>\"" | "‘<operand>’" | "`<operand>'"
    )
}

fn current_owner() -> Option<u32> {
    // SAFETY: these calls only retrieve the invoking process IDs.
    let (real, effective) = unsafe { (libc::getuid(), libc::geteuid()) };
    (real == effective).then_some(effective)
}

fn create_output_parent(
    scoped: &ScopedPath,
    output: &Path,
    context: &ErrorContext,
) -> Option<ManualAction> {
    let parent = scoped.parent_path().ok()?;
    let ancestor = parent.parent_path().ok()?;
    let owner = current_owner()?;
    let before = ancestor.metadata().ok()?;
    if !before.is_dir()
        || before.uid() != owner
        || !ancestor.effective_access(libc::W_OK | libc::X_OK).ok()?
        || !matches!(parent.metadata(), Err(ObservationError::Missing))
        || !matches!(scoped.metadata(), Err(ObservationError::Missing))
        || !same_metadata(&before, &ancestor.metadata().ok()?)
    {
        return None;
    }
    let target = output.parent()?.to_str()?.to_owned();
    Some(ManualAction {
        action: Action::CreateOutputParent {
            output: output.to_str()?.to_owned(),
            argv: std::iter::once(context.executable.clone()).chain(context.argv.iter().cloned()).collect(),
        },
        target: target.clone(),
        prerequisites: &["Confirm this is the intended output location.",
            "Confirm the directory remains absent and its existing parent is still owned and writable by this account."],
        supporting_evidence: vec![SupportingEvidence {
            source: target,
            observation: "The output directory is absent and its immediate parent is an owned directory with effective write and traversal access in the authorized scope.".into(),
        }],
        expected_effect: "The output has an existing parent directory where the original operation may create it.".into(),
        possible_side_effects: &["Other operations can observe the new directory.",
            "A manual retry can create the output and perform other effects of the original invocation."],
        verification: "Verify that the directory was created with the intended ownership and permissions. After reviewing the original operation, check that the missing-parent error is gone and the output is in the expected location.".into(),
    })
}

fn restore_owner_read(scoped: &ScopedPath, resource: &str) -> Option<ManualAction> {
    let owner = current_owner().filter(|uid| *uid != 0)?;
    let before = scoped.metadata().ok()?;
    if !before.is_file()
        || before.uid() != owner
        || before.nlink() != 1
        || before.mode() & (libc::S_IRUSR | libc::S_ISUID | libc::S_ISGID) != 0
        || scoped.effective_access(libc::R_OK).ok()?
        || !same_metadata(&before, &scoped.metadata().ok()?)
    {
        return None;
    }
    Some(ManualAction {
        action: Action::RestoreOwnerRead,
        target: resource.to_owned(),
        prerequisites: &["Confirm the file remains yours and is intended to be readable by this account."],
        supporting_evidence: vec![SupportingEvidence {
            source: resource.to_owned(),
            observation: "An owned regular file with one hard link lacks the owner read bit, and the current account's effective read access is denied.".into(),
        }],
        expected_effect: "The owner read bit will be set while group and other permissions retain their existing values.".into(),
        possible_side_effects: &["Processes running as the owner may be able to read this file."],
        verification: "Check that the same account can read the intended file and that group and other permissions retain their previous values.".into(),
    })
}

fn restore_owner_traversal(scoped: &ScopedPath, resource: &Path) -> Option<ManualAction> {
    let owner = current_owner().filter(|uid| *uid != 0)?;
    if !matches!(scoped.metadata(), Err(ObservationError::Permission)) {
        return None;
    }
    let mut observed = scoped.parent_path().ok()?;
    for path in resource.ancestors().skip(1).take(12) {
        match observed.metadata() {
            Err(ObservationError::Permission) => observed = observed.parent_path().ok()?,
            Ok(before)
                if before.is_dir()
                    && before.uid() == owner
                    && before.mode() & (libc::S_IXUSR | libc::S_ISUID | libc::S_ISGID) == 0
                    && !observed.effective_access(libc::X_OK).ok()?
                    && same_metadata(&before, &observed.metadata().ok()?) =>
            {
                let target = path.to_str()?.to_owned();
                if !repair_local::safe_operand_name(path) {
                    return None;
                }
                return Some(ManualAction {
                    action: Action::RestoreOwnerTraversal,
                    target: target.clone(),
                    prerequisites: &["Confirm the directory is yours and this account is intended to traverse it."],
                    supporting_evidence: vec![SupportingEvidence { source: target, observation: "Scoped lookup identifies this directory as the first inaccessible component. Its owner search bit is unset.".into() }],
                    expected_effect: "The account can traverse this directory while group and other mode bits stay unchanged.".into(),
                    possible_side_effects: &["Processes running as this owner may be able to access entries whose names they know."],
                    verification: "Check owner traversal and then verify that the original input is the intended readable file before retrying.".into(),
                });
            }
            _ => return None,
        }
    }
    None
}

fn same_metadata(before: &std::fs::Metadata, after: &std::fs::Metadata) -> bool {
    before.dev() == after.dev()
        && before.ino() == after.ino()
        && before.uid() == after.uid()
        && before.mode() == after.mode()
        && before.nlink() == after.nlink()
        && before.ctime() == after.ctime()
        && before.ctime_nsec() == after.ctime_nsec()
}

#[cfg(test)]
mod tests;
