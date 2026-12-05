use std::io::Write;
use std::process::{Command, Stdio};

fn interpret(program: &str, status: &str, stderr: &str, flags: &[&str]) -> serde_json::Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["interpret", program, "--status", status])
        .args(flags)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stderr.as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}

#[test]
fn compiler_code_is_line_bound_without_requiring_exact_message() {
    let report = interpret(
        "rustc",
        "1",
        "warning: old example\nerror[E0597]: value lifetime ended early",
        &[],
    );
    assert_eq!(report["diagnostic"], "rust.borrow_conflict");
    assert_eq!(report["observations"][0]["line"], 2);
    assert_eq!(report["observations"][0]["identifier"], "E0597");
    assert_eq!(report["cause_confirmed"], false);
    assert_eq!(report["repair_executed"], false);
    assert_eq!(report["production_override"], false);
    assert_eq!(report["neural_inference_used"], false);
}

#[test]
fn traceback_code_lines_and_chain_context_do_not_confirm_a_cause() {
    let trace = "Traceback (most recent call last):\n  File \"runner.py\", line 3\n    # TypeError: displayed source\nModuleNotFoundError: No module named 'private_module'";
    let report = interpret("python3", "1", trace, &[]);
    assert_eq!(report["diagnostic"], "python.module_missing");
    assert_eq!(report["observations"][0]["line"], 4);
    assert!(report["possible_causes"].as_array().unwrap().len() >= 3);
    assert!(!report.to_string().contains("private_module"));

    let chain = format!("{trace}\n\nDuring handling of the above exception, another exception occurred:\n\nTraceback (most recent call last):\n  File \"runner.py\", line 8\nRuntimeError: command wrapper failed");
    let report = interpret("python3", "1", &chain, &[]);
    assert!(report["diagnostic"].is_null());
    assert_eq!(report["reason"], "exception_chain_requires_context");
}

#[test]
fn narrower_scope_and_status_reject_spoofed_or_ambiguous_input() {
    for (program, status, stderr, flags) in [
        ("git", "1", "error[E0597]: lifetime", &[][..]),
        (
            "curl",
            "6",
            "curl: (22) HTTP response was rejected",
            &[][..],
        ),
        ("curl", "7", "curl: (7) Couldn't connect to server", &[][..]),
        (
            "rustc",
            "1",
            "example:\n```text\nerror[E0597]: borrowed value\n```",
            &[][..],
        ),
        (
            "rustc",
            "1",
            "error[E0597]: borrowed value",
            &["--incomplete"][..],
        ),
        (
            "rustc",
            "1",
            "error[E0597]: borrowed value\nerror[E0308]: wrong type",
            &[][..],
        ),
        ("python3", "1", "    TypeError: displayed source", &[][..]),
    ] {
        let report = interpret(program, status, stderr, flags);
        assert!(report["diagnostic"].is_null(), "{program}: {report}");
    }
}

#[test]
fn unknown_structured_error_suppresses_lexical_promotion() {
    let report = interpret(
        "python3",
        "1",
        "RuntimeError: previous TypeError: unsupported operand",
        &[],
    );
    assert!(report["diagnostic"].is_null());
    assert_eq!(report["observations"][0]["identifier"], "RuntimeError");
}

#[test]
fn supported_git_and_wget_formats_use_structured_assertions() {
    let git = interpret(
        "git",
        "128",
        "fatal: Not a valid object name refs/heads/other",
        &[],
    );
    assert_eq!(git["diagnostic"], "git.reference_missing");
    assert_eq!(git["supporting_lines"][0], 1);
    let wget = interpret(
        "wget",
        "8",
        "HTTP request sent, awaiting response... 404 Not Found\nERROR 404: Not Found.",
        &[],
    );
    assert_eq!(wget["diagnostic"], "network.http_error");
    assert_eq!(wget["observations"][0]["identifier"], "404");
}

#[test]
fn reviewed_local_state_and_optional_models_are_explicit() {
    let invalid = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["interpret", "python3", "--status", "1", "--embedded"])
        .output()
        .unwrap();
    assert!(!invalid.status.success());
    let report = interpret(
        "/usr/bin/python3.11",
        "1",
        "ModuleNotFoundError: No module named 'not-found'",
        &["--arg=-I"],
    );
    assert_eq!(report["diagnostic"], "python.module_missing");
    assert_eq!(report["argument_context"], "isolated_interpreter_requested");
    assert!(report["reviewed_references"].as_array().unwrap().is_empty());
    assert_eq!(report["subprocesses_executed"], false);
    assert_eq!(report["network_used"], false);
}
