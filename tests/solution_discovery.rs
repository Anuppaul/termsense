use std::io::Write;
use std::process::{Command, Output, Stdio};

fn discover(provider: &str, questions: serde_json::Value, answers: serde_json::Value) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args([
            "research-solutions",
            "--provider",
            provider,
            "--query",
            "apt unable to locate package",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn solution discovery");
    let input = serde_json::json!({"questions": questions, "answers": answers});
    let _ = child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input.to_string().as_bytes());
    child.wait_with_output().expect("wait")
}

fn questions() -> serde_json::Value {
    serde_json::json!({"items":[{
        "question_id":123,"accepted_answer_id":456,
        "link":"https://askubuntu.com/questions/123/example",
        "title":"APT unable to locate package","body":"<p>Package unavailable</p>"
    }],"quota_remaining":299})
}

fn answer(id: u64, question: u64, accepted: bool, score: i64) -> serde_json::Value {
    serde_json::json!({"answer_id":id,"question_id":question,"is_accepted":accepted,
        "score":score,"body":"<p>Inspect the package index and repositories.</p>"})
}

fn report(output: Output) -> serde_json::Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(value["network_used"], false);
    assert_eq!(value["confirmed_cause"], false);
    value
}

#[test]
fn links_accepted_and_highest_voted_answers_to_question() {
    let value = report(discover(
        "ask-ubuntu",
        questions(),
        serde_json::json!({
            "items":[answer(457,123,false,40),answer(456,123,true,5),answer(458,123,false,10)]
        }),
    ));
    let solutions = value["solutions"].as_array().expect("solutions");
    assert_eq!(solutions.len(), 2);
    assert_eq!(solutions[0]["answer_id"], 456);
    assert_eq!(
        solutions[0]["question_title"],
        "APT unable to locate package"
    );
    assert_eq!(
        solutions[0]["question_url"],
        "https://askubuntu.com/questions/123/example"
    );
    assert_eq!(solutions[1]["answer_id"], 457);
}

#[test]
fn rejects_answers_for_unrelated_questions() {
    let value = report(discover(
        "ask-ubuntu",
        questions(),
        serde_json::json!({
            "items":[answer(999,999,true,100),answer(456,123,true,5)]
        }),
    ));
    assert_eq!(value["solutions"].as_array().expect("solutions").len(), 1);
    assert_eq!(value["solutions"][0]["answer_id"], 456);
}

#[test]
fn duplicate_answers_are_not_counted_twice() {
    let value = report(discover(
        "ask-ubuntu",
        questions(),
        serde_json::json!({
            "items":[answer(456,123,true,5),answer(456,123,true,5)]
        }),
    ));
    assert_eq!(value["solutions"].as_array().expect("solutions").len(), 1);
}

#[test]
fn unverified_acceptance_flag_does_not_override_question_metadata() {
    let value = report(discover(
        "ask-ubuntu",
        questions(),
        serde_json::json!({
            "items":[answer(457,123,true,40),answer(456,123,true,5)]
        }),
    ));
    assert_eq!(value["solutions"][0]["answer_id"], 456);
    assert_eq!(value["solutions"][1]["is_accepted"], false);
}

#[test]
fn missing_answers_produce_abstention_not_invented_solution() {
    let value = report(discover(
        "ask-ubuntu",
        questions(),
        serde_json::json!({"items":[]}),
    ));
    assert!(value["solutions"].as_array().expect("solutions").is_empty());
    assert_eq!(value["abstained"], true);
}

#[test]
fn extracts_diagnostic_checks_from_the_answer_with_source_attribution() {
    let mut item = answer(456, 123, true, 20);
    item["body"] = serde_json::json!(
        "<p>Check the visible candidate:</p><pre><code>$ apt-cache policy example\nsudo apt install example\ndf -i .\ndf -h . &amp;&amp; echo done</code></pre>"
    );
    let result = report(discover(
        "ask-ubuntu",
        questions(),
        serde_json::json!({"items": [item]}),
    ));
    let solution = &result["solutions"][0];
    assert_eq!(solution["url"], "https://askubuntu.com/a/456");
    let checks = solution["diagnostic_checks"].as_array().unwrap();
    assert_eq!(checks.len(), 2);
    assert_eq!(checks[0]["command"], "apt-cache policy example");
    assert_eq!(checks[1]["command"], "df -i .");
    assert_eq!(checks[0]["requires_manual_review"], true);
}

