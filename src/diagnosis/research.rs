//! Approved research request construction and bounded HTTPS transport.
use super::research_cache::{self, Cache, Lookup};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use ureq::http::{HeaderMap, Uri};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{
    ConnectionDetails, Connector, DefaultConnector, NextTimeout, Transport,
};

const DEADLINE_SECONDS: u64 = 15;
const MAX_REQUESTS: u64 = 3;
pub(super) const AUTOMATIC_TIMEOUT: Duration = Duration::from_secs(2);
const STACK_QUOTA_RESET_DELAY: u64 = 24 * 60 * 60;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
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

pub(super) fn encode(query: &str) -> String {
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

fn transport_config(remaining: Duration, https_only: bool) -> ureq::config::Config {
    ureq::Agent::config_builder()
        .https_only(https_only)
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(remaining))
        .timeout_resolve(Some(remaining.min(Duration::from_secs(5))))
        .timeout_connect(Some(remaining.min(Duration::from_secs(8))))
        .build()
}

#[derive(Debug, Default)]
struct PublicResolver(DefaultResolver);

impl Resolver for PublicResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        if !matches!(
            uri.authority().map(|authority| authority.as_str()),
            Some(
                "api.github.com"
                    | "api.stackexchange.com"
                    | "api.search.brave.com"
                    | "api.mwmbl.org"
                    | "nodejs.org"
                    | "git-scm.com"
                    | "docs.python.org"
                    | "docs.docker.com"
                    | "doc.rust-lang.org"
                    | "packaging.python.org"
                    | "docs.nvidia.com"
                    | "www.freedesktop.org"
                    | "manpages.debian.org"
                    | "kubernetes.io"
            )
        ) || uri.scheme_str() != Some("https")
        {
            return Err(ureq::Error::HostNotFound);
        }
        let candidates = self.0.resolve(uri, config, timeout)?;
        let mut addresses = self.empty();
        for &address in &candidates {
            if public_address(address.ip()) {
                addresses.push(address);
            }
        }
        if addresses.is_empty() {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(addresses)
    }
}

fn public_address(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(ip) => {
            let [a, b, _, _] = ip.octets();
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_documentation()
                && !(a == 0
                    || a >= 224
                    || (a == 100 && (64..=127).contains(&b))
                    || (a == 198 && (18..=19).contains(&b)))
        }
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            a & 0xe000 == 0x2000 && !(a == 0x2001 && b == 0x0db8) && a != 0x2002
        }
    }
}

#[derive(Debug)]
struct TimedConnector {
    inner: DefaultConnector,
    connected: Arc<Mutex<Option<Instant>>>,
}

impl Connector for TimedConnector {
    type Out = Box<dyn Transport>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<()>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        let transport = self.inner.connect(details, chained)?;
        // ureq's default Rustls connector completes the TLS handshake before returning.
        if transport
            .as_ref()
            .is_some_and(|transport| transport.is_tls())
        {
            *self.connected.lock().expect("connection timing mutex") = Some(Instant::now());
        }
        Ok(transport)
    }
}

fn request_with_agent(
    agent: &ureq::Agent,
    url: &str,
) -> Result<ureq::http::Response<ureq::Body>, String> {
    agent
        .get(url)
        .header("Accept", "application/json")
        .header(
            "User-Agent",
            concat!("TermSense/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|_| {
            "Research HTTPS request failed; check connectivity and retry manually.".to_string()
        })
}

