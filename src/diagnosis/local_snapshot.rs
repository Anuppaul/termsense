//! Explicit local diagnostic snapshot; no subprocesses, networking or repairs.
//! Existing bounded metadata readers are reused; filesystem I/O has no hard deadline.
pub(crate) mod scoped;
use super::{reasoning, runtime_context, software_context, system_context};
use serde::Serialize;
use serde_json::Value;
use std::ffi::OsString;
use std::path::Path;

#[derive(Serialize)]
pub struct Report {
    schema_version: u32,
    pub(super) diagnosis: reasoning::Report,
    pub(super) system: Option<Value>,
    runtime: Option<Value>,
    pub(super) executable: Option<Value>,
    unavailable: Vec<&'static str>,
    pub(super) probes: Vec<super::probes::Probe>,
    subprocesses_executed: bool,
    network_used: bool,
    repair_executed: bool,
}

pub fn inspect(
    program: &str,
    status: i32,
    text: &str,
    complete: bool,
    arguments: &[OsString],
) -> Report {
    let diagnosis = reasoning::analyze(program, status, text, complete, arguments, true);
    let mut report = Report {
        schema_version: 1,
        diagnosis,
        system: None,
        runtime: None,
        executable: None,
        unavailable: Vec::new(),
        probes: Vec::new(),
        subprocesses_executed: false,
        network_used: false,
        repair_executed: false,
    };
    if !matches!(
        report.diagnosis.outcome,
        reasoning::Outcome::PossibleIssue
            | reasoning::Outcome::Unknown
            | reasoning::Outcome::ConflictingEvidence
    ) {
        return report;
    }
    let name = Path::new(program)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    report.system = system_context::local()
        .ok()
        .and_then(|v| serde_json::to_value(v).ok());
    report.runtime = runtime_context::inspect(false)
        .ok()
        .and_then(|v| serde_json::to_value(v).ok());
    report.executable = software_context::inspect(name)
        .ok()
        .and_then(|v| serde_json::to_value(v).ok());
    if report.system.is_none() {
        report.unavailable.push("system");
    }
    if report.runtime.is_none() {
        report.unavailable.push("runtime");
    }
    if report.executable.is_none() {
        report.unavailable.push("executable");
    }
    if let Some(issue) = report.diagnosis.selected_issue.as_deref() {
        report.probes = super::probes::inspect(issue);
    }
    report
}
