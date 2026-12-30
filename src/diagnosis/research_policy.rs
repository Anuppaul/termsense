//! Authorization for fixed public concepts used by automatic terminal research.
use super::{research::Provider, web_query::PUBLIC_SCOPE_VERSION};
use clap::ValueEnum;
use ring::{hmac, rand::SecureRandom};
use serde::{Deserialize, Serialize};
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

const SETTINGS_FILE: &str = "research-policy.json";
const LOCK_FILE: &str = "research-policy.lock";
const SESSION_ENV: &str = "TERMSENSE_RESEARCH_SESSION";
const WEBPAGE_SESSION_ENV: &str = "TERMSENSE_RESEARCH_WEBPAGE_SESSION";
const OFFLINE_ENV: &str = "TERMSENSE_RESEARCH_OFFLINE";
const MAX_SETTINGS_BYTES: u64 = 1024;
const SCOPE_DESCRIPTION: &str = "Automatic research sends fixed public error categories and documented tool names, such as a Git error or a Python exception class. Raw terminal output, arguments, paths, usernames, URLs, credentials and environment values stay local, except the optional Brave Search API key sent only to Brave when explicitly enabled with `research-policy auto`. Manual searches for uncatalogued split names require an exact foreground confirmation.";

fn provider_label(provider: Provider) -> &'static str {
    match provider {
        Provider::Github => "GitHub (api.github.com)",
        Provider::StackOverflow => "Stack Overflow via Stack Exchange (api.stackexchange.com)",
        Provider::AskUbuntu => "Ask Ubuntu via Stack Exchange (api.stackexchange.com)",
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Mode {
    Offline,
    Ask(Provider),
    Persistent(Provider),
    Automatic,
    PublicAutomatic,
    Web,
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    scope: u32,
    key: [u8; 32],
    mode: Mode,
}

#[derive(Debug, clap::Subcommand)]
pub enum PolicyCommand {
    /// Show the current mode, provider and query scope.
    Status,
    /// Authorize automatic selection of the supported public research sites.
    Auto,
    /// Add the keyless Mwmbl web index to automatic public research.
    Web,
    /// Ask before sending each exact automatic query.
    Ask {
        #[arg(value_enum, default_value = "ask-ubuntu")]
        provider: Provider,
    },
    /// Allow this provider to receive the built-in public error categories across sessions.
    #[command(long_about = concat!(
        "Allow the selected provider to receive automatic research queries across sessions.\n\n",
        "The scope consists of built-in public error categories for supported commands, such as Git errors and Python exception classes. ",
        "Raw terminal output, arguments, paths, usernames, URLs, credentials and environment values stay local. ",
        "Revoke grants with `termsense research-policy revoke`."
    ))]
    Persistent {
        #[arg(value_enum)]
        provider: Provider,
    },
    /// Print a scoped authorization token to export in the current shell.
    #[command(long_about = concat!(
        "Generate a token for the selected provider and built-in public error categories.\n\n",
        "In Bash or Zsh\n  export TERMSENSE_RESEARCH_SESSION=\"$(termsense research-policy session ask-ubuntu)\"\n\n",
        "In Fish\n  set -gx TERMSENSE_RESEARCH_SESSION (termsense research-policy session ask-ubuntu)\n\n",
        "The token applies to the shell that exports it and processes that inherit it. ",
        "Unset the variable to end this shell's grant or run `termsense research-policy revoke` to revoke all grants."
    ))]
    Session {
        #[arg(value_enum)]
        provider: Provider,
    },
    /// Print session tokens authorizing retrieval from up to three exact public HTTPS origins.
    #[command(long_about = concat!(
        "Authorize read-only public HTML retrieval from up to three exact HTTPS origins for this shell. ",
        "Only grant access to an origin whose pages may be retrieved. No subdomains are included. ",
        "Export the token in TERMSENSE_RESEARCH_WEBPAGE_SESSION. Revoke with research-policy revoke."
    ))]
    WebpageSession {
        /// HTTPS origins without a path, query, or fragment.
        #[arg(required = true, num_args = 1..=3)]
        origin: Vec<String>,
    },
    /// Revoke automatic research grants and return to offline mode.
    #[command(visible_alias = "offline")]
    Revoke,
}

