//! Shared evidence fusion for interactive capture and structured reports.
//! Source agreement is a heuristic, not a calibrated probability or proof.
use super::{classify, retrieval, terminal_rules, Kind};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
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
    #[allow(dead_code)] // Retain the report schema; bundled corpus is validated at build time.
    KnowledgeUnavailable,
}

#[derive(Clone, Copy, Default, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
enum EvidenceScope {
    #[default]
    GenericPattern,
    ProgramScopedPattern,
    TerminalSignature,
}

#[derive(Serialize)]
pub struct Hypothesis {
    pub id: String,
    pub sources: Vec<&'static str>,
    pub support: &'static str,
    pub evidence_lines: Vec<usize>,
    evidence_scope: EvidenceScope,
    #[serde(skip)]
    phrase_tokens: usize,
}

#[derive(Serialize)]
pub struct Report {
    pub schema_version: u32,
    pub outcome: Outcome,
    pub status: i32,
    pub hypotheses: Vec<Hypothesis>,
    pub selected_issue: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) native_guidance: Option<super::native_diagnostic::Guidance>,
    pub confirmed_cause: bool,
    pub confidence: &'static str,
    pub observations: Vec<&'static str>,
    pub diagnostic_commands: Vec<String>,
    pub diagnostic_steps: Vec<super::investigation::DiagnosticStep>,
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
            native_guidance: None,
            confirmed_cause: false,
            confidence: "insufficient",
            observations: Vec::new(),
            diagnostic_commands: Vec::new(),
            diagnostic_steps: Vec::new(),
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
pub fn analyze(
    program: &str,
    status: i32,
    text: &str,
    complete: bool,
    arguments: &[OsString],
    local_context: bool,
) -> Report {
    let mut report = evidence_report(program, status, text, complete, local_context);
    let Some(id) = report.selected_issue.as_deref() else {
        return report;
    };
    let program = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    let investigation =
        super::investigation::inspect_with_context(id, program, arguments, text, local_context);
    report.diagnostic_steps = investigation.steps(id, program);
    report.observations = investigation.observations;
    if let Some(command) = investigation.command {
        report.diagnostic_commands.push(command);
    }
    report.prerequisites.push(
        "Verify that the reported symptom belongs to the failed command and current environment.",
    );
    report.prerequisites.push(
        "Review diagnostic commands before executing them; no command is automatically authorized.",
    );
    report.conditional_advice = report
        .native_guidance
        .map(|guide| guide.check)
        .or(investigation.advice);
    report.risk = investigation.risk;
    report
}

