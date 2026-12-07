use std::process::Command;

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_termsense"))
}

#[test]
fn status_advertises_live_https_capability() {
    let output = binary().arg("status").output().expect("status");
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("web research: live HTTPS (opt-in)"));
}

#[test]
fn stack_exchange_request_includes_evidence_body_filter() {
    let output = binary()
        .args([
            "research",
            "--provider",
            "ask-ubuntu",
            "--query",
            "apt unable to locate package",
            "--approve",
            "--dry-run",
        ])
        .output()
        .expect("request preview");
    assert!(output.status.success());
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    let url = result["url"].as_str().expect("URL");
    assert!(url.contains("filter=withbody"));
    assert_eq!(result["network_used"], false);
}

#[test]
#[ignore = "requires explicit network access to the public GitHub API"]
fn live_github_returns_normalized_evidence() {
    let output = binary()
        .args([
            "research",
            "--provider",
            "github",
            "--query",
            "repo:curl/curl Could not resolve host",
            "--approve",
        ])
        .output()
        .expect("live GitHub research");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(result["provider"], "github");
    assert_eq!(result["network_used"], true);
    assert_eq!(result["confirmed_cause"], false);
    assert!(result["results"].as_array().expect("results").len() <= 5);
}

#[test]
#[ignore = "requires explicit network access to the public Stack Exchange API"]
fn live_ask_ubuntu_returns_normalized_evidence() {
    let output = binary()
        .args([
            "research",
            "--provider",
            "ask-ubuntu",
            "--query",
            "unable to locate package",
            "--approve",
        ])
        .output()
        .expect("live Ask Ubuntu research");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(result["provider"], "ask-ubuntu");
    assert_eq!(result["network_used"], true);
    assert_eq!(result["confirmed_cause"], false);
    assert!(result["results"].as_array().expect("results").len() <= 5);
}
