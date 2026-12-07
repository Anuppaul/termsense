//! Optional broad-web discovery and fixed first-party documentation checks.
//! No result URL is fetched, no search snippet is printed, and no command runs.
use super::{evidence_text, research, research_assessment, research_cache};
use serde_json::{json, Value};
use std::time::Instant;

#[derive(Clone, Copy)]
pub(super) struct OfficialDoc {
    pub(super) url: &'static str,
    marker: &'static str,
    pub(super) guidance: &'static str,
    pub(super) verification: Option<&'static str>,
}

fn document(issue: &str, query: &str) -> Option<OfficialDoc> {
    Some(match (issue, query) {
        ("rust.type_mismatch", "Rust E0308 mismatched types") => OfficialDoc {
            url: "https://doc.rust-lang.org/error_codes/E0308.html",
            marker: "error code e0308",
            guidance: "Compare the type expected at the highlighted expression with the type the compiler found.",
            verification: None,
        },
        ("rust.unresolved_import", "Rust E0432 unresolved import") => OfficialDoc {
            url: "https://doc.rust-lang.org/error_codes/E0432.html",
            marker: "error code e0432",
            guidance: "Check the highlighted import spelling, its module path, and the crate dependency when it is an external import.",
            verification: None,
        },
        ("rust.borrow_conflict", "Rust E0502 conflicting borrows") => OfficialDoc {
            url: "https://doc.rust-lang.org/error_codes/E0502.html",
            marker: "error code e0502",
            guidance: "Use the compiler's marked locations to check where the earlier borrow ends and where the mutable borrow starts.",
            verification: None,
        },
        ("git.repository_missing", _) => OfficialDoc {
            url: "https://git-scm.com/docs/git-rev-parse",
            marker: "--show-toplevel",
            guidance: "git rev-parse --show-toplevel inspects the working tree root.",
            verification: Some("git rev-parse --show-toplevel"),
        },
        ("git.upstream_missing", _) => OfficialDoc {
            url: "https://git-scm.com/docs/git-push",
            marker: "--set-upstream",
            guidance: "Review upstream tracking configuration before changing it; the documentation describes --set-upstream.",
            verification: None,
        },
        ("python.module_missing", _) => OfficialDoc {
            url: "https://docs.python.org/3/library/venv.html",
            marker: "virtual environment",
            guidance: "Compare the active Python interpreter and its virtual environment.",
            verification: None,
        },
        ("python.externally_managed", _) => OfficialDoc {
            url: "https://packaging.python.org/en/latest/specifications/externally-managed-environments/",
            marker: "externally-managed",
            guidance: "Review the distribution-managed Python environment and virtual environment guidance.",
            verification: None,
        },
        ("docker.daemon_unavailable", _) => OfficialDoc {
            url: "https://docs.docker.com/reference/cli/docker/context/show/",
            marker: "docker context show",
            guidance: "docker context show inspects the active Docker context.",
            verification: Some("docker context show"),
        },
        _ => return None,
    })
}

