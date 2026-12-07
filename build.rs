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
    embedded_model(&out_dir);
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

fn embedded_model(out_dir: &std::path::Path) {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;

    println!("cargo:rerun-if-env-changed=TERMSENSE_EMBEDDED_MODEL");
    println!("cargo:rerun-if-env-changed=TERMSENSE_EMBEDDED_SHA256");
    println!("cargo:rerun-if-env-changed=TERMSENSE_EMBEDDED_CATALOG_SHA256");
    if std::env::var_os("CARGO_FEATURE_EMBEDDED_MODEL").is_none() {
        return;
    }
    let path = PathBuf::from(
        std::env::var_os("TERMSENSE_EMBEDDED_MODEL").expect("explicit embedded model path"),
    );
    assert!(path.is_absolute(), "embedded model path must be absolute");
    println!("cargo:rerun-if-changed={}", path.display());
    let expected =
        std::env::var("TERMSENSE_EMBEDDED_SHA256").expect("explicit embedded model digest");
    assert!(
        expected.len() == 64 && expected.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid embedded model SHA-256"
    );
    let catalog_digest = sha256(draft_catalog::DRAFT.as_bytes());
    let taxonomy_digest = sha256(draft_catalog::TAXONOMY.as_bytes());
    let signature_digest = sha256(draft_catalog::SIGNATURES.as_bytes());
    let expected_catalog = std::env::var("TERMSENSE_EMBEDDED_CATALOG_SHA256")
        .expect("explicit model training catalog digest");
    assert!(
        catalog_digest.eq_ignore_ascii_case(&expected_catalog),
        "embedded model catalog digest mismatch"
    );
    const SIZE: usize = 8 + (4096 * 32 + 32 * 123 + 123 + 32 + 1) * 4;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path)
        .expect("open embedded model");
    let metadata = file.metadata().expect("inspect embedded model");
    assert!(
        metadata.is_file() && metadata.len() == SIZE as u64,
        "invalid embedded model size or type"
    );
    let mut bytes = Vec::with_capacity(SIZE + 1);
    file.take((SIZE + 1) as u64)
        .read_to_end(&mut bytes)
        .expect("read embedded model");
    assert!(
        bytes.len() == SIZE && bytes.starts_with(b"TSNV2F32"),
        "invalid embedded model format"
    );
    let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
    let actual: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    assert!(
        actual.eq_ignore_ascii_case(&expected),
        "embedded model digest mismatch"
    );
    assert!(
        bytes[8..].as_chunks::<4>().0.iter().all(|raw| {
            let value = f32::from_le_bytes(*raw);
            value.is_finite() && value.abs() <= 100.0
        }),
        "invalid embedded model weights"
    );
    // Copy the validated bytes, not the original path. Rust embeds this
    // snapshot into the executable rather than opening the source at runtime.
    std::fs::write(out_dir.join("embedded-v2.tsmodel"), bytes)
        .expect("write validated embedded model");
    println!("cargo:rustc-env=TERMSENSE_COMPILED_MODEL_SHA256={actual}");
    println!("cargo:rustc-env=TERMSENSE_COMPILED_CATALOG_SHA256={catalog_digest}");
    println!("cargo:rustc-env=TERMSENSE_COMPILED_TAXONOMY_SHA256={taxonomy_digest}");
    println!("cargo:rustc-env=TERMSENSE_COMPILED_SIGNATURES_SHA256={signature_digest}");
}

fn sha256(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
