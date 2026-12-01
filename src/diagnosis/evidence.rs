//! Normalize untrusted provider responses without performing network requests.
use super::research::Provider;
use serde::{Deserialize, Serialize};

pub const MAX_RESPONSE: usize = 1024 * 1024;
const MAX_RESULTS: usize = 5;

#[derive(Deserialize)]
struct Envelope {
    items: Vec<Item>,
    backoff: Option<u64>,
    quota_remaining: Option<u64>,
    incomplete_results: Option<bool>,
    has_more: Option<bool>,
}

#[derive(Deserialize)]
struct Item {
    html_url: Option<String>,
    link: Option<String>,
    title: Option<String>,
    body: Option<String>,
    body_markdown: Option<String>,
}

#[derive(Serialize)]
struct Evidence {
    url: String,
    title: String,
    evidence: String,
}

#[derive(Serialize)]
pub struct Report {
    provider: &'static str,
    network_used: bool,
    retrieved_at_unix: Option<u64>,
    confirmed_cause: bool,
    backoff_seconds: Option<u64>,
    quota_remaining: Option<u64>,
    incomplete_results: Option<bool>,
    has_more: Option<bool>,
    results: Vec<Evidence>,
}

impl Report {
    pub(super) fn mark_live(&mut self, timestamp: u64) {
        self.network_used = true;
        self.retrieved_at_unix = Some(timestamp);
    }
}

fn safe_url(url: &str, host: &str) -> bool {
    if url.len() > 2048
        || url.chars().any(|c| c.is_control() || c.is_whitespace())
        || url.contains('\\')
    {
        return false;
    }
    url.strip_prefix("https://")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(authority, path)| authority == host && !path.is_empty())
}

fn clean(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(
                    *c,
                    '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                        | '\u{2060}'..='\u{206f}' | '\u{feff}'
                )
        })
        .take(limit)
        .collect()
}

pub fn normalize(provider: Provider, bytes: &[u8]) -> Result<Report, String> {
    if bytes.len() > MAX_RESPONSE {
        return Err("Provider response exceeds 1 MiB".into());
    }
    let raw: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| "Invalid provider JSON".to_string())?;
    if raw.get("error_id").is_some() || raw.get("message").is_some() {
        return Err("Provider reported an API error".into());
    }
    let envelope: Envelope =
        serde_json::from_value(raw).map_err(|_| "Invalid provider response schema".to_string())?;
    let (name, host) = match provider {
        Provider::Github => ("github", "github.com"),
        Provider::StackOverflow => ("stack-overflow", "stackoverflow.com"),
        Provider::AskUbuntu => ("ask-ubuntu", "askubuntu.com"),
    };
    let mut results = Vec::new();
    for item in envelope.items {
        let (url, body) = match provider {
            Provider::Github => (item.html_url, item.body),
            _ => (item.link, item.body_markdown.or(item.body)),
        };
        let (Some(url), Some(title)) = (url, item.title) else {
            continue;
        };
        if !safe_url(&url, host) || results.iter().any(|entry: &Evidence| entry.url == url) {
            continue;
        }
        let title = clean(&title, 300);
        if title.trim().is_empty() {
            continue;
        }
        results.push(Evidence {
            url,
            title,
            evidence: clean(body.as_deref().unwrap_or(""), 4000),
        });
        if results.len() == MAX_RESULTS {
            break;
        }
    }
    Ok(Report {
        provider: name,
        network_used: false,
        retrieved_at_unix: None,
        confirmed_cause: false,
        backoff_seconds: envelope.backoff,
        quota_remaining: envelope.quota_remaining,
        incomplete_results: envelope.incomplete_results,
        has_more: envelope.has_more,
        results,
    })
}