// flock is associated with an open file description. Merely closing the
// parent's descriptor can leave a lock held by a concurrently forked child
// until exec/exit. Explicitly release it when the owning guard ends.
struct PolicyLock(File);

impl Drop for PolicyLock {
    fn drop(&mut self) {
        loop {
            // SAFETY: the guard owns an open descriptor throughout this call.
            if unsafe { libc::flock(self.0.as_raw_fd(), libc::LOCK_UN) } == 0 {
                break;
            }
            if std::io::Error::last_os_error().kind() != ErrorKind::Interrupted {
                break;
            }
        }
    }
}

pub(super) struct Authorization {
    provider: Option<Provider>,
    allow_general_search: bool,
    pub(super) allow_index: bool,
    _lock: PolicyLock,
}

impl Authorization {
    pub(super) fn provider(&self) -> Provider {
        self.provider.expect("single-provider authorization")
    }

    pub(super) fn is_automatic(&self) -> bool {
        self.provider.is_none()
    }

    pub(super) fn allows_general_search(&self) -> bool {
        self.allow_general_search
    }

    pub(super) fn route(&self, query: &str) -> Vec<Provider> {
        if let Some(provider) = self.provider {
            return vec![provider];
        }
        automatic_route(query)
    }
}

fn automatic_route(query: &str) -> Vec<Provider> {
    let lower = query.to_ascii_lowercase();
    let system = ["linux ", "apt ", "systemd ", "systemctl "]
        .iter()
        .any(|prefix| lower.starts_with(prefix));
    let (primary, alternate) = if system {
        (Provider::AskUbuntu, Provider::StackOverflow)
    } else {
        (Provider::StackOverflow, Provider::AskUbuntu)
    };
    vec![Provider::Github, primary, alternate]
}

const PUBLIC_SOURCES: &str =
    "Searches GitHub Issues, Stack Exchange and the fixed official documentation catalog.";

// Callers supply only a fixed concept produced by web_query. Keep the returned
// guard until the bounded research attempt finishes so revoke cannot race a send.
pub(super) fn authorize(
    query: &str,
    ask: impl FnOnce(Provider, &str) -> bool,
) -> Option<Authorization> {
    if offline_override() {
        return None;
    }
    let path = policy_dir().ok()?;
    authorize_in(
        &path,
        std::env::var(SESSION_ENV).ok().as_deref(),
        query,
        ask,
    )
}

fn authorize_in(
    path: &Path,
    token: Option<&str>,
    query: &str,
    ask: impl FnOnce(Provider, &str) -> bool,
) -> Option<Authorization> {
    authorize_request(path, token, query, ask, false)
}

// Dynamic names require a fresh, exact-query approval even under a standing grant.
pub(super) fn review_name(
    query: &str,
    ask: impl FnOnce(Provider, &str) -> bool,
) -> Option<Authorization> {
    if offline_override() {
        return None;
    }
    authorize_request(
        &policy_dir().ok()?,
        std::env::var(SESSION_ENV).ok().as_deref(),
        query,
        ask,
        true,
    )
}

