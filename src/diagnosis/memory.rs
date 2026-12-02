//! Offline reviewed source-link memory. Explicit writes only; no raw command
//! output, executable actions, credentials, or automatic knowledge promotion.
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt, MetadataExt};
use std::path::Path;

const MAX_BYTES: u64 = 256 * 1024;
const MAX_ENTRIES: usize = 256;

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Entry {
    issue: String,
    source: String,
    disposition: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Store {
    schema_version: u32,
    entries: Vec<Entry>,
}
#[derive(Serialize)]
pub struct Report {
    schema_version: u32,
    pub(super) source_links: Vec<String>,
    stored_entries: usize,
    production_approved: bool,
    confirmed_cause: bool,
    repair_executed: bool,
    network_used: bool,
}

fn effective_uid() -> u32 {
    // SAFETY: geteuid has no pointer arguments and no preconditions.
    unsafe { libc::geteuid() }
}

pub(super) fn configured_path() -> Option<std::path::PathBuf> {
    let path = std::path::PathBuf::from(std::env::var_os("TERMSENSE_MEMORY")?);
    path.is_absolute().then_some(path)
}

fn valid_source(source: &str) -> bool {
    // Only canonical numeric Stack Exchange answer links. No query string,
    // fragments, private paths or arbitrary source hosts.
    ["https://askubuntu.com/a/", "https://stackoverflow.com/a/"]
        .iter().any(|prefix| source.strip_prefix(prefix).is_some_and(|id| {
            !id.is_empty() && !id.starts_with('0') && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit())
                && id.parse::<u64>().is_ok_and(|n| n > 0)
        }))
}

fn valid_issue(issue: &str) -> bool {
    static CATALOG: std::sync::OnceLock<Option<serde_json::Value>> = std::sync::OnceLock::new();
    let Some(catalog) = CATALOG.get_or_init(|| serde_json::from_str(
        include_str!("../../benchmarks/diagnosis/data/knowledge-draft-v2.json")).ok()).as_ref() else { return false; };
    catalog["entries"].as_array().is_some_and(|entries| entries.iter().any(|e| e["id"].as_str() == Some(issue)))
}

fn valid(entry: &Entry) -> bool {
    valid_issue(&entry.issue) && valid_source(&entry.source)
        && matches!(entry.disposition.as_str(), "reviewed_reference" | "rejected_reference")
}

fn read(path: &Path) -> Result<Store,String> {
    let file = match std::fs::OpenOptions::new().read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Store { schema_version: 1, entries: Vec::new() }),
        Err(_) => return Err("Cannot open memory store".into()),
    };
    let meta = file.metadata().map_err(|_| "Cannot inspect memory store")?;
    if !meta.is_file() || meta.len() > MAX_BYTES || meta.permissions().mode() & 0o077 != 0 || meta.uid() != effective_uid() {
        return Err("Memory store must be a private bounded regular file".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES+1).read_to_end(&mut bytes).map_err(|_| "Cannot read memory store")?;
    if bytes.len() as u64 > MAX_BYTES { return Err("Memory store exceeds size limit".into()); }
    let store: Store = serde_json::from_slice(&bytes).map_err(|_| "Invalid memory schema")?;
    if store.schema_version != 1 || store.entries.len() > MAX_ENTRIES || !store.entries.iter().all(valid) {
        return Err("Invalid memory entries".into());
    }
    let mut keys = std::collections::BTreeSet::new();
    if !store.entries.iter().all(|e| keys.insert((&e.issue,&e.source))) {
        return Err("Duplicate memory entries".into());
    }
    Ok(store)
}

pub fn lookup(path: &Path, issue: &str) -> Result<Report,String> {
    if !valid_issue(issue) { return Err("Unknown taxonomy issue".into()); }
    let store = read(path)?;
    Ok(report(&store,issue))
}

fn report(store: &Store, issue: &str) -> Report {
    Report { schema_version: 1,
        source_links: store.entries.iter().filter(|e| e.issue == issue && e.disposition == "reviewed_reference")
            .take(5).map(|e| e.source.clone()).collect(),
        stored_entries: store.entries.len(), production_approved: false,
        confirmed_cause: false, repair_executed: false, network_used: false }
}

pub fn record(path: &Path, issue: &str, source: &str, reject: bool) -> Result<Report,String> {
    let entry = Entry { issue: issue.into(), source: source.into(),
        disposition: if reject { "rejected_reference" } else { "reviewed_reference" }.into() };
    if !valid(&entry) { return Err("Invalid issue or canonical source link".into()); }
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).ok_or("Use a path with a private parent directory")?;
    let metadata = std::fs::symlink_metadata(parent).map_err(|_| "Create a private memory directory first")?;
    if !metadata.is_dir() || metadata.permissions().mode() & 0o077 != 0 || metadata.uid() != effective_uid() {
        return Err("Memory directory must be private (0700)".into());
    }
    // Serialize writers with an exclusive sibling lock. A stale lock after a
    // crash requires explicit removal; never silently break another writer.
    let lock_path = path.with_extension("lock");
    if lock_path == path { return Err("Invalid memory filename".into()); }
    let _lock = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600)
        .open(&lock_path).map_err(|_| "Memory write lock unavailable")?;
    struct Cleanup<'a>(&'a Path);
    impl Drop for Cleanup<'_> { fn drop(&mut self) { let _ = std::fs::remove_file(self.0); } }
    let _cleanup = Cleanup(&lock_path);
    let mut store = read(path)?;
    if let Some(old) = store.entries.iter_mut().find(|e| e.issue == issue && e.source == source) {
        *old = entry;
    } else {
        if store.entries.len() >= MAX_ENTRIES { return Err("Memory entry limit reached".into()); }
        store.entries.push(entry);
    }
    let bytes = serde_json::to_vec(&store).map_err(|_| "Cannot serialize memory")?;
    let tmp = path.with_extension("pending");
    if tmp == path { return Err("Invalid memory filename".into()); }
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600)
        .open(&tmp).map_err(|_| "Memory temporary file unavailable")?;
    let _tmp_cleanup = Cleanup(&tmp);
    file.write_all(&bytes).and_then(|_| file.sync_all()).map_err(|_| "Cannot write memory")?;
    std::fs::rename(&tmp,path).map_err(|_| "Cannot replace memory")?;
    std::fs::File::open(parent).and_then(|f| f.sync_all()).map_err(|_| "Cannot sync memory directory")?;
    Ok(report(&store,issue))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canonical_sources_only() {
        assert!(valid_source("https://askubuntu.com/a/1095045"));
        assert!(!valid_source("https://askubuntu.com/a/1095045?secret=x"));
        assert!(!valid_source("https://askubuntu.com.evil/a/123"));
        assert!(!valid_source("https://stackoverflow.com/a/0"));
    }
    #[test]
    fn reviewed_link_persists_and_rejection_withholds_it() {
        use std::os::unix::fs::DirBuilderExt;
        let dir = std::env::temp_dir().join(format!("termsense-memory-test-{}",std::process::id()));
        std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let path = dir.join("memory.json");
        let issue = "python.module_missing";
        let source = "https://askubuntu.com/a/1095045";
        assert_eq!(record(&path,issue,source,false).unwrap().source_links,vec![source.to_owned()]);
        assert_eq!(lookup(&path,issue).unwrap().source_links.len(),1);
        assert!(record(&path,issue,source,true).unwrap().source_links.is_empty());
        assert!(lookup(&path,issue).unwrap().source_links.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
