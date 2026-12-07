//! Read-only lexical retrieval over a bundled, versioned knowledge corpus.
use serde::Serialize;
use std::path::Path;

const MAX_CANDIDATES: usize = 3;
pub(super) const MAX_EVIDENCE_LINES: usize = 8;

struct Entry {
    id: &'static str,
    version: u32,
    category: &'static str,
    programs: &'static [&'static str],
    patterns: &'static [&'static [&'static str]],
    hypotheses: &'static [&'static str],
    source: &'static str,
    license: &'static str,
}

include!(concat!(env!("OUT_DIR"), "/production_catalog.rs"));

#[derive(Serialize)]
pub struct Candidate {
    pub(super) id: String,
    version: u32,
    category: String,
    pub(super) lexical_score: usize,
    hypotheses: Vec<String>,
    source: String,
    license: String,
}

#[derive(Serialize)]
pub struct Retrieval {
    confirmed_cause: bool,
    pub(super) candidates: Vec<Candidate>,
}

fn tokenize(text: &str) -> Vec<&str> {
    text.split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .collect()
}

pub fn retrieve(program: &str, output: &str) -> Result<Retrieval, String> {
    let mut result = retrieve_all(program, output)?;
    result.candidates.truncate(MAX_CANDIDATES);
    Ok(result)
}

pub(super) fn retrieve_all(program: &str, output: &str) -> Result<Retrieval, String> {
    let mut candidates: Vec<_> = lexical_matches(program, output)
        .into_iter()
        .map(|matched| Candidate {
            id: matched.entry.id.to_owned(),
            version: matched.entry.version,
            category: matched.entry.category.to_owned(),
            lexical_score: matched.lexical_score,
            hypotheses: matched
                .entry
                .hypotheses
                .iter()
                .map(|h| (*h).to_owned())
                .collect(),
            source: matched.entry.source.to_owned(),
            license: matched.entry.license.to_owned(),
        })
        .collect();

    candidates.sort_unstable_by(|a, b| {
        b.lexical_score
            .cmp(&a.lexical_score)
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(Retrieval {
        confirmed_cause: false,
        candidates,
    })
}

struct LexicalMatch {
    entry: &'static Entry,
    evidence_lines: Vec<usize>,
    lexical_score: usize,
}

fn lexical_matches(program: &str, output: &str) -> Vec<LexicalMatch> {
    let program = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    let lines: Vec<_> = output
        .lines()
        .enumerate()
        .filter(|(_, line)| super::assertion::eligible(line))
        .map(|(index, line)| (index + 1, line.trim(), tokenize(line)))
        .collect();
    let mut matches = Vec::new();

    for entry in ENTRIES {
        if !entry.programs.is_empty() && !entry.programs.contains(&program) {
            continue;
        }
        let mut score = 0;
        let mut evidence_lines = Vec::new();
        for (number, line, tokens) in &lines {
            let lexical_score = entry
                .patterns
                .iter()
                .filter(|words| {
                    tokens.windows(words.len()).any(|window| {
                        window
                            .iter()
                            .zip(words.iter())
                            .all(|(actual, expected)| actual.eq_ignore_ascii_case(expected))
                    })
                })
                .map(|words| words.len())
                .max()
                .unwrap_or(0);
            // Runtime alias for newer APT versions.
            let alias = entry.id == "apt.package_unavailable"
                && matches!(*line, "Error: No packages found" | "E: No packages found");
            let line_score = lexical_score.max(if alias { 3 } else { 0 });
            if line_score > 0 {
                score = score.max(line_score);
                if evidence_lines.len() < MAX_EVIDENCE_LINES {
                    evidence_lines.push(*number);
                }
            }
        }
        if score == 0 {
            continue;
        }
        matches.push(LexicalMatch {
            entry,
            evidence_lines,
            lexical_score: score,
        });
    }

    matches
}

pub(super) struct EvidenceMatch {
    pub(super) id: &'static str,
    pub(super) evidence_lines: Vec<usize>,
    pub(super) program_scoped: bool,
    pub(super) lexical_score: usize,
}

pub(super) fn evidence_matches(program: &str, output: &str) -> Vec<EvidenceMatch> {
    lexical_matches(program, output)
        .into_iter()
        .map(|matched| EvidenceMatch {
            id: matched.entry.id,
            evidence_lines: matched.evidence_lines,
            program_scoped: !matched.entry.programs.is_empty(),
            lexical_score: matched.lexical_score,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiled_catalog_preserves_source_metadata_and_tokenization() {
        let source: serde_json::Value =
            serde_json::from_str(include_str!("../../knowledge/linux-errors-v1.json")).unwrap();
        let entries = source["entries"].as_array().unwrap();
        assert_eq!(ENTRIES.len(), entries.len());
        for (compiled, original) in ENTRIES.iter().zip(entries) {
            assert_eq!(compiled.id, original["id"].as_str().unwrap());
            assert_eq!(
                u64::from(compiled.version),
                original["version"].as_u64().unwrap()
            );
            assert_eq!(compiled.category, original["category"].as_str().unwrap());
            assert_eq!(compiled.source, original["source"].as_str().unwrap());
            assert_eq!(compiled.license, original["license"].as_str().unwrap());
            assert_eq!(serde_json::json!(compiled.programs), original["programs"]);
            assert_eq!(
                serde_json::json!(compiled.hypotheses),
                original["hypotheses"]
            );
            let patterns: Vec<Vec<String>> = original["patterns"]
                .as_array()
                .unwrap()
                .iter()
                .map(|pattern| {
                    tokenize(pattern.as_str().unwrap())
                        .into_iter()
                        .map(str::to_ascii_lowercase)
                        .collect::<Vec<_>>()
                })
                .filter(|pattern| !pattern.is_empty())
                .collect();
            assert_eq!(
                serde_json::json!(compiled.patterns),
                serde_json::json!(patterns)
            );
        }
    }

    #[test]
    fn borrowed_matching_and_evidence_path_preserve_retrieval() {
        for (program, text) in [
            ("cat", "PERMISSION--Denied"),
            ("cat", "permission\ndenied"),
            ("apt", "E: No packages found"),
            ("git", "fatal: not a git repository\npermission denied"),
            ("cat", "permission denied\npermission denied"),
            ("python3", "example: permission denied"),
        ] {
            let mut evidence = evidence_matches(program, text);
            evidence.sort_unstable_by(|a, b| {
                b.lexical_score
                    .cmp(&a.lexical_score)
                    .then_with(|| a.id.cmp(b.id))
            });
            let full = retrieve_all(program, text).unwrap();
            assert_eq!(evidence.len(), full.candidates.len());
            for (a, b) in evidence.iter().zip(full.candidates) {
                assert_eq!(a.id, b.id);
                assert_eq!(a.lexical_score, b.lexical_score);
            }
        }
        let evidence = evidence_matches("git", "has no upstream branch\nno upstream configured");
        let repository = evidence
            .iter()
            .find(|matched| matched.id == "git.upstream_missing")
            .unwrap();
        assert_eq!(repository.evidence_lines, [1, 2]);
        assert!(repository.program_scoped);
        assert!(retrieve_all("cat", "PERMISSION--Denied")
            .unwrap()
            .candidates
            .iter()
            .any(|c| c.id == "system.permission_denied"));
        assert!(!retrieve_all("cat", "permission\ndenied")
            .unwrap()
            .candidates
            .iter()
            .any(|c| c.id == "system.permission_denied"));
    }
}
