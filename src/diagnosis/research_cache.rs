//! Bounded cache of unreviewed automatic research. Never stores terminal data.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const MAX_BYTES: usize = 256 * 1024;
const MAX_ENTRIES: usize = 24;
const TTL: u64 = 24 * 60 * 60;
pub(super) const RETRY_DELAY: u64 = 60;

#[derive(Deserialize, Serialize)]
struct Entry {
    provider: String,
    query: String,
    retrieved_at: u64,
    report: Option<Value>,
}

#[derive(Default, Deserialize, Serialize)]
struct State {
    retry_at: u64,
    entries: Vec<Entry>,
}

pub(super) struct Cache {
    _lock: File,
    path: PathBuf,
    state: State,
}

pub(super) enum Lookup {
    Hit(Value),
    Suppressed,
    Miss,
}

fn private_directory(path: &Path) -> io::Result<()> {
    match DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => (),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
        Err(error) => return Err(error),
    }
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() || metadata.uid() != uid() || metadata.mode() & 0o077 != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

fn uid() -> u32 {
    // SAFETY: geteuid has no pointer arguments or side effects.
    unsafe { libc::geteuid() }
}

pub(super) fn location() -> Option<PathBuf> {
    let absolute = |value| {
        std::env::var_os(value)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let base = absolute("XDG_CACHE_HOME").or_else(|| absolute("HOME").map(|p| p.join(".cache")))?;
    fs::create_dir_all(&base).ok()?;
    let metadata = fs::symlink_metadata(&base).ok()?;
    if !metadata.is_dir() || metadata.uid() != uid() || metadata.mode() & 0o022 != 0 {
        return None;
    }
    let directory = base.join("termsense-research-v1");
    private_directory(&directory).ok()?;
    Some(directory)
}

fn check_file(file: &File) -> io::Result<()> {
    let metadata = file.metadata()?;
    if !metadata.is_file()
        || metadata.uid() != uid()
        || metadata.mode() & 0o077 != 0
        || metadata.nlink() != 1
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

fn load(path: &Path) -> Option<State> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    check_file(&file).ok()?;
    let mut bytes = Vec::new();
    file.take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_BYTES {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

impl Cache {
    pub(super) fn open(directory: &Path, bucket: &str) -> Option<Self> {
        let path = directory.join(bucket).with_extension("json");
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path.with_extension("lock"))
            .ok()?;
        check_file(&lock).ok()?;
        // SAFETY: lock owns a valid descriptor, and the lock is released on close.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return None;
        }
        let state = load(&path).unwrap_or_default();
        Some(Self {
            _lock: lock,
            path,
            state,
        })
    }

    pub(super) fn retry_at(&self, now: u64) -> Option<u64> {
        (self.state.retry_at > now).then_some(self.state.retry_at)
    }

    pub(super) fn lookup(&self, provider: &str, query: &str, now: u64) -> Lookup {
        if let Some(entry) =
            self.state.entries.iter().find(|entry| {
                entry.provider == provider && entry.query == query && entry.fresh(now)
            })
        {
            let Some(report) = &entry.report else {
                return Lookup::Suppressed;
            };
            if report["provider"].as_str() == Some(provider)
                && report["retrieved_at_unix"].as_u64() == Some(entry.retrieved_at)
                && report["results"].is_array()
            {
                let mut report = report.clone();
                report["network_used"] = Value::Bool(false);
                return Lookup::Hit(report);
            }
        }
        if self.state.retry_at > now {
            return Lookup::Suppressed;
        }
        Lookup::Miss
    }

    pub(super) fn store(
        &mut self,
        provider: &str,
        query: &str,
        now: u64,
        report: Option<&Value>,
        retry_at: u64,
    ) -> io::Result<()> {
        self.state.retry_at = self.state.retry_at.max(retry_at);
        self.state.entries.retain(|entry| {
            entry.fresh(now) && (entry.provider != provider || entry.query != query)
        });
        self.state.entries.insert(
            0,
            Entry {
                provider: provider.to_owned(),
                query: query.to_owned(),
                retrieved_at: now,
                report: report.cloned(),
            },
        );
        self.state.entries.truncate(MAX_ENTRIES);
        let bytes = loop {
            let bytes = serde_json::to_vec(&self.state)?;
            if bytes.len() <= MAX_BYTES {
                break bytes;
            }
            self.state.entries.pop();
        };
        let pending = self.path.with_extension("pending");
        // With the bucket locked, a leftover staging file can only be from an interrupted write.
        if let Err(error) = fs::remove_file(&pending) {
            if error.kind() != io::ErrorKind::NotFound {
                return Err(error);
            }
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&pending)?;
        file.write_all(&bytes)?;
        fs::rename(pending, &self.path)
    }
}

impl Drop for Cache {
    fn drop(&mut self) {
        // A concurrent fork can retain the open file description until exec.
        // Release ownership at the end of the cache operation even in that window.
        loop {
            // SAFETY: the cache owns a valid descriptor throughout this call.
            if unsafe { libc::flock(self._lock.as_raw_fd(), libc::LOCK_UN) } == 0
                || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted
            {
                break;
            }
        }
    }
}

impl Entry {
    fn fresh(&self, now: u64) -> bool {
        let ttl = if self.report.is_some() {
            TTL
        } else {
            RETRY_DELAY
        };
        now.checked_sub(self.retrieved_at)
            .is_some_and(|age| age < ttl)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Directory(PathBuf);

    impl Directory {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "termsense-research-cache-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            private_directory(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Directory {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn report(now: u64) -> Value {
        json!({
            "provider": "github",
            "retrieved_at_unix": now,
            "network_used": true,
            "results": [{"url":"https://github.com/git/git/issues/123"}]
        })
    }

    #[test]
    fn a_copy_of_the_descriptor_does_not_outlive_cache_lock_ownership() {
        let directory = Directory::new();
        let cache = Cache::open(&directory.0, "github").unwrap();
        let inherited = cache._lock.try_clone().unwrap();
        assert!(Cache::open(&directory.0, "github").is_none());
        drop(cache);
        assert!(Cache::open(&directory.0, "github").is_some());
        drop(inherited);
    }

    #[test]
    fn cache_expires_and_has_space_for_fresh_evidence() {
        let directory = Directory::new();
        let mut cache = Cache::open(&directory.0, "github").unwrap();
        let query = "git not a git repository";
        let now = 1000;
        cache
            .store("github", query, now, Some(&report(now)), 0)
            .unwrap();
        assert!(matches!(
            cache.lookup("github", query, now - 1),
            Lookup::Miss
        ));
        assert!(matches!(
            cache.lookup("github", query, now + TTL - 1),
            Lookup::Hit(_)
        ));
        assert!(matches!(
            cache.lookup("github", query, now + TTL),
            Lookup::Miss
        ));
        cache
            .store("github", query, now + TTL, Some(&report(now + TTL)), 0)
            .unwrap();
        assert_eq!(cache.state.entries.len(), 1);
        assert!(matches!(
            cache.lookup("github", query, now + TTL),
            Lookup::Hit(_)
        ));
    }

    #[test]
    fn cache_is_bounded_on_disk() {
        let directory = Directory::new();
        let mut cache = Cache::open(&directory.0, "github").unwrap();
        let mut evidence = report(1000);
        evidence["results"][0]["evidence"] = json!("test fixture ".repeat(MAX_BYTES / 100));
        for i in 0..(MAX_ENTRIES + 1) {
            cache
                .store("github", &format!("query {i}"), 1000, Some(&evidence), 0)
                .unwrap();
        }
        let metadata = fs::metadata(directory.0.join("github.json")).unwrap();
        assert!(metadata.len() <= MAX_BYTES as u64);
        assert_eq!(metadata.mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(&directory.0).unwrap().mode() & 0o777, 0o700);
        assert!(matches!(
            cache.lookup("github", &format!("query {MAX_ENTRIES}"), 1000),
            Lookup::Hit(_)
        ));
        assert!(matches!(
            cache.lookup("github", "query 0", 1000),
            Lookup::Miss
        ));
    }

    #[test]
    fn cache_rejects_symlinked_state_and_lock() {
        let directory = Directory::new();
        let target = directory.0.join("other-app.json");
        let state = State {
            entries: vec![Entry {
                provider: "github".into(),
                query: "example".into(),
                retrieved_at: 1000,
                report: Some(report(1000)),
            }],
            retry_at: 0,
        };
        let bytes = serde_json::to_vec(&state).unwrap();
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&target)
            .unwrap();
        file.write_all(&bytes).unwrap();

        symlink(&target, directory.0.join("github.json")).unwrap();
        let mut cache = Cache::open(&directory.0, "github").unwrap();
        assert!(matches!(
            cache.lookup("github", "example", 1000),
            Lookup::Miss
        ));
        cache
            .store("github", "example", 1001, Some(&report(1001)), 0)
            .unwrap();
        assert_eq!(fs::read(&target).unwrap(), bytes);
        drop(cache);

        fs::remove_file(directory.0.join("github.lock")).unwrap();
        symlink(&target, directory.0.join("github.lock")).unwrap();
        assert!(Cache::open(&directory.0, "github").is_none());
    }
}
