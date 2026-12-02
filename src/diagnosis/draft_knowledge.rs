//! Experimental draft retrieval. Never feeds production diagnosis or repair.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::OnceLock;

const DRAFT: &str = include_str!("../../benchmarks/diagnosis/data/knowledge-draft-v2.json");
const TAXONOMY: &str = include_str!("../../benchmarks/diagnosis/data/taxonomy-v2.json");
const SIGNATURES: &str = include_str!("../../knowledge/draft-signatures-v1.json");

#[derive(Deserialize)]
struct Draft {
    schema_version: u32,
    entries: Vec<Entry>,
}
#[derive(Deserialize, Serialize)]
struct Entry {
    id: String,
    programs: Vec<String>,
    symptom: String,
    hypotheses: Vec<String>,
    verification: String,
    confusable: Vec<String>,
    source: String,
    source_status: String,
    review_state: String,
    license: String,
}
#[derive(Deserialize)]
struct Taxonomy {
    schema_version: u32,
    status: String,
    domains: Vec<Domain>,
}
#[derive(Deserialize)]
struct Domain {
    domain: String,
    classes: Vec<String>,
}
#[derive(Deserialize)]
struct Signatures {
    schema_version: u32,
    review_state: String,
    entries: Vec<Signature>,
}
#[derive(Deserialize)]
struct Signature {
    id: String,
    patterns: Vec<String>,
    requires: Vec<String>,
    excludes: Vec<String>,
}
struct Catalog {
    entries: BTreeMap<String, Entry>,
    signatures: Vec<Signature>,
    domains: usize,
}
#[derive(Serialize)]
pub struct Audit {
    schema_version: u32,
    draft_entries: usize,
    domains: usize,
    signature_entries: usize,
    unsigned_entries: Vec<String>,
    production_approved: usize,
    source_verified: usize,
    structural_validation: &'static str,
}
#[derive(Serialize)]
struct Match<'a> {
    id: &'a str,
    symptom: &'a str,
    hypotheses: &'a [String],
    verification: &'a str,
    confusable: &'a [String],
    source: &'a str,
    source_status: &'a str,
    review_state: &'a str,
    matched_pattern: &'a str,
    lexical_score: usize,
}
#[derive(Serialize)]
pub struct Report<'a> {
    schema_version: u32,
    outcome: &'static str,
    experimental: bool,
    confirmed_cause: bool,
    production_eligible: bool,
    repair_executed: bool,
    network_used: bool,
    candidates: Vec<Match<'a>>,
    candidate_count: usize,
}

fn parse_catalog(draft: &str, taxonomy: &str, signatures: &str) -> Result<Catalog, String> {
    let draft: Draft = serde_json::from_str(draft).map_err(|_| "Invalid draft schema")?;
    let taxonomy: Taxonomy =
        serde_json::from_str(taxonomy).map_err(|_| "Invalid taxonomy schema")?;
    let signatures: Signatures =
        serde_json::from_str(signatures).map_err(|_| "Invalid signature schema")?;
    if draft.schema_version != 1
        || taxonomy.schema_version != 1
        || signatures.schema_version != 1
        || taxonomy.status != "proposed_taxonomy_not_verified_labels"
        || signatures.review_state != "experimental_unreviewed"
    {
        return Err("Unsupported draft knowledge schema or review state".into());
    }
    let mut ids = BTreeSet::new();
    let mut domains = BTreeSet::new();
    for domain in taxonomy.domains {
        if domain.domain.is_empty()
            || !domains.insert(domain.domain.clone())
            || domain.classes.is_empty()
        {
            return Err("Invalid taxonomy domain".into());
        }
        for id in domain.classes {
            if !id.starts_with(&format!("{}.", domain.domain)) || !ids.insert(id) {
                return Err("Invalid or duplicate taxonomy ID".into());
            }
        }
    }
    let mut entries = BTreeMap::new();
    for entry in draft.entries {
        if !ids.contains(&entry.id)
            || entry.programs.is_empty()
            || entry.programs.iter().any(|p| {
                p.is_empty()
                    || !p
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
            })
            || entry.symptom.trim().is_empty()
            || entry.hypotheses.is_empty()
            || entry.hypotheses.iter().any(|h| h.trim().is_empty())
            || entry.verification.trim().is_empty()
            || !entry.source.starts_with("https://")
            || entry.source_status != "reference_pending_review"
            || entry.review_state != "draft"
            || entry.license.trim().is_empty()
            || entry
                .confusable
                .iter()
                .any(|id| !ids.contains(id) || id == &entry.id)
        {
            return Err("Invalid draft entry or unapproved review state".into());
        }
        if entries.insert(entry.id.clone(), entry).is_some() {
            return Err("Duplicate draft ID".into());
        }
    }
    if entries.len() != ids.len() {
        return Err("Draft does not cover taxonomy".into());
    }
    let mut seen = BTreeSet::new();
    for signature in &signatures.entries {
        if !entries.contains_key(&signature.id)
            || !seen.insert(&signature.id)
            || signature.patterns.is_empty()
            || signature
                .patterns
                .iter()
                .chain(&signature.requires)
                .chain(&signature.excludes)
                .any(|p| {
                    p.trim().is_empty() || !p.is_ascii() || p.bytes().any(|b| b.is_ascii_control())
                })
        {
            return Err("Invalid or duplicate draft signature".into());
        }
    }
    Ok(Catalog {
        entries,
        signatures: signatures.entries,
        domains: domains.len(),
    })
}

