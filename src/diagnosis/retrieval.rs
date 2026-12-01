//! Read-only lexical retrieval over a bundled, versioned knowledge corpus.
use serde::{Deserialize, Serialize};
use std::path::Path;

const CORPUS: &str = include_str!("../../knowledge/linux-errors-v1.json");
const MAX_CANDIDATES: usize = 3;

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

#[derive(Serialize)]
pub struct Candidate {
    pub(super) id: String,
    version: u32,
    category: String,
    lexical_score: usize,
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

fn pattern_score(tokens: &[String], pattern: &str) -> usize {
    let words = tokenize(pattern);
    if words.is_empty() {
        return 0;
    }
    if tokens
        .windows(words.len())
        .any(|window| window == words.as_slice())
    {
        words.len()
    } else {
        0
    }
}

pub fn retrieve(program: &str, output: &str) -> Result<Retrieval, String> {
    let corpus: Corpus = serde_json::from_str(CORPUS)
        .map_err(|_| "Invalid bundled knowledge corpus".to_string())?;
    if corpus.schema_version != 1 {
        return Err("Unsupported knowledge corpus schema".into());
    }
    let program = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    let lines: Vec<Vec<String>> = output.lines()
        .filter(|line| super::assertion::eligible(line))
        .map(tokenize).collect();
    let mut candidates = Vec::new();

    for entry in corpus.entries {
        if !entry.programs.is_empty() && !entry.programs.iter().any(|name| name == program) {
            continue;
        }
        let score = entry
            .patterns
            .iter()
            .map(|pattern| lines.iter().map(|tokens| pattern_score(tokens, pattern)).max().unwrap_or(0))
            .max()
            .unwrap_or(0);
        // Keep the frozen model-training corpus unchanged; this runtime-only
        // alias covers APT's terminal diagnostic on newer releases.
        let score = if entry.id == "apt.package_unavailable" && output.lines().any(|line| {
            super::assertion::eligible(line) && matches!(line.trim(), "Error: No packages found" | "E: No packages found")
        }) { score.max(3) } else { score };
        if score == 0 {
            continue;
        }
        candidates.push(Candidate {
            id: entry.id,
            version: entry.version,
            category: entry.category,
            lexical_score: score,
            hypotheses: entry.hypotheses,
            source: entry.source,
            license: entry.license,
        });
    }

    candidates.sort_unstable_by(|a, b| {
        b.lexical_score
            .cmp(&a.lexical_score)
            .then_with(|| a.id.cmp(&b.id))
    });
    candidates.truncate(MAX_CANDIDATES);

    Ok(Retrieval {
        confirmed_cause: false,
        candidates,
    })
}
