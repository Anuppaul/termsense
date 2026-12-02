use std::io::Write;
use std::process::{Command, Stdio};

fn run(program: &str, text: &str) -> serde_json::Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["draft-retrieve", program, "--status", "1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn draft retrieval");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(text.as_bytes())
        .expect("write fixture");
    let output = child.wait_with_output().expect("draft report");
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).expect("report JSON")
}

#[test]
fn expanded_candidates_are_unreviewed_and_not_production_eligible() {
    let report = run("cargo", "error[E0308]: mismatched types");
    assert_eq!(report["outcome"], "draft_candidate");
    assert_eq!(report["candidates"][0]["id"], "rust.type_mismatch");
    assert_eq!(report["candidates"][0]["review_state"], "draft");
    assert_eq!(report["production_eligible"], false);
    assert_eq!(report["confirmed_cause"], false);
    assert_eq!(report["network_used"], false);
    assert_eq!(report["repair_executed"], false);
}

#[test]
fn conflicting_drafts_remain_unselected() {
    let report = run(
        "git",
        "fatal: authentication failed\nfatal: not a git repository",
    );
    assert_eq!(report["outcome"], "conflicting_draft_candidates");
    assert_eq!(report["candidate_count"], 2);
    assert!(report.get("selected_issue").is_none());
}

#[test]
fn negative_mentions_and_foreign_programs_abstain() {
    for (program, text) in [
        ("git", "Note: authentication failed is an example"),
        ("git", "not experiencing authentication failed"),
        ("cat", "error[E0308]: mismatched types"),
        ("git", "fatal: not authentication failed"),
    ] {
        assert_eq!(
            run(program, text)["candidate_count"],
            0,
            "{program}: {text}"
        );
    }
}

#[test]
fn private_input_is_not_echoed() {
    let report = run("git", "fatal: authentication failed for private-token-91ab");
    assert!(!report.to_string().contains("private-token-91ab"));
}

#[test]
fn production_analyze_does_not_use_draft_only_candidates() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["analyze", "cargo", "--status", "1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"error[E0308]: mismatched types")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["outcome"], "unknown");
    assert!(report["selected_issue"].is_null());
}
