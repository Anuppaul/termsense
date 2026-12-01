use std::io::Write;
use std::process::{Command, Stdio};

fn analyze(program: &str, status: &str, text: &str, options: &[&str]) -> serde_json::Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["analyze", program, "--status", status])
        .args(options)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn analyze");
    child.stdin.take().expect("stdin").write_all(text.as_bytes()).expect("write fixture");
    let output = child.wait_with_output().expect("report");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    serde_json::from_slice(&output.stdout).expect("structured report")
}

#[test]
fn report_has_versioned_evidence_and_no_implicit_local_context() {
    let report = analyze("python3", "1", "ModuleNotFoundError: No module named 'fixture'", &[]);
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["outcome"], "possible_issue");
    assert_eq!(report["selected_issue"], "python.module_missing");
    assert_eq!(report["local_context_requested"], false);
    assert_eq!(report["observations"], serde_json::json!([]));
    assert_eq!(report["confirmed_cause"], false);
    assert_eq!(report["repair_executed"], false);
    assert_eq!(report["network_used"], false);
    assert_eq!(report["neural_inference_used"], false);
    assert!(report["diagnostic_commands"][0].as_str().unwrap().contains("find_spec('fixture')"));
}

#[test]
fn conflicting_report_preserves_candidates_but_has_no_plan() {
    let report = analyze("cat", "1", "Permission denied\nNo space left on device", &[]);
    assert_eq!(report["outcome"], "conflicting_evidence");
    assert!(report["selected_issue"].is_null());
    assert!(report["hypotheses"].as_array().unwrap().len() >= 2);
    assert_eq!(report["diagnostic_commands"], serde_json::json!([]));
}

#[test]
fn report_does_not_echo_raw_error_or_executable_path() {
    let report = analyze("/private/secret/cat", "1", "Permission denied: private-token-91ab", &[]);
    let serialized = report.to_string();
    assert!(!serialized.contains("/private/secret"));
    assert!(!serialized.contains("private-token-91ab"));
}

#[test]
fn incomplete_report_never_recommends_actions() {
    let report = analyze("cat", "1", "Permission denied", &["--incomplete"]);
    assert_eq!(report["outcome"], "incomplete");
    assert_eq!(report["hypotheses"], serde_json::json!([]));
    assert_eq!(report["diagnostic_commands"], serde_json::json!([]));
}

#[test]
fn local_context_is_explicit() {
    let report = analyze("python3", "1", "ModuleNotFoundError: No module named 'fixture'", &["--local-context"]);
    assert_eq!(report["local_context_requested"], true);
    assert!(!report["observations"].as_array().unwrap().is_empty());
}
