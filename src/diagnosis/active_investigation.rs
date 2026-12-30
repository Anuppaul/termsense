//! Bounded investigation of a captured failure. Local observations describe
//! post-failure state, and every check is linked to the hypotheses it can test.
mod checks;
mod hypotheses;

use self::checks::{Check, Observation, Observer, Outcome};
pub(super) use self::hypotheses::Cause;
use self::hypotheses::{plan, Confidence, Hypothesis};
use super::dynamic_knowledge::CommandKnowledge;
use super::dynamic_reason::{ErrorCategory, ErrorContext};
use super::runtime_evidence::RuntimeEvidence;
use crate::diagnosis::evidence_text;
use serde::Serialize;
use std::path::Path;
use std::time::Instant;

#[cfg(test)]
mod tests;

const MAX_OBSERVATIONS: usize = 6;

#[derive(Debug, Serialize)]
pub(super) struct InvestigationReport {
    category: ErrorCategory,
    resource: Option<String>,
    hypotheses: Vec<Hypothesis>,
    trace: Vec<Observation>,
    pending_checks: Vec<PendingCheck>,
    stop_reason: StopReason,
}

impl InvestigationReport {
    fn unique_cause(&self) -> Option<Cause> {
        let mut supported = self
            .hypotheses
            .iter()
            .filter(|hypothesis| hypothesis.confidence == Confidence::Supported);
        let cause = supported.next()?.cause;
        supported.next().is_none().then_some(cause)
    }

    pub(super) fn uniquely_supports(&self, expected: Cause) -> bool {
        self.unique_cause() == Some(expected)
    }

