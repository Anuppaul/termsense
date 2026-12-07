//! Experimental draft retrieval. Never feeds production diagnosis or repair.
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::Path;

pub(super) struct Entry {
    pub(super) id: &'static str,
    pub(super) programs: &'static [&'static str],
    pub(super) symptom: &'static str,
    pub(super) hypotheses: &'static [&'static str],
    pub(super) verification: &'static str,
    confusable: &'static [&'static str],
    source: &'static str,
    source_status: &'static str,
    review_state: &'static str,
}

struct Signature {
    entry: usize,
    patterns: &'static [&'static str],
    requires: &'static [&'static str],
    excludes: &'static [&'static str],
}

include!(concat!(env!("OUT_DIR"), "/draft_catalog.rs"));

pub(super) fn model_label(index: usize) -> &'static str {
    ENTRIES[index].id
}

pub(super) fn entry_for(label: &str) -> Option<&'static Entry> {
    ENTRIES
        .binary_search_by(|entry| entry.id.cmp(label))
        .ok()
        .map(|index| &ENTRIES[index])
}

pub(super) fn has_model_label(label: &str) -> bool {
    ENTRIES
        .binary_search_by(|entry| entry.id.cmp(label))
        .is_ok()
}

pub(super) fn model_class_count() -> usize {
    ENTRIES.len() + 1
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
    hypotheses: &'a [&'a str],
    verification: &'a str,
    confusable: &'a [&'a str],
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

pub fn audit() -> Result<Audit, String> {
    let signed: BTreeSet<_> = SIGNATURES.iter().map(|s| s.entry).collect();
    Ok(Audit {
        schema_version: 1,
        draft_entries: ENTRIES.len(),
        domains: DOMAIN_COUNT,
        signature_entries: signed.len(),
        unsigned_entries: ENTRIES
            .iter()
            .enumerate()
            .filter(|(index, _)| !signed.contains(index))
            .map(|(_, entry)| entry.id.to_owned())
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
                before == *negative
                    || before
                        .strip_suffix(negative)
                        .is_some_and(|prefix| prefix.ends_with(' '))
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
        .copied()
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
    let lines: Vec<String> = output.lines().map(str::to_ascii_lowercase).collect();
    for signature in SIGNATURES {
        let entry = &ENTRIES[signature.entry];
        if !entry.programs.contains(&program) {
            continue;
        }
        if let Some(pattern) = best_pattern(signature, &lines) {
            report.candidates.push(Match {
                id: entry.id,
                symptom: entry.symptom,
                hypotheses: entry.hypotheses,
                verification: entry.verification,
                confusable: entry.confusable,
                source: entry.source,
                source_status: entry.source_status,
                review_state: entry.review_state,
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

/// A bounded explanation of actual signature matches. The original retrieval
/// report and the neural consensus path keep their existing schema and work.
#[derive(Serialize)]
pub(super) struct Assertion {
    pub(super) line: usize,
    matched_pattern: &'static str,
}

#[derive(Serialize)]
pub(super) struct TraceCandidate {
    pub(super) id: &'static str,
    symptom: &'static str,
    hypotheses: &'static [&'static str],
    verification: &'static str,
    confusable: &'static [&'static str],
    source: &'static str,
    source_status: &'static str,
    review_state: &'static str,
    pub(super) assertions: Vec<Assertion>,
    assertion_count: usize,
    assertions_truncated: bool,
}

pub(super) struct Trace {
    pub(super) candidates: Vec<TraceCandidate>,
    pub(super) candidate_count: usize,
}

pub(super) fn trace(
    program: &str,
    status: i32,
    output: &str,
    complete: bool,
) -> Result<Trace, String> {
    // Reuse retrieval for eligibility, scope, candidate ordering and the full
    // count before truncation. Tracing is never requested on the hot path.
    let retrieved = retrieve(program, status, output, complete)?;
    let mut trace = Trace {
        candidates: Vec::with_capacity(retrieved.candidates.len()),
        candidate_count: retrieved.candidate_count,
    };
    if retrieved.candidates.is_empty() {
        return Ok(trace);
    }
    let lines: Vec<String> = output.lines().map(str::to_ascii_lowercase).collect();
    for candidate in retrieved.candidates {
        let signature = SIGNATURES
            .iter()
            .find(|signature| ENTRIES[signature.entry].id == candidate.id)
            .ok_or("Matched draft signature is unavailable")?;
        let mut assertions = Vec::new();
        let mut assertion_count = 0;
        for (index, line) in lines.iter().enumerate() {
            // Invoke the exact matcher on one line. Each reported line is
            // bound to its own asserted pattern, including requires/excludes.
            if let Some(pattern) = best_pattern(signature, std::slice::from_ref(line)) {
                assertion_count += 1;
                if assertions.len() < super::retrieval::MAX_EVIDENCE_LINES {
                    assertions.push(Assertion {
                        line: index + 1,
                        matched_pattern: pattern,
                    });
                }
            }
        }
        let assertions_truncated = assertion_count > assertions.len();
        trace.candidates.push(TraceCandidate {
            id: candidate.id,
            symptom: candidate.symptom,
            hypotheses: candidate.hypotheses,
            verification: candidate.verification,
            confusable: candidate.confusable,
            source: candidate.source,
            source_status: candidate.source_status,
            review_state: candidate.review_state,
            assertions,
            assertion_count,
            assertions_truncated,
        });
    }
    Ok(trace)
}

#[cfg(test)]
#[path = "../../build_support/draft_catalog.rs"]
mod build_catalog;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_covers_all_taxonomy_entries_without_approval() {
        let parsed = build_catalog::parse_catalog(
            build_catalog::DRAFT,
            build_catalog::TAXONOMY,
            build_catalog::SIGNATURES,
        )
        .unwrap();
        let audit = audit().unwrap();
        assert_eq!(parsed.domains, audit.domains);
        assert!(parsed
            .entries
            .keys()
            .map(String::as_str)
            .eq(ENTRIES.iter().map(|entry| entry.id)));
        assert!(parsed
            .signatures
            .iter()
            .map(|signature| signature.id.as_str())
            .eq(SIGNATURES
                .iter()
                .map(|signature| ENTRIES[signature.entry].id)));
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
        use build_catalog::{parse_catalog, DRAFT, SIGNATURES, TAXONOMY};
        let changed = DRAFT.replacen(
            "\"review_state\": \"draft\"",
            "\"review_state\": \"approved\"",
            1,
        );
        assert!(parse_catalog(&changed, TAXONOMY, SIGNATURES).is_err());
    }
}