fn authorize_request(
    path: &Path,
    token: Option<&str>,
    query: &str,
    ask: impl FnOnce(Provider, &str) -> bool,
    review: bool,
) -> Option<Authorization> {
    let lock = match take_lock(path, libc::LOCK_SH | libc::LOCK_NB, false) {
        Ok(lock) => lock,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            create_policy_dir(path).ok()?;
            take_lock(path, libc::LOCK_SH | libc::LOCK_NB, true).ok()?
        }
        Err(_) => return None,
    };
    let settings = read_settings(path).ok()?;
    let (mode, session) = match settings.as_ref() {
        Some(settings) if settings.scope == PUBLIC_SCOPE_VERSION => (
            settings.mode,
            token.and_then(|token| session_provider(settings, token)),
        ),
        Some(_) => return None,
        None => (Mode::PublicAutomatic, None),
    };
    let mode = session.map_or(mode, Mode::Persistent);
    let provider = match mode {
        Mode::Offline => return None,
        Mode::Web | Mode::Automatic | Mode::PublicAutomatic if review => Provider::AskUbuntu,
        Mode::Persistent(provider) if review => provider,
        Mode::Web | Mode::Automatic | Mode::PublicAutomatic => {
            return Some(Authorization {
                provider: None,
                allow_general_search: matches!(mode, Mode::Automatic | Mode::Web),
                allow_index: mode == Mode::Web,
                _lock: lock,
            })
        }
        Mode::Persistent(provider) => {
            return Some(Authorization {
                provider: Some(provider),
                allow_general_search: false,
                allow_index: false,
                _lock: lock,
            })
        }
        Mode::Ask(provider) => provider,
    };
    // Waiting for terminal input must never block revocation.
    drop(lock);
    if !ask(provider, query) {
        return None;
    }
    let lock = take_lock(path, libc::LOCK_SH | libc::LOCK_NB, false).ok()?;
    if read_settings(path).ok()? != settings {
        return None;
    }
    Some(Authorization {
        provider: Some(provider),
        allow_general_search: false,
        allow_index: false,
        _lock: lock,
    })
}

impl PolicyCommand {
    pub fn run(self) -> Result<(), String> {
        let path = policy_dir()?;
        match self {
            Self::Status => {
                if offline_override() {
                    println!("Automatic research is offline in this shell ({OFFLINE_ENV}=1).");
                } else {
                    match current_mode(&path)? {
                        (_, Some(provider)) => {
                            println!("Session authorization for {}.", provider_label(provider))
                        }
                        (Mode::Offline, None) => println!("Automatic research is offline."),
                        (Mode::PublicAutomatic, None) => {
                            println!("Automatic public-source research is on. {PUBLIC_SOURCES}")
                        }
                        (Mode::Web, None) => println!(
                            "Keyless web search is on. {PUBLIC_SOURCES} Uses Mwmbl and optionally configured Brave Search."
                        ),
                        (Mode::Automatic, None) => println!(
                            "Automatic research is authorized. {PUBLIC_SOURCES} Uses Brave Search when configured."
                        ),
                        (Mode::Ask(provider), None) => println!(
                            "Ask before sending each exact query to {}.",
                            provider_label(provider)
                        ),
                        (Mode::Persistent(provider), None) => {
                            println!("Persistent authorization for {}.", provider_label(provider))
                        }
                    }
                }
                println!("{SCOPE_DESCRIPTION}");
                println!("Public webpage retrieval requires a separate origin grant from `termsense research-policy webpage-session`.");
                println!("Set {OFFLINE_ENV}=1 to go offline in this shell.");
                println!("Revoke grants with `termsense research-policy revoke`.");
            }
            Self::Web => {
                replace_mode(&path, Mode::Web)?;
                println!("Keyless web search enabled. {PUBLIC_SOURCES} Also searches Mwmbl and optionally configured Brave Search.");
                println!("Revoke grants with `termsense research-policy revoke`.");
            }
            Self::Auto => {
                replace_mode(&path, Mode::Automatic)?;
                println!(
                    "Automatic research is authorized. {PUBLIC_SOURCES} Uses Brave Search when configured."
                );
                println!("Revoke grants with `termsense research-policy revoke`.");
            }
            Self::Ask { provider } => {
                replace_mode(&path, Mode::Ask(provider))?;
                println!(
                    "TermSense will ask before sending each exact query to {}.",
                    provider_label(provider)
                );
            }
            Self::Persistent { provider } => {
                replace_mode(&path, Mode::Persistent(provider))?;
                println!(
                    "Persistent authorization granted for {}.",
                    provider_label(provider)
                );
                println!("{SCOPE_DESCRIPTION}");
                println!("Revoke grants with `termsense research-policy revoke`.");
            }
            Self::Session { provider } => {
                let token = session_in(&path, provider)?;
                eprintln!(
                    "Session grant for {}. {SCOPE_DESCRIPTION}",
                    provider_label(provider)
                );
                eprintln!("Export the token in {SESSION_ENV} in this shell. Revoke grants with `termsense research-policy revoke`.");
                println!("{token}");
            }
            Self::WebpageSession { origin } => {
                let mut hosts = std::collections::BTreeSet::new();
                for value in origin {
                    let url = super::dynamic_fetch::PublicPageUrl::parse(&value)
                        .map_err(|error| error.to_string())?;
                    if !url.is_origin() {
                        return Err("Pass only HTTPS origins, without a webpage path.".into());
                    }
                    hosts.insert(url.host().to_owned());
                }
                let tokens = hosts
                    .iter()
                    .map(|host| webpage_session_in(&path, host))
                    .collect::<Result<Vec<_>, _>>()?;
                eprintln!(
                    "Webpage retrieval authorized for {}. Export the token in {WEBPAGE_SESSION_ENV} in this shell.",
                    hosts.into_iter().map(|host| format!("https://{host}")).collect::<Vec<_>>().join(", ")
                );
                println!("{}", tokens.join(","));
            }
            Self::Revoke => {
                replace_mode(&path, Mode::Offline)?;
                println!("Automatic research grants revoked. TermSense is offline.");
            }
        }
        Ok(())
    }
}

