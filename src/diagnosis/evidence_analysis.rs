//! Explicit, model-free explanations of experimental diagnostic evidence.
//! Matching text identifies a possible symptom, never an established cause.
use super::{draft_knowledge, reasoning};
use serde::Serialize;

#[derive(Serialize)]
pub struct Report {
    schema_version: u32,
    experimental: bool,
    outcome: &'static str,
    pub(super) reason: &'static str,
    relationship: &'static str,
    pub(super) selected_hypothesis: Option<&'static str>,
    // Unsafe terminal text is rejected before either matcher is evaluated.
    pub(super) production: Option<reasoning::Report>,
    pub(super) evidence: Vec<draft_knowledge::TraceCandidate>,
    candidate_count: usize,
    candidates_truncated: bool,
    limitations: [&'static str; 3],
    production_approved: bool,
    production_override: bool,
    confirmed_cause: bool,
    neural_inference_used: bool,
    subprocesses_executed: bool,
    network_used: bool,
    repair_executed: bool,
}

impl Report {
    fn new() -> Self {
        Self {
            schema_version: 1,
            experimental: true,
            outcome: "unknown",
            reason: "no_asserted_signature",
            relationship: "insufficient_evidence",
            selected_hypothesis: None,
            production: None,
            evidence: Vec::new(),
            candidate_count: 0,
            candidates_truncated: false,
            limitations: [
                "Matching channels share the supplied stderr and are not independent confirmation.",
                "A signature identifies a possible symptom; its underlying cause requires verification.",
                "Draft sources and hypotheses have not passed independent accuracy validation.",
            ],
            production_approved: false,
            production_override: false,
            confirmed_cause: false,
            neural_inference_used: false,
            subprocesses_executed: false,
            network_used: false,
            repair_executed: false,
        }
    }
}

pub fn analyze(program: &str, status: i32, text: &str, complete: bool) -> Report {
    let mut report = Report::new();
    if !complete || text.len() > 64 * 1024 {
        report.outcome = "incomplete";
        report.reason = "incomplete_input";
        report.production = Some(reasoning::evidence_report(
            program, status, text, complete, false,
        ));
        return report;
    }
    if !text.is_ascii()
        || text
            .bytes()
            .any(|byte| byte.is_ascii_control() && !matches!(byte, b'\n' | b'\r' | b'\t'))
    {
        report.outcome = "unsupported_text";
        report.reason = "non_ascii_or_control_text";
        return report;
    }
    let production = reasoning::evidence_report(program, status, text, complete, false);
    match production.outcome {
        reasoning::Outcome::Success => {
            report.outcome = "success";
            report.reason = "successful_exit_status";
        }
        reasoning::Outcome::ExpectedNonMatch => {
            report.outcome = "expected_non_match";
            report.reason = "expected_non_match";
        }
        reasoning::Outcome::AmbiguousStatus => {
            report.outcome = "ambiguous_status";
            report.reason = "ambiguous_exit_status";
        }
        reasoning::Outcome::Incomplete => {
            report.outcome = "incomplete";
            report.reason = "incomplete_input";
        }
        reasoning::Outcome::KnowledgeUnavailable => {
            report.outcome = "knowledge_unavailable";
            report.reason = "production_knowledge_unavailable";
        }
        reasoning::Outcome::Unknown
        | reasoning::Outcome::PossibleIssue
        | reasoning::Outcome::ConflictingEvidence => {
            explain(&mut report, &production, program, status, text, complete);
        }
    }
    report.production = Some(production);
    report
}

fn explain(
    report: &mut Report,
    production: &reasoning::Report,
    program: &str,
    status: i32,
    text: &str,
    complete: bool,
) {
    let Ok(trace) = draft_knowledge::trace(program, status, text, complete) else {
        report.outcome = "knowledge_unavailable";
        report.reason = "draft_knowledge_unavailable";
        return;
    };
    report.candidate_count = trace.candidate_count;
    report.candidates_truncated = trace.candidate_count > trace.candidates.len();
    report.evidence = trace.candidates;
    if production.outcome == reasoning::Outcome::ConflictingEvidence {
        report.outcome = "conflicting_evidence";
        report.reason = "production_conflict";
        report.relationship = "conflicting_evidence";
        return;
    }
    if report.candidate_count > 1 {
        report.outcome = "conflicting_evidence";
        report.reason = "multiple_draft_hypotheses";
        report.relationship = "conflicting_evidence";
        return;
    }
    let Some(candidate) = report.evidence.first() else {
        if production.selected_issue.is_some() {
            report.outcome = "core_evidence";
            report.reason = "no_asserted_draft_signature";
            report.relationship = "core_only";
        }
        return;
    };
    report.relationship = match production.selected_issue.as_deref() {
        None => "draft_only",
        Some(id) if id == candidate.id => "matching_symptom",
        Some("filesystem.path_missing")
            if matches!(
                candidate.id,
                "shell.interpreter_missing" | "build.header_missing"
            ) =>
        {
            // These are the same narrow refinements allowed by expanded_gate.
            // The original production result is retained without modification.
            "compatible_refinement"
        }
        Some(_) => {
            report.outcome = "conflicting_evidence";
            report.reason = "production_draft_conflict";
            report.relationship = "conflicting_evidence";
            return;
        }
    };
    report.selected_hypothesis = Some(candidate.id);
    report.outcome = "experimental_hypothesis";
    report.reason = "asserted_evidence_requires_verification";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_input_is_rejected_without_matching_a_prefix() {
        let text = format!("fatal: not a git repository\n{}", "x".repeat(65536));
        let report = analyze("git", 1, &text, true);
        assert_eq!(report.outcome, "incomplete");
        assert!(report.selected_hypothesis.is_none());
        assert!(report.evidence.is_empty());
        assert_eq!(report.candidate_count, 0);
    }
}