fn document_matches(doc: OfficialDoc, bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    evidence_text::html_text(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
        .contains(doc.marker)
}

pub(super) fn official(issue: Option<&str>, query: &str, deadline: Instant) -> Option<OfficialDoc> {
    let issue = issue?;
    let doc = document(issue, query)?;
    let directory = research_cache::location()?;
    let mut cache = research_cache::Cache::open(&directory, "official-docs")?;
    let now = research::timestamp().ok()?;
    match cache.lookup("official-docs", doc.url, now) {
        research_cache::Lookup::Hit(report) => {
            return (report["results"][0]["url"].as_str() == Some(doc.url)).then_some(doc);
        }
        research_cache::Lookup::Suppressed => return None,
        research_cache::Lookup::Miss => (),
    }
    let outcome = research::supplemental_fetch(doc.url, None, deadline);
    let (matched, retry) = outcome.map_or((false, 0), |(status, retry, body)| {
        (
            (200..300).contains(&status) && document_matches(doc, &body),
            retry,
        )
    });
    let now = research::timestamp().ok()?;
    let report = matched.then(|| {
        json!({
            "provider": "official-docs",
            "retrieved_at_unix": now,
            "network_used": true,
            "results": [{"url": doc.url}]
        })
    });
    let _ = cache.store("official-docs", doc.url, now, report.as_ref(), retry);
    matched.then_some(doc)
}

// Only safe, ordinary HTTPS DNS URLs are rendered. No IP literals, userinfo,
// ports, query strings, control characters, or arbitrary destinations are used.
fn safe_link(url: &str) -> bool {
    if url.len() > 768
        || !url.is_ascii()
        || url.bytes().any(|b| b <= 32 || b >= 127)
        || url.contains(['\\', '?', '#', '<', '>', '"', '\''])
    {
        return false;
    }
    let Some((host, path)) = url.strip_prefix("https://").and_then(|s| s.split_once('/')) else {
        return false;
    };
    if path.is_empty() || host.len() > 253 || host != host.to_ascii_lowercase() {
        return false;
    }
    let Some((_, tld)) = host.rsplit_once('.') else {
        return false;
    };
    tld.len() >= 2
        && tld.bytes().all(|b| b.is_ascii_alphabetic())
        && !matches!(
            tld,
            "local" | "localhost" | "internal" | "test" | "invalid" | "example" | "onion"
        )
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn relevant(query: &str, issue: Option<&str>, title: &str, body: &str) -> bool {
    let title = title.to_lowercase();
    let body = body.to_lowercase();
    let contains = research_assessment::contains_phrase;
    match issue {
        Some(issue) => {
            let matches_symptom = research_assessment::symptom_markers(issue)
                .iter()
                .any(|marker| contains(&title, marker));
            let subject = query
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            let subject_matches = if subject == "linux" {
                ["linux", "ubuntu", "debian", "fedora"]
                    .iter()
                    .any(|word| contains(&title, word) || contains(&body, word))
            } else {
                !subject.is_empty() && (contains(&title, &subject) || contains(&body, &subject))
            };
            matches_symptom && subject_matches
        }
        None => research_assessment::unknown_markers(query).is_some_and(|(program, markers)| {
            (contains(&title, program) || contains(&body, program))
                && markers.iter().any(|marker| contains(&title, marker))
        }),
    }
}

fn links(
    query: &str,
    issue: Option<&str>,
    bytes: &[u8],
    compatible: impl Fn(&str, &str) -> bool,
) -> Vec<String> {
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        return Vec::new();
    };
    let Some(results) = value["web"]["results"].as_array() else {
        return Vec::new();
    };
    let mut links = Vec::new();
    for item in results.iter().take(10) {
        let (Some(url), Some(title), Some(body)) = (
            item["url"].as_str(),
            item["title"].as_str(),
            item["description"].as_str(),
        ) else {
            continue;
        };
        if title.len() > 2000
            || body.len() > 8000
            || !safe_link(url)
            || !relevant(query, issue, title, body)
            || !compatible(title, body)
            || links.iter().any(|old| old == url)
        {
            continue;
        }
        links.push(url.to_owned());
        if links.len() == 3 {
            break;
        }
    }
    links
}

pub(super) fn general(
    query: &'static str,
    issue: Option<&str>,
    facts: &research_assessment::LocalEvidence,
    deadline: Instant,
) -> Vec<String> {
    let Ok(token) = std::env::var("TERMSENSE_BRAVE_API_KEY") else {
        return Vec::new();
    };
    if token.is_empty()
        || token.len() > 256
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        return Vec::new();
    }
    let Some(directory) = research_cache::location() else {
        return Vec::new();
    };
    let Some(mut cache) = research_cache::Cache::open(&directory, "brave") else {
        return Vec::new();
    };
    let Ok(now) = research::timestamp() else {
        return Vec::new();
    };
    if !matches!(
        cache.lookup("brave", query, now),
        research_cache::Lookup::Miss
    ) {
        return Vec::new();
    }
    let url = format!("https://api.search.brave.com/res/v1/web/search?q={}&count=10&search_lang=en&safesearch=strict", research::encode(query));
    let outcome = research::supplemental_fetch(&url, Some(&token), deadline);
    let (results, retry) = outcome.map_or((Vec::new(), 0), |(status, retry, body)| {
        if (200..300).contains(&status) {
            (
                links(query, issue, &body, |title, body| {
                    facts.compatible_web(title, body)
                }),
                retry,
            )
        } else {
            (Vec::new(), retry)
        }
    });
    // Cache only throttle metadata, never Brave result content or credentials.
    let _ = cache.store(
        "brave",
        query,
        research::timestamp().unwrap_or(now),
        None,
        retry,
    );
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_untrusted_urls_and_unrelated_results() {
        for url in [
            "http://example.com/path",
            "https://127.0.0.1/path",
            "https://user@example.com/path",
            "https://example.com:443/path",
            "https://example.local/path",
            "https://example.com/path?secret=x",
            "https://example.com/\npath",
        ] {
            assert!(!safe_link(url), "{url}");
        }
        let data = br#"{"web":{"results":[{"url":"https://example.com/git","title":"Git fatal: not a git repository","description":"Git working tree"},{"url":"https://example.com/other","title":"Unrelated Git tutorial","description":"Git commands"},{"url":"https://127.0.0.1/path","title":"Git not a git repository","description":"Git"}]}}"#;
        assert_eq!(
            links(
                "git not a git repository",
                Some("git.repository_missing"),
                data,
                |_, _| true
            ),
            vec!["https://example.com/git"]
        );
    }

    #[test]
    fn official_compiler_pages_require_the_matching_local_code_and_family() {
        let query = "Rust E0502 conflicting borrows";
        assert!(document("rust.unresolved_import", query).is_none());
        assert!(document("rust.borrow_conflict", "Rust E0597 private code").is_none());
        let page = document("rust.borrow_conflict", query).unwrap();
        assert_eq!(page.url, "https://doc.rust-lang.org/error_codes/E0502.html");
        assert!(document_matches(page, b"<h1>Error code E0502</h1>"));
        assert!(!document_matches(page, b"<h1>Error code E0432</h1>"));
    }

    #[test]
    fn official_docs_require_visible_document_content() {
        let doc = document("git.repository_missing", "").unwrap();
        assert!(document_matches(doc, b"<p>--show-toplevel</p>"));
        assert!(!document_matches(doc, b"<script>--show-toplevel</script>"));
        assert!(!document_matches(doc, b"<p>Unrelated page</p>"));
        assert!(document("unknown", "").is_none());
    }
}
