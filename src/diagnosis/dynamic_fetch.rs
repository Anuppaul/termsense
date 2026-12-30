//! Credential-free HTTPS retrieval for separately authorized public destinations.
use super::research_policy;
use std::fmt;
use std::io::Read;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use ureq::http::{HeaderMap, StatusCode, Uri};
use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{
    Buffers, ConnectionDetails, Connector, DefaultConnector, NextTimeout, Transport,
};

const MAX_URL_BYTES: usize = 2_048;
const MAX_BODY_BYTES: usize = 512 * 1024;
const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_HTTP_BYTES: usize = MAX_BODY_BYTES + 64 * 1024;
const MAX_REQUESTS: usize = 3;
// General search supplies its own five-second deadline. Explicit manual
// retrieval can request a longer, still bounded deadline.
const MAX_DEADLINE: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublicPageUrl {
    url: String,
    host: String,
}

impl PublicPageUrl {
    pub fn parse(raw: &str) -> Result<Self, FetchError> {
        if raw.len() > MAX_URL_BYTES
            || !raw.starts_with("https://")
            || raw.bytes().any(|byte| {
                !byte.is_ascii_graphic() || matches!(byte, b'?' | b'#' | b'%' | b';' | b'\\')
            })
        {
            return Err(FetchError::InvalidUrl);
        }
        let uri: Uri = raw.parse().map_err(|_| FetchError::InvalidUrl)?;
        if uri.path().contains("//")
            || uri
                .path()
                .split('/')
                .any(|component| matches!(component, "." | ".."))
        {
            return Err(FetchError::InvalidUrl);
        }
        let authority = uri.authority().ok_or(FetchError::InvalidUrl)?;
        let host = authority.host();
        if authority.as_str() != host && authority.as_str().strip_suffix(":443") != Some(host) {
            return Err(FetchError::InvalidUrl);
        }
        let host = host.to_ascii_lowercase();
        let final_label = host.rsplit_once('.').map(|(_, label)| label);
        if host.len() > 253
            || !final_label.is_some_and(|label| {
                label.starts_with(|ch: char| ch.is_ascii_alphabetic())
                    && !matches!(
                        label,
                        "local" | "localhost" | "internal" | "onion" | "invalid" | "test"
                    )
            })
            || host.ends_with(".home.arpa")
            || host.split('.').any(|label| {
                label.is_empty()
                    || label.len() > 63
                    || label.starts_with('-')
                    || label.ends_with('-')
                    || !label
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            })
        {
            return Err(FetchError::InvalidUrl);
        }
        Ok(Self {
            url: format!("https://{host}{}", uri.path()),
            host,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.url
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub(super) fn is_origin(&self) -> bool {
        self.url.len() == "https://".len() + self.host.len() + 1
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FetchError {
    InvalidUrl,
    Unauthorized,
    Deadline,
    Budget,
    Transport,
    Redirect,
    Status(u16),
    UnsupportedContent,
    TooLarge,
}

impl fmt::Display for FetchError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::InvalidUrl => "Expected an HTTPS URL with a public DNS name, standard port, and a canonical path without credentials, escapes, query, or fragment.",
            Self::Unauthorized => "This public webpage origin has no active session authorization.",
            Self::Deadline => "Public webpage retrieval reached its deadline.",
            Self::Budget => "Public webpage retrieval reached its request limit.",
            Self::Transport => "Public webpage retrieval failed during DNS, HTTPS, or response reading.",
            Self::Redirect => "The public webpage redirect could not be followed within its authorized origin and path scope.",
            Self::Status(status) => return write!(output, "Public webpage returned HTTP {status}."),
            Self::UnsupportedContent => "The public webpage response was not HTML.",
            Self::TooLarge => "The public webpage response exceeded its size limit.",
        };
        output.write_str(message)
    }
}

impl std::error::Error for FetchError {}

pub struct PublicPage {
    pub url: String,
    pub body: Vec<u8>,
}

pub struct PageAccess<'a> {
    url: &'a PublicPageUrl,
    _authorization: research_policy::WebpageAuthorization,
}

impl PageAccess<'_> {
    pub fn url(&self) -> &PublicPageUrl {
        self.url
    }
}

pub struct PageBudget {
    deadline: Instant,
    requests_left: usize,
}

impl PageBudget {
    // The calling investigation shares this deadline between all network sources.
    pub fn new(deadline: Instant, request_limit: usize) -> Self {
        Self {
            deadline: deadline.min(Instant::now() + MAX_DEADLINE),
            requests_left: request_limit.min(MAX_REQUESTS),
        }
    }

    pub fn authorized(url: &PublicPageUrl) -> bool {
        Self::authorize(url).is_ok()
    }

