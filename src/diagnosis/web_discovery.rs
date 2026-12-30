//! Optional broad-web discovery and fixed first-party documentation checks.
//! Search excerpts remain local. Public result content requires a separate exact-origin grant.
use super::dynamic_reason::{Compatibility, EvidenceKind, EvidenceRef, ExtractedPage};
use super::{evidence_text, repair_web, research, research_assessment, research_cache};
use serde_json::{json, Value};
use std::time::Instant;

const EXTERNALLY_MANAGED: &str =
    "https://packaging.python.org/en/latest/specifications/externally-managed-environments/";

#[derive(Clone, Copy)]
pub(super) struct OfficialDoc {
    pub(super) url: &'static str,
    markers: &'static [&'static str],
    pub(super) guidance: &'static str,
    pub(super) verification: Option<&'static str>,
}

pub(super) struct OfficialResult {
    pub(super) doc: OfficialDoc,
    pub(super) isolated_install: bool,
    content: Option<(ExtractedPage, EvidenceRef)>,
}

impl OfficialResult {
    fn new(doc: OfficialDoc, content: Option<ExtractedPage>, isolated_install: bool) -> Self {
        Self {
            doc,
            isolated_install,
            content: content.map(|document| {
                (
                    document,
                    EvidenceRef {
                        location: doc.url.into(),
                        section: None,
                        kind: EvidenceKind::OfficialDocumentation,
                        compatibility: Compatibility::Generic,
                    },
                )
            }),
        }
    }

    pub(super) fn repair_page(&self) -> Option<repair_web::Page<'_>> {
        let (document, source) = self.content.as_ref()?;
        Some(repair_web::Page { document, source })
    }
}