#[test]
fn corroboration_requires_distinct_threads_and_authors() {
    let mut threads = questions();
    threads["items"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "question_id":124, "accepted_answer_id":457,
            "link":"https://askubuntu.com/questions/124/another",
            "title":"APT unable to locate package again", "body":"<p>Different incident</p>"
        }));
    let fixture = |id, question, user, body: &str| {
        let mut item = answer(id, question, true, 20);
        item["body"] = serde_json::json!(body);
        item["owner"] = serde_json::json!({"user_id":user});
        item
    };
    let result = report(discover(
        "ask-ubuntu",
        threads,
        serde_json::json!({"items": [
            fixture(456, 123, 12, "apt-cache policy example\ndf -i ."),
            fixture(457, 124, 11, "apt-cache policy example"),
            fixture(458, 124, 12, "df -i .")
        ]}),
    ));
    let checks = result["corroborated_checks"].as_array().unwrap();
    assert_eq!(checks.len(), 1);
    assert_eq!(checks[0]["command"], "apt-cache policy example");
    assert_eq!(
        checks[0]["sources"],
        serde_json::json!(["https://askubuntu.com/a/456", "https://askubuntu.com/a/457"])
    );
    assert_eq!(result["confirmed_cause"], false);
}

#[test]
fn copied_or_explicitly_attributed_answers_do_not_corroborate_one_another() {
    let mut threads = questions();
    threads["items"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "question_id":124, "accepted_answer_id":457,
            "link":"https://askubuntu.com/questions/124/another",
            "title":"No space left on device", "body":"<p>Different incident</p>"
        }));
    let mut original = answer(456, 123, true, 20);
    let mut repost = answer(457, 124, true, 20);
    original["owner"] = serde_json::json!({"user_id":11});
    repost["owner"] = serde_json::json!({"user_id":12});
    original["body"] = serde_json::json!("Inspect the inode count.\ndf -i");

    for (body, corroborated) in [
        ("Inspect the inode count.\n\ndf -i", false),
        (
            "See the original diagnostic.\ndf -i\nSource: https://askubuntu.com/a/456/127",
            false,
        ),
        (
            "Compare free inodes on the affected mount.\ndf -i\nhttps://askubuntu.com/a/4567",
            true,
        ),
    ] {
        repost["body"] = serde_json::json!(body);
        let result = report(discover(
            "ask-ubuntu",
            threads.clone(),
            serde_json::json!({
                "items":[original.clone(),repost.clone()]
            }),
        ));
        assert_eq!(result["solutions"].as_array().unwrap().len(), 2);
        assert_eq!(
            result["corroborated_checks"].as_array().unwrap().len(),
            usize::from(corroborated),
            "{body}"
        );
    }
}

#[test]
fn provider_backoff_prevents_followup_plan() {
    let mut q = questions();
    q["backoff"] = serde_json::json!(30);
    let value = report(discover("ask-ubuntu", q, serde_json::json!({"items":[]})));
    assert_eq!(value["followup_allowed"], false);
    assert_eq!(value["backoff_seconds"], 30);
}

#[test]
fn exhausted_quota_prevents_followup_plan() {
    let mut q = questions();
    q["quota_remaining"] = serde_json::json!(0);
    let value = report(discover("ask-ubuntu", q, serde_json::json!({"items":[]})));
    assert_eq!(value["followup_allowed"], false);
}

#[test]
fn github_cannot_use_stack_exchange_answer_pipeline() {
    let output = discover("github", questions(), serde_json::json!({"items":[]}));
    assert!(!output.status.success());
}

#[test]
fn answer_api_error_is_not_a_solution() {
    let output = discover(
        "ask-ubuntu",
        questions(),
        serde_json::json!({"error_id":502,"error_message":"throttle"}),
    );
    assert!(!output.status.success());
}

#[test]
fn bounded_followup_uses_only_question_ids() {
    let value = report(discover(
        "ask-ubuntu",
        questions(),
        serde_json::json!({"items":[]}),
    ));
    assert_eq!(value["followup_allowed"], true);
    assert_eq!(value["question_ids"], serde_json::json!([123]));
}
