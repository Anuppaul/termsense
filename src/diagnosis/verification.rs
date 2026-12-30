//! Compare two explicitly supplied observations, without rerunning commands.
use super::reasoning::{self, Outcome};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    status: i32,
    stderr: String,
    complete: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OutputCheck {
    expected_stdout: String,
    observed_stdout: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    program: String,
    before: Observation,
    after: Observation,
    output_check: Option<OutputCheck>,
}
#[derive(Serialize)]
pub struct Report {
    schema_version: u32,
    before_issue: Option<String>,
    after_issue: Option<String>,
    outcome: &'static str,
    user_supplied_observations: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_match: Option<bool>,
    repair_verified: bool,
    repair_executed: bool,
    command_executed: bool,
    network_used: bool,
}

pub fn compare(bytes: &[u8]) -> Result<Report, String> {
    if bytes.len() > 512 * 1024 {
        return Err("Verification input exceeds 512 KiB".into());
    }
    let input: Input = serde_json::from_slice(bytes).map_err(|_| "Invalid verification schema")?;
    if input.program.is_empty()
        || input.program.len() > 255
        || !input
            .program
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
    {
        return Err("Expected a single program name".into());
    }
    for observation in [&input.before, &input.after] {
        if !(0..=255).contains(&observation.status) || observation.stderr.len() > 65536 {
            return Err("Invalid observation size or status".into());
        }
    }
    if let Some(check) = &input.output_check {
        if check.expected_stdout.len() > 65536 || check.observed_stdout.len() > 65536 {
            return Err("Output check exceeds 64 KiB per value".into());
        }
    }
    let before = reasoning::analyze(
        &input.program,
        input.before.status,
        &input.before.stderr,
        input.before.complete,
        &[],
        false,
    );
    let after = reasoning::analyze(
        &input.program,
        input.after.status,
        &input.after.stderr,
        input.after.complete,
        &[],
        false,
    );
    // A supplied sample can show an output mismatch, never causality.
    let output_match = input.output_check.as_ref().and_then(|check| {
        (input.before.complete
            && input.after.complete
            && before.outcome == Outcome::PossibleIssue
            && after.outcome == Outcome::Success
            && input.after.status == 0)
            .then_some(check.expected_stdout == check.observed_stdout)
    });
    let outcome = if before.outcome != Outcome::PossibleIssue {
        "baseline_insufficient"
    } else if output_match == Some(false) {
        "successful_exit_output_mismatch"
    } else if output_match == Some(true) {
        "expected_output_observed_not_repair_proof"
    } else if after.outcome == Outcome::Success {
        "successful_exit_observed_not_repair_proof"
    } else if after.outcome == Outcome::PossibleIssue
        && before.selected_issue == after.selected_issue
    {
        "same_symptom_observed"
    } else if after.outcome == Outcome::PossibleIssue {
        "different_symptom_observed"
    } else {
        "followup_insufficient"
    };
    Ok(Report {
        schema_version: 1,
        before_issue: before.selected_issue,
        after_issue: after.selected_issue,
        outcome,
        user_supplied_observations: true,
        output_match,
        repair_verified: false,
        repair_executed: false,
        command_executed: false,
        network_used: false,
    })
}
