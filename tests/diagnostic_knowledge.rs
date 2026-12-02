use std::io::Write;
use std::process::{Command, Stdio};

fn diagnose(program: &str, status: &str, input: &str, incomplete: bool) -> serde_json::Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_termsense"));
    command.args(["diagnose", program, "--status", status]);
    if incomplete {
        command.arg("--incomplete");
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn diagnostic CLI");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input.as_bytes())
        .expect("write fixture");
    let output = child.wait_with_output().expect("wait for diagnosis");
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).expect("valid JSON")
}

#[test]
fn known_symptom_has_versioned_knowledge() {
    let result = diagnose("apt", "100", "E: Unable to locate package fixture", false);
    assert_eq!(result["kind"], "apt_package_unavailable");
    assert_eq!(result["knowledge"][0]["id"], "apt.package_unavailable");
    assert_eq!(result["knowledge"][0]["version"], 1);
    assert_eq!(result["confirmed_cause"], false);
    assert!(result["knowledge"][0]["hypotheses"]
        .as_array()
        .is_some_and(|v| !v.is_empty()));
}

#[test]
fn incomplete_capture_abstains() {
    let result = diagnose("apt", "100", "E: Unable to locate package fixture", true);
    assert_eq!(result["kind"], "unknown");
    assert_eq!(result["confirmed_cause"], false);
    assert_eq!(result["knowledge"], serde_json::json!([]));
}

#[test]
fn unknown_error_has_no_invented_knowledge() {
    let result = diagnose("custom", "1", "unclassified failure", false);
    assert_eq!(result["knowledge"], serde_json::json!([]));
}

#[test]
fn conflicting_signatures_have_no_ranked_repair() {
    let result = diagnose(
        "custom",
        "1",
        "Permission denied\nNo space left on device",
        false,
    );
    assert_eq!(result["kind"], "unknown");
    assert_eq!(result["knowledge"], serde_json::json!([]));
}

#[test]
fn expected_nonmatch_has_no_repair_knowledge() {
    let result = diagnose("grep", "1", "", false);
    assert_eq!(result["kind"], "expected_non_match");
    assert_eq!(result["knowledge"], serde_json::json!([]));
}

#[test]
fn raw_output_is_not_echoed_in_knowledge() {
    let result = diagnose(
        "apt",
        "100",
        "E: Unable to locate package secret-fixture-987",
        false,
    );
    assert!(!result.to_string().contains("secret-fixture-987"));
}
