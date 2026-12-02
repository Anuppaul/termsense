//! Normalize untrusted provider responses without performing network requests.
use super::evidence_text::{clean, decode, html_text};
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
    question_id: Option<u64>,
    answer_id: Option<u64>,
    accepted_answer_id: Option<u64>,
    is_accepted: Option<bool>,
    score: Option<serde_json::Number>,
    last_activity_date: Option<u64>,
    owner: Option<Author>,
    user: Option<Author>,
    content_license: Option<String>,
    pull_request: Option<serde_json::Value>,
    state: Option<String>,
}

#[derive(Deserialize)]
struct Author {
    display_name: Option<String>,
    login: Option<String>,
    user_id: Option<u64>,
}

#[derive(Serialize)]
pub(super) struct Evidence {
    pub(super) url: String,
    pub(super) title: String,
    pub(super) evidence: String,
    pub(super) source_type: &'static str,
    pub(super) question_id: Option<u64>,
    pub(super) answer_id: Option<u64>,
    pub(super) accepted_answer_id: Option<u64>,
    pub(super) is_accepted: Option<bool>,
    pub(super) score: Option<i64>,
    search_score: Option<f64>,
    last_activity_unix: Option<u64>,
    author: Option<String>,
    #[serde(skip)]
    pub(super) author_id: Option<u64>,
    content_license: Option<String>,
    state: Option<String>,
}

#[derive(Serialize)]
pub struct Report {
    provider: &'static str,
    network_used: bool,
    retrieved_at_unix: Option<u64>,
    confirmed_cause: bool,
    pub(super) backoff_seconds: Option<u64>,
    pub(super) quota_remaining: Option<u64>,
    incomplete_results: Option<bool>,
    has_more: Option<bool>,
    pub(super) results: Vec<Evidence>,
}

impl Report {
    pub(super) fn mark_live(&mut self, timestamp: u64) {
        self.network_used = true;
        self.retrieved_at_unix = Some(timestamp);
    }
}

fn safe_url(url: &str, host: &str) -> bool {
    if url.len() > 2048
        || !url.is_ascii()
        || url.chars().any(|c| c.is_control() || c.is_whitespace())
        || url.contains('\\')
    {
        return false;
    }
    url.strip_prefix("https://")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(authority, path)| authority == host && !path.is_empty())
}

fn relevance(query: &str, item: &Evidence) -> usize {
    let words: std::collections::BTreeSet<_> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.len() > 2)
        .map(str::to_lowercase)
        .collect();
    let title = item.title.to_lowercase();
    let body = item.evidence.to_lowercase();
    words
        .iter()
        .map(|word| {
            usize::from(
                title
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|w| w == word.as_str()),
            ) * 3
                + usize::from(
                    body.split(|c: char| !c.is_alphanumeric())
                        .any(|w| w == word.as_str()),
                )
        })
        .sum()
}

pub fn normalize(provider: Provider, bytes: &[u8], query: Option<&str>) -> Result<Report, String> {
    normalize_with_limit(provider, bytes, query, MAX_RESULTS)
}

pub(super) fn normalize_with_limit(
    provider: Provider,
    bytes: &[u8],
    query: Option<&str>,
    limit: usize,
) -> Result<Report, String> {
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
        let github = matches!(provider, Provider::Github);
        let source_type = if github {
            if item.pull_request.is_some() {
                "pull_request"
            } else {
                "issue"
            }
        } else if item.answer_id.is_some() {
            "answer"
        } else {
            "question"
        };
        let url = if github {
            item.html_url
        } else if let Some(id) = item.answer_id {
            Some(format!("https://{host}/a/{id}"))
        } else {
            item.link
        };
        let Some(url) = url else {
            continue;
        };
        if !safe_url(&url, host) || results.iter().any(|entry: &Evidence| entry.url == url) {
            continue;
        }
        let raw_title = item.title.or_else(|| {
            item.answer_id
                .filter(|_| !github)
                .map(|id| format!("Answer {id}"))
        });
        let Some(raw_title) = raw_title else {
            continue;
        };
        let title = if github {
            clean(&raw_title, 300, false)
        } else {
            clean(&decode(&raw_title), 300, false)
        };
        if title.trim().is_empty() {
            continue;
        }
        let evidence = if github {
            clean(item.body.as_deref().unwrap_or(""), 4000, true)
        } else if let Some(markdown) = item.body_markdown {
            clean(&markdown, 4000, true)
        } else {
            clean(&html_text(item.body.as_deref().unwrap_or("")), 4000, true)
        };
        let owner = item.owner.or(item.user);
        let author_id = owner
            .as_ref()
            .and_then(|author| author.user_id)
            .filter(|id| *id > 0);
        let author = owner.and_then(|author| {
            author.display_name.or(author.login).map(|name| {
                let name = if github { name } else { decode(&name) };
                clean(&name, 200, false)
            })
        });
        results.push(Evidence {
            url,
            title,
            evidence,
            source_type,
            question_id: item.question_id,
            answer_id: item.answer_id,
            accepted_answer_id: item.accepted_answer_id,
            is_accepted: item.is_accepted,
            score: if github {
                None
            } else {
                item.score.as_ref().and_then(serde_json::Number::as_i64)
            },
            search_score: if github {
                item.score.as_ref().and_then(serde_json::Number::as_f64)
            } else {
                None
            },
            last_activity_unix: item.last_activity_date,
            author,
            author_id,
            content_license: item.content_license.map(|s| clean(&s, 100, false)),
            state: item.state.map(|s| clean(&s, 50, false)),
        });
    }
    if let Some(query) = query {
        results.sort_by_cached_key(|item| std::cmp::Reverse(relevance(query, item)));
    }
    results.truncate(limit);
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
