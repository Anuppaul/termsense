use std::io::Write;
use std::process::{Command, Output, Stdio};

fn normalize(provider: &str, input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["research-normalize", "--provider", provider])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn fixture normalizer");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input)
        .expect("write");
    child.wait_with_output().expect("wait")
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
fn github_evidence_is_attributed_and_unverified() {
    let result = json(normalize("github", br#"{"items":[{"html_url":"https://github.com/example/project/issues/1","title":"DNS failure","body":"Resolver configuration example"}],"incomplete_results":false}"#));
    assert_eq!(result["network_used"], false);
    assert_eq!(result["confirmed_cause"], false);
    assert_eq!(
        result["results"][0]["url"],
        "https://github.com/example/project/issues/1"
    );
    assert_eq!(result["results"][0]["title"], "DNS failure");
    assert_eq!(
        result["results"][0]["evidence"],
        "Resolver configuration example"
    );
}

#[test]
fn stack_exchange_evidence_is_attributed() {
    let result = json(normalize("ask-ubuntu", br#"{"items":[{"link":"https://askubuntu.com/questions/123/example","title":"APT issue","body_markdown":"Example explanation"}],"quota_remaining":20,"has_more":false}"#));
    assert_eq!(
        result["results"][0]["url"],
        "https://askubuntu.com/questions/123/example"
    );
    assert_eq!(result["results"][0]["evidence"], "Example explanation");
}

#[test]
fn invalid_source_urls_are_discarded() {
    let result = json(normalize("github", br#"{"items":[{"html_url":"https://github.com.evil.invalid/x","title":"fake"},{"html_url":"http://github.com/x","title":"insecure"},{"html_url":"https://github.com/example/project/issues/2","title":"valid"}]}"#));
    assert_eq!(result["results"].as_array().expect("array").len(), 1);
}

#[test]
fn provider_errors_are_not_evidence() {
    let output = normalize("github", br#"{"message":"API rate limit exceeded"}"#);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}

#[test]
fn stack_exchange_backoff_is_preserved() {
    let result = json(normalize(
        "stack-overflow",
        br#"{"items":[],"backoff":30,"quota_remaining":0}"#,
    ));
    assert_eq!(result["backoff_seconds"], 30);
    assert_eq!(result["quota_remaining"], 0);
}

#[test]
fn terminal_control_characters_are_removed() {
    let result = json(normalize("github", br#"{"items":[{"html_url":"https://github.com/example/project/issues/1","title":"bad\u001b[31m","body":"text\u0007"}]}"#));
    assert!(!result["results"][0]["title"]
        .as_str()
        .expect("title")
        .contains('\u{1b}'));
    assert!(!result["results"][0]["evidence"]
        .as_str()
        .expect("body")
        .contains('\u{7}'));
}

#[test]
fn result_count_is_bounded() {
    let items: Vec<_> = (0..10).map(|n| serde_json::json!({"html_url":format!("https://github.com/example/project/issues/{n}"),"title":"fixture"})).collect();
    let input = serde_json::to_vec(&serde_json::json!({"items":items})).expect("fixture");
    let result = json(normalize("github", &input));
    assert!(result["results"].as_array().expect("array").len() <= 5);
}

#[test]
fn malformed_json_is_rejected() {
    let output = normalize("github", b"not JSON");
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}
