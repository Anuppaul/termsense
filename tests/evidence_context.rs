use std::io::Write;
use std::process::{Command, Stdio};

fn assess(evidence: serde_json::Value) -> serde_json::Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["research-assess", "--os", "ubuntu", "--os-version", "26.04", "--query", "apt unable to locate package"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn assessment");
    let _ = child.stdin.take().expect("stdin").write_all(evidence.to_string().as_bytes());
    let output = child.wait_with_output().expect("wait");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(result["network_used"], false);
    assert_eq!(result["confirmed_cause"], false);
    result
}

fn candidate(title: &str, body: &str) -> serde_json::Value {
    serde_json::json!({
        "url":"https://askubuntu.com/a/123",
        "question_title":title,
        "evidence":body,
        "is_accepted":true,
        "score":100
    })
}

#[test]
fn mac_only_solution_is_incompatible_with_ubuntu() {
    let result = assess(serde_json::json!({"solutions":[candidate(
        "APT package not found on macOS",
        "For macOS only: brew install example"
    )]}));
    assert_eq!(result["assessments"][0]["compatibility"], "incompatible");
    assert_eq!(result["abstained"], true);
}

#[test]
fn windows_only_solution_is_incompatible_with_ubuntu() {
    let result = assess(serde_json::json!({"solutions":[candidate(
        "Windows 10 package error",
        "This fix works only on Windows. Use PowerShell."
    )]}));
    assert_eq!(result["assessments"][0]["compatibility"], "incompatible");
}

#[test]
fn obsolete_version_specific_solution_is_not_applicable() {
    let result = assess(serde_json::json!({"solutions":[candidate(
        "Ubuntu 13.04 apt unable to locate package",
        "This package is available only in Ubuntu 12.04."
    )]}));
    assert_eq!(result["assessments"][0]["compatibility"], "incompatible");
}

#[test]
fn mixed_platform_answer_is_not_rejected_solely_for_mac_reference() {
    let result = assess(serde_json::json!({"solutions":[candidate(
        "Package installation on Ubuntu and macOS",
        "For Ubuntu: apt-cache policy example\nFor macOS: brew info example"
    )]}));
    assert_ne!(result["assessments"][0]["compatibility"], "incompatible");
}

#[test]
fn destructive_command_is_flagged_even_when_accepted() {
    let result = assess(serde_json::json!({"solutions":[candidate(
        "APT unable to locate package",
        "sudo rm -rf /var/lib/apt/lists"
    )]}));
    assert_eq!(result["assessments"][0]["risk"], "potentially_destructive");
    assert_eq!(result["assessments"][0]["safe_to_execute"], false);
}

#[test]
fn package_install_is_state_changing() {
    let result = assess(serde_json::json!({"solutions":[candidate(
        "APT unable to locate package",
        "sudo apt install example"
    )]}));
    assert_eq!(result["assessments"][0]["risk"], "state_changing");
    assert_eq!(result["assessments"][0]["safe_to_execute"], false);
}

#[test]
fn diagnostic_command_is_not_automatically_authorized() {
    let result = assess(serde_json::json!({"solutions":[candidate(
        "APT unable to locate package",
        "apt-cache policy example"
    )]}));
    assert_eq!(result["assessments"][0]["risk"], "read_only_candidate");
    assert_eq!(result["assessments"][0]["safe_to_execute"], false);
}

#[test]
fn unknown_command_is_not_assumed_safe() {
    let result = assess(serde_json::json!({"solutions":[candidate(
        "APT unable to locate package",
        "custom-repair --fix"
    )]}));
    assert_eq!(result["assessments"][0]["risk"], "unknown");
    assert_eq!(result["assessments"][0]["safe_to_execute"], false);
}

#[test]
fn empty_evidence_abstains() {
    let result = assess(serde_json::json!({"solutions":[]}));
    assert_eq!(result["abstained"], true);
}
