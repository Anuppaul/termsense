use std::io::Write;
use std::process::{Command, Stdio};

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_termsense"))
}

fn fixture(input: &str) -> serde_json::Value {
    let mut child = binary()
        .args(["system-context", "--os-release-stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn context");
    let _ = child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input.as_bytes());
    let output = child.wait_with_output().expect("wait");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("JSON")
}

#[test]
fn ubuntu_context_is_parsed_without_shell_execution() {
    let value = fixture("ID=ubuntu\nVERSION_ID=\"26.04\"\nID_LIKE=debian\n");
    assert_eq!(value["os"], "ubuntu");
    assert_eq!(value["os_version"], "26.04");
    assert_eq!(value["package_manager_family"], "apt");
    assert_eq!(value["network_used"], false);
    assert_eq!(value["source"], "fixture");
}

#[test]
fn rolling_distribution_does_not_invent_version() {
    let value = fixture("ID=arch\n");
    assert_eq!(value["os"], "arch");
    assert!(value["os_version"].is_null());
    assert_eq!(value["package_manager_family"], "pacman");
}

#[test]
fn derived_distribution_uses_family_hint() {
    let value = fixture("ID=exampleos\nID_LIKE=\"fedora rhel\"\nVERSION_ID=10\n");
    assert_eq!(value["os"], "exampleos");
    assert_eq!(value["package_manager_family"], "dnf");
}

#[test]
fn unknown_distribution_does_not_invent_package_manager() {
    let value = fixture("ID=exampleos\nVERSION_ID=1\n");
    assert!(value["package_manager_family"].is_null());
}

#[test]
fn duplicate_conflicting_identity_abstains() {
    let value = fixture("ID=ubuntu\nID=fedora\nVERSION_ID=26.04\n");
    assert!(value["os"].is_null());
    assert!(value["package_manager_family"].is_null());
}

#[test]
fn shell_syntax_is_not_evaluated_or_echoed() {
    let value = fixture("ID=$(touch /tmp/termsense-invalid-fixture)\nVERSION_ID=1\n");
    assert!(value["os"].is_null());
    assert!(!value.to_string().contains("touch"));
}

#[test]
fn irrelevant_private_fields_are_not_exported() {
    let value = fixture(
        "ID=ubuntu\nVERSION_ID=26.04\nSECRET_TOKEN=private-fixture\nHOME=/home/private-fixture\n",
    );
    assert!(!value.to_string().contains("private-fixture"));
}

#[test]
fn native_context_is_local_and_bounded() {
    let output = binary().arg("system-context").output().expect("context");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(value["network_used"], false);
    assert_eq!(value["architecture"], std::env::consts::ARCH);
    assert_eq!(value["source"], "local");
    assert!(value["kernel_release"].is_string() || value["kernel_release"].is_null());
    assert!(output.stdout.len() < 4096);
}

#[test]
fn fixture_does_not_mix_in_host_kernel_or_architecture() {
    let value = fixture("ID=ubuntu\nVERSION_ID=26.04\n");
    assert!(value["architecture"].is_null());
    assert!(value["kernel_release"].is_null());
}

#[test]
fn oversized_os_release_is_rejected() {
    let mut child = binary()
        .args(["system-context", "--os-release-stdin"])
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