pub(super) fn web_enabled() -> bool {
    !offline_override()
        && matches!(
            policy_dir().and_then(|path| current_mode(&path)),
            Ok((Mode::Web, None))
        )
}

fn offline_override() -> bool {
    std::env::var_os(OFFLINE_ENV).is_some_and(|value| value == "1")
}

fn current_mode(path: &Path) -> Result<(Mode, Option<Provider>), String> {
    let _lock = match take_lock(path, libc::LOCK_SH, false) {
        Ok(lock) => Some(lock),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => return Err(format!("Cannot open research policy: {error}")),
    };
    let Some(settings) = read_settings(path)? else {
        return Ok((Mode::PublicAutomatic, None));
    };
    if settings.scope != PUBLIC_SCOPE_VERSION {
        return Ok((Mode::Offline, None));
    }
    let session = std::env::var(SESSION_ENV)
        .ok()
        .and_then(|token| session_provider(&settings, &token));
    Ok((settings.mode, session))
}

fn policy_dir() -> Result<PathBuf, String> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|path| path.join(".config"))
        })
        .map(|path| path.join("termsense"))
        .ok_or_else(|| "Cannot find configuration directory for automatic research.".into())
}

fn take_lock(path: &Path, operation: libc::c_int, create: bool) -> std::io::Result<PolicyLock> {
    let metadata = std::fs::symlink_metadata(path)?;
    if !metadata.is_dir() || !private(&metadata) {
        return Err(std::io::Error::new(
            ErrorKind::PermissionDenied,
            "research policy directory is not private",
        ));
    }
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(create)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path.join(LOCK_FILE))?;
    let metadata = lock.metadata()?;
    if !metadata.is_file() || !private(&metadata) {
        return Err(std::io::Error::new(
            ErrorKind::PermissionDenied,
            "research policy lock is not private",
        ));
    }
    loop {
        // SAFETY: lock owns a valid descriptor for the duration of flock.
        if unsafe { libc::flock(lock.as_raw_fd(), operation) } == 0 {
            return Ok(PolicyLock(lock));
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

fn private(metadata: &std::fs::Metadata) -> bool {
    // SAFETY: geteuid uses no pointers and has no preconditions.
    metadata.uid() == unsafe { libc::geteuid() } && metadata.permissions().mode() & 0o077 == 0
}

fn read_settings(path: &Path) -> Result<Option<Settings>, String> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path.join(SETTINGS_FILE))
    {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("Cannot open research policy: {error}")),
    };
    let metadata = file
        .metadata()
        .map_err(|_| "Cannot inspect research policy.")?;
    if !metadata.is_file() || !private(&metadata) || metadata.len() > MAX_SETTINGS_BYTES {
        return Err("Research policy must be a private bounded regular file.".into());
    }
    let mut data = Vec::new();
    file.take(MAX_SETTINGS_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(|_| "Cannot read research policy.")?;
    if data.len() as u64 > MAX_SETTINGS_BYTES {
        return Err("Research policy exceeds its size limit.".into());
    }
    serde_json::from_slice(&data).map(Some).map_err(|_| {
        "Invalid research policy. Run `termsense research-policy revoke` to reset it.".into()
    })
}