    pub fn authorize(url: &PublicPageUrl) -> Result<PageAccess<'_>, FetchError> {
        let authorization =
            research_policy::authorize_webpage(url.host()).ok_or(FetchError::Unauthorized)?;
        Ok(PageAccess {
            url,
            _authorization: authorization,
        })
    }

    pub fn fetch(&mut self, access: &PageAccess<'_>) -> Result<PublicPage, FetchError> {
        self.fetch_with_redirect_scope(access, |_| true)
    }

    pub(super) fn fetch_with_redirect_scope(
        &mut self,
        access: &PageAccess<'_>,
        redirect_allowed: impl Fn(&PublicPageUrl) -> bool,
    ) -> Result<PublicPage, FetchError> {
        let mut url = access.url().clone();
        let mut response = self.request(&url)?;
        if matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
            url = redirect_target(&url, response.headers(), redirect_allowed)?;
            // The new request revalidates DNS within the same deadline and
            // consumes another slot from the investigation's request budget.
            drop(response);
            response = self.request(&url)?;
        }
        check_response(response.status(), response.headers())?;
        let body = bounded_body(response.body_mut().as_reader()).map_err(|error| {
            if error == FetchError::Transport {
                self.transport_error()
            } else {
                error
            }
        })?;
        if Instant::now() >= self.deadline {
            return Err(FetchError::Deadline);
        }
        Ok(PublicPage { url: url.url, body })
    }

    fn request(
        &mut self,
        url: &PublicPageUrl,
    ) -> Result<ureq::http::Response<ureq::Body>, FetchError> {
        let remaining = self.reserve()?;
        let config = ureq::Agent::config_builder()
            .https_only(true)
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .max_response_header_size(MAX_HEADER_BYTES)
            .timeout_global(Some(remaining))
            .timeout_resolve(Some(remaining))
            .timeout_connect(Some(remaining))
            .build();
        let agent = ureq::Agent::with_parts(
            config,
            LimitedConnector(DefaultConnector::new()),
            VerifiedResolver(url.host().to_owned()),
        );
        agent
            .get(url.as_str())
            .header("Accept", "text/html, application/xhtml+xml")
            .header("Accept-Encoding", "identity")
            .header(
                "User-Agent",
                concat!("TermSense/", env!("CARGO_PKG_VERSION")),
            )
            .call()
            .map_err(|error| match error {
                ureq::Error::BodyExceedsLimit(_) => FetchError::TooLarge,
                _ => self.transport_error(),
            })
    }

    fn reserve(&mut self) -> Result<Duration, FetchError> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(FetchError::Deadline);
        }
        if self.requests_left == 0 {
            return Err(FetchError::Budget);
        }
        self.requests_left -= 1;
        Ok(remaining)
    }

    fn transport_error(&self) -> FetchError {
        if Instant::now() >= self.deadline {
            FetchError::Deadline
        } else {
            FetchError::Transport
        }
    }
}

fn redirect_target(
    current: &PublicPageUrl,
    headers: &HeaderMap,
    allowed: impl Fn(&PublicPageUrl) -> bool,
) -> Result<PublicPageUrl, FetchError> {
    let mut locations = headers.get_all("location").iter();
    let location = locations
        .next()
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty() && value.len() <= MAX_URL_BYTES)
        .ok_or(FetchError::Redirect)?;
    if locations.next().is_some() || location.starts_with("//") {
        return Err(FetchError::Redirect);
    }
    let target = if location.starts_with("https://") {
        PublicPageUrl::parse(location)
    } else if location.starts_with('/') {
        PublicPageUrl::parse(&format!("https://{}{location}", current.host()))
    } else if !location.contains(':') {
        let (directory, _) = current
            .as_str()
            .rsplit_once('/')
            .ok_or(FetchError::Redirect)?;
        PublicPageUrl::parse(&format!("{directory}/{location}"))
    } else {
        return Err(FetchError::Redirect);
    }
    .map_err(|_| FetchError::Redirect)?;
    if target.host() != current.host() || target == *current || !allowed(&target) {
        return Err(FetchError::Redirect);
    }
    Ok(target)
}

fn check_response(status: StatusCode, headers: &HeaderMap) -> Result<(), FetchError> {
    if status.is_redirection() {
        return Err(FetchError::Redirect);
    }
    if status != StatusCode::OK {
        return Err(FetchError::Status(status.as_u16()));
    }
    let mut header_values = headers.get_all("content-type").iter();
    let media_type = header_values
        .next()
        .and_then(|value| value.to_str().ok())
        .map(|value| value.split(';').next().unwrap_or_default().trim());
    if header_values.next().is_some()
        || !media_type.is_some_and(|media| {
            media.eq_ignore_ascii_case("text/html")
                || media.eq_ignore_ascii_case("application/xhtml+xml")
        })
    {
        return Err(FetchError::UnsupportedContent);
    }
    if headers
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .is_some_and(|length| length > MAX_BODY_BYTES as u64)
    {
        return Err(FetchError::TooLarge);
    }
    Ok(())
}