fn read_body(response: &mut ureq::http::Response<ureq::Body>) -> Result<Vec<u8>, String> {
    use std::io::Read;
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

fn fetch(url: &str, deadline: Instant) -> Result<Vec<u8>, String> {
    // Explicit requests and automatic searches share provider-wide backoff,
    // including Stack Overflow and Ask Ubuntu. Do not rotate providers to
    // evade a shared quota and do not hold a terminal open waiting for reset.
    let bucket = if url.starts_with("https://api.github.com/") {
        "github"
    } else {
        "stack-exchange"
    };
    let directory = research_cache::location().ok_or("Private research cache unavailable.")?;
    let mut cache = Cache::open(&directory, bucket).ok_or("Research provider is busy.")?;
    let now = timestamp()?;
    if let Some(retry) = cache.retry_at(now) {
        return Err(format!(
            "Research provider backoff active until Unix time {retry}; no request sent."
        ));
    }
    let response = automatic_fetch(url, deadline)
        .ok_or("Research response unavailable or deadline exhausted.")?;
    let now = timestamp()?;
    let mut retry = response.retry_at;
    if bucket == "stack-exchange" {
        if let Ok(bytes) = &response.bytes {
            retry = retry.max(stack_retry_at(bytes, now));
        }
    }
    if retry > now {
        cache
            .store(bucket, "provider-backoff", now, None, retry)
            .map_err(|_| "Could not persist provider backoff.")?;
    }
    if matches!(response.status, 403 | 429) {
        return Err(
            "Research provider denied or rate-limited the request; no automatic retry.".into(),
        );
    }
    if !(200..300).contains(&response.status) {
        return Err(format!(
            "Research provider returned HTTP {}; no automatic retry.",
            response.status
        ));
    }
    response.bytes
}

pub(super) struct ResearchResult {
    pub(super) report: Value,
    pub(super) cached: bool,
    pub(super) connection: Option<Duration>,
    pub(super) response: Option<Duration>,
    pub(super) normalization: Duration,
}

struct AutomaticResponse {
    status: u16,
    retry_at: u64,
    bytes: Result<Vec<u8>, String>,
    connection: Option<Duration>,
    response: Option<Duration>,
}

// Retry-After accepts seconds or an IMF-fixdate (UTC). A malformed date
// must not become an immediate retry. No network or locale-dependent parsing.
fn retry_after_at(value: &str, now: u64) -> Option<u64> {
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(now.saturating_add(seconds));
    }
    let mut fields = value.split_ascii_whitespace();
    let weekday = fields.next()?;
    if !["Mon,", "Tue,", "Wed,", "Thu,", "Fri,", "Sat,", "Sun,"].contains(&weekday) {
        return None;
    }
    let day = fields.next()?.parse::<u64>().ok()?;
    let month_name = fields.next()?;
    let month = "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec"
        .split_ascii_whitespace()
        .position(|month| month == month_name)?;
    let year = fields.next()?.parse::<u64>().ok()?;
    if !(1970..=9999).contains(&year) {
        return None;
    }
    let mut clock = fields.next()?.split(':');
    let hour = clock.next()?.parse::<u64>().ok()?;
    let minute = clock.next()?.parse::<u64>().ok()?;
    let second = clock.next()?.parse::<u64>().ok()?;
    if clock.next().is_some()
        || fields.next() != Some("GMT")
        || fields.next().is_some()
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let feb = 28 + u64::from(leap);
    let lengths = [31, feb, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if day == 0 || day > lengths[month] {
        return None;
    }
    let before_year = |year: u64| {
        let previous = year - 1;
        previous * 365 + previous / 4 - previous / 100 + previous / 400
    };
    let days =
        before_year(year) - before_year(1970) + lengths[..month].iter().sum::<u64>() + day - 1;
    Some(days * 86400 + hour * 3600 + minute * 60 + second)
}

fn http_retry_at(headers: &HeaderMap, status: u16, now: u64) -> u64 {
    let header = |name| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())?
            .parse::<u64>()
            .ok()
    };
    let retry_after = headers
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| retry_after_at(value, now));
    let reset_at = (header("x-ratelimit-remaining") == Some(0))
        .then(|| header("x-ratelimit-reset"))
        .flatten()
        .filter(|reset| *reset > now);
    retry_after
        .into_iter()
        .chain(reset_at)
        .max()
        .unwrap_or(0)
        .max(if matches!(status, 403 | 429) {
            now.saturating_add(research_cache::RETRY_DELAY)
        } else {
            0
        })
}

