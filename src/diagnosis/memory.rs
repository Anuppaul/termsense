//! Offline reviewed references and solution notes with explicit writes.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

const MAX_BYTES: u64 = 256 * 1024;
const MAX_ENTRIES: usize = 256;
pub const MAX_SOLUTION_BYTES: u64 = 16 * 1024;

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Entry {
    issue: String,
    source: String,
    disposition: Disposition,
    #[serde(skip_serializing_if = "Option::is_none")]
    solution: Option<Solution>,
    #[serde(skip_serializing_if = "Option::is_none")]
    solution_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attempts: Option<AttemptHistory>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum AttemptOutcome {
    Failed,
    Succeeded,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct AttemptHistory {
    failed_attempts: u32,
    successful_attempts: u32,
    latest: AttemptOutcome,
}

#[derive(Serialize)]
struct SourceOutcome {
    source: String,
    #[serde(flatten)]
    history: AttemptHistory,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    symptom_example: Option<String>,
    steps: Vec<String>,
    verification: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    environment: Option<Environment>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Environment {
    distribution: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    distribution_version: Option<String>,
    program: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    program_version: Option<String>,
}

#[derive(Serialize)]
struct ReviewedSolution {
    source: String,
    sources: Vec<String>,
    solution: Solution,
    revision: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    environment_status: Option<&'static str>,
}

#[derive(Serialize)]
struct SimilarSolution {
    issue: String,
    source: String,
    sources: Vec<String>,
    similarity: f64,
    solution: Solution,
}

#[derive(Serialize)]
pub struct SearchReport {
    matches: Vec<SimilarSolution>,
    experimental: bool,
    confirmed_cause: bool,
    repair_executed: bool,
    network_used: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Disposition {
    ReviewedReference,
    RejectedReference,
    FailedSolution,
    SuccessfulSolution,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Store {
    schema_version: u32,
    entries: Vec<Entry>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    solutions: BTreeMap<String, Solution>,
}

fn solution_key(solution: &Solution) -> Result<String, String> {
    let bytes = serde_json::to_vec(solution).map_err(|_| "Cannot serialize solution knowledge")?;
    Ok(ring::digest::digest(&ring::digest::SHA256, &bytes)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}
#[derive(Serialize)]
pub struct Report {
    schema_version: u32,
    pub(super) source_links: Vec<String>,
    pub failed_source_links: Vec<String>,
    reviewed_solutions: Vec<ReviewedSolution>,
    source_outcomes: Vec<SourceOutcome>,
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
        .iter()
        .any(|prefix| {
            source.strip_prefix(prefix).is_some_and(|id| {
                !id.is_empty()
                    && !id.starts_with('0')
                    && id.len() <= 20
                    && id.bytes().all(|b| b.is_ascii_digit())
                    && id.parse::<u64>().is_ok_and(|n| n > 0)
            })
        })
}

fn valid_issue(issue: &str) -> bool {
    static CATALOG: std::sync::OnceLock<Option<serde_json::Value>> = std::sync::OnceLock::new();
    let Some(catalog) = CATALOG
        .get_or_init(|| {
            serde_json::from_str(include_str!(
                "../../benchmarks/diagnosis/data/knowledge-draft-v2.json"
            ))
            .ok()
        })
        .as_ref()
    else {
        return false;
    };
    catalog["entries"]
        .as_array()
        .is_some_and(|entries| entries.iter().any(|e| e["id"].as_str() == Some(issue)))
}

fn valid(entry: &Entry) -> bool {
    valid_issue(&entry.issue)
        && valid_source(&entry.source)
        && entry.solution.as_ref().is_none_or(Solution::valid)
        && entry.attempts.is_none_or(|history| match history.latest {
            AttemptOutcome::Failed => history.failed_attempts > 0,
            AttemptOutcome::Succeeded => history.successful_attempts > 0,
        })
}

impl Entry {
    fn attempt_history(&self) -> Option<AttemptHistory> {
        self.attempts.or_else(|| {
            (self.disposition == Disposition::FailedSolution).then_some(AttemptHistory {
                failed_attempts: 1,
                successful_attempts: 0,
                latest: AttemptOutcome::Failed,
            })
        })
    }

    fn previously_failed(&self) -> bool {
        self.attempt_history()
            .is_some_and(|attempt| attempt.latest == AttemptOutcome::Failed)
    }

    fn reviewed(&self) -> bool {
        self.disposition != Disposition::RejectedReference && !self.previously_failed()
    }
}

impl Solution {
    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() as u64 > MAX_SOLUTION_BYTES {
            return Err("Solution input exceeds 16 KiB".into());
        }
        let solution: Self =
            serde_json::from_slice(bytes).map_err(|_| "Invalid reviewed solution schema")?;
        if !solution.valid() {
            return Err("Invalid reviewed solution fields".into());
        }
        Ok(solution)
    }

    fn valid(&self) -> bool {
        let note = |value: &str| {
            !value.trim().is_empty()
                && value.len() <= 1024
                && !value.chars().any(|c| {
                    c.is_control()
                        || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
                })
        };
        note(&self.summary)
            && self
                .symptom_example
                .as_deref()
                .is_none_or(|text| note(text) && text.is_ascii())
            && note(&self.verification)
            && (1..=8).contains(&self.steps.len())
            && self.steps.iter().all(|step| note(step))
            && self.environment.as_ref().is_none_or(Environment::valid)
    }
}

impl Environment {
    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() as u64 > MAX_SOLUTION_BYTES {
            return Err("Environment input exceeds 16 KiB".into());
        }
        let environment: Self =
            serde_json::from_slice(bytes).map_err(|_| "Invalid environment schema")?;
        if !environment.valid() {
            return Err("Invalid environment fields".into());
        }
        Ok(environment)
    }

    fn valid(&self) -> bool {
        let identifier = |value: &str| {
            !value.is_empty()
                && value.len() <= 64
                && value.as_bytes()[0].is_ascii_alphanumeric()
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._+-:~".contains(&b))
        };
        identifier(&self.distribution)
            && identifier(&self.program)
            && self.distribution_version.as_deref().is_none_or(identifier)
            && self.program_version.as_deref().is_none_or(identifier)
    }
}

impl Report {
    pub fn assess_environment(&mut self, current: &Environment) {
        for item in &mut self.reviewed_solutions {
            item.environment_status = Some(item.solution.environment.as_ref().map_or(
                "insufficient_context",
                |recorded| {
                    let versions = [
                        recorded
                            .distribution_version
                            .as_ref()
                            .zip(current.distribution_version.as_ref()),
                        recorded
                            .program_version
                            .as_ref()
                            .zip(current.program_version.as_ref()),
                    ];
                    if recorded.distribution != current.distribution
                        || recorded.program != current.program
                        || versions
                            .iter()
                            .flatten()
                            .any(|(previous, current)| previous != current)
                    {
                        "review_required"
                    } else if versions.iter().all(Option::is_some) {
                        "recorded_environment_matches"
                    } else {
                        "insufficient_context"
                    }
                },
            ));
        }
    }
}

fn read(path: &Path) -> Result<Store, String> {
    Ok(read_existing(path)?.unwrap_or_else(|| Store {
        schema_version: 1,
        entries: Vec::new(),
        solutions: BTreeMap::new(),
    }))
}

fn read_existing(path: &Path) -> Result<Option<Store>, String> {
    let file = match std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("Cannot open memory store".into()),
    };
    let meta = file.metadata().map_err(|_| "Cannot inspect memory store")?;
    if !meta.is_file()
        || meta.len() > MAX_BYTES
        || meta.permissions().mode() & 0o077 != 0
        || meta.uid() != effective_uid()
    {
        return Err("Memory store must be a private bounded regular file".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Cannot read memory store")?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Memory store exceeds size limit".into());
    }
    let mut store: Store = serde_json::from_slice(&bytes).map_err(|_| "Invalid memory schema")?;
    if store.schema_version != 1
        || store.entries.len() > MAX_ENTRIES
        || store.solutions.len() > MAX_ENTRIES
        || !store.entries.iter().all(valid)
    {
        return Err("Invalid memory entries".into());
    }
    let pool = std::mem::take(&mut store.solutions);
    if pool
        .iter()
        .any(|(key, solution)| !solution.valid() || solution_key(solution).as_ref() != Ok(key))
    {
        return Err("Invalid stored solution knowledge".into());
    }
    for entry in &mut store.entries {
        if let Some(key) = entry.solution_key.take() {
            if entry.solution.is_some() {
                return Err("Ambiguous stored solution knowledge".into());
            }
            entry.solution = Some(
                pool.get(&key)
                    .ok_or("Missing stored solution knowledge")?
                    .clone(),
            );
        }
    }
    let mut keys = std::collections::BTreeSet::new();
    if !store
        .entries
        .iter()
        .all(|e| keys.insert((&e.issue, &e.source)))
    {
        return Err("Duplicate memory entries".into());
    }
    Ok(Some(store))
}

pub fn lookup(path: &Path, issue: &str) -> Result<Report, String> {
    if !valid_issue(issue) {
        return Err("Unknown taxonomy issue".into());
    }
    let store = read(path)?;
    report(&store, issue)
}

pub(super) struct ResearchReferences {
    pub(super) reviewed: Vec<String>,
    pub(super) withheld: Vec<String>,
}

pub(super) fn research_references(path: &Path, issue: &str) -> Result<ResearchReferences, String> {
    let (mut reviewed, mut withheld) = (Vec::new(), Vec::new());
    for entry in read(path)?
        .entries
        .into_iter()
        .filter(|entry| entry.issue == issue)
    {
        if entry.reviewed() {
            reviewed.push(entry.source);
        } else {
            withheld.push(entry.source);
        }
    }
    Ok(ResearchReferences { reviewed, withheld })
}

pub fn search(
    path: &Path,
    model: &super::neural::Model,
    program: &str,
    status: i32,
    text: &str,
    complete: bool,
) -> Result<SearchReport, String> {
    use super::reasoning::{self, Outcome};

    let mut report = SearchReport {
        matches: Vec::new(),
        experimental: true,
        confirmed_cause: false,
        repair_executed: false,
        network_used: false,
    };
    if text
        .bytes()
        .any(|b| b.is_ascii_control() && !matches!(b, b'\r' | b'\n' | b'\t'))
    {
        return Ok(report);
    }
    let diagnosis = reasoning::analyze(program, status, text, complete, &[], false);
    if !matches!(diagnosis.outcome, Outcome::Unknown | Outcome::PossibleIssue) {
        return Ok(report);
    }
    let Some(program) = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
    else {
        return Ok(report);
    };
    let Some(query) = model.unit_embedding(program, status, text) else {
        return Ok(report);
    };
    for entry in read(path)?.entries {
        if !entry.reviewed()
            || diagnosis
                .selected_issue
                .as_deref()
                .is_some_and(|issue| issue != entry.issue)
        {
            continue;
        }
        let Some(solution) = entry.solution else {
            continue;
        };
        if !solution
            .environment
            .as_ref()
            .is_some_and(|environment| environment.program == program)
        {
            continue;
        }
        if let Some(same) = report
            .matches
            .iter_mut()
            .find(|item| item.issue == entry.issue && item.solution == solution)
        {
            same.sources.push(entry.source);
            continue;
        }
        let Some(example) = solution
            .symptom_example
            .as_deref()
            .and_then(|text| model.unit_embedding(program, 1, text))
        else {
            continue;
        };
        let similarity = query
            .iter()
            .zip(example)
            .map(|(a, b)| a * b)
            .sum::<f64>()
            .clamp(-1.0, 1.0);
        if similarity > 0.0 {
            report.matches.push(SimilarSolution {
                issue: entry.issue,
                source: entry.source.clone(),
                sources: vec![entry.source],
                similarity,
                solution,
            });
        }
    }
    report.matches.sort_by(|a, b| {
        b.similarity
            .total_cmp(&a.similarity)
            .then_with(|| a.source.cmp(&b.source))
    });
    report.matches.truncate(5);
    Ok(report)
}

fn report(store: &Store, issue: &str) -> Result<Report, String> {
    let mut reviewed_solutions: Vec<ReviewedSolution> = Vec::new();
    for entry in store
        .entries
        .iter()
        .filter(|e| e.issue == issue && e.reviewed())
    {
        let Some(solution) = entry.solution.as_ref() else {
            continue;
        };
        if let Some(existing) = reviewed_solutions
            .iter_mut()
            .find(|item| &item.solution == solution)
        {
            existing.sources.push(entry.source.clone());
        } else if reviewed_solutions.len() < 5 {
            reviewed_solutions.push(ReviewedSolution {
                source: entry.source.clone(),
                sources: vec![entry.source.clone()],
                solution: solution.clone(),
                revision: solution_key(solution)?,
                environment_status: None,
            });
        }
    }
    Ok(Report {
        schema_version: 1,
        source_links: store
            .entries
            .iter()
            .filter(|e| e.issue == issue && e.reviewed())
            .take(5)
            .map(|e| e.source.clone())
            .collect(),
        failed_source_links: store
            .entries
            .iter()
            .filter(|e| e.issue == issue && e.previously_failed())
            .map(|e| e.source.clone())
            .collect(),
        reviewed_solutions,
        source_outcomes: store
            .entries
            .iter()
            .filter(|e| e.issue == issue)
            .filter_map(|entry| {
                entry.attempt_history().map(|history| SourceOutcome {
                    source: entry.source.clone(),
                    history,
                })
            })
            .collect(),
        stored_entries: store.entries.len(),
        production_approved: false,
        confirmed_cause: false,
        repair_executed: false,
        network_used: false,
    })
}

pub fn record(
    path: &Path,
    issue: &str,
    source: &str,
    disposition: Disposition,
    solution: Option<Solution>,
    expected_revision: Option<&str>,
) -> Result<Report, String> {
    let mut entry = Entry {
        issue: issue.into(),
        source: source.into(),
        disposition,
        solution,
        solution_key: None,
        attempts: None,
    };
    if !valid(&entry) {
        return Err("Invalid issue or canonical source link".into());
    }
    let _lock = write_lock(path)?;
    let mut store = read(path)?;
    let previous = store
        .entries
        .iter_mut()
        .find(|e| e.issue == issue && e.source == source);
    if let Some(expected) = expected_revision {
        let actual = previous
            .as_ref()
            .and_then(|entry| entry.solution.as_ref())
            .map(solution_key)
            .transpose()?;
        if !actual.is_some_and(|actual| actual.eq_ignore_ascii_case(expected)) {
            return Err("Stored solution revision changed or is missing".into());
        }
    }
    if let Some(outcome) = match disposition {
        Disposition::FailedSolution => Some(AttemptOutcome::Failed),
        Disposition::SuccessfulSolution => Some(AttemptOutcome::Succeeded),
        _ => None,
    } {
        let mut history = previous
            .as_ref()
            .and_then(|entry| entry.attempt_history())
            .unwrap_or(AttemptHistory {
                failed_attempts: 0,
                successful_attempts: 0,
                latest: outcome,
            });
        let count = match outcome {
            AttemptOutcome::Failed => &mut history.failed_attempts,
            AttemptOutcome::Succeeded => &mut history.successful_attempts,
        };
        *count = count.checked_add(1).ok_or("Attempt count limit reached")?;
        history.latest = outcome;
        entry.attempts = Some(history);
    }
    if let Some(old) = previous {
        entry.attempts = entry.attempts.or_else(|| old.attempt_history());
        if entry.solution.is_none() {
            entry.solution = old.solution.take();
        }
        *old = entry;
    } else {
        if store.entries.len() >= MAX_ENTRIES {
            return Err("Memory entry limit reached".into());
        }
        store.entries.push(entry);
    }
    let report = report(&store, issue)?;
    write_store(path, store, true)?;
    Ok(report)
}

struct Cleanup(PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn private_parent(path: &Path) -> Result<&Path, String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or("Use a path with a private parent directory")?;
    let metadata =
        std::fs::symlink_metadata(parent).map_err(|_| "Create a private memory directory first")?;
    if !metadata.is_dir()
        || metadata.permissions().mode() & 0o077 != 0
        || metadata.uid() != effective_uid()
    {
        return Err("Memory directory must be private (0700)".into());
    }
    Ok(parent)
}

fn write_lock(path: &Path) -> Result<Cleanup, String> {
    private_parent(path)?;
    // Serialize writers with an exclusive sibling lock. A stale lock after a
    // crash requires explicit removal; never silently break another writer.
    let lock_path = path.with_extension("lock");
    if lock_path == path {
        return Err("Invalid memory filename".into());
    }
    let _lock = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&lock_path)
        .map_err(|_| "Memory write lock unavailable")?;
    Ok(Cleanup(lock_path))
}

fn write_store(path: &Path, mut store: Store, replace: bool) -> Result<(), String> {
    let parent = private_parent(path)?;
    for entry in &mut store.entries {
        if let Some(solution) = entry.solution.take() {
            let key = solution_key(&solution)?;
            store.solutions.entry(key.clone()).or_insert(solution);
            entry.solution_key = Some(key);
        }
    }
    let bytes = serde_json::to_vec(&store).map_err(|_| "Cannot serialize memory")?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Memory store exceeds size limit".into());
    }
    let tmp = path.with_extension("pending");
    if tmp == path {
        return Err("Invalid memory filename".into());
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|_| "Memory temporary file unavailable")?;
    let _tmp_cleanup = Cleanup(tmp.clone());
    file.write_all(&bytes)
        .and_then(|_| file.sync_all())
        .map_err(|_| "Cannot write memory")?;
    if replace {
        std::fs::rename(&tmp, path).map_err(|_| "Cannot replace memory")?;
    } else {
        std::fs::hard_link(&tmp, path)
            .map_err(|_| "Cannot create new memory file at destination")?;
        std::fs::remove_file(&tmp).map_err(|_| "Cannot remove temporary memory file")?;
    }
    std::fs::File::open(parent)
        .and_then(|f| f.sync_all())
        .map_err(|_| "Cannot sync memory directory")?;
    Ok(())
}

pub fn copy_store(source: &Path, destination: &Path) -> Result<usize, String> {
    let store = read_existing(source)?.ok_or("Memory source does not exist")?;
    let count = store.entries.len();
    let _lock = write_lock(destination)?;
    write_store(destination, store, false)?;
    Ok(count)
}

pub fn compact_store(path: &Path) -> Result<usize, String> {
    let _lock = write_lock(path)?;
    let store = read_existing(path)?.ok_or("Memory store does not exist")?;
    let count = store.entries.len();
    write_store(path, store, true)?;
    Ok(count)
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
        let dir =
            std::env::temp_dir().join(format!("termsense-memory-test-{}", std::process::id()));
        std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let path = dir.join("memory.json");
        let issue = "python.module_missing";
        let source = "https://askubuntu.com/a/1095045";
        assert_eq!(
            record(
                &path,
                issue,
                source,
                Disposition::ReviewedReference,
                None,
                None
            )
            .unwrap()
            .source_links,
            vec![source.to_owned()]
        );
        assert_eq!(lookup(&path, issue).unwrap().source_links.len(), 1);
        assert!(record(
            &path,
            issue,
            source,
            Disposition::RejectedReference,
            None,
            None
        )
        .unwrap()
        .source_links
        .is_empty());
        assert!(lookup(&path, issue).unwrap().source_links.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
