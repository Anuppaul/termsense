//! Bundled, versioned model inventory. Identity is not diagnostic approval.
//! No local manifest can silently promote a model into automatic diagnosis.
use serde::Serialize;

#[derive(Serialize)]
pub struct Entry {
    pub id: &'static str,
    pub format: &'static str,
    pub sha256: &'static str,
    pub catalog_sha256: &'static str,
    pub bytes: usize,
    pub classes: usize,
    pub automatic_experimental: bool,
    pub production_approved: bool,
    pub evidence_state: &'static str,
}

pub const V1: Entry = Entry {
    id: "subword-v1",
    format: "TSNV1F32",
    sha256: "645895c17dadfb9fc7aa27480c75e989289f4a8e199a410b99ccbbc996c52719",
    catalog_sha256: "",
    bytes: 526672,
    classes: 17,
    automatic_experimental: true,
    production_approved: false,
    evidence_state: "previously_parity_tested_experimental",
};
pub const V2: Entry = Entry {
    id: "expanded-v2",
    format: "TSNV2F32",
    sha256: "c8feefd881e4f65fbc00aca9a56de146c7cd276016adb45a6c1f8da8ceeb0972",
    catalog_sha256: "67898a73ee8d2032f5004f4c77a061b8acd905c329cba87db4d887f48713747b",
    bytes: 540664,
    classes: 123,
    automatic_experimental: false,
    production_approved: false,
    evidence_state: "synthetic_parity_tested_independent_validation_missing",
};

pub fn inventory() -> [Entry; 2] {
    [V1, V2]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inventory_never_claims_production_approval() {
        let entries = inventory();
        assert!(entries
            .iter()
            .all(|e| !e.production_approved && e.sha256.len() == 64));
        assert_eq!(
            entries.iter().filter(|e| e.automatic_experimental).count(),
            1
        );
        assert_eq!(entries[1].classes, 123);
    }
    #[test]
    fn expanded_catalog_is_bound_to_registered_artifact() {
        let bytes = include_bytes!("../../benchmarks/diagnosis/data/knowledge-draft-v2.json");
        let actual = ring::digest::digest(&ring::digest::SHA256, bytes)
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        assert_eq!(actual, V2.catalog_sha256);
    }
}

#[derive(Serialize)]
pub struct EmbeddedIdentity {
    schema_version: u32,
    enabled: bool,
    model_sha256: Option<&'static str>,
    catalog_sha256: Option<&'static str>,
    taxonomy_sha256: Option<&'static str>,
    signatures_sha256: Option<&'static str>,
    format: &'static str,
    bytes: usize,
    classes: usize,
    automatic_experimental: bool,
    production_approved: bool,
}

pub fn embedded_identity() -> EmbeddedIdentity {
    EmbeddedIdentity {
        schema_version: 1,
        enabled: cfg!(feature = "embedded-model"),
        model_sha256: option_env!("TERMSENSE_COMPILED_MODEL_SHA256")
            .filter(|_| cfg!(feature = "embedded-model")),
        catalog_sha256: option_env!("TERMSENSE_COMPILED_CATALOG_SHA256")
            .filter(|_| cfg!(feature = "embedded-model")),
        taxonomy_sha256: option_env!("TERMSENSE_COMPILED_TAXONOMY_SHA256")
            .filter(|_| cfg!(feature = "embedded-model")),
        signatures_sha256: option_env!("TERMSENSE_COMPILED_SIGNATURES_SHA256")
            .filter(|_| cfg!(feature = "embedded-model")),
        format: V2.format,
        bytes: V2.bytes,
        classes: V2.classes,
        automatic_experimental: false,
        production_approved: false,
    }
}
