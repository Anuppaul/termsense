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
    pub(super) fn uniquely_supports(&self, expected: Cause) -> bool {
        let mut supported = self
            .hypotheses
            .iter()
            .filter(|hypothesis| hypothesis.confidence == Confidence::Supported);
        supported
            .next()
            .is_some_and(|hypothesis| hypothesis.cause == expected)
            && supported.next().is_none()
    }

    pub(super) fn supported_cause(&self) -> Option<&'static str> {
        let mut supported = self
            .hypotheses
            .iter()
            .filter(|hypothesis| hypothesis.confidence == Confidence::Supported);
        let cause = supported.next()?.cause;
        supported.next().is_none().then(|| cause.description())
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
