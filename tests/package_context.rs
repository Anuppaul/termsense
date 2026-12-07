use std::io::Write;
use std::process::{Command, Stdio};

fn fixture(package: &str, input: &str) -> serde_json::Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["package-context", package, "--dpkg-status-stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn package context");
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
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(value["network_used"], false);
    assert_eq!(value["executed"], false);
    value
}

#[test]
fn installed_package_version_is_preserved_exactly() {
    let value = fixture("git", "Package: git\nStatus: install ok installed\nArchitecture: amd64\nVersion: 1:2.50.1-1ubuntu2\n\n");
    assert_eq!(value["state"], "installed");
    assert_eq!(value["version"], "1:2.50.1-1ubuntu2");
    assert_eq!(value["source"], "fixture");
}

#[test]
fn residual_configuration_is_not_an_installed_package() {
    let value = fixture(
        "git",
        "Package: git\nStatus: deinstall ok config-files\nVersion: 2.50.1\n\n",
    );
    assert_ne!(value["state"], "installed");
    assert!(value["version"].is_null());
}

#[test]
fn unpacked_package_is_not_fully_installed() {
    let value = fixture(
        "git",
        "Package: git\nStatus: install ok unpacked\nVersion: 2.50.1\n\n",
    );
    assert_ne!(value["state"], "installed");
    assert!(value["version"].is_null());
}

#[test]
fn package_matching_is_exact() {
    let value = fixture(
        "git",
        "Package: git-man\nStatus: install ok installed\nVersion: 2.50.1\n\n",
    );
    assert_eq!(value["state"], "not_found");
    assert!(value["version"].is_null());
}

#[test]
fn conflicting_multiarch_versions_abstain() {
    let value = fixture("libexample", "Package: libexample\nStatus: install ok installed\nArchitecture: amd64\nVersion: 1.0\n\nPackage: libexample\nStatus: install ok installed\nArchitecture: arm64\nVersion: 2.0\n\n");
    assert_eq!(value["state"], "ambiguous");
    assert!(value["version"].is_null());
}

#[test]
fn identical_multiarch_versions_are_not_ambiguous() {
    let value = fixture("libexample", "Package: libexample\nStatus: install ok installed\nArchitecture: amd64\nVersion: 1.0\n\nPackage: libexample\nStatus: install ok installed\nArchitecture: arm64\nVersion: 1.0\n\n");
    assert_eq!(value["state"], "installed");
    assert_eq!(value["version"], "1.0");
}

#[test]
fn conflicting_duplicate_fields_do_not_confirm_installation() {
    let value = fixture(
        "git",
        "Package: git\nStatus: install ok installed\nVersion: 1.0\nVersion: 2.0\n\n",
    );
    assert_ne!(value["state"], "installed");
    assert!(value["version"].is_null());
}

#[test]
fn package_description_cannot_inject_metadata() {
    let value = fixture("git", "Package: git\nStatus: deinstall ok config-files\nDescription: sample\n Status: install ok installed\n Version: 99.0\n\n");
    assert_ne!(value["state"], "installed");
    assert!(value["version"].is_null());
}

#[test]
fn private_fields_are_not_exported() {
    let value = fixture("git", "Package: git\nStatus: install ok installed\nVersion: 2.50.1\nDescription: private-fixture-secret\nMaintainer: private-fixture-email\n\n");
    assert!(!value.to_string().contains("private-fixture"));
}

#[test]
fn malformed_version_is_not_exported() {
    let value = fixture(
        "git",
        "Package: git\nStatus: install ok installed\nVersion: $(touch /tmp/private-fixture)\n\n",
    );
    assert_ne!(value["state"], "installed");
    assert!(value["version"].is_null());
    assert!(!value.to_string().contains("touch"));
}

#[test]
fn local_package_inspection_never_launches_a_program() {
    let output = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["package-context", "git"])
        .env("PATH", "/nonexistent")
        .output()
        .expect("inspect local metadata");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(value["source"], "local");
    assert_eq!(value["executed"], false);
    assert_eq!(value["network_used"], false);
}
