//! Explicit experimental comparison, never a production promotion mechanism.
use super::{draft_knowledge, neural, reasoning};
use serde::Serialize;
use std::path::Path;

#[derive(Serialize)]
pub struct Report {
    schema_version: u32,
    production: reasoning::Report,
    pub(super) draft: draft_knowledge::Report<'static>,
    pub(super) neural: Option<neural::Prediction>,
    pub(super) agreement: &'static str,
    pub(super) experimental_candidate: Option<String>,
    production_override: bool,
    repair_executed: bool,
    network_used: bool,
}

pub fn analyze(
    program: &str,
    status: i32,
    text: &str,
    complete: bool,
    model: Option<&Path>,
) -> Result<Report, String> {
    let production = reasoning::analyze(program, status, text, complete, &[], false);
    let draft = draft_knowledge::retrieve(program, status, text, complete)?;
    let neural = model
        .map(neural::Model::load)
        .transpose()?
        .map(|m| m.predict(program, status, text, complete));
    let p = production.selected_issue.as_deref();
    let d = draft.unique_id();
    let n = neural.as_ref().and_then(|v| v.candidate.as_deref());
    let eligible = matches!(
        production.outcome,
        reasoning::Outcome::Unknown | reasoning::Outcome::PossibleIssue
    );
    let (agreement, candidate) = if !eligible {
        ("withheld_by_production_outcome", None)
    } else if draft.conflicting()
        || matches!((p,d), (Some(a),Some(b)) if a != b)
        || matches!((p,n), (Some(a),Some(b)) if a != b)
        || matches!((d,n), (Some(a),Some(b)) if a != b)
    {
        ("conflicting_channels", None)
    } else if let (Some(a), Some(_)) = (d, n) {
        ("draft_neural_agreement_unverified", Some(a.to_owned()))
    } else if p.is_some() && (d.is_some() || n.is_some()) {
        ("production_supported_unverified", None)
    } else {
        ("insufficient_experimental_agreement", None)
    };
    Ok(Report {
        schema_version: 1,
        production,
        draft,
        neural,
        agreement,
        experimental_candidate: candidate,
        production_override: false,
        repair_executed: false,
        network_used: false,
    })
}
