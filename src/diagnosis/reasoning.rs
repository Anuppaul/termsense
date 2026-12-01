//! Shared evidence fusion for interactive capture and structured reports.
//! Source agreement is a heuristic, not a calibrated probability or proof.
use super::{classify, retrieval, terminal_rules, Kind};
use serde::Serialize;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::Path;

#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Success,
    ExpectedNonMatch,
    Incomplete,
    AmbiguousStatus,
    ConflictingEvidence,
    Unknown,
    PossibleIssue,
    KnowledgeUnavailable,
}

#[derive(Serialize)]
pub struct Hypothesis {
    pub id: String,
    pub sources: Vec<&'static str>,
    pub support: &'static str,
}

#[derive(Serialize)]
pub struct Report {
    pub schema_version: u32,
    pub outcome: Outcome,
    pub status: i32,
    pub hypotheses: Vec<Hypothesis>,
    pub selected_issue: Option<String>,
    pub confirmed_cause: bool,
    pub confidence: &'static str,
    pub observations: Vec<&'static str>,
    pub diagnostic_commands: Vec<String>,
    pub prerequisites: Vec<&'static str>,
    pub conditional_advice: Option<&'static str>,
    pub risk: Option<&'static str>,
    pub repair_executed: bool,
    pub network_used: bool,
    pub neural_inference_used: bool,
    pub local_context_requested: bool,
}

impl Report {
    fn new(status: i32, local_context_requested: bool) -> Self {
        Self {
            schema_version: 1,
            outcome: Outcome::Unknown,
            status,
            hypotheses: Vec::new(),
            selected_issue: None,
            confirmed_cause: false,
            confidence: "insufficient",
            observations: Vec::new(),
            diagnostic_commands: Vec::new(),
            prerequisites: Vec::new(),
            conditional_advice: None,
            risk: None,
            repair_executed: false,
            network_used: false,
            neural_inference_used: false,
            local_context_requested,
        }
    }
}

// This typed evidence boundary is also the future extension point for model
// candidates. Neural predictions are intentionally not accepted in this version.
pub fn analyze(program: &str, status: i32, text: &str, complete: bool,
               arguments: &[OsString], local_context: bool) -> Report {
    let mut report = Report::new(status, local_context);
    if !complete || text.len() > 64 * 1024 {
        report.outcome = Outcome::Incomplete;
        return report;
    }
    if !(0..=128).contains(&status) {
        report.outcome = Outcome::AmbiguousStatus;
        return report;
    }
    let program = Path::new(program).file_name().and_then(|name| name.to_str()).unwrap_or("");
    let diagnosis = classify(program, status, text);
    match diagnosis.kind {
        Kind::Success => { report.outcome = Outcome::Success; return report; }
        Kind::ExpectedNonMatch => { report.outcome = Outcome::ExpectedNonMatch; return report; }
        _ => {}
    }
    let mut candidates: BTreeMap<String, Vec<&'static str>> = BTreeMap::new();
    for known in &diagnosis.knowledge {
        candidates.entry(known.id.to_owned()).or_default().push("deterministic_rule");
    }
    let asserted = super::assertion::filtered(text);
    for id in terminal_rules::candidates(program, &asserted) {
        candidates.entry(id.to_owned()).or_default().push("terminal_signature");
    }
    let Ok(retrieved) = retrieval::retrieve(program, text) else {
        report.outcome = Outcome::KnowledgeUnavailable;
        return report;
    };
    for candidate in retrieved.candidates {
        candidates.entry(candidate.id).or_default().push("lexical_knowledge");
    }
    report.hypotheses = candidates.into_iter().map(|(id, sources)| {
        let support = if sources.len() > 1 { "multiple_matching_channels" } else { "single_matching_channel" };
        Hypothesis { id, sources, support }
    }).collect();
    report.hypotheses.sort_by(|a, b| b.sources.len().cmp(&a.sources.len()).then_with(|| a.id.cmp(&b.id)));
    // The channels share the same stderr and are not independent evidence.
    // Never choose a winner solely because it has more matching channels.
    if report.hypotheses.len() > 1 || diagnosis.explanation == "Multiple error signatures were found; additional evidence is required." {
        report.outcome = Outcome::ConflictingEvidence;
        return report;
    }
    let [hypothesis] = report.hypotheses.as_slice() else { return report; };
    if diagnosis.kind == Kind::Unknown && diagnosis.explanation != "Insufficient evidence to classify this outcome." {
        return report;
    }
    let id = hypothesis.id.clone();
    report.confidence = hypothesis.support;
    report.selected_issue = Some(id.clone());
    report.outcome = Outcome::PossibleIssue;
    let investigation = super::investigation::inspect_with_context(&id, program, arguments, text, local_context);
    report.observations = investigation.observations;
    if let Some(command) = investigation.command {
        report.diagnostic_commands.push(command);
    }
    report.prerequisites.push("Verify that the reported symptom belongs to the failed command and current environment.");
    report.prerequisites.push("Review diagnostic commands before executing them; no command is automatically authorized.");
    report.conditional_advice = investigation.advice;
    report.risk = investigation.risk;
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn success_and_expected_nonmatch_have_no_hypotheses() {
        assert_eq!(analyze("git", 0, "Permission denied", true, &[], false).outcome, Outcome::Success);
        assert_eq!(analyze("grep", 1, "", true, &[], false).outcome, Outcome::ExpectedNonMatch);
    }

    #[test]
    fn conflicting_signatures_cannot_be_ranked_into_a_repair() {
        let report = analyze("cat", 1, "Permission denied\nNo space left on device", true, &[], false);
        assert_eq!(report.outcome, Outcome::ConflictingEvidence);
        assert!(report.selected_issue.is_none());
        assert!(report.diagnostic_commands.is_empty());
        assert!(!report.confirmed_cause);
    }

    #[test]
    fn same_symptom_merges_sources_without_claiming_certainty() {
        let report = analyze("cat", 1, "Permission denied", true, &[], false);
        assert_eq!(report.selected_issue.as_deref(), Some("system.permission_denied"));
        assert_eq!(report.hypotheses.len(), 1);
        assert_eq!(report.confidence, "multiple_matching_channels");
        assert!(!report.confirmed_cause);
    }

    #[test]
    fn incomplete_or_signal_like_outcomes_do_not_produce_candidates() {
        for report in [
            analyze("cat", 1, "Permission denied", false, &[], false),
            analyze("cat", 130, "Permission denied", true, &[], false),
        ] {
            assert!(report.hypotheses.is_empty());
            assert!(report.selected_issue.is_none());
        }
    }
}
