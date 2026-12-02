#[path = "build_support/draft_catalog.rs"]
mod draft_catalog;

use std::fmt::Write;
use std::path::PathBuf;

fn main() {
    for input in [
        "build_support/draft_catalog.rs",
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
}
