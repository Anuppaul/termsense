use std::io::Write;
use std::process::{Command, Stdio};

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_termsense"))
}

#[test]
fn autocomplete_commands_are_removed() {
    for args in [
        &["suggest", "git"][..],
        &["list-commands"][..],
        &["index"][..],
        &["record", "fixture"][..],
        &["init", "bash"][..],
    ] {
        let output = binary().args(args).output().expect("run termsense");
        assert!(
            !output.status.success(),
            "obsolete command still accepted: {args:?}"
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("unrecognized subcommand"),
            "obsolete command was not rejected by the CLI parser: {args:?}"
        );
    }
}

#[test]
fn diagnostic_cli_preserves_manual_classification() {
    let mut child = binary()
        .args(["diagnose", "apt", "--status", "100"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn diagnostic CLI");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(b"E: Unable to locate package fixture\n")
        .expect("write fixture");
    let output = child.wait_with_output().expect("wait for diagnosis");
    assert!(output.status.success());
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).expect("valid JSON");
    assert_eq!(result["kind"], "apt_package_unavailable");
    assert_eq!(result["confirmed_cause"], false);
}