fn write_settings(path: &Path, settings: &Settings) -> Result<(), String> {
    let temp = path.join(format!("research-policy.{}.tmp", hex(&fresh_key()?)));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)
        .map_err(|error| format!("Cannot create research policy: {error}"))?;
    let result = (|| {
        serde_json::to_writer(&mut file, settings).map_err(std::io::Error::other)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        std::fs::rename(&temp, path.join(SETTINGS_FILE))?;
        File::open(path)?.sync_all()
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result.map_err(|error| format!("Cannot save research policy: {error}"))
}

fn create_policy_dir(path: &Path) -> Result<(), String> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|error| format!("Cannot create research policy directory: {error}"))
}

fn lock_for_update(path: &Path) -> Result<PolicyLock, String> {
    create_policy_dir(path)?;
    take_lock(path, libc::LOCK_EX, true)
        .map_err(|error| format!("Cannot lock research policy: {error}"))
}

fn replace_mode(path: &Path, mode: Mode) -> Result<(), String> {
    let _lock = lock_for_update(path)?;
    let settings = Settings {
        scope: PUBLIC_SCOPE_VERSION,
        key: fresh_key()?,
        mode,
    };
    write_settings(path, &settings)
}

fn session_in(path: &Path, provider: Provider) -> Result<String, String> {
    let _lock = lock_for_update(path)?;
    let settings = match read_settings(path)? {
        Some(settings) if settings.scope == PUBLIC_SCOPE_VERSION => settings,
        _ => {
            let settings = Settings {
                scope: PUBLIC_SCOPE_VERSION,
                key: fresh_key()?,
                mode: Mode::Offline,
            };
            write_settings(path, &settings)?;
            settings
        }
    };
    let key = hmac::Key::new(hmac::HMAC_SHA256, &settings.key);
    let value = provider
        .to_possible_value()
        .ok_or("Unknown research provider.")?;
    let name = value.get_name();
    let signature = hmac::sign(&key, name.as_bytes());
    Ok(format!("{name}:{}", hex(signature.as_ref())))
}

fn session_provider(settings: &Settings, token: &str) -> Option<Provider> {
    let (name, signature) = token.split_once(':')?;
    let provider = Provider::from_str(name, false).ok()?;
    verify_signature(settings, name.as_bytes(), signature)?;
    Some(provider)
}

pub(super) struct WebpageAuthorization {
    _lock: PolicyLock,
}

pub(super) fn authorize_webpage(host: &str) -> Option<WebpageAuthorization> {
    if offline_override() {
        return None;
    }
    let token = std::env::var(WEBPAGE_SESSION_ENV).ok()?;
    authorize_webpage_in(&policy_dir().ok()?, Some(&token), host)
}

fn authorize_webpage_in(
    path: &Path,
    token: Option<&str>,
    host: &str,
) -> Option<WebpageAuthorization> {
    let tokens = token?;
    if tokens.len() > 1024 || tokens.split(',').count() > 3 {
        return None;
    }
    let signature = tokens.split(',').find_map(|token| {
        let (token_host, signature) = token.split_once(':')?;
        (token_host == host).then_some(signature)
    })?;
    let lock = take_lock(path, libc::LOCK_SH | libc::LOCK_NB, false).ok()?;
    let settings = read_settings(path).ok()??;
    if settings.scope != PUBLIC_SCOPE_VERSION {
        return None;
    }
    verify_signature(&settings, webpage_scope(host).as_bytes(), signature)?;
    Some(WebpageAuthorization { _lock: lock })
}