fn stack_retry(backoff: Option<u64>, quota: Option<u64>, now: u64) -> u64 {
    let delay = backoff.unwrap_or(0).max(if quota == Some(0) {
        STACK_QUOTA_RESET_DELAY
    } else {
        0
    });
    if delay == 0 {
        return 0;
    }
    now.saturating_add(delay)
}

fn stack_retry_at(bytes: &[u8], now: u64) -> u64 {
    #[derive(Deserialize)]
    struct Limits {
        backoff: Option<u64>,
        quota_remaining: Option<u64>,
    }
    serde_json::from_slice::<Limits>(bytes).map_or(0, |limits| {
        stack_retry(limits.backoff, limits.quota_remaining, now)
    })
}

fn automatic_fetch(url: &str, deadline: Instant) -> Option<AutomaticResponse> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return None;
    }
    let connected = Arc::new(Mutex::new(None));
    let agent = ureq::Agent::with_parts(
        transport_config(remaining, true),
        TimedConnector {
            inner: DefaultConnector::new(),
            connected: Arc::clone(&connected),
        },
        PublicResolver::default(),
    );
    let started = Instant::now();
    let mut response = request_with_agent(&agent, url).ok()?;
    let status = response.status().as_u16();
    let retry_at = http_retry_at(response.headers(), status, timestamp().ok()?);
    let bytes = read_body(&mut response);
    let completed = Instant::now();
    let connected = *connected.lock().expect("connection timing mutex");
    Some(AutomaticResponse {
        status,
        retry_at,
        bytes,
        connection: connected.map(|time| time.duration_since(started)),
        response: connected.map(|time| completed.duration_since(time)),
    })
}

pub(super) fn automatic(
    provider: Provider,
    query: &str,
    deadline: Instant,
) -> Option<ResearchResult> {
    if Instant::now() >= deadline {
        return None;
    }
    let directory = research_cache::location()?;
    automatic_with(provider, query, &directory, deadline, automatic_fetch)
}

pub(super) fn provider_backoff(provider: Provider) -> Option<u64> {
    let directory = research_cache::location()?;
    let bucket = if matches!(provider, Provider::Github) {
        "github"
    } else {
        "stack-exchange"
    };
    Cache::open(&directory, bucket)?.retry_at(timestamp().ok()?)
}

