use std::process::Command;

fn research(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_termsense"))
        .arg("research")
        .args(args)
        .output()
        .expect("run research CLI")
}

#[test]
fn network_requires_explicit_approval() {
    let output = research(&[
        "--provider",
        "github",
        "--query",
        "curl could not resolve host",
    ]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--approve"));
}

#[test]
fn approved_dry_run_exposes_exact_github_request_without_network() {
    let output = research(&[
        "--provider",
        "github",
        "--query",
        "curl could not resolve host",
        "--approve",
        "--dry-run",
    ]);
    assert!(output.status.success());
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(result["provider"], "github");
    assert_eq!(result["query"], "curl could not resolve host");
    assert_eq!(result["network_used"], false);
    assert_eq!(result["confirmed_cause"], false);
    assert!(result["url"]
        .as_str()
        .expect("URL")
        .starts_with("https://api.github.com/search/issues?"));
}

#[test]
fn approved_dry_run_supports_ask_ubuntu() {
    let output = research(&[
        "--provider",
        "ask-ubuntu",
        "--query",
        "apt unable to locate package",
        "--approve",
        "--dry-run",
    ]);
    assert!(output.status.success());
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    let url = result["url"].as_str().expect("URL");
    assert!(url.starts_with("https://api.stackexchange.com/2.3/search/advanced?"));
    assert!(url.contains("site=askubuntu"));
    assert_eq!(result["network_used"], false);
}

#[test]
fn provider_cannot_be_an_arbitrary_host() {
    let output = research(&[
        "--provider",
        "http://127.0.0.1:8080",
        "--query",
        "example error",
        "--approve",
        "--dry-run",
    ]);
    assert!(!output.status.success());
}

#[test]
fn query_cannot_inject_url_parameters() {
    let output = research(&[
        "--provider",
        "github",
        "--query",
        "curl &per_page=100",
        "--approve",
        "--dry-run",
    ]);
    assert!(output.status.success());
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    let url = result["url"].as_str().expect("URL");
    assert!(url.contains("%26per_page%3D100"));
    assert!(!url.contains("&per_page=100"));
}

#[test]
fn oversized_query_is_rejected() {
    let long = "x".repeat(513);
    let output = research(&[
        "--provider",
        "github",
        "--query",
        &long,
        "--approve",
        "--dry-run",
    ]);
    assert!(!output.status.success());
}
