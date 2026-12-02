use std::io::Write;
use std::process::{Command, Stdio};

fn report(command: &str, program: &str, text: &str) -> serde_json::Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args([command, program, "--status", "1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn shared_filter_rejects_contextual_negative_evidence() {
    for (program, text) in [
        ("git", "authentication failed was not observed"),
        ("python3", "TypeError: example from documentation only"),
        ("cat", "Permission denied was resolved"),
        ("cat", "Note: No space left on device"),
        ("cat", "No evidence of Permission denied"),
    ] {
        assert_eq!(
            report("draft-retrieve", program, text)["candidate_count"],
            0
        );
        assert!(report("analyze", program, text)["selected_issue"].is_null());
    }
}

#[test]
fn current_failure_is_not_erased_by_separate_historical_line() {
    let text = "Note: earlier permission denied was resolved\nNo space left on device";
    let result = report("analyze", "cat", text);
    assert_eq!(result["selected_issue"], "storage.allocation_failed");
    assert_eq!(result["confirmed_cause"], false);
}

#[test]
fn production_lexical_patterns_do_not_cross_line_boundaries() {
    let result = report("analyze", "cat", "Permission\n denied");
    assert!(result["selected_issue"].is_null());
}
