use std::io::Write;
use std::process::{Command, Stdio};

fn analyze(program: &str, status: &str, text: &str, options: &[&str]) -> serde_json::Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["evidence-analyze", program, "--status", status])
        .args(options)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn evidence analysis");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(text.as_bytes())
        .expect("write evidence fixture");
    let output = child.wait_with_output().expect("evidence report");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("structured evidence report")
}

#[test]
fn draft_only_symptom_has_a_verifiable_explanation_without_promotion() {
    let report = analyze("cargo", "1", "error[E0308]: mismatched types", &[]);
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["outcome"], "experimental_hypothesis");
    assert_eq!(report["relationship"], "draft_only");
    assert_eq!(report["selected_hypothesis"], "rust.type_mismatch");
    assert_eq!(report["production"]["outcome"], "unknown");
    assert!(report["production"]["selected_issue"].is_null());
    let evidence = &report["evidence"][0];
    assert_eq!(evidence["id"], "rust.type_mismatch");
    assert_eq!(evidence["assertions"][0]["line"], 1);
    assert_eq!(evidence["assertions"][0]["matched_pattern"], "error[e0308]");
    assert!(!evidence["hypotheses"].as_array().unwrap().is_empty());
    assert!(!evidence["verification"].as_str().unwrap().is_empty());
    assert_eq!(evidence["review_state"], "draft");
    assert!(evidence["confusable"].is_array());
    assert_eq!(report["experimental"], true);
    for field in [
        "production_approved",
        "production_override",
        "confirmed_cause",
        "neural_inference_used",
        "subprocesses_executed",
        "network_used",
        "repair_executed",
    ] {
        assert_eq!(report[field], false, "{field}");
    }
}

#[test]
fn matching_core_symptom_remains_correlated_and_unconfirmed() {
    let report = analyze("git", "128", "fatal: not a git repository", &[]);
    assert_eq!(report["relationship"], "matching_symptom");
    assert_eq!(report["selected_hypothesis"], "git.repository_missing");
    assert_eq!(
        report["production"]["selected_issue"],
        "git.repository_missing"
    );
    assert_eq!(report["confirmed_cause"], false);
    assert_eq!(report["production"]["confirmed_cause"], false);
    assert_eq!(
        report["production"]["diagnostic_commands"],
        serde_json::json!([])
    );
    assert_eq!(report["production"]["local_context_requested"], false);
}

#[test]
fn a_core_only_symptom_explains_why_no_draft_hypothesis_was_selected() {
    let report = analyze("custom-tool", "1", "Permission denied", &[]);
    assert_eq!(report["outcome"], "core_evidence");
    assert_eq!(report["relationship"], "core_only");
    assert_eq!(report["reason"], "no_asserted_draft_signature");
    assert_eq!(
        report["production"]["selected_issue"],
        "system.permission_denied"
    );
    assert!(report["selected_hypothesis"].is_null());
    assert_eq!(report["candidate_count"], 0);
}

#[test]
fn each_line_is_bound_to_the_pattern_that_actually_matched() {
    let report = analyze(
        "cargo",
        "1",
        "Note: error[E0382] is an example\nerror[E0502]: mutable borrow\nerror[E0499]: overlapping borrow\nerror[E0382]: moved value",
        &[],
    );
    assert_eq!(report["selected_hypothesis"], "rust.borrow_conflict");
    assert_eq!(
        report["evidence"][0]["assertions"],
        serde_json::json!([
            {"line": 2, "matched_pattern": "error[e0502]"},
            {"line": 3, "matched_pattern": "error[e0499]"},
            {"line": 4, "matched_pattern": "error[e0382]"}
        ])
    );
    assert_eq!(report["evidence"][0]["assertion_count"], 3);
    assert_eq!(report["evidence"][0]["assertions_truncated"], false);
}

#[test]
fn requirements_must_occur_on_the_same_asserted_line() {
    let split = analyze(
        "gcc",
        "1",
        "fatal error:\nwidget.h: No such file or directory",
        &[],
    );
    assert!(split["selected_hypothesis"].is_null());
    assert_eq!(split["candidate_count"], 0);
    let together = analyze(
        "gcc",
        "1",
        "fatal error: widget.h: No such file or directory",
        &[],
    );
    assert_eq!(together["selected_hypothesis"], "build.header_missing");
    assert_eq!(together["relationship"], "compatible_refinement");
    assert_eq!(
        together["production"]["selected_issue"],
        "filesystem.path_missing"
    );
}

