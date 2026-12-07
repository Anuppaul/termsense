use std::io::Write;
use std::process::{Command, Stdio};

fn environment(input: serde_json::Value) -> serde_json::Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["runtime-context", "--fixture-stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn runtime inspection");
    let _ = child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input.to_string().as_bytes());
    let output = child.wait_with_output().expect("wait");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(value["network_used"], false);
    assert_eq!(value["executed"], false);
    assert_eq!(value["source"], "fixture");
    value
}

#[test]
fn wsl_kernel_marker_is_detected() {
    let value = environment(serde_json::json!({
        "kernel_release": "5.15.167.4-microsoft-standard-WSL2"
    }));
    assert_eq!(value["wsl"], "detected");
}

#[test]
fn ordinary_kernel_does_not_prove_native_environment() {
    let value = environment(serde_json::json!({
        "kernel_release": "7.0.0-44-generic"
    }));
    assert_eq!(value["wsl"], "not_detected");
    assert_eq!(value["container"], "unknown");
}

#[test]
fn docker_marker_is_detected() {
    let value = environment(serde_json::json!({"docker_marker": true}));
    assert_eq!(value["container"], "detected");
    assert_eq!(value["container_kind"], "docker");
}

#[test]
fn podman_marker_is_detected() {
    let value = environment(serde_json::json!({"container_marker": "podman"}));
    assert_eq!(value["container"], "detected");
    assert_eq!(value["container_kind"], "podman");
}

#[test]
fn conflicting_container_markers_do_not_invent_a_kind() {
    let value = environment(serde_json::json!({
        "docker_marker": true,
        "container_marker": "podman"
    }));
    assert_eq!(value["container"], "detected");
    assert!(value["container_kind"].is_null());
}

#[test]
fn wsl_and_container_can_coexist() {
    let value = environment(serde_json::json!({
        "kernel_release": "5.15.167.4-microsoft-standard-WSL2",
        "docker_marker": true
    }));
    assert_eq!(value["wsl"], "detected");
    assert_eq!(value["container"], "detected");
}

#[test]
fn raw_metadata_is_never_exported() {
    let value = environment(serde_json::json!({
        "kernel_release": "private-fixture-secret",
        "container_marker": "private-fixture-secret",
        "private_path": "/home/private-fixture-secret"
    }));
    assert!(!value.to_string().contains("private-fixture-secret"));
}

#[test]
fn absent_metadata_remains_unknown() {
    let value = environment(serde_json::json!({}));
    assert_eq!(value["wsl"], "unknown");
    assert_eq!(value["container"], "unknown");
}

#[test]
fn local_runtime_inspection_requires_no_executable() {
    let output = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .arg("runtime-context")
        .env("PATH", "/nonexistent")
        .output()
        .expect("local runtime context");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(value["source"], "local");
    assert_eq!(value["network_used"], false);
    assert_eq!(value["executed"], false);
    assert!(output.stdout.len() < 4096);
}

#[test]
fn oversized_fixture_is_rejected() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["runtime-context", "--fixture-stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    let _ = child
        .stdin
        .take()
        .expect("stdin")
        .write_all(&vec![b'x'; 65537]);
    let output = child.wait_with_output().expect("wait");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("64 KiB"));
}