fn webpage_session_in(path: &Path, host: &str) -> Result<String, String> {
    let _lock = lock_for_update(path)?;
    let settings = match read_settings(path)? {
        Some(settings) if settings.scope == PUBLIC_SCOPE_VERSION => settings,
        Some(_) => {
            return Err(
                "Research policy scope is obsolete. Run research-policy revoke first.".into(),
            )
        }
        None => {
            let settings = Settings {
                scope: PUBLIC_SCOPE_VERSION,
                key: fresh_key()?,
                mode: Mode::PublicAutomatic,
            };
            write_settings(path, &settings)?;
            settings
        }
    };
    let key = hmac::Key::new(hmac::HMAC_SHA256, &settings.key);
    let signature = hmac::sign(&key, webpage_scope(host).as_bytes());
    Ok(format!("{host}:{}", hex(signature.as_ref())))
}

fn webpage_scope(host: &str) -> String {
    format!("webpage-https-origin-v1:{host}")
}

fn verify_signature(settings: &Settings, scope: &[u8], signature: &str) -> Option<()> {
    if signature.len() != 64 || !signature.is_ascii() {
        return None;
    }
    let mut bytes = [0; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&signature[index * 2..][..2], 16).ok()?;
    }
    let key = hmac::Key::new(hmac::HMAC_SHA256, &settings.key);
    hmac::verify(&key, scope, &bytes).ok()
}

