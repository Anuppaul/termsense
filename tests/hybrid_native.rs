use std::io::Write;
use std::process::{Command, Stdio};

fn invoke(args: &[&str], input: &str) -> serde_json::Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn hybrid_never_promotes_draft_only_candidate() {
    let result = invoke(
        &["hybrid-analyze", "cargo", "--status", "1"],
        "error[E0308]: mismatched types",
    );
    assert_eq!(result["production"]["outcome"], "unknown");
    assert_eq!(result["draft"]["candidates"][0]["id"], "rust.type_mismatch");
    assert!(result["experimental_candidate"].is_null());
    assert_eq!(result["production_override"], false);
    assert_eq!(result["repair_executed"], false);
    assert_eq!(result["network_used"], false);
}

#[test]
fn hybrid_withholds_conflicts_and_incomplete_input() {
    let result = invoke(
        &["hybrid-analyze", "cat", "--status", "1"],
        "Permission denied\nNo space left on device",
    );
    assert_eq!(result["agreement"], "withheld_by_production_outcome");
    assert!(result["experimental_candidate"].is_null());
    let result = invoke(
        &["hybrid-analyze", "cat", "--status", "1", "--incomplete"],
        "Permission denied",
    );
    assert_eq!(result["production"]["outcome"], "incomplete");
    assert!(result["experimental_candidate"].is_null());
}

#[test]
fn native_model_rejects_wrong_length() {
    let output = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args([
            "neural-predict",
            "cat",
            "--status",
            "1",
            "--model",
            "/dev/null",
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}

#[test]
fn investigation_uses_local_context_without_subprocess_or_repair() {
    let result = invoke(
        &["investigate", "cat", "--status", "1"],
        "Permission denied",
    );
    assert_eq!(
        result["diagnosis"]["selected_issue"],
        "system.permission_denied"
    );
    assert_eq!(result["subprocesses_executed"], false);
    assert_eq!(result["network_used"], false);
    assert_eq!(result["repair_executed"], false);
    let success = invoke(
        &["investigate", "cat", "--status", "0"],
        "Permission denied",
    );
    assert!(success["system"].is_null());
    assert!(success["runtime"].is_null());
    assert!(success["executable"].is_null());
}
