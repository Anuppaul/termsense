//! Keyless index search. Only canonical links leave this layer. Neither a
//! snippet nor a title can become an executable instruction.
use super::{research, research_assessment, research_cache, research_policy, web_discovery};
use research::Provider;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

const INDEX: &str = "mwmbl";
const LIMIT: usize = 5;

#[derive(Default, Serialize)]
pub(super) struct Results {
    provider: &'static str,
    status: &'static str,
    results: Vec<String>,
    checks: Vec<Check>,
}

#[derive(Clone, Serialize)]
struct Check {
    command: String,
    purpose: &'static str,
    source: String,
    #[serde(skip)]
    evidence: String,
}

fn terms(s: &str) -> BTreeSet<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 2)
        .map(str::to_lowercase)
        .filter(|s| {
            !matches!(
                s.as_str(),
                "an" | "the"
                    | "how"
                    | "to"
                    | "in"
                    | "on"
                    | "of"
                    | "and"
                    | "with"
                    | "for"
                    | "is"
                    | "it"
                    | "my"
                    | "fix"
                    | "troubleshooting"
            )
        })
        .collect()
}

fn score(query: &str, title: &str, body: &str, url: &str) -> Option<usize> {
    if title.len() > 2000 || body.len() > 8000 || !web_discovery::safe_link(url) {
        return None;
    }
    let label = format!("{title} {url}").to_ascii_lowercase();
    if [
        "benchmark",
        " review",
        "/review-",
        "-review-",
        "topology",
        "-output/",
        "/gallery/",
        "/images/",
    ]
    .iter()
    .any(|marker| label.contains(marker))
        && !["benchmark", "review", "topology", "output"]
            .iter()
            .any(|word| terms(query).contains(*word))
    {
        return None;
    }
    let keywords = terms(query);
    let heading = terms(title);
    let content = terms(body);
    let h = keywords.intersection(&heading).count();
    let total = keywords
        .iter()
        .filter(|k| heading.contains(*k) || content.contains(*k))
        .count();
    if h == 0 || total * 3 < keywords.len() * 2 {
        return None;
    }
    let generic = [
        "linux", "command", "not", "found", "error", "no", "such", "unable", "failed",
    ];
    let subject = query
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .find(|s| keywords.contains(s) && !generic.contains(&s.as_str()));
    if subject.is_some_and(|s| !heading.contains(&s) && !content.contains(&s)) {
        return None;
    }
    if !super::command_lookup::topic_matches(query, &title.to_lowercase()) {
        return None;
    }
    let boost = match url.split('/').nth(2)? {
        "docs.python.org"
        | "docs.nvidia.com"
        | "doc.rust-lang.org"
        | "docs.docker.com"
        | "manpages.debian.org"
        | "www.freedesktop.org"
        | "kubernetes.io"
        | "nodejs.org"
        | "curl.se"
        | "www.gnu.org"
        | "packaging.python.org" => 6,
        _ => 0,
    };
    Some(h * 3 + total + boost)
}

fn rank(
    query: &str,
    body: &Value,
    issue: Option<&str>,
    facts: Option<&research_assessment::LocalEvidence>,
) -> Vec<String> {
    let Some(rows) = body["results"].as_array() else {
        return Vec::new();
    };
    let mut ranked: Vec<_> = rows
        .iter()
        .take(40)
        .filter_map(|item| {
            let url = item["url"].as_str()?.split(['?', '#']).next()?;
            let title = item["title"].as_str()?;
            let body = item["content"].as_str()?;
            let score = score(query, title, body, url)?;
            if facts.is_some_and(|f| !f.compatible_web(title, body)) {
                return None;
            }
            if let Some(issue) = issue {
                let markers = research_assessment::symptom_markers(issue);
                let text = format!("{title} {body}").to_lowercase();
                if !markers.is_empty()
                    && !markers
                        .iter()
                        .any(|m| research_assessment::contains_phrase(&text, m))
                {
                    return None;
                }
            }
            Some((score, url))
        })
        .collect();
    ranked.sort_by_key(|item| std::cmp::Reverse(item.0));
    let mut seen = BTreeSet::new();
    let mut hosts = BTreeSet::new();
    ranked
        .into_iter()
        .filter(|(_, url)| {
            seen.insert(url.trim_end_matches('/'))
                && url.split('/').nth(2).is_some_and(|host| hosts.insert(host))
        })
        .take(LIMIT)
        .map(|(_, url)| url.to_string())
        .collect()
}