fn bounded_body(reader: impl Read) -> Result<Vec<u8>, FetchError> {
    let mut body = Vec::new();
    reader
        .take((MAX_BODY_BYTES + 1) as u64)
        .read_to_end(&mut body)
        .map_err(|error| match ureq::Error::from(error) {
            ureq::Error::BodyExceedsLimit(_) => FetchError::TooLarge,
            _ => FetchError::Transport,
        })?;
    if body.len() > MAX_BODY_BYTES {
        return Err(FetchError::TooLarge);
    }
    Ok(body)
}

// Limit bytes before gzip decoding as well, so compressed streams and HTTP
// framing cannot bypass the response cap.
#[derive(Debug)]
struct LimitedConnector(DefaultConnector);

impl Connector for LimitedConnector {
    type Out = LimitedTransport;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<()>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        let inner = self.0.connect(details, chained)?;
        if inner.as_ref().is_some_and(|transport| !transport.is_tls()) {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(inner.map(|inner| LimitedTransport { inner, bytes: 0 }))
    }
}

#[derive(Debug)]
struct LimitedTransport {
    inner: Box<dyn Transport>,
    bytes: usize,
}

impl Transport for LimitedTransport {
    fn buffers(&mut self) -> &mut dyn Buffers {
        self.inner.buffers()
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        self.inner.transmit_output(amount, timeout)
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        let before = self.inner.buffers().input().len();
        let made_progress = self.inner.await_input(timeout)?;
        self.bytes += self.inner.buffers().input().len() - before;
        if self.bytes > MAX_HTTP_BYTES {
            return Err(ureq::Error::BodyExceedsLimit(MAX_HTTP_BYTES as u64));
        }
        Ok(made_progress)
    }

    fn is_open(&mut self) -> bool {
        self.inner.is_open()
    }

    fn is_tls(&self) -> bool {
        self.inner.is_tls()
    }
}

// ureq's connector gets the vetted socket addresses from this resolver while
// TLS SNI and certificate validation still use the authorized DNS name.
#[derive(Debug)]
struct VerifiedResolver(String);

impl Resolver for VerifiedResolver {
    fn resolve(
        &self,
        uri: &Uri,
        _config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        if uri.scheme_str() != Some("https")
            || uri.authority().map(|authority| authority.as_str()) != Some(self.0.as_str())
        {
            return Err(ureq::Error::HostNotFound);
        }

        // An absolute hostname avoids local DNS search suffix expansion. Check
        // all returned records before selecting the limited set ureq can pin.
        let hostname = format!("{}.", self.0);
        let (send, receive) = mpsc::sync_channel(1);
        std::thread::Builder::new().spawn(move || {
            let result = (hostname.as_str(), 443).to_socket_addrs();
            let _ = send.send(result);
        })?;
        let resolved = receive
            .recv_timeout(*timeout.after)
            .map_err(|_| ureq::Error::Timeout(timeout.reason))??;
        validate_addresses(resolved)
    }
}

fn validate_addresses(
    candidates: impl IntoIterator<Item = SocketAddr>,
) -> Result<ResolvedSocketAddrs, ureq::Error> {
    let mut addresses = VerifiedResolver(String::new()).empty();
    for address in candidates {
        if address.port() != 443
            || !public_address(address.ip())
            || matches!(address, SocketAddr::V6(ip) if ip.scope_id() != 0)
        {
            return Err(ureq::Error::HostNotFound);
        }
        if !addresses.contains(&address) {
            let _ = addresses.try_push(address);
        }
    }
    if addresses.is_empty() {
        return Err(ureq::Error::HostNotFound);
    }
    Ok(addresses)
}

