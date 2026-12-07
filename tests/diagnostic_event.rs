use std::io::Write;
use std::process::{Command, Output, Stdio};

fn diagnose(program: &str, status: &str, input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["diagnose", program, "--status", status])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn diagnostic CLI");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input)
        .expect("write diagnostic fixture");
    child.wait_with_output().expect("wait for diagnostic CLI")
}

fn kind(output: Output) -> serde_json::Value {
    assert!(output.status.success());
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).expect("valid JSON");
    assert_eq!(result["confirmed_cause"], false);
    result["kind"].clone()
}

#[test]
fn exactly_64_kib_is_accepted() {
    assert_eq!(kind(diagnose("custom", "1", &vec![b'x'; 65536])), "unknown");
}

#[test]
fn oversized_input_is_rejected() {
    let output = diagnose("custom", "1", &vec![b'x'; 65537]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("exceeds 64 KiB"));
}

#[test]
fn invalid_utf8_is_rejected() {
    let output = diagnose("custom", "1", &[0xff]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}

#[test]
fn signal_like_status_does_not_classify_stale_error() {
    assert_eq!(
        kind(diagnose("git", "130", b"Permission denied")),
        "unknown"
    );
}

#[test]
fn invalid_shell_status_is_rejected() {
    // Invalid status is rejected before stdin is read. An empty fixture avoids
    // racing the child closing its stdin, and the exact error checks the contract.
    let output = diagnose("git", "256", b"");
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("shell exit status must be between 0 and 255"));
}

#[test]
fn conflicting_error_signatures_are_not_a_single_diagnosis() {
    assert_eq!(
        kind(diagnose(
            "custom",
            "1",
            b"Permission denied\nNo space left on device"
        )),
        "unknown"
    );
}
