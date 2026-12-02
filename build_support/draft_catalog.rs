use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

pub const DRAFT: &str = include_str!("../benchmarks/diagnosis/data/knowledge-draft-v2.json");
pub const TAXONOMY: &str = include_str!("../benchmarks/diagnosis/data/taxonomy-v2.json");
pub const SIGNATURES: &str = include_str!("../knowledge/draft-signatures-v1.json");

#[derive(Deserialize)]
struct Draft {
    schema_version: u32,
    entries: Vec<Entry>,
}
#[derive(Deserialize)]
pub struct Entry {
    pub id: String,
    pub programs: Vec<String>,
    pub symptom: String,
    pub hypotheses: Vec<String>,
    pub verification: String,
    pub confusable: Vec<String>,
    pub source: String,
    pub source_status: String,
    pub review_state: String,
    pub license: String,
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
pub struct Signature {
    pub id: String,
    pub patterns: Vec<String>,
    pub requires: Vec<String>,
    pub excludes: Vec<String>,
}
pub struct Catalog {
    pub entries: BTreeMap<String, Entry>,
    pub signatures: Vec<Signature>,
    pub domains: usize,
}
pub fn parse_catalog(draft: &str, taxonomy: &str, signatures: &str) -> Result<Catalog, String> {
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