fn automatic_with(
    provider: Provider,
    query: &str,
    directory: &std::path::Path,
    deadline: Instant,
    mut fetch: impl FnMut(&str, Instant) -> Option<AutomaticResponse>,
) -> Option<ResearchResult> {
    let request = prepare(provider, query, true).ok()?;
    let github = matches!(provider, Provider::Github);
    let mut cache = Cache::open(directory, if github { "github" } else { "stack-exchange" })?;
    match cache.lookup(request.provider, query, timestamp().ok()?) {
        Lookup::Hit(report) => {
            return Some(ResearchResult {
                report,
                cached: true,
                connection: None,
                response: None,
                normalization: Duration::ZERO,
            })
        }
        Lookup::Suppressed => return None,
        Lookup::Miss => (),
    }
    let outcome = fetch(&request.url, deadline);
    let now = timestamp().ok()?;
    let Some(response) = outcome else {
        let _ = cache.store(request.provider, query, now, None, 0);
        return None;
    };
    let start = Instant::now();
    let mut retry_at = response.retry_at;
    let mut report = None;
    if let Ok(bytes) = response.bytes {
        if (200..300).contains(&response.status) {
            report = super::evidence::normalize(provider, &bytes, Some(query)).ok();
        }
        if !github {
            retry_at = retry_at.max(report.as_ref().map_or_else(
                || stack_retry_at(&bytes, now),
                |report| stack_retry(report.backoff_seconds, report.quota_remaining, now),
            ));
        }
    }
    // Fetch accepted answer bodies only for linked, normalized questions, under
    // the same cache lock, transport deadline and Stack Exchange backoff.
    if !github && retry_at <= now && Instant::now() < deadline {
        if let Some(report) = report.as_mut() {
            if allow_followup(report.backoff_seconds, report.quota_remaining) {
                let ids: Vec<_> = report
                    .results
                    .iter()
                    .filter_map(|item| {
                        (item.source_type == "question" && item.question_id.is_some())
                            .then_some(item.accepted_answer_id)
                            .flatten()
                            .filter(|id| *id > 0)
                    })
                    .collect();
                if !ids.is_empty() {
                    if let Ok(site) = stack_site(provider) {
                        let url = format!("https://api.stackexchange.com/2.3/answers/{}?site={site}&filter=withbody&pagesize=5", ids_path(&ids));
                        if let Some(answer_response) = fetch(&url, deadline) {
                            retry_at = retry_at.max(answer_response.retry_at);
                            if let Ok(bytes) = answer_response.bytes {
                                retry_at = retry_at
                                    .max(stack_retry_at(&bytes, timestamp().unwrap_or(now)));
                                if (200..300).contains(&answer_response.status) {
                                    if let Ok(answers) =
                                        super::evidence::normalize(provider, &bytes, None)
                                    {
                                        link_accepted_answers(report, answers);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let report = report.and_then(|mut report| {
        report.mark_live(now);
        serde_json::to_value(report).ok()
    });
    let normalization = start.elapsed();
    let _ = cache.store(request.provider, query, now, report.as_ref(), retry_at);
    report.map(|report| ResearchResult {
        report,
        cached: false,
        connection: response.connection,
        response: response.response,
        normalization,
    })
}

// Parent question titles provide relevance context; the evidence text and
// source URL remain those of the accepted answer, not the question.
fn link_accepted_answers(
    questions: &mut super::evidence::Report,
    answers: super::evidence::Report,
) {
    let mut linked = Vec::new();
    for mut answer in answers.results {
        if answer.source_type != "answer" || answer.evidence.trim().is_empty() {
            continue;
        }
        if let Some(question) = questions.results.iter().find(|question| {
            question.source_type == "question"
                && question.question_id.is_some()
                && question.question_id == answer.question_id
                && question.accepted_answer_id.is_some()
                && question.accepted_answer_id == answer.answer_id
        }) {
            answer.title = question.title.clone();
            answer.is_accepted = Some(true);
            linked.push(answer);
        }
    }
    linked.append(&mut questions.results);
    linked.truncate(5);
    questions.results = linked;
}

pub(super) fn timestamp() -> Result<u64, String> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "System clock is before the Unix epoch.".to_string())?
        .as_secs())
}

// Only fixed documentation URLs or the fixed Brave API endpoint may reach
// this transport. Search-result URLs are never fetched.
pub(super) fn supplemental_fetch(
    url: &str,
    token: Option<&str>,
    deadline: Instant,
) -> Option<(u16, u64, Vec<u8>)> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return None;
    }
    let agent = ureq::Agent::with_parts(
        transport_config(remaining, true),
        DefaultConnector::new(),
        PublicResolver::default(),
    );
    let request = agent.get(url).header(
        "User-Agent",
        concat!("TermSense/", env!("CARGO_PKG_VERSION")),
    );
    let request = match token {
        Some(token) if url.starts_with("https://api.search.brave.com/res/v1/web/search?") => {
            request
                .header("Accept", "application/json")
                .header("X-Subscription-Token", token)
        }
        Some(_) => return None,
        None => request.header("Accept", "text/html"),
    };
    let mut response = request.call().ok()?;
    let status = response.status().as_u16();
    let retry = http_retry_at(response.headers(), status, timestamp().ok()?);
    let body = if (200..300).contains(&status) {
        read_body(&mut response).ok()?
    } else {
        Vec::new()
    };
    Some((status, retry, body))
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

#[cfg(test)]
mod automatic_tests {
    use super::*;
    use std::fs::{self, DirBuilder};
    use std::os::unix::fs::DirBuilderExt;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    const GIT_QUERY: &str = "git not a git repository";
    const GIT_FIXTURE: &[u8] = br#"{"items":[{"html_url":"https://github.com/git/git/issues/123",
        "title":"fatal: not a git repository","body":"Check the current directory."}]}"#;

    struct Directory(PathBuf);

    impl Directory {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "termsense-research-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            DirBuilder::new().mode(0o700).create(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Directory {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn reply(bytes: &[u8]) -> Option<AutomaticResponse> {
        Some(AutomaticResponse {
            status: 200,
            retry_at: 0,
            bytes: Ok(bytes.to_vec()),
            connection: Some(Duration::from_millis(35)),
            response: Some(Duration::from_millis(95)),
        })
    }

    fn github(
        directory: &Path,
        fetch: impl FnMut(&str, Instant) -> Option<AutomaticResponse>,
    ) -> Option<ResearchResult> {
        automatic_with(
            Provider::Github,
            GIT_QUERY,
            directory,
            Instant::now() + AUTOMATIC_TIMEOUT,
            fetch,
        )
    }

    #[test]
    fn retry_after_date_and_zero_delay_are_bounded() {
        assert_eq!(retry_after_at("120", 100), Some(220));
        let epoch = retry_after_at("Thu, 01 Jan 1970 00:01:00 GMT", 0);
        let leap = retry_after_at("Tue, 29 Feb 2000 00:00:00 GMT", 0);
        assert_eq!(epoch, Some(60));
        assert_eq!(leap, Some(951782400));
        assert!(retry_after_at("Mon, 29 Feb 2021 00:00:00 GMT", 0).is_none());
        let mut headers = HeaderMap::new();
        headers.insert("retry-after", "0".parse().unwrap());
        assert_eq!(http_retry_at(&headers, 429, 100), 160);
    }

    #[test]
    fn caches_normalized_public_evidence_and_original_timestamp() {
        let directory = Directory::new();
        let online = github(&directory.0, |url, _| {
            assert_eq!(url, "https://api.github.com/search/issues?q=git%20not%20a%20git%20repository&per_page=5");
            reply(GIT_FIXTURE)
        }).unwrap();
        assert!(!online.cached);
        assert_eq!(online.report["network_used"], true);
        assert_eq!(
            online.report["results"][0]["url"],
            "https://github.com/git/git/issues/123"
        );

        let cached = github(&directory.0, |_, _| panic!("duplicate request")).unwrap();
        assert!(cached.cached);
        assert_eq!(cached.report["network_used"], false);
        assert_eq!(
            cached.report["retrieved_at_unix"],
            online.report["retrieved_at_unix"]
        );
        assert_eq!(cached.report["results"], online.report["results"]);
        assert!(cached.connection.is_none());
        assert!(cached.response.is_none());
        assert_eq!(cached.normalization, Duration::ZERO);
    }

    #[test]
    fn invalid_response_never_becomes_evidence_and_is_not_repeated_immediately() {
        let directory = Directory::new();
        assert!(github(&directory.0, |_, _| reply(br#"<html>Bad Gateway</html>"#)).is_none());
        assert!(github(&directory.0, |_, _| panic!("duplicate invalid response")).is_none());
    }

    #[test]
    fn concurrent_search_skips_the_locked_bucket() {
        let directory = Directory::new();
        let lock = Cache::open(&directory.0, "github").unwrap();
        assert!(github(&directory.0, |_, _| panic!("duplicate in-flight request")).is_none());
        drop(lock);
        assert!(github(&directory.0, |_, _| reply(GIT_FIXTURE)).is_some());
    }

    #[test]
    fn automatic_search_fetches_only_linked_accepted_answers() {
        let directory = Directory::new();
        let mut calls = 0;
        let result = automatic_with(
            Provider::StackOverflow,
            "git not a git repository",
            &directory.0,
            Instant::now() + AUTOMATIC_TIMEOUT,
            |url, _| {
                calls += 1;
                if calls == 1 {
                    reply(br#"{"items":[{"question_id":12,"accepted_answer_id":34,"link":"https://stackoverflow.com/questions/12","title":"fatal: not a git repository","body":"Question only"}],"quota_remaining":10}"#)
                } else {
                    assert!(url.contains("/answers/34?"));
                    reply(br#"{"items":[{"question_id":12,"answer_id":34,"body":"Run git rev-parse --show-toplevel"},{"question_id":999,"answer_id":35,"body":"Unrelated answer"}],"quota_remaining":9}"#)
                }
            },
        )
        .unwrap();
        assert_eq!(calls, 2);
        assert_eq!(
            result.report["results"][0]["url"],
            "https://stackoverflow.com/a/34"
        );
        assert_eq!(
            result.report["results"][0]["title"],
            "fatal: not a git repository"
        );
        assert_eq!(
            result.report["results"][0]["evidence"],
            "Run git rev-parse --show-toplevel"
        );
        assert_eq!(result.report["results"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn stack_backoff_suppresses_other_queries_across_both_sites() {
        let directory = Directory::new();
        let deadline = Instant::now() + AUTOMATIC_TIMEOUT;
        assert!(automatic_with(
            Provider::AskUbuntu,
            "apt unable to locate package",
            &directory.0,
            deadline,
            |_, _| reply(br#"{"items":[],"backoff":120,"quota_remaining":6}"#),
        )
        .is_some());
        assert!(automatic_with(
            Provider::StackOverflow,
            "Python ModuleNotFoundError",
            &directory.0,
            deadline,
            |_, _| panic!("ignored Stack Exchange method backoff"),
        )
        .is_none());
        assert!(github(&directory.0, |_, _| reply(GIT_FIXTURE)).is_some());
    }

    #[test]
    fn slow_provider_headers_timeout_within_transport_budget() {
        use std::io::Read;
        use std::net::TcpListener;
        use std::sync::mpsc;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/search", listener.local_addr().unwrap());
        let (finished, release) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            let mut request = [0u8; 1024];
            assert_ne!(stream.read(&mut request).unwrap(), 0);
            // Hold the connection open. Release it as soon as the client returns.
            let _ = release.recv_timeout(Duration::from_secs(1));
        });
        let budget = Duration::from_millis(90);
        // Change only the HTTPS requirement for this loopback mock.
        let config = transport_config(budget, false);
        let agent = ureq::Agent::new_with_config(config);
        let start = Instant::now();
        assert!(request_with_agent(&agent, &url).is_err());
        let elapsed = start.elapsed();
        finished.send(()).unwrap();
        server.join().unwrap();
        assert!(elapsed < Duration::from_millis(800), "{elapsed:?}");
    }

    #[test]
    fn only_globally_routable_provider_destinations_are_used() {
        for address in [
            "127.0.0.1",
            "10.0.0.4",
            "100.64.0.1",
            "169.254.169.254",
            "198.18.0.1",
            "::1",
            "::ffff:127.0.0.1",
            "fe80::1",
            "fc00::1",
            "2001:db8::1",
        ] {
            assert!(!public_address(address.parse().unwrap()), "{address}");
        }
        assert!(public_address("8.8.8.8".parse().unwrap()));
        assert!(public_address("2606:4700:4700::1111".parse().unwrap()));
    }

    #[test]
    fn honours_provider_backoff_on_an_error_envelope() {
        assert_eq!(
            stack_retry_at(
                br#"{"error_id":502,"backoff":120,"quota_remaining":6}"#,
                100
            ),
            220,
        );
        assert_eq!(stack_retry_at(br#"<html>Bad Gateway</html>"#, 100), 0);
    }

    #[test]
    fn rate_limit_uses_the_longest_provider_instruction() {
        let mut headers = ureq::http::HeaderMap::new();
        headers.insert("retry-after", "60".parse().unwrap());
        headers.insert("x-ratelimit-remaining", "0".parse().unwrap());
        headers.insert("x-ratelimit-reset", "500".parse().unwrap());
        assert_eq!(http_retry_at(&headers, 429, 20), 500);
        assert_eq!(http_retry_at(&Default::default(), 403, 20), 80);
        assert_eq!(http_retry_at(&Default::default(), 302, 20), 0);
    }
}
