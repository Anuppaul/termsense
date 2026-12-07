use std::io::Write;
use std::process::{Command, Stdio};

fn analyze(program: &str, status: &str, text: &str, options: &[&str]) -> serde_json::Value {
    invoke("analyze", program, status, text, options)
}

fn invoke(
    command: &str,
    program: &str,
    status: &str,
    text: &str,
    options: &[&str],
) -> serde_json::Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args([command, program, "--status", status])
        .args(options)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn analyze");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(text.as_bytes())
        .expect("write fixture");
    let output = child.wait_with_output().expect("report");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("structured report")
}

#[test]
fn report_has_versioned_evidence_and_no_implicit_local_context() {
    let report = analyze(
        "python3",
        "1",
        "ModuleNotFoundError: No module named 'fixture'",
        &[],
    );
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["outcome"], "possible_issue");
    assert_eq!(report["selected_issue"], "python.module_missing");
    assert_eq!(report["local_context_requested"], false);
    assert_eq!(report["observations"], serde_json::json!([]));
    assert_eq!(report["confirmed_cause"], false);
    assert_eq!(report["repair_executed"], false);
    assert_eq!(report["network_used"], false);
    assert_eq!(report["neural_inference_used"], false);
    assert!(report["diagnostic_commands"][0]
        .as_str()
        .unwrap()
        .contains("find_spec('fixture')"));
}

#[test]
fn conflicting_report_preserves_candidates_but_has_no_plan() {
    let report = analyze(
        "cat",
        "1",
        "Permission denied\nNo space left on device",
        &[],
    );
    assert_eq!(report["outcome"], "conflicting_evidence");
    assert!(report["selected_issue"].is_null());
    assert!(report["hypotheses"].as_array().unwrap().len() >= 2);
    assert_eq!(report["diagnostic_commands"], serde_json::json!([]));
}

#[test]
fn report_does_not_echo_raw_error_or_executable_path() {
    let report = analyze(
        "/private/secret/cat",
        "1",
        "Permission denied: private-token-91ab",
        &[],
    );
    let serialized = report.to_string();
    assert!(!serialized.contains("/private/secret"));
    assert!(!serialized.contains("private-token-91ab"));
}

#[test]
fn incomplete_report_never_recommends_actions() {
    let report = analyze("cat", "1", "Permission denied", &["--incomplete"]);
    assert_eq!(report["outcome"], "incomplete");
    assert_eq!(report["hypotheses"], serde_json::json!([]));
    assert_eq!(report["diagnostic_commands"], serde_json::json!([]));
}

#[test]
fn local_context_is_explicit() {
    let report = analyze(
        "python3",
        "1",
        "ModuleNotFoundError: No module named 'fixture'",
        &["--local-context"],
    );
    assert_eq!(report["local_context_requested"], true);
    assert!(!report["observations"].as_array().unwrap().is_empty());
}

#[test]
fn storage_failure_checks_blocks_and_inodes_before_rechecking_the_symptom() {
    let report = analyze("cp", "1", "No space left on device", &[]);
    let steps = report["diagnostic_steps"].as_array().unwrap();
    assert_eq!(steps.len(), 3);
    assert_eq!(steps[0]["command"], "df -h .");
    assert_eq!(steps[1]["command"], "df -i .");
    assert!(steps[1]["interpretation"]
        .as_str()
        .unwrap()
        .contains("inodes"));
    assert_eq!(steps[2]["stage"], "verify");
    assert!(steps[2]["command"].is_null());
    assert_eq!(report["diagnostic_commands"][0], "df -h . && df -i .");
    assert_eq!(report["confirmed_cause"], false);
}

#[test]
fn python_checks_the_interpreter_before_looking_up_the_top_level_import() {
    let report = analyze(
        "python3",
        "1",
        "ModuleNotFoundError: No module named 'fixture.child'",
        &[],
    );
    let steps = report["diagnostic_steps"].as_array().unwrap();
    assert_eq!(steps[0]["stage"], "identify_environment");
    assert!(steps[0]["command"]
        .as_str()
        .unwrap()
        .starts_with("python3 "));
    assert!(steps[1]["command"]
        .as_str()
        .unwrap()
        .contains("find_spec('fixture')"));
    assert!(!steps[1]["command"]
        .as_str()
        .unwrap()
        .contains("fixture.child"));
    assert_eq!(steps.last().unwrap()["stage"], "verify");
}

