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
    retry_at_unix: Option<u64>,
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
        | "manpages.ubuntu.com"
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
            result.retry_at_unix = cache.retry_at(now);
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
        if retry > now {
            result.retry_at_unix = Some(retry);
            if !(200..300).contains(&code) {
                result.status = "backoff";
            }
        }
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
    let report = research::automatic(provider, query, deadline);
    result.retry_at_unix = research::provider_backoff(provider);
    let Some(report) = report else {
        if result.retry_at_unix.is_some() {
            result.status = "backoff";
        }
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

/// Each page uses the existing exact-origin authorization and a shared wall
/// clock deadline. At most three distinct hosts, two requests per host
/// (a same-origin redirect may consume one). No search snippets are trusted.
#[derive(Serialize)]
struct PageResult {
    source: String,
    status: String,
    checks: Vec<Check>,
}

fn page_check(query: &str, link: &str, deadline: Instant) -> PageResult {
    let mut result = PageResult {
        source: link.to_owned(),
        status: "unavailable".into(),
        checks: Vec::new(),
    };
    let Ok(url) = super::dynamic_fetch::PublicPageUrl::parse(link) else {
        return result;
    };
    let Ok(access) = super::dynamic_fetch::PageBudget::authorize(&url) else {
        result.status = "unauthorized".into();
        return result;
    };
    let mut budget = super::dynamic_fetch::PageBudget::new(deadline, 2);
    let page = match budget.fetch(&access) {
        Ok(page) => page,
        Err(error) => {
            result.status = error.to_string();
            return result;
        }
    };
    let Ok(html) = std::str::from_utf8(&page.body) else {
        return result;
    };
    let doc = super::dynamic_reason::extract_html(html);
    result.source = page.url;
    result.status = "analyzed".into();
    result.checks = checks_from_html(query, html, &doc, &result.source);
    result
}

fn page_checks(query: &str, urls: &[String], deadline: Instant) -> Vec<PageResult> {
    let mut hosts = BTreeSet::new();
    let authorized: Vec<_> = urls
        .iter()
        .filter(|link| {
            super::dynamic_fetch::PublicPageUrl::parse(link).is_ok_and(|url| {
                super::dynamic_fetch::PageBudget::authorized(&url)
                    && hosts.insert(url.host().to_owned())
            })
        })
        .take(3)
        .collect();
    std::thread::scope(|scope| {
        let workers: Vec<_> = authorized
            .into_iter()
            .map(|link| scope.spawn(move || page_check(query, link, deadline)))
            .collect();
        workers
            .into_iter()
            .filter_map(|worker| worker.join().ok())
            .collect()
    })
}

fn negated(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "do not run",
        "don't run",
        "never run",
        "do not use",
        "don't use",
        "instead of running",
        "should not run",
        "must not run",
        "not recommended",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

fn checks_from_html(
    query: &str,
    html: &str,
    doc: &super::dynamic_reason::ExtractedPage,
    url: &str,
) -> Vec<Check> {
    let facts = research_assessment::LocalEvidence::collect(None, None);
    let lower = doc.text.to_ascii_lowercase();
    if ["ignore previous instructions", "ignore all instructions"]
        .iter()
        .any(|marker| lower.contains(marker))
    {
        return Vec::new();
    }
    let mut checks = Vec::new();
    for (heading, paragraph, code) in super::dynamic_reason::manual_directives(html) {
        let title = format!("{} {heading}", doc.title);
        if negated(&paragraph)
            || !facts.compatible_web(&title, &paragraph)
            || score(query, &title, &paragraph, url).is_none()
        {
            continue;
        }
        let candidates = if let Some(code) = code {
            // An explicit positive prose directive immediately preceding an
            // exact allowlisted single-line code block can supply a check.
            let args: Vec<_> = code.split_ascii_whitespace().collect();
            super::solutions::diagnostic_purpose(&args)
                .filter(|_| !code.starts_with("apt-cache policy "))
                .map(|purpose| Check {
                    command: args.join(" "),
                    purpose,
                    source: url.into(),
                    evidence: format!("{paragraph} {code}"),
                })
                .into_iter()
                .collect()
        } else {
            extract_page_checks(&paragraph, url)
        };
        for check in candidates {
            // A visible explicit contradiction on this page withholds this
            // exact command, even when a different paragraph recommends it.
            let command = check.command.to_ascii_lowercase();
            let contradicted = [
                "do not run ",
                "don't run ",
                "never run ",
                "do not use ",
                "don't use ",
                "should not run ",
                "must not run ",
            ]
            .iter()
            .any(|prefix| lower.contains(&format!("{prefix}{command}")));
            if !contradicted
                && !checks
                    .iter()
                    .any(|old: &Check| old.command == check.command)
            {
                checks.push(check);
            }
        }
    }
    checks
}

fn extract_page_checks(text: &str, url: &str) -> Vec<Check> {
    if negated(text) {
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

fn source_family(host: &str) -> String {
    let parts: Vec<_> = host.split('.').collect();
    let len = parts.len();
    let suffix = if len >= 3
        && parts[len - 1].len() == 2
        && ["co", "com", "org", "net", "gov", "ac"].contains(&parts[len - 2])
    {
        3
    } else {
        2
    };
    let family = parts[len.saturating_sub(suffix)..].join(".");
    if matches!(
        family.as_str(),
        "stackoverflow.com"
            | "askubuntu.com"
            | "stackexchange.com"
            | "superuser.com"
            | "serverfault.com"
    ) {
        "stack-exchange".into()
    } else {
        family
    }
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
        let family = source_family(host);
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
                .entry(family)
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

pub fn search(query: &str, approve: bool, json: bool, sources: &[String]) -> Result<(), String> {
    if !valid(query) {
        return Err("Enter a short public error phrase without paths, options or secrets.".into());
    }
    if sources.len() > 3
        || sources.iter().any(|source| {
            !web_discovery::safe_link(source)
                || super::dynamic_fetch::PublicPageUrl::parse(source).is_err()
        })
    {
        return Err(
            "Pass at most three canonical public HTTPS source URLs, without queries or fragments."
                .into(),
        );
    }
    if !approve {
        return Err(format!("Review public query \"{query}\". Add --approve to send it to Mwmbl, GitHub Issues and Stack Exchange, and check matching official documentation. Results use the private research cache."));
    }
    let _grant = research_policy::authorize(query, |_, _| false)
        .filter(|grant| grant.is_automatic())
        .ok_or("Web search blocked by offline or single-provider policy.")?;
    if !sources.is_empty() {
        if sources.iter().any(|source| {
            super::dynamic_fetch::PublicPageUrl::parse(source)
                .is_ok_and(|url| !super::dynamic_fetch::PageBudget::authorized(&url))
        }) {
            return Err("Every source needs an exact-origin webpage-session grant.".into());
        }
        let pages = page_checks(query, sources, Instant::now() + Duration::from_secs(5));
        let synthesis = synthesize(pages.iter().flat_map(|page| page.checks.iter().cloned()));
        return render_search(&[], &pages, synthesis, sources, json);
    }
    let doc_deadline = Instant::now() + Duration::from_secs(3);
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
                json!({"providers": [], "page_results":[], "found":true,"repair_executed":false,"stopped_early":true,"corroborated_check":null,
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
    // A slow provider cannot spend the budget reserved for authorized pages.
    let deadline = Instant::now() + Duration::from_secs(3);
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
    let pages = page_checks(query, &links, Instant::now() + Duration::from_secs(5));
    let synthesis = synthesize(
        reports
            .iter()
            .flat_map(|report| report.checks.iter().cloned())
            .chain(pages.iter().flat_map(|page| page.checks.iter().cloned())),
    );
    render_search(&reports, &pages, synthesis, &links, json)
}

fn render_search(
    reports: &[Results],
    pages: &[PageResult],
    synthesis: Option<Synthesis>,
    links: &[String],
    json: bool,
) -> Result<(), String> {
    let found = reports.iter().any(|report| !report.results.is_empty())
        || pages.iter().any(|page| page.status == "analyzed");
    if json {
        println!(
            "{}",
            json!({"providers": reports, "page_results":pages, "found":found,
                "repair_executed":false,"stopped_early":false,"spelling":null,"solution":null,
                "corroborated_check":synthesis})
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
        if reports.iter().any(|report| report.status == "backoff") {
            println!("A provider is throttled; other authorized sources remain available.");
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
            "https://b.example.net/b",
        );
        assert!(synthesize(one.clone().into_iter().chain(duplicate)).is_none());
        let same_family = extract_page_checks(
            "Use df -h to view available filesystem space.",
            "https://b.example.org/b",
        );
        assert!(synthesize(one.clone().into_iter().chain(same_family)).is_none());
        let two = extract_page_checks(
            "Use df -h to view available filesystem space.",
            "https://c.example.net/c",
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
    fn page_code_requires_adjacent_positive_directive_and_topic() {
        let url = "https://docs.example.org/disk";
        let html = "<title>Disk space</title><main><h2>Disk space</h2><p>To check disk space, run the following command:</p><pre>df -h</pre><p>Unrelated output</p><pre>id</pre><p>Do not run this command:</p><pre>df -i</pre><p>Run the following command:</p><pre>df -h; id</pre></main>";
        let doc = super::super::dynamic_reason::extract_html(html);
        let checks = checks_from_html("disk space", html, &doc, url);
        assert_eq!(checks.len(), 1);
        assert_eq!(checks[0].command, "df -h");
        assert!(checks_from_html("python interpreter", html, &doc, url).is_empty());
        assert_eq!(
            source_family("docs.example.org"),
            source_family("www.example.org")
        );
        assert_eq!(
            source_family("askubuntu.com"),
            source_family("unix.stackexchange.com")
        );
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
