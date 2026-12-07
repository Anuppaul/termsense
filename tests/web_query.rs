use std::io::Write;
use std::process::{Command, Stdio};

fn preview(program: &str, input: &str) -> serde_json::Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["research-preview", program])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn preview");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input.as_bytes())
        .expect("write fixture");
    let output = child.wait_with_output().expect("wait for preview");
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).expect("valid JSON")
}

#[test]
fn preview_uses_public_error_concepts_only() {
    let result = preview("curl", "Could not resolve host: private-fixture.invalid");
    assert_eq!(result["query"], "curl could not resolve host");
    assert!(!result.to_string().contains("private-fixture"));
}

#[test]
fn preview_requires_explicit_approval_without_network() {
    let result = preview("apt", "Unable to locate package secret-fixture");
    assert_eq!(result["requires_approval"], true);
    assert_eq!(result["network_used"], false);
    assert_eq!(result["query"], "apt unable to locate package");
    assert!(!result.to_string().contains("secret-fixture"));
}

#[test]
fn preview_excludes_private_executable_path_and_tokens() {
    let result = preview(
        "/home/private-user/bin/git",
        "fatal: has no upstream branch token=private-token",
    );
    assert_eq!(result["query"], "git no upstream branch");
    let serialized = result.to_string();
    assert!(!serialized.contains("private-user"));
    assert!(!serialized.contains("private-token"));
}

#[test]
fn preview_rejects_unknown_error() {
    let result = preview("custom", "secret-fixture unexpected failure");
    assert!(result["query"].is_null());
    assert_eq!(result["network_used"], false);
}

#[test]
fn preview_rejects_unrelated_program() {
    let result = preview("echo", "Unable to locate package private-fixture");
    assert!(result["query"].is_null());
}

#[test]
fn preview_abstains_on_conflicting_signatures() {
    let result = preview("curl", "Could not resolve host; Connection refused");
    assert!(result["query"].is_null());
}
