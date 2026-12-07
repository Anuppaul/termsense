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
const OFFLINE_ENV: &str = "TERMSENSE_RESEARCH_OFFLINE";
const MAX_SETTINGS_BYTES: u64 = 1024;
const SCOPE_DESCRIPTION: &str = "Only fixed public error categories from supported commands are sent, such as a Git error or a Python exception class. Raw terminal output, arguments, paths, usernames, URLs, credentials and environment values stay local, except the optional Brave Search API key sent only to Brave under expanded automatic consent.";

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
    _lock: PolicyLock,
}

impl Authorization {
    #[cfg(test)]
    pub(super) fn provider(&self) -> Provider {
        self.provider.expect("single-provider authorization")
    }

    pub(super) fn is_automatic(&self) -> bool {
        self.provider.is_none()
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

const AUTO_SCOPE: &str = "Allow automatic research across future terminal sessions until revoked? Only fixed public error categories may be sent to GitHub Issues and Stack Exchange (Stack Overflow and Ask Ubuntu). Relevant fixed official documentation URLs may be requested; if TERMSENSE_BRAVE_API_KEY is configured, fixed categories may also be sent to Brave Search, with its API key sent only to Brave. No raw terminal output, paths, arguments, module names or other credentials or environment values are sent.";

pub(super) fn auto_scope() -> &'static str {
    AUTO_SCOPE
}

// An older opt-in needs a fresh decision before the broader catalog can be
// used. Declines, revocations, current grants and unknown newer policies stay
// in place. Recheck the snapshot under the lock before saving any decision.
fn ensure_automatic_consent(
    path: &Path,
    offer: impl FnOnce() -> Option<bool>,
) -> Result<bool, String> {
    let prior = read_settings(path)?;
    if prior.as_ref().is_some_and(|settings| {
        settings.mode == Mode::Offline
            || settings.scope == 0
            || settings.scope >= PUBLIC_SCOPE_VERSION
    }) {
        return Ok(true);
    }
    let Some(accepted) = offer() else {
        return Ok(false);
    };
    let _lock = lock_for_update(path)?;
    if read_settings(path)? != prior {
        return Ok(false);
    }
    write_settings(
        path,
        &Settings {
            scope: PUBLIC_SCOPE_VERSION,
            key: fresh_key()?,
            mode: if accepted {
                Mode::Automatic
            } else {
                Mode::Offline
            },
        },
    )?;
    Ok(accepted)
}

// Callers supply only a fixed concept produced by web_query. Keep the returned
// guard until the bounded research attempt finishes so revoke cannot race a send.
pub(super) fn authorize(
    query: &'static str,
    ask: impl FnOnce(Provider, &str) -> bool,
    offer: impl FnOnce() -> Option<bool>,
) -> Option<Authorization> {
    if offline_override() {
        return None;
    }
    let path = policy_dir().ok()?;
    if !ensure_automatic_consent(&path, offer).ok()? {
        return None;
    }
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
    query: &'static str,
    ask: impl FnOnce(Provider, &str) -> bool,
) -> Option<Authorization> {
    let lock = take_lock(path, libc::LOCK_SH | libc::LOCK_NB, false).ok()?;
    let settings = read_settings(path).ok().flatten()?;
    if settings.scope != PUBLIC_SCOPE_VERSION {
        return None;
    }
    if let Some(provider) = token.and_then(|token| session_provider(&settings, token)) {
        return Some(Authorization {
            provider: Some(provider),
            _lock: lock,
        });
    }
    let provider = match settings.mode {
        Mode::Offline => return None,
        Mode::Automatic => {
            return Some(Authorization {
                provider: None,
                _lock: lock,
            })
        }
        Mode::Persistent(provider) => {
            return Some(Authorization {
                provider: Some(provider),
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
    let current = read_settings(path).ok().flatten()?;
    if current.scope != settings.scope
        || current.key != settings.key
        || current.mode != settings.mode
    {
        return None;
    }
    Some(Authorization {
        provider: Some(provider),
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
                        (Mode::Automatic, None) => println!(
                            "Automatic research is authorized. {}",
                            AUTO_SCOPE
                                .split_once("? ")
                                .map_or(AUTO_SCOPE, |(_, scope)| scope)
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
                println!("Set {OFFLINE_ENV}=1 to go offline in this shell.");
                println!("Revoke grants with `termsense research-policy revoke`.");
            }
            Self::Auto => {
                replace_mode(&path, Mode::Automatic)?;
                println!(
                    "Automatic research is authorized. {}",
                    AUTO_SCOPE
                        .split_once("? ")
                        .map_or(AUTO_SCOPE, |(_, scope)| scope)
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
            Self::Revoke => {
                replace_mode(&path, Mode::Offline)?;
                println!("Automatic research grants revoked. TermSense is offline.");
            }
        }
        Ok(())
    }
}

fn offline_override() -> bool {
    std::env::var_os(OFFLINE_ENV).is_some_and(|value| value == "1")
}

fn current_mode(path: &Path) -> Result<(Mode, Option<Provider>), String> {
    let _lock = match take_lock(path, libc::LOCK_SH, false) {
        Ok(lock) => lock,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok((Mode::Offline, None)),
        Err(error) => return Err(format!("Cannot open research policy: {error}")),
    };
    let Some(settings) = read_settings(path)? else {
        return Ok((Mode::Offline, None));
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

fn lock_for_update(path: &Path) -> Result<PolicyLock, String> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|error| format!("Cannot create research policy directory: {error}"))?;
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
    if signature.len() != 64 || !signature.is_ascii() {
        return None;
    }
    let mut bytes = [0; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&signature[index * 2..][..2], 16).ok()?;
    }
    let key = hmac::Key::new(hmac::HMAC_SHA256, &settings.key);
    hmac::verify(&key, name.as_bytes(), &bytes).ok()?;
    Some(provider)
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
    fn default_is_offline_and_ask_is_exact_and_revocable() {
        let directory = TestDirectory::new();
        let path = &directory.0;
        assert!(authorize_in(path, None, QUERY, |_, _| panic!("default prompted")).is_none());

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
    fn automatic_consent_routes_without_widening_legacy_grants() {
        let directory = TestDirectory::new();
        let path = &directory.0;
        ensure_automatic_consent(path, || Some(true)).unwrap();
        let grant = authorize_in(path, None, QUERY, |_, _| panic!("unexpected prompt"))
            .expect("automatic consent");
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
        ensure_automatic_consent(path, || panic!("existing grant must not be widened")).unwrap();
        let grant = authorize_in(path, None, QUERY, |_, _| panic!("unexpected prompt")).unwrap();
        assert_eq!(grant.route(QUERY), [Provider::Github]);
        drop(grant);
        replace_mode(path, Mode::Offline).unwrap();
        ensure_automatic_consent(path, || panic!("revoked grant prompted")).unwrap();
        assert!(authorize_in(path, None, QUERY, |_, _| panic!("unexpected prompt")).is_none());
    }

    #[test]
    fn stale_authorization_can_be_renewed_inside_the_next_failure() {
        let directory = TestDirectory::new();
        let path = &directory.0;
        for mode in [Mode::Persistent(Provider::Github), Mode::Offline] {
            replace_mode(path, mode).unwrap();
            let mut prior = read_settings(path).unwrap().unwrap();
            prior.scope -= 1;
            write_settings(path, &prior).unwrap();
            let offered = std::cell::Cell::new(false);
            ensure_automatic_consent(path, || {
                offered.set(true);
                Some(true)
            })
            .unwrap();
            assert_eq!(offered.get(), mode != Mode::Offline);
            let grant = authorize_in(path, None, QUERY, |_, _| panic!("no per-query prompt"));
            assert_eq!(
                grant.is_some_and(|grant| grant.is_automatic()),
                mode != Mode::Offline
            );
        }
    }

    #[test]
    fn first_use_decline_and_concurrent_revocation_stay_offline() {
        let directory = TestDirectory::new();
        let path = &directory.0;
        ensure_automatic_consent(path, || Some(false)).unwrap();
        ensure_automatic_consent(path, || panic!("declined policy prompted")).unwrap();
        assert!(authorize_in(path, None, QUERY, |_, _| panic!("unexpected prompt")).is_none());

        let directory = TestDirectory::new();
        let path = &directory.0;
        ensure_automatic_consent(path, || {
            replace_mode(path, Mode::Offline).unwrap();
            Some(true)
        })
        .unwrap();
        assert!(authorize_in(path, None, QUERY, |_, _| panic!("unexpected prompt")).is_none());
    }

    #[test]
    fn an_online_authorization_holds_the_revocation_lock() {
        let directory = TestDirectory::new();
        let path = &directory.0;
        replace_mode(path, Mode::Persistent(Provider::AskUbuntu)).unwrap();

        let authorization = authorize_in(path, None, QUERY, |_, _| panic!("unexpected prompt"))
            .expect("persistent authorization");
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
