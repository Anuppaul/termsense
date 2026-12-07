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
    },
    RestoreOwnerRead,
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
            Action::CreateOutputParent { output } => format!(
                "If {output} is the intended output, create the directory {} with your normal project permissions.",
                self.target,
            ),
            Action::RestoreOwnerRead => format!(
                "If this account should read the input, add only the owner's read permission to {}.",
                self.target,
            ),
            Action::CorrectInvocation { replacement, .. } => format!(
                "Replace the rejected argument to {} with the documented {replacement}.",
                self.target,
            ),
        }
    }

    pub(super) fn root_cause(&self) -> Option<&'static str> {
        match &self.action {
            Action::CreateOutputParent { .. } => Some("The parent directory for the output named by the failed invocation is missing."),
            Action::RestoreOwnerRead => Some("The account owns the named input but its owner read permission is absent and effective read access is denied."),
            Action::UseExistingInput { .. } | Action::CorrectInvocation { .. } => None,
        }
    }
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
            argv: repair.argv.clone(),
            replacement: repair.replacement.clone(),
        },
        prerequisites: &["Confirm the replacement matches the intended operation."],
        supporting_evidence: std::iter::once(SupportingEvidence {
            source: "captured stderr from the failed invocation".into(),
            observation: repair.root_cause.clone(),
        }).chain(repair.sources.iter().map(|source| SupportingEvidence {
            source: source.location.clone(),
            observation: "Compatible documentation for the argument accepted by the parser.".into(),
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
            ErrorCategory::MissingResource | ErrorCategory::PermissionDenied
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
            let operands = if context.argv.first().is_some_and(|arg| arg == "--") {
                &context.argv[1..]
            } else {
                &context.argv
            };
            if operands.iter().any(|argument| argument.starts_with('-')) {
                return None;
            }
            bound_failure(&messages, resource, missing_output)?;
            let scoped = ScopedPath::open(root, path).ok()?;
            create_output_parent(&scoped, path)?
        }
        ErrorCategory::PermissionDenied => {
            bound_failure(&messages, resource, denied_read)?;
            repair_local::input_operand(context, resource, Some(knowledge))?;
            let scoped = ScopedPath::open(root, path).ok()?;
            restore_owner_read(&scoped, resource)?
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

fn bound_failure(
    messages: &[&str],
    resource: &str,
    corroborates: impl Fn(&str) -> bool,
) -> Option<()> {
    // Do not disregard conflicting native statements about the same operand.
    let diagnostic = repair_local::resource_report(messages, resource, |_| true)?;
    corroborates(&diagnostic).then_some(())
}

fn missing_output(diagnostic: &str) -> bool {
    let Some(operation) = diagnostic.strip_suffix(": No such file or directory") else {
        return false;
    };
    let Some((prefix, name)) = operation.rsplit_once(' ') else {
        return false;
    };
    operand_marker(name)
        && matches!(
            prefix,
            "cannot create regular file" | "cannot create directory" | "cannot open output file"
        )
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

fn create_output_parent(scoped: &ScopedPath, output: &Path) -> Option<ManualAction> {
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
        action: Action::CreateOutputParent { output: output.to_str()?.to_owned() },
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
