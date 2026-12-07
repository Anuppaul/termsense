use std::process::Command;

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(args)
        .output()
        .expect("run research")
}

#[test]
fn live_solutions_requires_approval() {
    let output = run(&[
        "research",
        "--provider",
        "ask-ubuntu",
        "--query",
        "apt unable to locate package",
        "--solutions",
    ]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--approve"));
}

#[test]
fn solution_preview_declares_bounded_followup_without_network() {
    let output = run(&[
        "research",
        "--provider",
        "ask-ubuntu",
        "--query",
        "apt unable to locate package",
        "--approve",
        "--solutions",
        "--dry-run",
    ]);
    assert!(output.status.success());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(value["network_used"], false);
    assert_eq!(value["solutions_requested"], true);
    assert_eq!(value["max_requests"], 3);
    assert_eq!(value["deadline_seconds"], 15);
}

#[test]
fn github_solution_mode_is_explicitly_unsupported() {
    let output = run(&[
        "research",
        "--provider",
        "github",
        "--query",
        "curl DNS",
        "--approve",
        "--solutions",
        "--dry-run",
    ]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Stack Exchange"));
}

#[test]
#[ignore = "explicit public API access required"]
fn live_solution_discovery_links_real_answers() {
    let output = run(&[
        "research",
        "--provider",
        "ask-ubuntu",
        "--query",
        "unable to locate package",
        "--approve",
        "--solutions",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(value["network_used"], true);
    assert_eq!(value["confirmed_cause"], false);
    assert!(value["requests_made"].as_u64().expect("request count") <= 3);
    let solutions = value["solutions"].as_array().expect("solutions");
    assert!(
        !solutions.is_empty(),
        "expected answer evidence for this public query"
    );
    for answer in solutions {
        assert!(answer["question_id"].as_u64().is_some());
        assert!(answer["answer_id"].as_u64().is_some());
        assert!(answer["url"]
            .as_str()
            .expect("URL")
            .starts_with("https://askubuntu.com/a/"));
    }
}
