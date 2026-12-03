#[path = "build_support/draft_catalog.rs"]
mod draft_catalog;

use std::fmt::Write;
use std::path::PathBuf;

fn main() {
    for input in [
        "build_support/draft_catalog.rs",
        "knowledge/linux-errors-v1.json",
        "benchmarks/diagnosis/data/knowledge-draft-v2.json",
        "benchmarks/diagnosis/data/taxonomy-v2.json",
        "knowledge/draft-signatures-v1.json",
    ] {
        println!("cargo:rerun-if-changed={input}");
    }

    let catalog = draft_catalog::parse_catalog(
        draft_catalog::DRAFT,
        draft_catalog::TAXONOMY,
        draft_catalog::SIGNATURES,
    )
    .expect("embedded draft catalog validation");
    let ids: Vec<_> = catalog.entries.keys().collect();
    let mut code = String::new();
    writeln!(code, "const DOMAIN_COUNT: usize = {};", catalog.domains).unwrap();
    writeln!(code, "static ENTRIES: &[Entry] = &[").unwrap();
    for entry in catalog.entries.values() {
        writeln!(
            code,
            "Entry {{ id: {:?}, programs: &{:?}, symptom: {:?}, hypotheses: &{:?}, \
             verification: {:?}, confusable: &{:?}, source: {:?}, source_status: {:?}, \
             review_state: {:?} }},",
            entry.id,
            entry.programs,
            entry.symptom,
            entry.hypotheses,
            entry.verification,
            entry.confusable,
            entry.source,
            entry.source_status,
            entry.review_state,
        )
        .unwrap();
    }
    writeln!(code, "];\nstatic SIGNATURES: &[Signature] = &[").unwrap();
    for signature in catalog.signatures {
        let entry = ids
            .binary_search(&&signature.id)
            .expect("validated signature ID");
        writeln!(
            code,
            "Signature {{ entry: {entry}, patterns: &{:?}, requires: &{:?}, excludes: &{:?} }},",
            signature.patterns, signature.requires, signature.excludes,
        )
        .unwrap();
    }
    writeln!(code, "];").unwrap();

    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo output directory"));
    std::fs::write(out_dir.join("draft_catalog.rs"), code).expect("write embedded draft catalog");
    production_catalog(&out_dir);
}

#[derive(serde::Deserialize)]
struct ProductionCorpus {
    schema_version: u32,
    entries: Vec<ProductionEntry>,
}

#[derive(serde::Deserialize)]
struct ProductionEntry {
    id: String,
    version: u32,
    category: String,
    programs: Vec<String>,
    patterns: Vec<String>,
    hypotheses: Vec<String>,
    source: String,
    license: String,
}

fn production_catalog(out_dir: &std::path::Path) {
    let corpus: ProductionCorpus =
        serde_json::from_str(include_str!("knowledge/linux-errors-v1.json"))
            .expect("valid bundled production corpus");
    assert_eq!(corpus.schema_version, 1, "unsupported production schema");
    let mut code = String::from("static ENTRIES: &[Entry] = &[\n");
    for entry in corpus.entries {
        let patterns: Vec<Vec<String>> = entry
            .patterns
            .iter()
            .map(|pattern| {
                pattern
                    .split(|ch: char| !ch.is_ascii_alphanumeric())
                    .filter(|token| !token.is_empty())
                    .map(str::to_ascii_lowercase)
                    .collect::<Vec<_>>()
            })
            .filter(|pattern| !pattern.is_empty())
            .collect();
        writeln!(
            code,
            "Entry {{ id: {:?}, version: {}, category: {:?}, programs: &{:?}, hypotheses: &{:?}, source: {:?}, license: {:?}, patterns: &[",
            entry.id, entry.version, entry.category, entry.programs,
            entry.hypotheses, entry.source, entry.license,
        )
        .unwrap();
        for pattern in patterns {
            writeln!(code, "&{:?},", pattern).unwrap();
        }
        writeln!(code, "] }},").unwrap();
    }
    writeln!(code, "];").unwrap();
    std::fs::write(out_dir.join("production_catalog.rs"), code)
        .expect("write embedded production catalog");
}
