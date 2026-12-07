//! Experimental open-set decision layer for expanded neural scores.
//! A signature and a neural score are correlated evidence, not proof.
use super::{draft_knowledge, neural, reasoning};
use serde::Serialize;

#[derive(Serialize)]
pub struct Decision {
    pub experimental_candidate: Option<String>,
    pub reason: &'static str,
    pub production_approved: bool,
}

pub fn assess(
    program: &str,
    status: i32,
    text: &str,
    complete: bool,
    scores: &neural::Prediction,
) -> Result<Decision, String> {
    let mut decision = Decision {
        experimental_candidate: None,
        reason: "ineligible_input",
        production_approved: false,
    };
    if !complete
        || !(1..=128).contains(&status)
        || text.len() > 65536
        || !text.is_ascii()
        || text
            .bytes()
            .any(|b| b.is_ascii_control() && !matches!(b, b'\r' | b'\n' | b'\t'))
    {
        return Ok(decision);
    }
    let production = reasoning::evidence_report(program, status, text, complete, false);
    if !matches!(
        production.outcome,
        reasoning::Outcome::Unknown | reasoning::Outcome::PossibleIssue
    ) {
        decision.reason = "production_outcome_withheld";
        return Ok(decision);
    }
    let draft = draft_knowledge::retrieve(program, status, text, complete)?;
    let Some(id) = draft.unique_id() else {
        decision.reason = if draft.conflicting() {
            "conflicting_draft_evidence"
        } else {
            "no_asserted_signature"
        };
        return Ok(decision);
    };
    if production.selected_issue.as_deref().is_some_and(|p| {
        p != id
            && !matches!(
                (p, id),
                (
                    "filesystem.path_missing",
                    "shell.interpreter_missing" | "build.header_missing"
                )
            )
    }) {
        decision.reason = "production_draft_conflict";
        return Ok(decision);
    }
    if scores.top_label.as_deref() != Some(id) {
        decision.reason = "neural_signature_disagreement";
        return Ok(decision);
    }
    if scores.feature_count == 0
        || !(scores.class_score >= 0.60 && scores.margin >= 0.15 && scores.assertion_score >= 0.70)
    {
        decision.reason = "neural_threshold_withheld";
        return Ok(decision);
    }
    decision.experimental_candidate = Some(id.to_owned());
    decision.reason = "correlated_evidence_agreement_unverified";
    Ok(decision)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scores(id: &str) -> neural::Prediction {
        neural::Prediction {
            candidate: None,
            top_label: Some(id.into()),
            class_score: 0.99,
            margin: 0.98,
            assertion_score: 0.99,
            feature_count: 20,
            reason: "fixture",
            experimental: true,
        }
    }
    #[test]
    fn high_confidence_does_not_override_context() {
        let p = scores("git.repository_missing");
        for (text, status, complete) in [
            ("Note: fatal: not a git repository", 1, true),
            ("fatal: not a git repository was not observed", 1, true),
            ("fatal: not a git repository", 0, true),
            ("fatal: not a git repository", 130, true),
            ("fatal: not a git repository", 1, false),
            (
                "fatal: not a git repository\nfatal: authentication failed",
                1,
                true,
            ),
            ("unfamiliar diagnostic", 1, true),
        ] {
            assert!(
                assess("git", status, text, complete, &p)
                    .unwrap()
                    .experimental_candidate
                    .is_none(),
                "{text}"
            );
        }
    }
    #[test]
    fn agreement_is_experimental_only() {
        let p = scores("git.repository_missing");
        let r = assess("git", 1, "fatal: not a git repository", true, &p).unwrap();
        assert_eq!(
            r.experimental_candidate.as_deref(),
            Some("git.repository_missing")
        );
        assert!(!r.production_approved);
        assert!(assess("cat", 1, "fatal: not a git repository", true, &p)
            .unwrap()
            .experimental_candidate
            .is_none());
    }
    #[test]
    fn neural_disagreement_or_low_score_abstains() {
        let mut p = scores("git.authentication_failure");
        assert!(assess("git", 1, "fatal: not a git repository", true, &p)
            .unwrap()
            .experimental_candidate
            .is_none());
        p.top_label = Some("git.repository_missing".into());
        p.margin = 0.01;
        assert!(assess("git", 1, "fatal: not a git repository", true, &p)
            .unwrap()
            .experimental_candidate
            .is_none());
    }

    #[test]
    fn specific_missing_file_diagnostics_refine_experimental_consensus() {
        for (program, text, label) in [
            (
                "bash",
                "/tmp/tool: bad interpreter: No such file or directory",
                "shell.interpreter_missing",
            ),
            (
                "gcc",
                "fatal error: widget.h: No such file or directory",
                "build.header_missing",
            ),
        ] {
            let decision = assess(program, 1, text, true, &scores(label)).unwrap();
            assert_eq!(decision.experimental_candidate.as_deref(), Some(label));
            assert!(!decision.production_approved);
        }
    }

    #[test]
    fn missing_compiler_input_without_header_evidence_abstains() {
        let decision = assess(
            "gcc",
            1,
            "fatal error: main.c: No such file or directory",
            true,
            &scores("build.header_missing"),
        )
        .unwrap();
        assert!(decision.experimental_candidate.is_none());
        assert_eq!(decision.reason, "no_asserted_signature");
    }
}