fn catalog() -> Result<&'static Catalog, String> {
    static CACHE: OnceLock<Result<Catalog, String>> = OnceLock::new();
    CACHE
        .get_or_init(|| parse_catalog(DRAFT, TAXONOMY, SIGNATURES))
        .as_ref()
        .map_err(Clone::clone)
}

pub(super) fn model_entries(
) -> Result<impl ExactSizeIterator<Item = (&'static str, &'static [String])>, String> {
    Ok(catalog()?
        .entries
        .values()
        .map(|entry| (entry.id.as_str(), entry.programs.as_slice())))
}

pub fn audit() -> Result<Audit, String> {
    let catalog = catalog()?;
    let signed: BTreeSet<_> = catalog.signatures.iter().map(|s| s.id.as_str()).collect();
    Ok(Audit {
        schema_version: 1,
        draft_entries: catalog.entries.len(),
        domains: catalog.domains,
        signature_entries: signed.len(),
        unsigned_entries: catalog
            .entries
            .keys()
            .filter(|id| !signed.contains(id.as_str()))
            .cloned()
            .collect(),
        production_approved: 0,
        source_verified: 0,
        structural_validation: "passed",
    })
}

// Conservative line-level assertion guard; intentionally incomplete natural
// language understanding. Do not treat quoted examples or negated mentions
// as positive evidence. Never cross line boundaries to satisfy a signature.
fn eligible_line(line: &str) -> bool {
    if !super::assertion::eligible(line) {
        return false;
    }
    let trimmed = line.trim_start();
    if trimmed.is_empty()
        || trimmed.starts_with(['"', '\'', '>'])
        || trimmed.starts_with("example:")
        || trimmed.starts_with("note:")
        || trimmed.starts_with("warning:")
        || trimmed.starts_with("documentation:")
    {
        return false;
    }
    ![
        "not a ",
        "no ",
        "without ",
        "never ",
        "did not ",
        "not experiencing ",
    ]
    .iter()
    .any(|prefix| {
        trimmed.starts_with(*prefix)
            && !trimmed.starts_with("not a directory")
            && !trimmed.starts_with("not a git repository")
            && !trimmed.starts_with("no such ")
            && !trimmed.starts_with("no space ")
            && !trimmed.starts_with("no rule ")
            && !trimmed.starts_with("no packages ")
            && !trimmed.starts_with("no route ")
            && !trimmed.starts_with("no cmake_")
    })
}

fn contains_pattern(line: &str, pattern: &str) -> bool {
    // Reject embedded identifiers and phrases explicitly negated immediately
    // before a match. Punctuation-ended signatures (e.g. TypeError:) are valid.
    line.match_indices(pattern).any(|(start, matched)| {
        let before = &line[..start];
        let after = &line[start + matched.len()..];
        if pattern.as_bytes()[0].is_ascii_alphanumeric()
            && before
                .as_bytes()
                .last()
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
        {
            return false;
        }
        if pattern
            .as_bytes()
            .last()
            .is_some_and(u8::is_ascii_alphanumeric)
            && after
                .as_bytes()
                .first()
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
        {
            return false;
        }
        let before = before.trim_end();
        !["not", "no", "without", "never", "example of", "absence of"]
            .iter()
            .any(|negative| {
                before == *negative || before.ends_with(format!(" {negative}").as_str())
            })
    })
}

fn best_pattern<'a>(signature: &'a Signature, lines: &[String]) -> Option<&'a str> {
    lines
        .iter()
        .filter(|line| eligible_line(line))
        .filter(|line| {
            signature.requires.iter().all(|p| contains_pattern(line, p))
                && !signature.excludes.iter().any(|p| contains_pattern(line, p))
        })
        .flat_map(|line| {
            signature
                .patterns
                .iter()
                .filter(move |p| contains_pattern(line, p))
        })
        .max_by_key(|p| p.len())
        .map(String::as_str)
}