fn document(issue: &str, query: &str) -> Option<OfficialDoc> {
    if issue == "shell.command_not_found" {
        let tool = super::command_lookup::public_tool(query)?;
        return Some(OfficialDoc {
            url: tool.url,
            markers: tool.markers,
            guidance: tool.guidance,
            verification: None,
        });
    }
    Some(match (issue, query) {
        ("rust.type_mismatch", "Rust E0308 mismatched types") => OfficialDoc {
            url: "https://doc.rust-lang.org/error_codes/E0308.html",
            markers: &["error code e0308"],
            guidance: "Compare the type expected at the highlighted expression with the type the compiler found.",
            verification: None,
        },
        ("rust.type_mismatch", "Rust E0271 type mismatch") => OfficialDoc {
            url: "https://doc.rust-lang.org/error_codes/E0271.html",
            markers: &["error code e0271", "associated type"],
            guidance: "Compare the trait bound's required associated type with the type declared by the implementation.",
            verification: None,
        },
        ("", "Rust E0382 use of moved value") => OfficialDoc {
            url: "https://doc.rust-lang.org/error_codes/E0382.html",
            markers: &["error code e0382", "ownership"],
            guidance: "Find the earlier move and check whether that operation can borrow the value instead of taking ownership.",
            verification: None,
        },
        ("", "Rust E0425 cannot find value") => OfficialDoc {
            url: "https://doc.rust-lang.org/error_codes/E0425.html",
            markers: &["error code e0425", "unresolved name"],
            guidance: "Check the spelling of the unresolved identifier and whether it is declared, visible, or imported in the current scope.",
            verification: None,
        },
        ("rust.unresolved_import", "Rust E0432 unresolved import") => OfficialDoc {
            url: "https://doc.rust-lang.org/error_codes/E0432.html",
            markers: &["error code e0432"],
            guidance: "Check the highlighted import spelling, its module path, and the crate dependency when it is an external import.",
            verification: None,
        },
        ("rust.borrow_conflict", "Rust E0502 conflicting borrows") => OfficialDoc {
            url: "https://doc.rust-lang.org/error_codes/E0502.html",
            markers: &["error code e0502"],
            guidance: "Use the compiler's marked locations to check where the earlier borrow ends and where the mutable borrow starts.",
            verification: None,
        },
        ("", "git unknown command line option" | "git unknown subcommand") => OfficialDoc {
            url: "https://git-scm.com/docs/git",
            markers: &["synopsis", "git commands", "--version"],
            guidance: "Check whether the argument belongs to Git itself or its subcommand, then compare it with the options and commands listed by your installed Git.",
            verification: None,
        },
        ("", "Cargo unexpected command line argument" | "Cargo no such subcommand") => OfficialDoc {
            url: "https://doc.rust-lang.org/cargo/commands/cargo.html",
            markers: &["cargo(1)", "external tools", "--list"],
            guidance: "Check whether the argument belongs to Cargo or its subcommand. Use cargo --list to see the commands available in your installation.",
            verification: None,
        },
        ("", "Python interpreter unknown command line option") => OfficialDoc {
            url: "https://docs.python.org/3/using/cmdline.html",
            markers: &["command line and environment", "interface options", "generic options"],
            guidance: "Compare the rejected option and its position with the help for the Python interpreter you invoked. Options can differ by release and implementation.",
            verification: None,
        },
        ("git.repository_missing", _) => OfficialDoc {
            url: "https://git-scm.com/docs/git-rev-parse",
            markers: &["--show-toplevel"],
            guidance: "git rev-parse --show-toplevel inspects the working tree root.",
            verification: Some("git rev-parse --show-toplevel"),
        },
        ("git.upstream_missing", _) => OfficialDoc {
            url: "https://git-scm.com/docs/git-push",
            markers: &["--set-upstream"],
            guidance: "Review upstream tracking configuration before changing it; the documentation describes --set-upstream.",
            verification: None,
        },
        ("git.numeric_configuration", _) => OfficialDoc {
            url: "https://git-scm.com/docs/git-config",
            markers: &["--show-origin", "--name-only", "type specifier"],
            guidance: "Use Git's configuration query mode to identify which file supplies the setting, then compare its value with the requested integer type.",
            verification: None,
        },
        ("python.module_missing", _) => OfficialDoc {
            url: "https://docs.python.org/3/library/venv.html",
            markers: &["virtual environment"],
            guidance: "Compare the active Python interpreter and its virtual environment.",
            verification: None,
        },
        ("python.externally_managed", _) => OfficialDoc {
            url: EXTERNALLY_MANAGED,
            markers: &["externally-managed"],
            guidance: "Review the distribution-managed Python environment and virtual environment guidance.",
            verification: None,
        },
        ("docker.daemon_unavailable", _) => OfficialDoc {
            url: "https://docs.docker.com/reference/cli/docker/context/show/",
            markers: &["docker context show"],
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
    let visible = evidence_text::html_text(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    doc.markers.iter().all(|marker| visible.contains(marker))
}

fn supports_isolated_install(doc: OfficialDoc, bytes: &[u8]) -> bool {
    if doc.url != EXTERNALLY_MANAGED {
        return false;
    }
    let Ok(html) = std::str::from_utf8(bytes) else {
        return false;
    };
    let visible = evidence_text::html_text(html)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    visible.contains("should instead guide the end user towards using virtual environments")
        && visible.contains("create a virtual environment using python3 -m venv path/to/venv. then use path/to/venv/bin/python and path/to/venv/bin/pip")
}

pub(super) fn official(
    issue: Option<&str>,
    query: &str,
    deadline: Instant,
) -> Option<OfficialResult> {
    let doc = document(issue.unwrap_or(""), query)?;
    let directory = research_cache::location()?;
    let mut cache = research_cache::Cache::open(&directory, "official-docs")?;
    let now = research::timestamp().ok()?;
    match cache.lookup("official-docs", doc.url, now) {
        research_cache::Lookup::Hit(report) => {
            if report["results"][0]["url"].as_str() != Some(doc.url) {
                return None;
            }
            if report["content_checked"].as_bool() == Some(true)
                && (doc.url != EXTERNALLY_MANAGED || report["isolated_install"].is_boolean())
            {
                return Some(OfficialResult::new(
                    doc,
                    serde_json::from_value(report["content"].clone()).ok(),
                    doc.url == EXTERNALLY_MANAGED
                        && report["isolated_install"].as_bool() == Some(true),
                ));
            }
        }
        research_cache::Lookup::Suppressed => return None,
        research_cache::Lookup::Miss => (),
    }
    let outcome = research::supplemental_fetch(doc.url, None, deadline);
    let (matched, content, isolated_install, retry) =
        outcome.map_or((false, None, false, 0), |(status, retry, body)| {
            let matched = (200..300).contains(&status) && document_matches(doc, &body);
            let content = matched
                .then(|| {
                    std::str::from_utf8(&body)
                        .ok()
                        .map(super::dynamic_reason::extract_html)
                })
                .flatten();
            (
                matched,
                content,
                matched && supports_isolated_install(doc, &body),
                retry,
            )
        });
    let now = research::timestamp().ok()?;
    let report = matched.then(|| {
        let mut record = json!({
            "provider": "official-docs",
            "retrieved_at_unix": now,
            "network_used": true,
            "content_checked": true,
            "results": [{"url": doc.url}]
        });
        if doc.url == EXTERNALLY_MANAGED {
            record["isolated_install"] = json!(isolated_install);
        }
        // Store bounded extracted evidence with the existing entry. Oversize
        // documents still provide the verified reference without evicting it.
        if let Some(value) = content
            .as_ref()
            .and_then(|page| serde_json::to_value(page).ok())
            .filter(|page| page.to_string().len() <= 16 * 1024)
        {
            record["content"] = value;
        }
        record
    });
    let _ = cache.store("official-docs", doc.url, now, report.as_ref(), retry);
    matched.then(|| OfficialResult::new(doc, content, isolated_install))
}

// Only safe, ordinary HTTPS DNS URLs are rendered. No IP literals, userinfo,
// ports, query strings, control characters, or arbitrary destinations are used.
pub(super) fn safe_link(url: &str) -> bool {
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
    if !super::command_lookup::topic_matches(query, &title) {
        return false;
    }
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
            matches_symptom && research_assessment::relevant_subject(&subject, &title, &body)
        }
        None => research_assessment::unknown_markers(query).is_some_and(|(subject, markers)| {
            research_assessment::relevant_subject(subject, &title, &body)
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

pub(super) struct GeneralLead {
    pub(super) url: String,
    pub(super) check: Option<&'static str>,
    pub(super) content_verified: bool,
    downloaded: Option<(ExtractedPage, EvidenceRef)>,
}

impl GeneralLead {
    pub(super) fn repair_page(&self) -> Option<repair_web::Page<'_>> {
        let (document, source) = self.downloaded.as_ref()?;
        Some(repair_web::Page { document, source })
    }
}

pub(super) fn general(
    query: &str,
    issue: Option<&str>,
    facts: &research_assessment::LocalEvidence,
    deadline: Instant,
) -> Vec<GeneralLead> {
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
    inspect_links(query, issue, facts, deadline, results)
}

pub(super) fn inspect_links(
    query: &str,
    issue: Option<&str>,
    facts: &research_assessment::LocalEvidence,
    deadline: Instant,
    results: Vec<String>,
) -> Vec<GeneralLead> {
    let mut budget = super::dynamic_fetch::PageBudget::new(deadline, 1);
    let mut analyzed = false;
    results
        .into_iter()
        .filter_map(|url| {
            let destination = super::dynamic_fetch::PublicPageUrl::parse(&url).ok();
            let access = destination.as_ref().and_then(|destination| {
                (!analyzed)
                    .then(|| super::dynamic_fetch::PageBudget::authorize(destination).ok())
                    .flatten()
            });
            let Some(access) = access else {
                return Some(GeneralLead {
                    url,
                    check: None,
                    content_verified: false,
                    downloaded: None,
                });
            };
            analyzed = true;
            let Ok(public_page) = budget.fetch(&access) else {
                return Some(GeneralLead {
                    url,
                    check: None,
                    content_verified: false,
                    downloaded: None,
                });
            };
            let body = std::str::from_utf8(&public_page.body).ok()?;
            let page = super::dynamic_reason::extract_html(body);
            if !relevant(query, issue, &page.title, &page.text)
                || !facts.compatible_web(&page.title, &page.text)
            {
                return None;
            }
            let check =
                issue.and_then(|issue| research_assessment::public_manual_check(issue, &page.text));
            let source = EvidenceRef {
                location: public_page.url,
                section: None,
                // Search ranking and page markup confer no special authority.
                kind: EvidenceKind::Other,
                compatibility: Compatibility::Generic,
            };
            Some(GeneralLead {
                url,
                check,
                content_verified: true,
                downloaded: Some((page, source)),
            })
        })
        .collect()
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
    fn fixed_compiler_pages_require_supporting_visible_explanations() {
        let doc = document("", "Rust E0382 use of moved value").unwrap();
        assert!(document("rust.type_mismatch", "Rust E0382 use of moved value").is_none());
        assert!(!document_matches(
            doc,
            b"<h1>Error code E0382</h1><style>ownership</style>"
        ));
        assert!(document_matches(
            doc,
            b"<h1>Error code E0382</h1><p>Check where ownership changed.</p>"
        ));
    }

    #[test]
    fn official_syntax_docs_only_follow_exact_public_queries() {
        for (query, url) in [
            ("git unknown subcommand", "https://git-scm.com/docs/git"),
            (
                "Cargo no such subcommand",
                "https://doc.rust-lang.org/cargo/commands/cargo.html",
            ),
            (
                "Python interpreter unknown command line option",
                "https://docs.python.org/3/using/cmdline.html",
            ),
        ] {
            assert_eq!(document("", query).unwrap().url, url);
            assert!(document("", &format!("{query} private context")).is_none());
        }
    }

    #[test]
    fn command_documents_require_the_exact_topic_and_visible_evidence() {
        let issue = "shell.command_not_found";
        let query = "nvidia-smi command not found Linux";
        let doc = document(issue, query).unwrap();
        let good = b"<h1>NVIDIA-SMI</h1><p>NVIDIA System Management Interface</p>";
        let hidden = b"<script>nvidia-smi</script><p>System Management Interface</p>";
        assert!(document_matches(doc, good));
        assert!(!document_matches(doc, hidden));
        assert!(document(issue, "nvidia-smi private").is_none());
        assert!(!relevant(
            query,
            Some(issue),
            "other command not found",
            "nvidia-smi"
        ));
        assert!(relevant(
            query,
            Some(issue),
            "nvidia-smi command not found",
            ""
        ));
    }

    #[test]
    fn official_docs_require_visible_document_content() {
        let doc = document("git.repository_missing", "").unwrap();
        assert!(document_matches(doc, b"<p>--show-toplevel</p>"));
        assert!(!document_matches(doc, b"<script>--show-toplevel</script>"));
        assert!(!document_matches(doc, b"<p>Unrelated page</p>"));
        assert!(document("unknown", "").is_none());
    }

    #[test]
    fn isolated_install_requires_visible_affirmative_guidance() {
        let doc = document("python.externally_managed", "").unwrap();
        let rule =
            "The installer should instead guide the end user towards using virtual environments.";
        let steps = "Create a virtual environment using <code>python3 -m venv path/to/venv</code>. Then use <code>path/to/venv/bin/python</code> and <code>path/to/venv/bin/pip</code>.";
        let content = format!("<p>{rule}</p><p>{steps}</p>");
        assert!(supports_isolated_install(doc, content.as_bytes()));
        assert!(!supports_isolated_install(doc, rule.as_bytes()));
        assert!(!supports_isolated_install(
            doc,
            format!("<p>{rule}</p><script>{steps}</script>").as_bytes()
        ));
        assert!(!supports_isolated_install(
            document("git.repository_missing", "").unwrap(),
            content.as_bytes()
        ));
    }
}