#[test]
fn investigation_requires_a_unique_usable_symptom() {
    for (status, text, options) in [
        ("0", "No space left on device", &[][..]),
        ("1", "No space left on device", &["--incomplete"][..]),
        ("130", "No space left on device", &[][..]),
        ("1", "Permission denied\nNo space left on device", &[][..]),
        ("1", "Unrecognized application error", &[][..]),
    ] {
        let report = analyze("cp", status, text, options);
        assert_eq!(report["diagnostic_steps"], serde_json::json!([]));
    }
}

#[test]
fn simultaneous_symptoms_retain_their_asserted_line_locations() {
    let report = analyze(
        "git",
        "1",
        "Note: no space left on device\nfatal: authentication failed\nPermission denied: private-fixture\n\nNo space left on device\nread-only file system\nConnection refused\nPermission denied",
        &[],
    );
    assert_eq!(report["outcome"], "conflicting_evidence");
    assert!(report["selected_issue"].is_null());
    let candidates = report["hypotheses"].as_array().unwrap();
    assert_eq!(candidates.len(), 5);
    for (id, lines) in [
        ("git.authentication_failure", &[2][..]),
        ("system.permission_denied", &[3, 8][..]),
        ("storage.allocation_failed", &[5][..]),
        ("filesystem.read_only", &[6][..]),
        ("network.connection_refused", &[7][..]),
    ] {
        let candidate = candidates.iter().find(|c| c["id"] == id).unwrap();
        assert_eq!(candidate["evidence_lines"], serde_json::json!(lines));
    }
    assert!(!report.to_string().contains("private-fixture"));
    assert_eq!(report["diagnostic_steps"], serde_json::json!([]));
}

#[test]
fn program_scoped_evidence_ranks_ahead_of_repeated_generic_failures() {
    let report = analyze(
        "git",
        "1",
        "Permission denied\nPermission denied\nCould not resolve host\nfatal: authentication failed",
        &[],
    );
    let candidates = report["hypotheses"].as_array().unwrap();
    let ranked: Vec<_> = candidates
        .iter()
        .map(|candidate| candidate["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ranked,
        [
            "git.authentication_failure",
            "network.dns_resolution",
            "system.permission_denied",
        ]
    );
    assert_eq!(candidates[0]["evidence_scope"], "terminal_signature");
    assert_eq!(candidates[1]["evidence_scope"], "program_scoped_pattern");
    assert_eq!(candidates[2]["evidence_scope"], "generic_pattern");
    assert!(report["selected_issue"].is_null());
    assert_eq!(report["confirmed_cause"], false);
}

#[test]
fn path_investigation_changes_its_next_check_with_local_evidence() {
    let directory =
        std::env::temp_dir().join(format!("termsense-reasoning-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let target = directory.join("input.txt");
    let inspect = || {
        invoke(
            "investigate",
            "cat",
            "1",
            "cat: input.txt: No such file or directory",
            &["--", target.to_str().unwrap()],
        )
    };
    let missing = inspect();
    std::fs::write(&target, "test").unwrap();
    let exists = inspect();
    std::fs::remove_dir_all(&directory).unwrap();

    assert_eq!(
        missing["diagnosis"]["diagnostic_steps"][0]["stage"],
        "check_directory_entry"
    );
    assert_eq!(
        exists["diagnosis"]["diagnostic_steps"][0]["stage"],
        "compare_failure_context"
    );
    assert!(exists["diagnosis"]["diagnostic_steps"][0]["command"].is_null());
    assert_eq!(exists["diagnosis"]["confirmed_cause"], false);
    assert_eq!(exists["subprocesses_executed"], false);
}

#[test]
fn unknown_public_tool_error_gets_a_fixed_offline_research_preview() {
    let report = invoke(
        "troubleshoot",
        "/private/team/bin/git",
        "1",
        "fatal: unexpected error in shadow-fixture repo token=secret-fixture",
        &[],
    );
    assert_eq!(report["diagnosis"]["outcome"], "unknown");
    assert_eq!(
        report["research_query"],
        "git fatal error troubleshooting Linux"
    );
    assert_eq!(report["research_status"], "approval_required");
    assert_eq!(report["network_attempted"], false);
    assert!(!report.to_string().contains("secret-fixture"));
    assert!(!report.to_string().contains("/private/team"));
    for (program, status, text) in [
        ("private-tool", "1", "fatal: unexpected operation"),
        ("git", "0", "fatal: unexpected operation"),
        ("git", "1", "Note: fatal: unexpected operation"),
        (
            "git",
            "1",
            "fatal: not a git repository\nfatal: authentication failed",
        ),
    ] {
        let withheld = invoke("troubleshoot", program, status, text, &[]);
        assert!(withheld["research_query"].is_null());
    }
}