impl Report<'_> {
    pub(super) fn unique_id(&self) -> Option<&str> {
        if self.candidate_count == 1 {
            self.candidates.first().map(|c| c.id)
        } else {
            None
        }
    }
    pub(super) fn conflicting(&self) -> bool {
        self.candidate_count > 1
    }
}

pub fn retrieve(
    program: &str,
    status: i32,
    output: &str,
    complete: bool,
) -> Result<Report<'static>, String> {
    let mut report = Report {
        schema_version: 1,
        outcome: "unknown",
        experimental: true,
        confirmed_cause: false,
        production_eligible: false,
        repair_executed: false,
        network_used: false,
        candidates: Vec::new(),
        candidate_count: 0,
    };
    if !complete || output.len() > 64 * 1024 {
        report.outcome = "incomplete";
        return Ok(report);
    }
    if status == 0 {
        report.outcome = "success";
        return Ok(report);
    }
    if !(1..=128).contains(&status) {
        report.outcome = "ambiguous_status";
        return Ok(report);
    }
    let program = Path::new(program)
        .file_name()
        .and_then(|p| p.to_str())
        .unwrap_or("");
    if program == "grep" && status == 1 && output.trim().is_empty() {
        report.outcome = "expected_nonmatch";
        return Ok(report);
    }
    // Escape/control sequences can alter the displayed meaning. Abstain
    // instead of normalizing potentially adversarial terminal text.
    if output
        .bytes()
        .any(|b| b.is_ascii_control() && !matches!(b, b'\n' | b'\r' | b'\t'))
    {
        report.outcome = "unsupported_control_text";
        return Ok(report);
    }
    let catalog = catalog()?;
    let lines: Vec<String> = output.lines().map(str::to_ascii_lowercase).collect();
    for signature in &catalog.signatures {
        let entry = &catalog.entries[&signature.id];
        if !entry.programs.iter().any(|p| p == program) {
            continue;
        }
        if let Some(pattern) = best_pattern(signature, &lines) {
            report.candidates.push(Match {
                id: &entry.id,
                symptom: &entry.symptom,
                hypotheses: &entry.hypotheses,
                verification: &entry.verification,
                confusable: &entry.confusable,
                source: &entry.source,
                source_status: &entry.source_status,
                review_state: &entry.review_state,
                matched_pattern: pattern,
                lexical_score: pattern.len(),
            });
        }
    }
    report.candidates.sort_by(|a, b| {
        b.lexical_score
            .cmp(&a.lexical_score)
            .then_with(|| a.id.cmp(b.id))
    });
    report.candidate_count = report.candidates.len();
    report.outcome = match report.candidate_count {
        0 => "unknown",
        1 => "draft_candidate",
        _ => "conflicting_draft_candidates",
    };
    report.candidates.truncate(5);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_covers_all_taxonomy_entries_without_approval() {
        let audit = audit().unwrap();
        assert_eq!(audit.draft_entries, 122);
        assert_eq!(audit.domains, 19);
        assert_eq!(audit.signature_entries, 115);
        assert_eq!(audit.unsigned_entries.len(), 7);
        assert_eq!(audit.production_approved, 0);
    }
    #[test]
    fn program_scope_negation_and_confusable_rules() {
        assert!(retrieve("cat", 1, "error[E0308]: mismatched types", true)
            .unwrap()
            .candidates
            .is_empty());
        assert!(
            retrieve("git", 1, "not experiencing authentication failed", true)
                .unwrap()
                .candidates
                .is_empty()
        );
        let result = retrieve(
            "python3",
            1,
            "ImportError: cannot import name x from partially initialized module y",
            true,
        )
        .unwrap();
        assert_eq!(result.candidate_count, 1);
        assert_eq!(result.candidates[0].id, "python.circular_import");
    }
    #[test]
    fn no_candidate_for_success_or_incomplete_or_signal_status() {
        for (status, complete) in [(0, true), (1, false), (130, true)] {
            assert!(
                retrieve("git", status, "fatal: not a git repository", complete)
                    .unwrap()
                    .candidates
                    .is_empty()
            );
        }
    }
    #[test]
    fn invalid_review_state_is_rejected() {
        let changed = DRAFT.replacen(
            "\"review_state\": \"draft\"",
            "\"review_state\": \"approved\"",
            1,
        );
        assert!(parse_catalog(&changed, TAXONOMY, SIGNATURES).is_err());
    }
}
