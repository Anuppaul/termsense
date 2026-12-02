//! Approved research request construction and bounded HTTPS transport.
use clap::ValueEnum;
use serde::Serialize;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DEADLINE_SECONDS: u64 = 15;
const MAX_REQUESTS: u64 = 3;

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Provider {
    Github,
    StackOverflow,
    AskUbuntu,
}

#[derive(Serialize)]
pub struct Request<'a> {
    provider: &'static str,
    query: &'a str,
    url: String,
    network_used: bool,
    confirmed_cause: bool,
}

fn encode(query: &str) -> String {
    use std::fmt::Write;
    let mut encoded = String::with_capacity(query.len());
    for byte in query.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            write!(&mut encoded, "%{byte:02X}").expect("writing to String cannot fail");
        }
    }
    encoded
}

pub fn prepare(provider: Provider, query: &str, approve: bool) -> Result<Request<'_>, String> {
    if !approve {
        return Err("Review the exact query and pass --approve to authorize research.".into());
    }
    if query.trim().is_empty() || query.len() > 512 || query.chars().any(char::is_control) {
        return Err("Query must contain 1–512 UTF-8 bytes and no control characters.".into());
    }
    let encoded = encode(query);
    let (name, url) = match provider {
        Provider::Github => (
            "github",
            format!("https://api.github.com/search/issues?q={encoded}&per_page=5"),
        ),
        Provider::StackOverflow | Provider::AskUbuntu => {
            let (name, site) = match provider {
                Provider::StackOverflow => ("stack-overflow", "stackoverflow"),
                _ => ("ask-ubuntu", "askubuntu"),
            };
            (
                name,
                format!("https://api.stackexchange.com/2.3/search/advanced?site={site}&q={encoded}&pagesize=5&order=desc&sort=relevance&filter=withbody"),
            )
        }
    };
    Ok(Request {
        provider: name,
        query,
        url,
        network_used: false,
        confirmed_cause: false,
    })
}

fn fetch(url: &str, deadline: Instant) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err("Research deadline exhausted.".into());
    }
    let config = ureq::Agent::config_builder()
        .https_only(true)
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(remaining))
        .timeout_resolve(Some(remaining.min(Duration::from_secs(5))))
        .timeout_connect(Some(remaining.min(Duration::from_secs(8))))
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let mut response = agent
        .get(url)
        .header("Accept", "application/json")
        .header(
            "User-Agent",
            concat!("TermSense/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|_| {
            "Research HTTPS request failed; check connectivity and retry manually.".to_string()
        })?;
    let status = response.status().as_u16();
    if status == 429 || status == 403 {
        return Err(
            "Research provider denied or rate-limited the request; no automatic retry.".into(),
        );
    }
    if !(200..300).contains(&status) {
        return Err(format!(
            "Research provider returned HTTP {status}; no automatic retry."
        ));
    }
    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take((super::evidence::MAX_RESPONSE + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "Research response read failed or timed out.".to_string())?;
    if bytes.len() > super::evidence::MAX_RESPONSE {
        return Err("Provider response exceeds 1 MiB".into());
    }
    Ok(bytes)
}

fn timestamp() -> Result<u64, String> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "System clock is before the Unix epoch.".to_string())?
        .as_secs())
}

pub fn execute(
    provider: Provider,
    request: &Request<'_>,
) -> Result<super::evidence::Report, String> {
    let bytes = fetch(
        &request.url,
        Instant::now() + Duration::from_secs(DEADLINE_SECONDS),
    )?;
    let mut report = super::evidence::normalize(provider, &bytes, Some(request.query))?;
    report.mark_live(timestamp()?);
    Ok(report)
}

fn stack_site(provider: Provider) -> Result<&'static str, String> {
    match provider {
        Provider::Github => Err("Solution mode requires a Stack Exchange provider".into()),
        Provider::AskUbuntu => Ok("askubuntu"),
        Provider::StackOverflow => Ok("stackoverflow"),
    }
}

pub fn solution_preview(
    provider: Provider,
    request: &Request<'_>,
) -> Result<serde_json::Value, String> {
    stack_site(provider)?;
    let mut preview = serde_json::to_value(request).map_err(|e| e.to_string())?;
    preview["solutions_requested"] = serde_json::json!(true);
    preview["max_requests"] = serde_json::json!(MAX_REQUESTS);
    preview["deadline_seconds"] = serde_json::json!(DEADLINE_SECONDS);
    Ok(preview)
}

fn ids_path(ids: &[u64]) -> String {
    ids.iter().map(u64::to_string).collect::<Vec<_>>().join(";")
}