// Consensus needs evidence and the selected issue, not investigation steps.
// Both callers share the exact same classification and abstention logic.
pub(super) fn evidence_report(
    program: &str,
    status: i32,
    text: &str,
    complete: bool,
    local_context: bool,
) -> Report {
    let mut report = Report::new(status, local_context);
    if !complete || text.len() > 64 * 1024 {
        report.outcome = Outcome::Incomplete;
        return report;
    }
    if !(0..=128).contains(&status) {
        report.outcome = Outcome::AmbiguousStatus;
        return report;
    }
    let program = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    let diagnosis = classify(program, status, text);
    match diagnosis.kind {
        Kind::Success => {
            report.outcome = Outcome::Success;
            return report;
        }
        Kind::ExpectedNonMatch => {
            report.outcome = Outcome::ExpectedNonMatch;
            return report;
        }
        _ => {}
    }
    #[derive(Default)]
    struct Evidence {
        sources: Vec<&'static str>,
        lines: BTreeSet<usize>,
        scope: EvidenceScope,
        phrase_tokens: usize,
    }
    let mut candidates: BTreeMap<String, Evidence> = BTreeMap::new();
    for known in &diagnosis.knowledge {
        candidates
            .entry(known.id.to_owned())
            .or_default()
            .sources
            .push("deterministic_rule");
    }
    for (id, line) in terminal_rules::matches(program, text) {
        let evidence = candidates.entry(id.to_owned()).or_default();
        if !evidence.sources.contains(&"terminal_signature") {
            evidence.sources.push("terminal_signature");
        }
        evidence.scope = EvidenceScope::TerminalSignature;
        if evidence.lines.len() < retrieval::MAX_EVIDENCE_LINES {
            evidence.lines.insert(line);
        }
    }
    for candidate in retrieval::evidence_matches(program, text) {
        let evidence = candidates.entry(candidate.id.to_owned()).or_default();
        evidence.sources.push("lexical_knowledge");
        evidence.lines.extend(candidate.evidence_lines);
        if candidate.program_scoped {
            evidence.scope = evidence.scope.max(EvidenceScope::ProgramScopedPattern);
        }
        evidence.phrase_tokens = candidate.lexical_score;
    }
    if candidates.is_empty() && diagnosis.kind == Kind::Unknown {
        if let Some(guide) = super::native_diagnostic::detect(program, status, text) {
            let evidence = candidates.entry(guide.id.into()).or_default();
            evidence.sources.push("terminal_signature");
            evidence.scope = EvidenceScope::TerminalSignature;
            evidence.lines.insert(1);
            report.native_guidance = Some(guide);
        }
    }
    report.hypotheses = candidates
        .into_iter()
        .map(
            |(
                id,
                Evidence {
                    sources,
                    lines,
                    scope,
                    phrase_tokens,
                },
            )| {
                let support = if sources.len() > 1 {
                    "multiple_matching_channels"
                } else {
                    "single_matching_channel"
                };
                Hypothesis {
                    id,
                    sources,
                    support,
                    evidence_scope: scope,
                    phrase_tokens,
                    evidence_lines: lines
                        .into_iter()
                        .take(retrieval::MAX_EVIDENCE_LINES)
                        .collect(),
                }
            },
        )
        .collect();
    report.hypotheses.sort_by(|a, b| {
        b.evidence_scope
            .cmp(&a.evidence_scope)
            .then_with(|| b.phrase_tokens.cmp(&a.phrase_tokens))
            .then_with(|| a.id.cmp(&b.id))
    });
    // The channels share the same stderr and are not independent evidence.
    // Never choose a winner solely because it has more matching channels.
    if report.hypotheses.len() > 1
        || diagnosis.explanation
            == "Multiple error signatures were found; additional evidence is required."
    {
        report.outcome = Outcome::ConflictingEvidence;
        return report;
    }
    let [hypothesis] = report.hypotheses.as_slice() else {
        return report;
    };
    if diagnosis.kind == Kind::Unknown
        && diagnosis.explanation != "Insufficient evidence to classify this outcome."
    {
        return report;
    }
    report.confidence = hypothesis.support;
    report.selected_issue = Some(hypothesis.id.clone());
    report.outcome = Outcome::PossibleIssue;
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consensus_evidence_matches_full_report_without_investigation() {
        for (program, status, text, complete) in [
            ("git", 128, "fatal: not a git repository", true),
            ("cat", 1, "Permission denied", true),
            ("cat", 1, "Permission denied\nNo space left on device", true),
            ("git", 1, "unfamiliar failure", true),
            ("grep", 1, "", true),
            ("git", 0, "Permission denied", true),
            ("git", 130, "Permission denied", true),
            ("git", 1, "Permission denied", false),
        ] {
            let evidence = evidence_report(program, status, text, complete, false);
            let full = analyze(program, status, text, complete, &[], false);
            assert_eq!(evidence.outcome, full.outcome);
            assert_eq!(evidence.selected_issue, full.selected_issue);
            assert_eq!(evidence.confidence, full.confidence);
            assert_eq!(
                serde_json::to_value(&evidence.hypotheses).unwrap(),
                serde_json::to_value(&full.hypotheses).unwrap()
            );
            assert!(evidence.diagnostic_steps.is_empty());
            assert!(evidence.diagnostic_commands.is_empty());
            assert!(evidence.prerequisites.is_empty());
        }
    }

    #[test]
    fn success_and_expected_nonmatch_have_no_hypotheses() {
        assert_eq!(
            analyze("git", 0, "Permission denied", true, &[], false).outcome,
            Outcome::Success
        );
        assert_eq!(
            analyze("grep", 1, "", true, &[], false).outcome,
            Outcome::ExpectedNonMatch
        );
    }

    #[test]
    fn conflicting_signatures_cannot_be_ranked_into_a_repair() {
        let report = analyze(
            "cat",
            1,
            "Permission denied\nNo space left on device",
            true,
            &[],
            false,
        );
        assert_eq!(report.outcome, Outcome::ConflictingEvidence);
        assert!(report.selected_issue.is_none());
        assert!(report.diagnostic_commands.is_empty());
        assert!(!report.confirmed_cause);
    }

    #[test]
    fn same_symptom_merges_sources_without_claiming_certainty() {
        let report = analyze("cat", 1, "Permission denied", true, &[], false);
        assert_eq!(
            report.selected_issue.as_deref(),
            Some("system.permission_denied")
        );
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
