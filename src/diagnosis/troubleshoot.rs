//! Orchestrate existing diagnostic stages without promoting experimental evidence.
use super::{context, hybrid, local_snapshot, reasoning, research, system_context, web_query};
use serde::Serialize;
use serde_json::Value;
use std::ffi::OsString;
use std::path::Path;

pub struct Options<'a> {
    pub model: Option<&'a Path>,
    pub local: bool,
    pub approve_probes: bool,
    pub memory: Option<&'a Path>,
    pub memory_model: Option<(&'a Path, &'a str)>,
    pub provider: research::Provider,
    pub approved_query: Option<&'a str>,
}

#[derive(Serialize)]
pub struct Report {
    schema_version: u32,
    pub diagnosis: reasoning::Report,
    pub(super) hybrid: Option<hybrid::Report>,
    pub(super) local_snapshot: Option<local_snapshot::Report>,
    pub(super) external_probe: Option<super::external_probe::Evidence>,
    pub(super) memory: Option<super::memory::Report>,
    #[serde(skip_serializing_if = "Option::is_none")]
    similar_memory: Option<super::memory::SearchReport>,
    pub research_query: Option<String>,
    pub(super) research_status: &'static str,
    research_evidence: Option<Value>,
    pub(super) research_assessment: Option<context::Report>,
    pub(super) warnings: Vec<&'static str>,
    network_attempted: bool,
    repair_executed: bool,
    confirmed_cause: bool,
}

pub fn run(
    program: &str,
    status: i32,
    text: &str,
    complete: bool,
    arguments: &[OsString],
    options: Options<'_>,
) -> Report {
    let diagnosis = reasoning::analyze(program, status, text, complete, arguments, false);
    let mut report = Report {
        schema_version: 1,
        diagnosis,
        hybrid: None,
        local_snapshot: None,
        external_probe: None,
        memory: None,
        similar_memory: None,
        research_query: None,
        research_status: "not_applicable",
        research_evidence: None,
        research_assessment: None,
        warnings: Vec::new(),
        network_attempted: false,
        repair_executed: false,
        confirmed_cause: false,
    };
    if !matches!(
        report.diagnosis.outcome,
        reasoning::Outcome::Unknown | reasoning::Outcome::PossibleIssue
    ) {
        return report;
    }
    match hybrid::analyze(program, status, text, complete, options.model) {
        Ok(value) => report.hybrid = Some(value),
        Err(_) => {
            report.warnings.push(
                "Experimental model or knowledge unavailable; deterministic report preserved.",
            );
            if options.model.is_some() {
                report.hybrid = hybrid::analyze(program, status, text, complete, None).ok();
            }
        }
    }
    if options.local {
        report.local_snapshot = Some(local_snapshot::inspect(
            program, status, text, complete, arguments,
        ));
    }
    if let Some((store, (artifact, digest))) = options.memory.zip(options.memory_model) {
        let related = super::neural::Model::load_expanded(artifact, digest).and_then(|model| {
            super::memory::search(store, &model, program, status, text, complete)
        });
        match related {
            Ok(related) => report.similar_memory = Some(related),
            Err(_) => report
                .warnings
                .push("Similar reviewed solutions could not be retrieved."),
        }
    }
    // Queries consist of fixed public phrases. Approval is required even for
    // the broad fallback for a known tool.
    let query = if let Some(selected) = report.diagnosis.selected_issue.as_deref() {
        if let Some(path) = options.memory {
            match super::memory::lookup(path, selected) {
                Ok(value) => report.memory = Some(value),
                Err(_) => report
                    .warnings
                    .push("Reviewed reference memory unavailable; diagnosis unchanged."),
            }
        }
        if options.local && options.approve_probes {
            let name = Path::new(program)
                .file_name()
                .and_then(|p| p.to_str())
                .unwrap_or("");
            report.external_probe = super::external_probe::inspect(name);
        }
        report.research_status = "query_unavailable";
        web_query::query_for_issue(program, selected)
    } else {
        report.research_status = "no_unique_production_issue";
        if report.diagnosis.hypotheses.is_empty() {
            web_query::query_for_unknown(program, text)
        } else {
            None
        }
    };
    let Some(query) = query else {
        return report;
    };
    report.research_query = Some(query.to_owned());
    report.research_status = "approval_required";
    if options.approved_query != Some(query) {
        if options.approved_query.is_some() {
            report.research_status = "approval_mismatch";
        }
        return report;
    }
    report.research(options.provider, options.local);
    report
}

impl Report {
    // Caller must have obtained explicit consent for the exact query and provider.
    pub(super) fn research(&mut self, provider: research::Provider, local: bool) {
        if self.network_attempted || self.research_status != "approval_required" {
            return;
        }
        let Some(query) = self.research_query.as_deref() else {
            return;
        };
        let Ok(request) = research::prepare(provider, query, true) else {
            self.research_status = "request_rejected";
            return;
        };
        self.network_attempted = true;
        let evidence = match provider {
            research::Provider::Github => research::execute(provider, &request).and_then(|value| {
                serde_json::to_value(value).map_err(|_| "Serialization failed".to_owned())
            }),
            _ => research::execute_solutions(provider, &request),
        };
        match evidence {
            Ok(value) => {
                self.research_status = "unverified_evidence_received";
                if local && !matches!(provider, research::Provider::Github) {
                    if let Ok(system) = system_context::local() {
                        if let Some(os) = system.os {
                            if let Ok(bytes) = serde_json::to_vec(&value) {
                                self.research_assessment = context::assess(
                                    &os,
                                    system.os_version.as_deref(),
                                    query,
                                    &bytes,
                                )
                                .ok();
                            }
                        }
                    }
                    if self.research_assessment.is_none() {
                        self.warnings
                            .push("Compatibility assessment unavailable; review source manually.");
                    }
                }
                if let (Some(assessment), Some(memory)) =
                    (&mut self.research_assessment, &self.memory)
                {
                    assessment.apply_failed_sources(&memory.failed_source_links);
                }
                self.research_evidence = Some(value);
            }
            Err(_) => self.research_status = "research_failed",
        }
    }
}