fn index(
    query: &str,
    issue: Option<&str>,
    facts: Option<&research_assessment::LocalEvidence>,
    deadline: Instant,
) -> Option<Results> {
    let directory = research_cache::location()?;
    let mut cache = research_cache::Cache::open(&directory, INDEX)?;
    let now = research::timestamp().ok()?;
    let key = format!(
        "v2|{}|{query}",
        issue.unwrap_or(if facts.is_some() { "auto" } else { "manual" })
    );
    let mut result = Results {
        provider: INDEX,
        status: "unavailable",
        ..Results::default()
    };
    match cache.lookup(INDEX, &key, now) {
        research_cache::Lookup::Hit(record) => {
            result.status = "cache";
            result.results = record["results"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .filter(|s| web_discovery::safe_link(s))
                .take(LIMIT)
                .map(str::to_owned)
                .collect();
            return Some(result);
        }
        research_cache::Lookup::Suppressed => {
            result.status = "backoff";
            return Some(result);
        }
        research_cache::Lookup::Miss => (),
    }
    let url = format!(
        "https://api.mwmbl.org/api/v2/search/?q={}",
        research::encode(query)
    );
    let response = research::supplemental_fetch(&url, None, deadline);
    let mut retry = 0;
    if let Some((code, after, bytes)) = response {
        retry = after;
        if (200..300).contains(&code) {
            if let Ok(data) = serde_json::from_slice::<Value>(&bytes) {
                if data["results"].is_array() {
                    result.status = "live";
                    result.results = rank(query, &data, issue, facts);
                }
            }
        }
    }
    let record = (!result.results.is_empty()).then(|| {
        json!({
            "provider": INDEX, "retrieved_at_unix": now, "results": result.results
        })
    });
    let _ = cache.store(INDEX, &key, now, record.as_ref(), retry);
    Some(result)
}

pub(super) fn discover(
    query: &str,
    issue: Option<&str>,
    facts: &research_assessment::LocalEvidence,
    deadline: Instant,
) -> Vec<web_discovery::GeneralLead> {
    let Some(data) = index(query, issue, Some(facts), deadline) else {
        return vec![];
    };
    let mut links = data.results;
    if links.is_empty() && data.status == "live" && Instant::now() < deadline {
        // A general index may miss long phrases. Retry with a short, public
        // topic only for automatic grants. Never rewrite approved manual text.
        let shorter = match issue {
            Some("python.module_missing") => Some("Python ModuleNotFoundError"),
            Some("apt.package_unavailable") => Some("unable to locate package"),
            Some("storage.allocation_failed") => Some("no space left on device"),
            Some("docker.daemon_unavailable") => Some("docker daemon"),
            Some("network.dns_resolution") => Some("could not resolve host"),
            Some("shell.command_not_found") => {
                super::command_lookup::public_tool(query).map(|tool| tool.name)
            }
            _ => None,
        };
        if let Some(retry) = shorter.filter(|short| *short != query) {
            if let Some(page) = index(retry, issue, Some(facts), deadline) {
                links = page.results;
            }
        }
    }
    web_discovery::inspect_links(query, issue, facts, deadline, links)
}

fn community(provider: Provider, query: &str, deadline: Instant) -> Results {
    let name = match provider {
        Provider::Github => "github",
        Provider::AskUbuntu => "ask-ubuntu",
        Provider::StackOverflow => "stack-overflow",
    };
    let mut result = Results {
        provider: name,
        status: "unavailable",
        ..Results::default()
    };
    let Some(report) = research::automatic(provider, query, deadline) else {
        return result;
    };
    result.status = if report.cached { "cache" } else { "live" };
    let facts = research_assessment::LocalEvidence::collect(None, None);
    if let Some(items) = report.report["results"].as_array() {
        for item in items.iter().take(LIMIT) {
            let (Some(url), Some(title), Some(body), Some(kind)) = (
                item["url"].as_str(),
                item["title"].as_str(),
                item["evidence"].as_str(),
                item["source_type"].as_str(),
            ) else {
                continue;
            };
            if !research_assessment::canonical_source(provider, url, kind)
                || score(query, title, body, url).is_none()
                || !facts.compatible_web(title, body)
            {
                continue;
            }
            result.results.push(url.into());
            if kind == "answer"
                && item["is_accepted"].as_bool() == Some(true)
                && item["score"].as_i64().is_some_and(|n| n > 0)
            {
                for check in extract_page_checks(body, url) {
                    if !result.checks.iter().any(|old| old.command == check.command) {
                        result.checks.push(check);
                    }
                }
            }
        }
    }
    result
}

/// Visible webpage content is evidence only. A matching directive must occur
/// on a relevant page, and a second distinct source must corroborate it.
fn page_checks(query: &str, urls: &[String], deadline: Instant) -> Vec<Check> {
    let mut budget = super::dynamic_fetch::PageBudget::new(deadline, 3);
    let facts = research_assessment::LocalEvidence::collect(None, None);
    let mut checks = Vec::new();
    for link in urls {
        let Ok(url) = super::dynamic_fetch::PublicPageUrl::parse(link) else {
            continue;
        };
        let Ok(access) = super::dynamic_fetch::PageBudget::authorize(&url) else {
            continue;
        };
        let Ok(page) = budget.fetch(&access) else {
            continue;
        };
        let Ok(html) = std::str::from_utf8(&page.body) else {
            continue;
        };
        let doc = super::dynamic_reason::extract_html(html);
        if !facts.compatible_web(&doc.title, &doc.text)
            || score(query, &doc.title, &doc.text, &page.url).is_none()
        {
            continue;
        }
        checks.extend(extract_page_checks(&doc.text, &page.url));
    }
    checks
}

fn extract_page_checks(text: &str, url: &str) -> Vec<Check> {
    let lower = text.to_ascii_lowercase();
    if [
        "do not run",
        "don't run",
        "never run",
        "do not use",
        "don't use",
        "instead of running",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
    {
        return Vec::new();
    }
    let directives = super::solutions::evidence_clauses(text)
        .filter(|clause| {
            ["run ", "use ", "try ", "check with ", "verify with "]
                .iter()
                .any(|prefix| clause.to_ascii_lowercase().starts_with(prefix))
        })
        .collect::<Vec<_>>()
        .join("\n");
    super::solutions::extract_checks(&directives)
        .into_iter()
        .filter(|check| !check.command.starts_with("apt-cache policy "))
        .map(|check| Check {
            command: check.command,
            purpose: check.purpose,
            source: url.to_owned(),
            evidence: directives.split_whitespace().collect::<Vec<_>>().join(" "),
        })
        .collect()
}

#[derive(Serialize)]
struct Synthesis {
    check: String,
    purpose: &'static str,
    sources: Vec<String>,
}

fn synthesize(checks: impl IntoIterator<Item = Check>) -> Option<Synthesis> {
    let mut groups = BTreeMap::<String, (&'static str, BTreeMap<String, (String, String)>)>::new();
    for item in checks {
        let Some(host) = item.source.split('/').nth(2) else {
            continue;
        };
        if !web_discovery::safe_link(&item.source) {
            continue;
        }
        // Stack Exchange sites are one source family.
        let family = if matches!(host, "stackoverflow.com" | "askubuntu.com") {
            "stack-exchange"
        } else {
            host
        };
        let group = groups
            .entry(item.command)
            .or_insert((item.purpose, BTreeMap::new()));
        if !group
            .1
            .values()
            .any(|(_, evidence)| evidence == &item.evidence)
        {
            group
                .1
                .entry(family.to_owned())
                .or_insert((item.source, item.evidence));
        }
    }
    let mut confirmed = groups
        .into_iter()
        .filter(|(_, (_, sources))| sources.len() >= 2);
    let (check, (purpose, sources)) = confirmed.next()?;
    if confirmed.next().is_some() {
        return None;
    }
    Some(Synthesis {
        check,
        purpose,
        sources: sources
            .into_values()
            .map(|(source, _)| source)
            .take(2)
            .collect(),
    })
}

fn valid(query: &str) -> bool {
    query.len() <= 160
        && !terms(query).is_empty()
        && query.split_whitespace().count() <= 20
        && query.split_whitespace().all(|term| term.len() <= 36)
        && query
            .chars()
            .all(|c| c.is_alphanumeric() || " -+._".contains(c))
        && !query.to_lowercase().split_whitespace().any(|w| {
            matches!(
                w,
                "token" | "password" | "secret" | "authorization" | "bearer" | "apikey"
            ) || w.starts_with("--")
        })
}

pub fn search(query: &str, approve: bool, json: bool) -> Result<(), String> {
    if !valid(query) {
        return Err("Enter a short public error phrase without paths, options or secrets.".into());
    }
    if !approve {
        return Err(format!("Review public query \"{query}\". Add --approve to send it to Mwmbl, GitHub Issues and Stack Exchange, and check matching official documentation. Results use the private research cache."));
    }
    let _grant = research_policy::authorize(query, |_, _| false)
        .filter(|grant| grant.is_automatic())
        .ok_or("Web search blocked by offline or single-provider policy.")?;
    let deadline = Instant::now() + Duration::from_secs(6);
    let doc_deadline = deadline.min(Instant::now() + Duration::from_secs(2));
    let topic = super::resolution::from_query(query);
    let tool = super::command_lookup::search_topic(query);
    let spelling = tool.and_then(|tool| {
        web_discovery::official(Some("shell.command_not_found"), tool.query, doc_deadline)?;
        Some((tool.name, tool.url, tool.guidance))
    });
    let solution = topic.and_then(|plan| {
        let result = web_discovery::official(Some(plan.issue), query, doc_deadline)?;
        Some((plan, result.doc.url))
    });
    if spelling.is_some() || solution.is_some() {
        if json {
            println!(
                "{}",
                json!({"providers": [], "found":true,"repair_executed":false,"stopped_early":true,"corroborated_check":null,
                "spelling": spelling.map(|(name,source,guidance)| json!({"command":name,"source":source,"guidance":guidance})),
                "solution": solution.map(|(plan,source)| json!({"source":source,"manual":plan}))})
            );
        } else if let Some((name, source, guidance)) = spelling {
            println!("Documented command: {name}\nManual check: command -v -- {name}\n{guidance}\nSource: {source}");
        } else if let Some((plan, source)) = solution {
            println!(
                "Manual check: {}\nConditional solution: {}\nVerify: {}\nSource: {}",
                plan.check, plan.action, plan.verify, source
            );
        }
        return Ok(());
    }
    let reports = std::thread::scope(|s| {
        let web = s.spawn(|| index(query, None, None, deadline));
        let github = s.spawn(|| community(Provider::Github, query, deadline));
        let mut all = vec![community(Provider::StackOverflow, query, deadline)];
        if Instant::now() < deadline {
            all.push(community(Provider::AskUbuntu, query, deadline));
        }
        if let Ok(result) = github.join() {
            all.push(result);
        }
        all.insert(
            0,
            web.join().ok().flatten().unwrap_or(Results {
                provider: INDEX,
                status: "unavailable",
                ..Results::default()
            }),
        );
        all
    });
    let links: Vec<_> = reports
        .iter()
        .flat_map(|report| report.results.iter().cloned())
        .collect();
    let pages = page_checks(query, &links, deadline);
    let synthesis = synthesize(
        reports
            .iter()
            .flat_map(|report| report.checks.iter().cloned())
            .chain(pages),
    );
    let found = !links.is_empty();
    if json {
        println!(
            "{}",
            json!({"providers": reports, "found":found, "repair_executed":false,
            "stopped_early":false,"spelling":null,"solution":null,"corroborated_check":synthesis})
        );
    } else if let Some(check) = synthesis {
        println!("Corroborated manual check: {}\n{}\nVerify: compare the result with the original failure.",check.check,check.purpose);
        for source in check.sources {
            println!("Source: {source}");
        }
    } else {
        println!("No verified solution yet. Inspect the local error before changing anything.");
        let mut seen = BTreeSet::new();
        for link in links
            .iter()
            .filter(|url| url.split('/').nth(2).is_some_and(|host| seen.insert(host)))
            .take(2)
        {
            println!("Relevant lead (unverified): {link}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthesis_requires_two_distinct_directives_and_abstains_on_conflicts() {
        let one = extract_page_checks(
            "Run df -h to inspect disk space.",
            "https://a.example.org/a",
        );
        let duplicate = extract_page_checks(
            "Run df -h to inspect disk space.",
            "https://b.example.org/b",
        );
        assert!(synthesize(one.clone().into_iter().chain(duplicate)).is_none());
        let two = extract_page_checks(
            "Use df -h to view available filesystem space.",
            "https://c.example.org/c",
        );
        assert_eq!(
            synthesize(one.into_iter().chain(two)).unwrap().check,
            "df -h"
        );
        assert!(
            extract_page_checks("Do not run df -h. Run df -h.", "https://a.example.org/a")
                .is_empty()
        );
        assert!(extract_page_checks("df -h", "https://a.example.org/a").is_empty());
    }

    #[test]
    fn spelling_requires_a_supported_public_topic() {
        assert_eq!(
            super::super::command_lookup::search_topic("NVIDIA SMI")
                .unwrap()
                .name,
            "nvidia-smi"
        );
        assert!(super::super::command_lookup::search_topic("nvidia-smi --token").is_none());
    }

    #[test]
    fn rank_by_coverage_and_authority_without_unrelated_or_duplicate_links() {
        let data = json!({"results":[
            {"title":"nvidia-smi command not found Linux benchmark review","content":"command not found", "url":"https://example.org/review-foo"},
            {"title":"NVIDIA driver command not found Linux","content":"command not found", "url":"https://example.org/wrong"},
            {"title":"nvidia-smi command not found Linux","content":"CUDA","url":"https://example.org/q#foo"},
            {"title":"nvidia-smi command not found Linux","content":"CUDA","url":"https://docs.nvidia.com/a"},
            {"title":"nvidia-smi command not found Linux","content":"CUDA","url":"https://example.org/q"},
            {"title":"nvidia-smi command not found Linux","content":"CUDA","url":"https://127.0.0.1/x"}
        ]});
        assert_eq!(
            rank(
                "nvidia-smi command not found Linux",
                &data,
                Some("shell.command_not_found"),
                None
            ),
            ["https://docs.nvidia.com/a", "https://example.org/q"]
        );
        assert!(valid("Python ModuleNotFoundError"));
        for text in [
            "--token secret",
            "password secret",
            "/tmp/personal",
            "foo;id",
            "a\nb",
        ] {
            assert!(!valid(text));
        }
    }
}
