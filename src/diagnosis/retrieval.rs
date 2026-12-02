//! Read-only lexical retrieval over a bundled, versioned knowledge corpus.
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::OnceLock;

const CORPUS: &str = include_str!("../../knowledge/linux-errors-v1.json");
const MAX_CANDIDATES: usize = 3;
pub(super) const MAX_EVIDENCE_LINES: usize = 8;

#[derive(Deserialize)]
struct Corpus {
    schema_version: u32,
    entries: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    id: String,
    version: u32,
    category: String,
    programs: Vec<String>,
    patterns: Vec<String>,
    hypotheses: Vec<String>,
    source: String,
    license: String,
}

struct IndexedEntry {
    definition: Entry,
    patterns: Vec<Vec<String>>,
}

fn index() -> Result<&'static [IndexedEntry], String> {
    static INDEX: OnceLock<Result<Vec<IndexedEntry>, &'static str>> = OnceLock::new();
    INDEX
        .get_or_init(|| {
            let corpus: Corpus =
                serde_json::from_str(CORPUS).map_err(|_| "Invalid bundled knowledge corpus")?;
            if corpus.schema_version != 1 {
                return Err("Unsupported knowledge corpus schema");
            }
            Ok(corpus
                .entries
                .into_iter()
                .map(|mut definition| {
                    let patterns = std::mem::take(&mut definition.patterns)
                        .into_iter()
                        .map(|pattern| tokenize(&pattern))
                        .filter(|pattern| !pattern.is_empty())
                        .collect();
                    IndexedEntry {
                        definition,
                        patterns,
                    }
                })
                .collect())
        })
        .as_ref()
        .map(Vec::as_slice)
        .map_err(|message| (*message).to_owned())
}

#[derive(Serialize)]
pub struct Candidate {
    pub(super) id: String,
    #[serde(skip)]
    pub(super) evidence_lines: Vec<usize>,
    #[serde(skip)]
    pub(super) program_scoped: bool,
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

fn tokenize(text: &str) -> Vec<String> {
    text.split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

pub fn retrieve(program: &str, output: &str) -> Result<Retrieval, String> {
    let mut result = retrieve_all(program, output)?;
    result.candidates.truncate(MAX_CANDIDATES);
    Ok(result)
}

pub(super) fn retrieve_all(program: &str, output: &str) -> Result<Retrieval, String> {
    let entries = index()?;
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
    let mut candidates = Vec::new();

    for IndexedEntry {
        definition: entry,
        patterns,
    } in entries
    {
        if !entry.programs.is_empty() && !entry.programs.iter().any(|name| name == program) {
            continue;
        }
        let mut score = 0;
        let mut evidence_lines = Vec::new();
        for (number, line, tokens) in &lines {
            let lexical_score = patterns
                .iter()
                .filter(|words| tokens.windows(words.len()).any(|window| window == *words))
                .map(Vec::len)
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
        candidates.push(Candidate {
            id: entry.id.clone(),
            evidence_lines,
            program_scoped: !entry.programs.is_empty(),
            version: entry.version,
            category: entry.category.clone(),
            lexical_score: score,
            hypotheses: entry.hypotheses.clone(),
            source: entry.source.clone(),
            license: entry.license.clone(),
        });
    }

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
