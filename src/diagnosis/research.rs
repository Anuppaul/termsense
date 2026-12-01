//! Approved research request construction and bounded HTTPS transport.
use clap::ValueEnum;
use serde::Serialize;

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

pub fn execute(provider: Provider, request: &Request<'_>) -> Result<super::evidence::Report, String> {
    use std::io::Read;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    let config = ureq::Agent::config_builder()
        .https_only(true)
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(15)))
        .timeout_resolve(Some(Duration::from_secs(5)))
        .timeout_connect(Some(Duration::from_secs(8)))
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let mut response = agent
        .get(&request.url)
        .header("Accept", "application/json")
        .header("User-Agent", concat!("TermSense/", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|_| "Research HTTPS request failed; check connectivity and retry manually.".to_string())?;
    let status = response.status().as_u16();
    if status == 429 || status == 403 {
        return Err("Research provider denied or rate-limited the request; no automatic retry.".into());
    }
    if !(200..300).contains(&status) {
        return Err(format!("Research provider returned HTTP {status}; no automatic retry."));
    }
    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take((super::evidence::MAX_RESPONSE + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "Research response read failed or timed out.".to_string())?;
    let mut report = super::evidence::normalize(provider, &bytes, Some(request.query))?;
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "System clock is before the Unix epoch.".to_string())?
        .as_secs();
    report.mark_live(timestamp);
    Ok(report)
}