// Exclude special-purpose, multicast, and reserved ranges. This deliberately
// also excludes special-use anycast and translation ranges that can be routed
// globally, since they aren't ordinary public webserver addresses.
fn public_address(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_documentation()
                && !(a == 0
                    || a >= 224
                    || (a == 100 && (64..=127).contains(&b))
                    || (a == 198 && (18..=19).contains(&b))
                    || matches!(
                        [a, b, c],
                        [192, 0, 0]
                            | [192, 31, 196]
                            | [192, 52, 193]
                            | [192, 88, 99]
                            | [192, 175, 48]
                    ))
        }
        IpAddr::V6(ip) => {
            let [a, b, c, ..] = ip.segments();
            a & 0xe000 == 0x2000
                && !(a == 0x2001 && (b <= 0x01ff || b == 0x0db8))
                && a != 0x2002
                && !(a == 0x2620 && b == 0x004f && c == 0x8000)
                && !(a == 0x3fff && b & 0xf000 == 0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn urls_are_canonical_https_dns_destinations() {
        let page = PublicPageUrl::parse("https://Docs.Example.Org:443/index.html").unwrap();
        assert_eq!(page.host(), "docs.example.org");
        assert_eq!(page.as_str(), "https://docs.example.org/index.html");
        for url in [
            "http://docs.example.org",
            "https://docs.example.org:8443",
            "https://user@docs.example.org",
            "https://docs.example.org/?q=search",
            "https://docs.example.org/path#section",
            "https://docs.example.org/a/../index.html",
            "https://docs.example.org/a/%2E/index.html",
            "https://docs.example.org/a//index.html",
            "https://127.0.0.1",
            "https://[::1]",
            "https://localhost",
            "https://printer.local",
        ] {
            assert!(PublicPageUrl::parse(url).is_err(), "{url}");
        }
    }

    #[test]
    fn private_or_special_use_dns_answers_make_entire_set_unusable() {
        let public: SocketAddr = "8.8.8.8:443".parse().unwrap();
        for address in [
            "127.0.0.1:443",
            "100.64.0.1:443",
            "192.168.0.1:443",
            "192.0.0.9:443",
            "[::ffff:192.168.0.1]:443",
            "[2001:db8::1]:443",
            "[3fff::1]:443",
        ] {
            let address: SocketAddr = address.parse().unwrap();
            assert!(
                validate_addresses([public; 16].into_iter().chain([address])).is_err(),
                "{address}"
            );
        }
        let addresses =
            validate_addresses([public, "[2606:4700:4700::1111]:443".parse().unwrap()]).unwrap();
        assert_eq!(addresses.len(), 2);
    }

    #[test]
    fn redirect_keeps_the_authorized_origin_and_checks_the_path_scope() {
        let url = PublicPageUrl::parse("https://docs.example.org/project/start.html").unwrap();
        let headers = |location: &str| {
            let mut headers = HeaderMap::new();
            headers.insert("location", location.parse().unwrap());
            headers
        };
        for location in [
            "manual.html",
            "/project/manual.html",
            "https://docs.example.org:443/project/manual.html",
        ] {
            let target = redirect_target(&url, &headers(location), |page| {
                page.as_str()
                    .starts_with("https://docs.example.org/project/")
            })
            .unwrap();
            assert_eq!(
                target.as_str(),
                "https://docs.example.org/project/manual.html"
            );
        }
        for location in [
            "https://other.example.org/project/manual.html",
            "//docs.example.org/project/manual.html",
            "http://docs.example.org/project/manual.html",
            "/project/start.html",
            "/other/manual.html",
            "../manual.html",
        ] {
            assert_eq!(
                redirect_target(&url, &headers(location), |page| {
                    page.as_str()
                        .starts_with("https://docs.example.org/project/")
                }),
                Err(FetchError::Redirect),
                "{location}"
            );
        }
    }

    #[test]
    fn response_policy_rejects_redirects_non_html_and_overflow() {
        let response = ureq::http::Response::builder()
            .status(302)
            .header("location", "https://docs.example.org/new-page")
            .header("content-type", "text/html")
            .body(())
            .unwrap();
        assert_eq!(
            check_response(response.status(), response.headers()),
            Err(FetchError::Redirect)
        );
        let response = ureq::http::Response::builder()
            .status(200)
            .header("content-type", "text/plain")
            .body(())
            .unwrap();
        assert_eq!(
            check_response(response.status(), response.headers()),
            Err(FetchError::UnsupportedContent)
        );
        assert_eq!(
            bounded_body(Cursor::new(vec![b'a'; MAX_BODY_BYTES + 1])),
            Err(FetchError::TooLarge)
        );
    }

    #[test]
    fn deadline_and_request_budget_are_shared_across_fetches() {
        let mut budget = PageBudget::new(Instant::now() + Duration::from_secs(1), 1);
        assert!(budget.reserve().is_ok());
        assert_eq!(budget.reserve().unwrap_err(), FetchError::Budget);
        let mut explicit = PageBudget::new(Instant::now() + Duration::from_secs(10), 1);
        assert!(explicit.reserve().unwrap() > Duration::from_secs(5));
        let mut excessive = PageBudget::new(Instant::now() + Duration::from_secs(60), 1);
        assert!(excessive.reserve().unwrap() <= MAX_DEADLINE);
        let mut expired = PageBudget::new(Instant::now(), 1);
        assert_eq!(expired.reserve().unwrap_err(), FetchError::Deadline);
    }
}
