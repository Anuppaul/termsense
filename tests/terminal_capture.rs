//! Contract tests for opt-in command capture. No shell hook or install required.
use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_termsense"))
        .arg("run")
        .arg("--")
        .args(args)
        .output()
        .expect("launch TermSense")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn successful_command_preserves_output_and_stays_quiet() {
    let output = run(&["/bin/bash", "-c", "printf 'hello'; printf 'Permission denied\\n' >&2"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"hello");
    assert_eq!(output.stderr, b"Permission denied\n");
}

#[test]
fn argument_is_not_reinterpreted_by_a_shell() {
    let value = "space ; $(printf injected) && *";
    let output = run(&["/usr/bin/printf", "%s", value]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, value.as_bytes());
    assert!(output.stderr.is_empty());
}

#[test]
fn failure_preserves_status_and_displays_possible_diagnosis() {
    let output = run(&["/bin/bash", "-c", "printf 'Permission denied\\n' >&2; exit 42"]);
    assert_eq!(output.status.code(), Some(42));
    assert!(output.stdout.is_empty());
    let text = stderr(&output);
    assert!(text.starts_with("Permission denied\n"));
    assert_eq!(text.matches("Permission denied").count(), 1);
    assert!(text.contains("TermSense:"));
    assert!(text.contains("system.permission_denied"));
    assert!(text.contains("not confirmed"));
}

#[test]
fn missing_path_uses_existing_knowledge_retrieval() {
    let output = run(&["/bin/cat", "/proc/self/termsense-fixture-missing-91ab"]);
    assert_eq!(output.status.code(), Some(1));
    let text = stderr(&output);
    assert!(text.contains("TermSense:"));
    assert!(text.contains("filesystem.path_missing"));
    assert!(text.contains("not confirmed"));
}

#[test]
fn expected_grep_nonmatch_is_quiet() {
    let output = run(&["/bin/grep", "missing", "/dev/null"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
}

#[test]
fn unknown_failure_does_not_invent_a_cause() {
    let output = run(&["/bin/bash", "-c", "printf 'unclassified fixture failure\\n' >&2; exit 7"]);
    assert_eq!(output.status.code(), Some(7));
    let text = stderr(&output);
    assert!(text.starts_with("unclassified fixture failure\n"));
    assert!(text.contains("TermSense:"));
    assert!(text.contains("insufficient evidence"));
}

#[test]
fn oversized_stderr_is_forwarded_but_not_classified() {
    let output = run(&["/bin/bash", "-c", "printf 'Permission denied\\n%065537d\\n' 0 >&2; exit 1"]);
    assert_eq!(output.status.code(), Some(1));
    let text = stderr(&output);
    assert!(text.starts_with("Permission denied\n"));
    assert!(text.len() > 65536);
    assert!(text.contains("incomplete"));
    assert!(!text.contains("system.permission_denied"));
}

#[test]
fn missing_executable_reports_shell_compatible_status() {
    let output = run(&["/proc/self/termsense-executable-missing-91ab"]);
    assert_eq!(output.status.code(), Some(127));
    assert!(stderr(&output).contains("TermSense:"));
}


#[test]
fn forced_color_is_limited_to_termsense_output() {
    let output = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .env("TERMSENSE_COLOR", "always")
        .args(["run", "--", "/bin/bash", "-c", "printf 'Permission denied\\n' >&2; exit 42"])
        .output()
        .expect("launch TermSense");
    assert_eq!(output.status.code(), Some(42));
    let text = stderr(&output);
    assert!(text.starts_with("Permission denied\n"));
    assert!(text.contains("\x1b[1;36mTermSense:"));
    assert!(text.contains("\x1b[36m  Check effective identity"));
    assert!(text.ends_with("\x1b[0m\n"));
}

#[test]
fn automatic_color_is_plain_when_stderr_is_piped() {
    let output = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .env("TERMSENSE_COLOR", "auto")
        .args(["run", "--", "/bin/cat", "/proc/self/termsense-fixture-missing-91ab"])
        .output()
        .expect("launch TermSense");
    assert_eq!(output.status.code(), Some(1));
    let text = stderr(&output);
    assert!(text.contains("TermSense:"));
    assert!(!text.contains('\x1b'));
}