fn fresh_key() -> Result<[u8; 32], String> {
    let mut bytes = [0; 32];
    ring::rand::SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "Cannot generate research authorization key.")?;
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut value = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(value, "{byte:02x}").expect("writing to String cannot fail");
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUERY: &str = "git not a git repository";

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let path = std::env::temp_dir()
                .join(format!("termsense-policy-{}", hex(&fresh_key().unwrap())));
            DirBuilder::new().mode(0o700).create(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn webpage_session_is_separate_exact_origin_scope_and_revocable() {
        let directory = TestDirectory::new();
        let path = &directory.0;
        let host = "docs.example.org";
        replace_mode(path, Mode::Automatic).unwrap();
        assert!(authorize_webpage_in(path, None, host).is_none());
        let provider_token = session_in(path, Provider::Github).unwrap();
        assert!(authorize_webpage_in(path, Some(&provider_token), host).is_none());

        let token = webpage_session_in(path, host).unwrap();
        assert!(authorize_webpage_in(path, Some(&token), "other.example.org").is_none());
        assert!(authorize_webpage_in(path, Some(&token), host).is_some());
        assert!(session_provider(&read_settings(path).unwrap().unwrap(), &token).is_none());
        let other = webpage_session_in(path, "other.example.org").unwrap();
        let combined = format!("{token},{other}");
        assert!(authorize_webpage_in(path, Some(&combined), host).is_some());
        assert!(authorize_webpage_in(path, Some(&combined), "other.example.org").is_some());
        assert!(authorize_webpage_in(path, Some(&combined), "child.docs.example.org").is_none());
        let authorization = authorize_webpage_in(path, Some(&token), host).unwrap();
        assert!(take_lock(path, libc::LOCK_EX | libc::LOCK_NB, false).is_err());
        drop(authorization);

        replace_mode(path, Mode::Offline).unwrap();
        assert!(authorize_webpage_in(path, Some(&token), host).is_none());
        assert!(authorize_webpage_in(path, Some(&combined), "other.example.org").is_none());
        let renewed = webpage_session_in(path, host).unwrap();
        assert!(authorize_webpage_in(path, Some(&renewed), host).is_some());
        assert!(authorize_webpage_in(path, Some(&token), host).is_none());
        assert!(authorize_in(path, None, QUERY, |_, _| panic!("unexpected prompt")).is_none());
    }

    #[test]
    fn reviewed_names_never_inherit_silent_access() {
        let dir = TestDirectory::new();
        let query = "example-tool command not found";
        let decide =
            |allow| authorize_request(&dir.0, None, query, |_, q| allow && q == query, true);
        assert!(decide(false).is_none());
        assert_eq!(decide(true).unwrap().provider(), Provider::AskUbuntu);
        replace_mode(&dir.0, Mode::Persistent(Provider::Github)).unwrap();
        assert!(decide(false).is_none());
        assert_eq!(decide(true).unwrap().provider(), Provider::Github);
        replace_mode(&dir.0, Mode::Offline).unwrap();
        assert!(decide(true).is_none());
    }

    #[test]
    fn default_is_automatic_and_explicit_ask_is_exact_and_revocable() {
        let directory = TestDirectory::new();
        let path = &directory.0;
        let grant = authorize_in(path, None, QUERY, |_, _| panic!("default prompted"))
            .expect("automatic default on a clean profile");
        assert!(grant.is_automatic());
        assert!(!grant.allows_general_search());
        assert!(!grant.allow_index);
        drop(grant);
        assert!(read_settings(path).unwrap().is_none());
        replace_mode(path, Mode::Web).unwrap();
        let web = authorize_in(path, None, QUERY, |_, _| false).unwrap();
        assert!(web.allow_index);
        drop(web);

        replace_mode(path, Mode::Ask(Provider::Github)).unwrap();
        assert!(authorize_in(path, None, QUERY, |provider, query| {
            assert_eq!(provider, Provider::Github);
            assert_eq!(query, QUERY);
            false
        })
        .is_none());
        assert_eq!(
            authorize_in(path, None, QUERY, |_, _| true)
                .unwrap()
                .provider(),
            Provider::Github
        );
        assert!(authorize_in(path, None, QUERY, |_, _| {
            replace_mode(path, Mode::Offline).unwrap();
            true
        })
        .is_none());
    }

    #[test]
    fn session_provider_is_authenticated_and_revocation_invalidates_existing_tokens() {
        let directory = TestDirectory::new();
        let path = &directory.0;
        let token = session_in(path, Provider::StackOverflow).unwrap();
        let unexpected_prompt = |_, _: &str| panic!("session prompted");

        assert!(matches!(
            authorize_in(path, Some(&token), QUERY, unexpected_prompt)
                .unwrap()
                .provider(),
            Provider::StackOverflow
        ));
        let tampered = token.replace("stack-overflow", "github");
        assert!(authorize_in(path, Some(&tampered), QUERY, unexpected_prompt).is_none());
        replace_mode(path, Mode::Offline).unwrap();
        assert!(authorize_in(path, Some(&token), QUERY, unexpected_prompt).is_none());
    }

    #[test]
    fn persistent_mode_selects_its_provider_and_invalid_configuration_fails_closed() {
        let directory = TestDirectory::new();
        let path = &directory.0;
        let unexpected_prompt = |_, _: &str| panic!("persistent mode prompted");
        replace_mode(path, Mode::Persistent(Provider::AskUbuntu)).unwrap();
        assert!(matches!(
            authorize_in(path, None, QUERY, unexpected_prompt)
                .unwrap()
                .provider(),
            Provider::AskUbuntu
        ));
        let mut settings = read_settings(path).unwrap().unwrap();
        settings.scope += 1;
        write_settings(path, &settings).unwrap();
        assert!(authorize_in(path, None, QUERY, unexpected_prompt).is_none());
        std::fs::write(path.join(SETTINGS_FILE), b"invalid").unwrap();
        assert!(authorize_in(path, None, QUERY, unexpected_prompt).is_none());
    }

    #[test]
    fn default_routes_public_sources_and_explicit_modes_control_expansion() {
        let directory = TestDirectory::new();
        let path = &directory.0;
        let grant = authorize_in(path, None, QUERY, |_, _| panic!("unexpected prompt"))
            .expect("automatic public routing");
        assert_eq!(
            grant.route("Python ModuleNotFoundError"),
            [
                Provider::Github,
                Provider::StackOverflow,
                Provider::AskUbuntu
            ]
        );
        assert_eq!(
            grant.route("Linux no such file or directory"),
            [
                Provider::Github,
                Provider::AskUbuntu,
                Provider::StackOverflow
            ]
        );
        drop(grant);
        replace_mode(path, Mode::Persistent(Provider::Github)).unwrap();
        let grant = authorize_in(path, None, QUERY, |_, _| panic!("unexpected prompt")).unwrap();
        assert_eq!(grant.route(QUERY), [Provider::Github]);
        drop(grant);
        replace_mode(path, Mode::Automatic).unwrap();
        assert!(
            authorize_in(path, None, QUERY, |_, _| panic!("unexpected prompt"))
                .unwrap()
                .allows_general_search()
        );
        replace_mode(path, Mode::Offline).unwrap();
        assert!(authorize_in(path, None, QUERY, |_, _| panic!("unexpected prompt")).is_none());
    }

    #[test]
    fn obsolete_policies_do_not_revert_to_the_default() {
        let directory = TestDirectory::new();
        let path = &directory.0;
        for mode in [Mode::Persistent(Provider::Github), Mode::Offline] {
            replace_mode(path, mode).unwrap();
            let mut prior = read_settings(path).unwrap().unwrap();
            prior.scope -= 1;
            write_settings(path, &prior).unwrap();
            assert!(authorize_in(path, None, QUERY, |_, _| panic!("unexpected prompt")).is_none());
        }
    }

    #[test]
    fn an_online_authorization_holds_the_revocation_lock() {
        let directory = TestDirectory::new();
        let path = &directory.0;
        let authorization = authorize_in(path, None, QUERY, |_, _| panic!("unexpected prompt"))
            .expect("automatic authorization");
        assert!(take_lock(path, libc::LOCK_EX | libc::LOCK_NB, false).is_err());
        drop(authorization);
        assert!(take_lock(path, libc::LOCK_EX | libc::LOCK_NB, false).is_ok());
    }

    #[test]
    fn released_policy_lock_does_not_survive_an_inherited_descriptor() {
        let directory = TestDirectory::new();
        let path = &directory.0;
        let writer = lock_for_update(path).unwrap();
        // A duplicate shares the open file description, just as an inherited
        // descriptor would across fork. Keep it open throughout the test.
        let inherited_writer = writer.0.try_clone().unwrap();
        assert!(take_lock(path, libc::LOCK_SH | libc::LOCK_NB, false).is_err());
        drop(writer);
        let reader = take_lock(path, libc::LOCK_SH | libc::LOCK_NB, false).unwrap();
        let inherited_reader = reader.0.try_clone().unwrap();
        assert!(take_lock(path, libc::LOCK_EX | libc::LOCK_NB, false).is_err());
        drop(reader);
        assert!(take_lock(path, libc::LOCK_EX | libc::LOCK_NB, false).is_ok());
        drop(inherited_reader);
        drop(inherited_writer);
    }

    #[test]
    fn loose_permissions_and_symlinked_settings_cannot_authorize_research() {
        let directory = TestDirectory::new();
        let path = &directory.0;
        replace_mode(path, Mode::Persistent(Provider::AskUbuntu)).unwrap();
        let original = path.join(SETTINGS_FILE);
        std::fs::set_permissions(&original, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(authorize_in(path, None, QUERY, |_, _| panic!("unexpected prompt")).is_none());

        std::fs::set_permissions(&original, std::fs::Permissions::from_mode(0o600)).unwrap();
        let target = path.join("target.json");
        std::fs::rename(&original, &target).unwrap();
        std::os::unix::fs::symlink(&target, &original).unwrap();
        assert!(authorize_in(path, None, QUERY, |_, _| panic!("unexpected prompt")).is_none());
    }
}
