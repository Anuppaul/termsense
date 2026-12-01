use std::io::Write;
use std::process::{Command, Stdio};

fn normalize(provider: &str, query: Option<&str>, value: serde_json::Value) -> serde_json::Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_termsense"));
    command.args(["research-normalize", "--provider", provider]);
    if let Some(query) = query {
        command.args(["--query", query]);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn normalizer");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(value.to_string().as_bytes())
        .expect("write fixture");
    let output = child.wait_with_output().expect("wait");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(report["confirmed_cause"], false);
    assert_eq!(report["network_used"], false);
    report
}

#[test]
fn github_preserves_line_boundaries() {
    let report = normalize(
        "github",
        None,
        serde_json::json!({"items":[{
            "html_url":"https://github.com/example/project/issues/1",
            "title":"Example",
            "body":"First line\nSecond line\r\nThird line"
        }]}),
    );
    assert_eq!(
        report["results"][0]["evidence"],
        "First line\nSecond line\nThird line"
    );
}

#[test]
fn stack_html_is_converted_to_readable_text() {
    let report = normalize(
        "ask-ubuntu",
        None,
        serde_json::json!({"items":[{
            "link":"https://askubuntu.com/questions/123/example",
            "title":"APT &amp; repositories",
            "body":"<p>First &amp; second</p><p>Next paragraph</p><pre><code>x &lt; y\nz</code></pre>"
        }]}),
    );
    let item = &report["results"][0];
    assert_eq!(item["title"], "APT & repositories");
    let text = item["evidence"].as_str().expect("text");
    assert!(text.contains("First & second"));
    assert!(text.contains("\nNext paragraph"));
    assert!(text.contains("x < y\nz"));
    assert!(!text.contains("<p>"));
    assert!(!text.contains("<code>"));
}

#[test]
fn stack_question_metadata_is_retained() {
    let report = normalize(
        "ask-ubuntu",
        None,
        serde_json::json!({"items":[{
            "link":"https://askubuntu.com/questions/123/example",
            "title":"Example",
            "question_id":123,
            "accepted_answer_id":456,
            "score":20,
            "last_activity_date":1700000000
        }]}),
    );
    let item = &report["results"][0];
    assert_eq!(item["source_type"], "question");
    assert_eq!(item["question_id"], 123);
    assert_eq!(item["accepted_answer_id"], 456);
    assert_eq!(item["score"], 20);
    assert_eq!(item["last_activity_unix"], 1700000000);
}

#[test]
fn accepted_answer_is_attributed_as_answer_not_verified_fix() {
    let report = normalize(
        "ask-ubuntu",
        None,
        serde_json::json!({"items":[{
            "answer_id":456,
            "question_id":123,
            "is_accepted":true,
            "score":20,
            "owner":{"display_name":"Example Author"},
            "content_license":"CC BY-SA 4.0",
            "body":"<p>Check the configured repositories.</p>"
        }]}),
    );
    let item = &report["results"][0];
    assert_eq!(item["source_type"], "answer");
    assert_eq!(item["url"], "https://askubuntu.com/a/456");
    assert_eq!(item["question_id"], 123);
    assert_eq!(item["is_accepted"], true);
    assert_eq!(item["author"], "Example Author");
    assert_eq!(item["content_license"], "CC BY-SA 4.0");
    assert_eq!(item["evidence"], "Check the configured repositories.");
}

#[test]
fn github_pull_requests_are_distinguished_from_issues() {
    let report = normalize(
        "github",
        None,
        serde_json::json!({"items":[{
            "html_url":"https://github.com/example/project/pull/1",
            "title":"Example patch",
            "pull_request":{},
            "state":"closed"
        }]}),
    );
    assert_eq!(report["results"][0]["source_type"], "pull_request");
}

#[test]
fn relevance_ranking_prefers_matching_error_over_unrelated_title() {
    let report = normalize(
        "github",
        Some("curl could not resolve host"),
        serde_json::json!({"items":[
            {"html_url":"https://github.com/example/project/issues/1","title":"Unrelated login issue","body":"Other issue"},
            {"html_url":"https://github.com/example/project/issues/2","title":"curl could not resolve host","body":"DNS failure"}
        ]}),
    );
    assert_eq!(
        report["results"][0]["url"],
        "https://github.com/example/project/issues/2"
    );
}

#[test]
fn html_entities_cannot_restore_terminal_controls() {
    let report = normalize(
        "stack-overflow",
        None,
        serde_json::json!({"items":[{
            "link":"https://stackoverflow.com/questions/123/example",
            "title":"Example",
            "body":"<p>Safe&#27;[31m &#x202e; text</p>"
        }]}),
    );
    let text = report["results"][0]["evidence"].as_str().expect("text");
    assert!(!text.contains('\u{1b}'));
    assert!(!text.contains('\u{202e}'));
}

#[test]
fn github_fractional_search_score_is_not_a_community_vote() {
    let report = normalize(
        "github",
        None,
        serde_json::json!({"items":[{
            "html_url":"https://github.com/example/project/issues/1",
            "title":"DNS failure",
            "score":12.75
        }]}),
    );
    let item = &report["results"][0];
    assert_eq!(item["search_score"], 12.75);
    assert!(item["score"].is_null());
}

#[test]
fn stack_negative_community_score_is_preserved() {
    let report = normalize(
        "ask-ubuntu",
        None,
        serde_json::json!({"items":[{
            "link":"https://askubuntu.com/questions/123/example",
            "title":"Example",
            "score":-3
        }]}),
    );
    assert_eq!(report["results"][0]["score"], -3);
    assert!(report["results"][0]["search_score"].is_null());
}
