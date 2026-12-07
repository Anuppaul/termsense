use std::fs;
use std::io::Write;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "termsense-software-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).expect("create fixture directory");
        Self(path)
    }

    fn file(&self, name: &str, mode: u32, body: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, body).expect("write fixture");
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).expect("permissions");
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_termsense"))
}

fn inspect(program: &str, path: &Path) -> Output {
    binary()
        .args(["software-context", program])
        .env("PATH", path)
        .output()
        .expect("inspect software")
}

fn json(output: Output) -> serde_json::Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("JSON")
}

#[test]
fn executable_is_detected_without_running_it() {
    let fixture = Fixture::new();
    let marker = fixture.0.join("executed");
    fixture.file(
        "sample-tool",
        0o755,
        &format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    );
    let value = json(inspect("sample-tool", &fixture.0));
    assert_eq!(value["program"], "sample-tool");
    assert_eq!(value["resolution"], "executable_candidate");
    assert_eq!(value["executed"], false);
    assert_eq!(value["network_used"], false);
    assert!(value["version"].is_null());
    assert!(!marker.exists());
}

#[test]
fn missing_executable_abstains() {
    let fixture = Fixture::new();
    let value = json(inspect("missing-tool", &fixture.0));
    assert_eq!(value["resolution"], "not_found");
    assert_eq!(value["executed"], false);
    assert!(value["version"].is_null());
}

#[test]
fn non_executable_file_is_not_an_executable_candidate() {
    let fixture = Fixture::new();
    fixture.file("sample-tool", 0o644, "not executable");
    let value = json(inspect("sample-tool", &fixture.0));
    assert_ne!(value["resolution"], "executable_candidate");
}

#[test]
fn directory_is_not_an_executable_candidate() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.0.join("sample-tool")).expect("directory");
    let value = json(inspect("sample-tool", &fixture.0));
    assert_ne!(value["resolution"], "executable_candidate");
}

#[test]
fn broken_symlink_is_not_an_executable_candidate() {
    let fixture = Fixture::new();
    symlink(fixture.0.join("missing"), fixture.0.join("sample-tool")).expect("symlink");
    let value = json(inspect("sample-tool", &fixture.0));
    assert_ne!(value["resolution"], "executable_candidate");
}

#[test]
fn valid_symlink_is_detected_without_execution() {
    let fixture = Fixture::new();
    let target = fixture.file("target", 0o755, "#!/bin/sh\nexit 1\n");
    symlink(target, fixture.0.join("sample-tool")).expect("symlink");
    let value = json(inspect("sample-tool", &fixture.0));
    assert_eq!(value["resolution"], "executable_candidate");
    assert_eq!(value["executed"], false);
}

#[test]
fn relative_path_entries_are_not_trusted() {
    let fixture = Fixture::new();
    fixture.file("sample-tool", 0o755, "#!/bin/sh\nexit 0\n");
    let value = json(
        binary()
            .args(["software-context", "sample-tool"])
            .current_dir(&fixture.0)
            .env("PATH", ".:")
            .output()
            .expect("inspect"),
    );
    assert_ne!(value["resolution"], "executable_candidate");
}

#[test]
fn shell_expressions_are_rejected_as_program_names() {
    let fixture = Fixture::new();
    let output = inspect("sample-tool; echo unsafe", &fixture.0);
    assert!(!output.status.success());
}

#[test]
fn private_path_is_not_exported_by_default() {
    let fixture = Fixture::new();
    fixture.file("sample-tool", 0o755, "#!/bin/sh\nexit 0\n");
    let value = json(inspect("sample-tool", &fixture.0));
    assert!(!value
        .to_string()
        .contains(&fixture.0.to_string_lossy().to_string()));
}

#[test]
fn automatic_assessment_context_is_local() {
    let mut child = binary()
        .args([
            "research-assess",
            "--auto-context",
            "--query",
            "apt unable to locate package",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("assessment");
    let _ = child
        .stdin
        .take()
        .expect("stdin")
        .write_all(br#"{"solutions":[]}"#);
    let value = json(child.wait_with_output().expect("wait"));
    assert_eq!(value["context_source"], "local");
    assert_eq!(value["network_used"], false);
    assert_eq!(value["confirmed_cause"], false);
    assert_eq!(value["abstained"], true);
}

#[test]
fn automatic_and_explicit_context_cannot_be_mixed() {
    let output = binary()
        .args([
            "research-assess",
            "--auto-context",
            "--os",
            "ubuntu",
            "--os-version",
            "26.04",
            "--query",
            "apt error",
        ])
        .stdin(Stdio::null())
        .output()
        .expect("assessment");
    assert!(!output.status.success());
}