    pub(super) fn supported_cause(&self) -> Option<&'static str> {
        self.unique_cause().map(Cause::description)
    }

    // Missing metadata by itself does not distinguish a file from a directory.
    // Require a resolved observation and an operand whose role is known.
    pub(super) fn missing_kind(&self, context: &ErrorContext) -> Option<&'static str> {
        if self.stop_reason != StopReason::SufficientEvidence
            || context.category != ErrorCategory::MissingResource
        {
            return None;
        }
        let resource = self.resource.as_deref()?;
        if context.resource.as_deref() != Some(resource) {
            return None;
        }
        match self.unique_cause()? {
            Cause::MissingParent | Cause::NonDirectoryComponent => {
                return Some("missing_directory")
            }
            Cause::MissingEntry => {}
            _ => return None,
        }
        let follows = |flag: &str| {
            context
                .argv
                .windows(2)
                .any(|pair| pair[0] == flag && pair[1] == resource)
        };
        match context.executable.as_str() {
            "tar" if follows("-C") || follows("--directory") => Some("missing_directory"),
            "find" if follows("-newer") => Some("missing_file"),
            "grep" | "sed" | "date" if follows("-f") => Some("missing_file"),
            "sha256sum" if follows("-c") || follows("--check") => Some("missing_file"),
            "cut" | "cat" => Some("missing_file"),
            "sort" if !follows("-o") && !follows("--output") => Some("missing_file"),
            _ => None,
        }
    }

    // These are post-failure checks. They never authorize a change or establish
    // that an input, permission, or filesystem was the one the operator intended.
    pub(super) fn filesystem_follow_up(&self) -> Option<(&'static str, &'static str)> {
        if self.stop_reason != StopReason::SufficientEvidence || self.resource.is_none() {
            return None;
        }
        Some(match self.unique_cause()? {
            Cause::MissingEntry => (
                "The parent is accessible. Check the final name, case and producing step before creating anything.",
                "Confirm the intended entry now exists in that parent and the original operation can use it.",
            ),
            Cause::MissingParent => (
                "Check the directory chain and expected mounts before considering any new directory.",
                "Confirm the expected parent is present and traversable in the original filesystem namespace.",
            ),
            Cause::NonDirectoryComponent => (
                "Identify the path component used as a directory and check its type. Preserve the existing entry.",
                "Confirm each intermediate component in the corrected path resolves to a directory.",
            ),
            Cause::UnexpectedDirectory => (
                "Check whether the operation needs a specific file inside this directory.",
                "Confirm the selected file is the intended input and the original operation reads that file.",
            ),
            Cause::UnexpectedFile => (
                "Identify the intended directory and preserve the regular file currently at this path.",
                "Check the selected directory under the same working directory and runtime identity.",
            ),
            Cause::IncompatibleFormat => (
                "Compare the observed file header with the required format before selecting an input.",
                "Validate the intended input with its format-specific integrity check before processing it.",
            ),
            Cause::TargetAccessDenied => (
                "Check the exact access mode, identity and access policy on the entry before changing permissions.",
                "Verify only the required access under the original account and leave unrelated permissions unchanged.",
            ),
            Cause::DirectoryTraversalDenied => (
                "Check search permission on the parent chain under the original account.",
                "Verify the account can traverse the intended parent chain without a recursive permission change.",
            ),
            Cause::FilesystemBlocksExhausted => (
                "Inspect available bytes on the filesystem containing the destination.",
                "Check that sufficient space is available on the same filesystem for the requested operation.",
            ),
            Cause::FilesystemInodesExhausted => (
                "Check free inodes on the destination filesystem even if free bytes remain.",
                "Confirm that free inodes are available on the intended mount before creating an entry.",
            ),
            _ => return None,
        })
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum StopReason {
    SufficientEvidence,
    NoFurtherChecks,
    ObservationBudget,
    Deadline,
}

#[derive(Debug, Serialize)]
struct PendingCheck {
    check: Check,
    reason: PendingReason,
    instruction: &'static str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum PendingReason {
    FilesystemGrantRequired,
    MissingBoundEvidence,
    ManualVerification,
    InconclusiveObservation,
    RejectedScope,
    ObservationBudget,
    Deadline,
    SufficientOtherEvidence,
}

pub(super) fn investigate(
    context: &ErrorContext,
    stderr: &str,
    knowledge: Option<&CommandKnowledge>,
    observation_root: Option<&Path>,
    deadline: Instant,
    runtime: Option<&RuntimeEvidence>,
) -> InvestigationReport {
    run(
        context,
        stderr,
        knowledge,
        observation_root,
        deadline,
        MAX_OBSERVATIONS,
        runtime,
    )
}

fn run(
    context: &ErrorContext,
    stderr: &str,
    knowledge: Option<&CommandKnowledge>,
    observation_root: Option<&Path>,
    deadline: Instant,
    budget: usize,
    runtime: Option<&RuntimeEvidence>,
) -> InvestigationReport {
    let mut observer = Observer::new(context, stderr, knowledge, observation_root, runtime);
    let category = observer.category();
    let mut report = InvestigationReport {
        category,
        resource: observer
            .resource()
            .map(|resource| evidence_text::clean(resource, 512, false)),
        hypotheses: plan(category, &observer),
        trace: Vec::new(),
        pending_checks: Vec::new(),
        stop_reason: StopReason::NoFurtherChecks,
    };
    let budget = budget.min(MAX_OBSERVATIONS);

    report.stop_reason = loop {
        if report.supported_cause().is_some() {
            break StopReason::SufficientEvidence;
        }
        if Instant::now() >= deadline {
            break StopReason::Deadline;
        }
        let Some(check) = next_check(&report, &observer) else {
            break StopReason::NoFurtherChecks;
        };
        if report.trace.len() >= budget {
            break StopReason::ObservationBudget;
        }
        let observation = observer.observe(check);
        // A late observation remains auditable, but cannot update a hypothesis
        // or authorize a recommendation after the investigation has expired.
        if Instant::now() >= deadline {
            report.trace.push(observation);
            break StopReason::Deadline;
        }
        let index = report.trace.len();
        for hypothesis in &mut report.hypotheses {
            hypothesis.evaluate(index, &observation);
        }
        report.trace.push(observation);
    };
    report.pending_checks = pending_checks(&report, &observer);
    report
}

fn next_check(report: &InvestigationReport, observer: &Observer<'_>) -> Option<Check> {
    let mut best = None;
    let mut highest_information = 0;
    for &check in Check::ORDER {
        if report.trace.iter().any(|entry| entry.check == check) || !observer.can_attempt(check) {
            continue;
        }
        // Give shared discriminators precedence. A check on an unavailable
        // target or with missing authority cannot outrank observable evidence.
        let information = report
            .hypotheses
            .iter()
            .filter(|hypothesis| {
                hypothesis.confidence == Confidence::Unresolved
                    && hypothesis.missing_evidence.contains(&check)
            })
            .count();
        if information > highest_information {
            best = Some(check);
            highest_information = information;
        }
    }
    best
}

fn pending_checks(report: &InvestigationReport, observer: &Observer<'_>) -> Vec<PendingCheck> {
    let mut pending = Vec::<PendingCheck>::new();
    for hypothesis in &report.hypotheses {
        if hypothesis.confidence != Confidence::Unresolved {
            continue;
        }
        for &check in &hypothesis.missing_evidence {
            if pending.iter().any(|entry| entry.check == check) {
                continue;
            }
            let reason = if report.stop_reason == StopReason::Deadline {
                PendingReason::Deadline
            } else if let Some(observation) = report.trace.iter().find(|entry| entry.check == check)
            {
                if observation.result == Outcome::ScopeRejected {
                    PendingReason::RejectedScope
                } else {
                    PendingReason::InconclusiveObservation
                }
            } else if !Check::ORDER.contains(&check) {
                PendingReason::ManualVerification
            } else if check.is_filesystem() && !observer.has_filesystem_scope() {
                PendingReason::FilesystemGrantRequired
            } else if !observer.can_attempt(check) {
                PendingReason::MissingBoundEvidence
            } else if report.stop_reason == StopReason::SufficientEvidence {
                PendingReason::SufficientOtherEvidence
            } else {
                PendingReason::ObservationBudget
            };
            pending.push(PendingCheck {
                check,
                reason,
                instruction: check.instruction(),
            });
        }
    }
    pending
}