#[test]
fn conflicting_symptoms_are_not_resolved_by_pattern_length_or_repetition() {
    let report = analyze(
        "git",
        "1",
        "fatal: authentication failed\nfatal: not a git repository\nfatal: not a git repository",
        &[],
    );
    assert_eq!(report["outcome"], "conflicting_evidence");
    assert_eq!(report["relationship"], "conflicting_evidence");
    assert!(report["selected_hypothesis"].is_null());
    assert_eq!(report["candidate_count"], 2);
    assert_eq!(report["evidence"].as_array().unwrap().len(), 2);
}

#[test]
fn scoped_negated_and_historical_text_cannot_create_a_hypothesis() {
    for (program, text) in [
        ("cat", "error[E0308]: mismatched types"),
        ("git", "Note: authentication failed is an example"),
        ("git", "fatal: not authentication failed"),
        ("git", "fatal: authentication failed was not observed"),
        ("git", "previously fatal: authentication failed"),
        ("git", "> fatal: authentication failed"),
        ("cargo", "unfamiliar application failure"),
    ] {
        let report = analyze(program, "1", text, &[]);
        assert!(report["selected_hypothesis"].is_null(), "{text}");
        assert_eq!(report["candidate_count"], 0, "{text}");
        assert_eq!(report["evidence"], serde_json::json!([]), "{text}");
    }
}

#[test]
fn ineligible_outcomes_have_no_experimental_evidence() {
    for (program, status, text, options, outcome) in [
        (
            "git",
            "0",
            "fatal: not a git repository",
            &[][..],
            "success",
        ),
        (
            "git",
            "1",
            "fatal: not a git repository",
            &["--incomplete"][..],
            "incomplete",
        ),
        (
            "git",
            "130",
            "fatal: not a git repository",
            &[][..],
            "ambiguous_status",
        ),
        ("grep", "1", "", &[][..], "expected_non_match"),
    ] {
        let report = analyze(program, status, text, options);
        assert_eq!(report["outcome"], outcome);
        assert!(report["selected_hypothesis"].is_null());
        assert_eq!(report["candidate_count"], 0);
        assert_eq!(report["evidence"], serde_json::json!([]));
    }
}

#[test]
fn unsafe_text_is_rejected_before_core_or_draft_matching() {
    for text in [
        "fatal: not a git repository\u{1b}[0m",
        "fatal: not a git repository\u{8}",
        "fatal: not a git repository\u{202e}",
        "fatal: not a git repository — localized suffix",
    ] {
        let report = analyze("git", "1", text, &[]);
        assert_eq!(report["outcome"], "unsupported_text");
        assert!(report["production"].is_null());
        assert!(report["selected_hypothesis"].is_null());
        assert_eq!(report["candidate_count"], 0);
        assert_eq!(report["evidence"], serde_json::json!([]));
    }
}

#[test]
fn trace_bounds_preserve_conflicts_and_report_truncation() {
    let many = analyze(
        "cargo",
        "1",
        "error[E0308]: mismatch\nerror[E0502]: borrow\nerror[E0432]: import\nfailed to parse manifest\nfailed to select a version for\nlinking with cc failed:",
        &[],
    );
    assert_eq!(many["outcome"], "conflicting_evidence");
    assert!(many["selected_hypothesis"].is_null());
    assert_eq!(many["candidate_count"], 6);
    assert_eq!(many["evidence"].as_array().unwrap().len(), 5);
    assert_eq!(many["candidates_truncated"], true);

    let repeated = analyze("cargo", "1", &"error[E0308]: mismatch\n".repeat(20), &[]);
    assert_eq!(repeated["candidate_count"], 1);
    assert_eq!(repeated["candidates_truncated"], false);
    assert_eq!(repeated["evidence"][0]["assertion_count"], 20);
    assert_eq!(repeated["evidence"][0]["assertions_truncated"], true);
    assert_eq!(
        repeated["evidence"][0]["assertions"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
}

#[test]
fn trace_never_echoes_private_input_or_executable_paths() {
    let report = analyze(
        "/private/team/bin/cargo",
        "1",
        "error[E0308]: private-token-91ab in /private/project",
        &[],
    );
    assert_eq!(report["selected_hypothesis"], "rust.type_mismatch");
    let serialized = report.to_string();
    assert!(!serialized.contains("private-token-91ab"));
    assert!(!serialized.contains("/private/"));
}
