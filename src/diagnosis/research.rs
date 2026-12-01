//! Approved research request construction. No network transport in this stage.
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
                format!("https://api.stackexchange.com/2.3/search/advanced?site={site}&q={encoded}&pagesize=5&order=desc&sort=relevance"),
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
