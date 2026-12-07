use std::io::Write;
use std::process::{Command, Stdio};

fn retrieve(program: &str, input: &str) -> serde_json::Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["retrieve", program])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn retrieval");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input.as_bytes())
        .expect("write fixture");
    let output = child.wait_with_output().expect("wait");
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).expect("valid JSON")
}

#[test]
fn lexical_retrieval_handles_dns_error() {
    let result = retrieve("curl", "Could not resolve host: fixture.invalid");
    assert_eq!(result["candidates"][0]["id"], "network.dns_resolution");
    assert_eq!(result["confirmed_cause"], false);
}

#[test]
fn lexical_retrieval_handles_python_import_error() {
    let result = retrieve("python3", "ModuleNotFoundError: No module named 'fixture'");
    assert_eq!(result["candidates"][0]["id"], "python.module_missing");
}

#[test]
fn unrelated_program_cannot_match_apt_specific_entry() {
    let result = retrieve("echo", "Unable to locate package fixture");
    assert_eq!(result["candidates"], serde_json::json!([]));
}

#[test]
fn unrelated_text_abstains() {
    let result = retrieve("custom", "zebra quantum banana");
    assert_eq!(result["candidates"], serde_json::json!([]));
}

#[test]
fn retrieval_does_not_echo_sensitive_input() {
    let result = retrieve("curl", "Could not resolve host: secret-987.invalid");
    assert!(!result.to_string().contains("secret-987"));
}

#[test]
fn retrieval_is_deterministic() {
    let input = "Permission denied; No space left on device";
    assert_eq!(retrieve("custom", input), retrieve("custom", input));
}