fn answer_envelope(bytes: &[u8], provider: Provider) -> Result<serde_json::Value, String> {
    // Validate the complete envelope before merging; API errors never become evidence.
    super::evidence::normalize_with_limit(provider, bytes, None, 100)?;
    serde_json::from_slice(bytes).map_err(|_| "Invalid answer response JSON".into())
}

fn allow_followup(backoff: Option<u64>, quota: Option<u64>) -> bool {
    backoff.unwrap_or(0) == 0 && quota != Some(0)
}

pub fn execute_solutions(
    provider: Provider,
    request: &Request<'_>,
) -> Result<serde_json::Value, String> {
    use serde_json::{json, Value};

    let site = stack_site(provider)?;
    let deadline = Instant::now() + Duration::from_secs(DEADLINE_SECONDS);
    let qbytes = fetch(&request.url, deadline)?;
    let questions = super::evidence::normalize(provider, &qbytes, Some(request.query))?;
    let raw_questions: Value = serde_json::from_slice(&qbytes)
        .map_err(|_| "Invalid question response JSON".to_string())?;
    let mut question_ids = Vec::new();
    let mut accepted_ids = Vec::new();
    for item in &questions.results {
        if item.source_type != "question" {
            continue;
        }
        if let Some(id) = item.question_id.filter(|id| *id > 0) {
            if !question_ids.contains(&id) {
                question_ids.push(id);
                if let Some(accepted) = item.accepted_answer_id.filter(|id| *id > 0) {
                    if !accepted_ids.contains(&accepted) {
                        accepted_ids.push(accepted);
                    }
                }
            }
        }
    }
    let mut requests_made = 1;
    let mut backoff = questions.backoff_seconds;
    let mut quota = questions.quota_remaining;
    let mut partial = false;
    let mut followup_error: Option<String> = None;
    let mut items = Vec::new();
    let mut urls = Vec::new();
    if !accepted_ids.is_empty() {
        urls.push(format!(
            "https://api.stackexchange.com/2.3/answers/{}?site={site}&filter=withbody&pagesize=5",
            ids_path(&accepted_ids)
        ));
    }
    if !question_ids.is_empty() {
        urls.push(format!("https://api.stackexchange.com/2.3/questions/{}/answers?site={site}&filter=withbody&sort=votes&order=desc&pagesize=50", ids_path(&question_ids)));
    }
    for url in urls {
        if !allow_followup(backoff, quota)
            || Instant::now() >= deadline
            || requests_made >= MAX_REQUESTS
        {
            partial = true;
            break;
        }
        requests_made += 1;
        let response = fetch(&url, deadline).and_then(|bytes| answer_envelope(&bytes, provider));
        match response {
            Ok(value) => {
                backoff = backoff.max(value["backoff"].as_u64());
                quota = value["quota_remaining"].as_u64().or(quota);
                partial |= value["has_more"].as_bool().unwrap_or(false);
                if let Some(entries) = value["items"].as_array() {
                    items.extend(entries.iter().cloned());
                }
            }
            Err(error) => {
                partial = true;
                followup_error = Some(error);
                break;
            }
        }
    }
    // Prioritize accepted answers fetched first; cap the combined decoded envelope.
    let mut raw_answers = json!({"items": [], "backoff": backoff, "quota_remaining": quota});
    let mut selected = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut budget = 256usize;
    for item in items {
        let Some(id) = item["answer_id"].as_u64() else {
            continue;
        };
        if id == 0 || !seen.insert(id) {
            continue;
        }
        let length = serde_json::to_vec(&item).map_err(|e| e.to_string())?.len() + 1;
        if budget.saturating_add(length) > super::evidence::MAX_RESPONSE || selected.len() >= 100 {
            partial = true;
            continue;
        }
        budget += length;
        selected.push(item);
    }
    raw_answers["items"] = json!(selected);
    let payload = serde_json::to_vec(&json!({"questions": raw_questions, "answers": raw_answers}))
        .map_err(|e| e.to_string())?;
    let result = super::solutions::discover(provider, request.query, &payload)?;
    let mut report: Value = serde_json::from_str(&result).map_err(|e| e.to_string())?;
    report["network_used"] = json!(true);
    report["provider"] = json!(request.provider);
    report["retrieved_at_unix"] = json!(timestamp()?);
    report["requests_made"] = json!(requests_made);
    report["partial"] = json!(partial);
    report["followup_error"] = json!(followup_error);
    report["questions"] = serde_json::to_value(&questions.results).map_err(|e| e.to_string())?;
    report["quota_remaining"] = json!(quota);
    Ok(report)
}
