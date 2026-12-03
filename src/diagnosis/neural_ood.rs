//! Explicit calibration for experimental expanded inference.
use super::expanded_gate::Decision;
use super::neural::{Model, Prediction, WIDTH};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub(super) fn terminal_candidate(
    program: &str,
    status: i32,
    text: &str,
) -> Result<Option<String>, String> {
    let external = std::env::var_os("TERMSENSE_EXPANDED_MODEL");
    let embedded = std::env::var("TERMSENSE_EXPANDED_EMBEDDED").as_deref() == Ok("1");
    if embedded && external.is_some() {
        return Err("Conflicting expanded model sources".into());
    }
    if !embedded && external.is_none() {
        return Ok(None);
    }
    let calibration_path = std::env::var_os("TERMSENSE_EXPANDED_CALIBRATION")
        .ok_or("Missing expanded calibration path")?;
    let model_pin = std::env::var("TERMSENSE_EXPANDED_MODEL_SHA256")
        .map_err(|_| "Missing expanded model digest")?;
    let calibration_pin = std::env::var("TERMSENSE_EXPANDED_CALIBRATION_SHA256")
        .map_err(|_| "Missing expanded calibration digest")?;
    let calibration_path = Path::new(&calibration_path);
    if !calibration_path.is_absolute() {
        return Err("Expanded model and calibration require absolute paths".into());
    }
    let model = if embedded {
        #[cfg(feature = "embedded-model")]
        {
            Model::load_embedded(&model_pin)?
        }
        #[cfg(not(feature = "embedded-model"))]
        {
            return Err("Embedded model is not enabled in this build".into());
        }
    } else {
        let path = external.as_deref().ok_or("Missing expanded model path")?;
        let path = Path::new(path);
        if !path.is_absolute() {
            return Err("Expanded model and calibration require absolute paths".into());
        }
        Model::load_expanded(path, &model_pin)?
    };
    let calibration = Calibration::load(calibration_path, &calibration_pin, &model_pin, &model)?;
    let (prediction, embedding) = model.predict_with_embedding(program, status, text, true);
    let mut decision = super::expanded_gate::assess(program, status, text, true, &prediction)?;
    calibration.restrict(&mut decision, &prediction, &embedding);
    Ok(decision.experimental_candidate)
}

const MAX_BYTES: u64 = 512 * 1024;

#[derive(Deserialize)]
pub struct Calibration {
    schema_version: u32,
    model_sha256: String,
    dataset_sha256: String,
    production_approved: bool,
    gates: BTreeMap<String, [f64; 4]>,
    centroids: BTreeMap<String, [f64; WIDTH]>,
}

#[derive(Serialize)]
pub struct Assessment {
    pub accepted: bool,
    pub similarity: Option<f64>,
    pub reason: &'static str,
}

fn valid_digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn norm(vector: &[f64; WIDTH]) -> f64 {
    vector.iter().map(|v| v * v).sum::<f64>().sqrt()
}

impl Calibration {
    pub fn load(
        path: &Path,
        expected: &str,
        model_digest: &str,
        model: &Model,
    ) -> Result<Self, String> {
        if !valid_digest(expected) {
            return Err("Expected an explicit calibration SHA-256 digest".into());
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .map_err(|_| "Cannot open calibration report")?;
        let meta = file
            .metadata()
            .map_err(|_| "Cannot inspect calibration report")?;
        if !meta.is_file() || meta.len() > MAX_BYTES {
            return Err("Invalid calibration report size or type".into());
        }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "Cannot read calibration report")?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("Calibration report exceeds size limit".into());
        }
        let sha = ring::digest::digest(&ring::digest::SHA256, &bytes);
        let actual: String = sha.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        if !actual.eq_ignore_ascii_case(expected) {
            return Err("Calibration report digest mismatch".into());
        }
        let report: Self =
            serde_json::from_slice(&bytes).map_err(|_| "Invalid calibration report schema")?;
        if report.schema_version != 1
            || report.production_approved
            || !report.model_sha256.eq_ignore_ascii_case(model_digest)
            || !valid_digest(&report.dataset_sha256)
        {
            return Err("Calibration report provenance mismatch".into());
        }
        if report
            .centroids
            .iter()
            .any(|(label, center)| !model.has_label(label) || (norm(center) - 1.0).abs() > 1e-4)
            || report.gates.iter().any(|(label, gate)| {
                !report.centroids.contains_key(label)
                    || gate[..3].iter().any(|v| !(0.0..=1.0).contains(v))
                    || !(-1.0..=1.0).contains(&gate[3])
            })
        {
            return Err("Invalid calibration centroid or class threshold".into());
        }
        Ok(report)
    }

    pub fn restrict(
        &self,
        decision: &mut Decision,
        prediction: &Prediction,
        embedding: &[f64; WIDTH],
    ) -> Assessment {
        let mut assessment = Assessment {
            accepted: false,
            similarity: None,
            reason: "consensus_withheld",
        };
        let Some(label) = decision.experimental_candidate.as_deref() else {
            return assessment;
        };
        assessment.reason = "class_calibration_unavailable";
        if let Some(gate) = self.gates.get(label) {
            let length = norm(embedding);
            if length > 1e-12 {
                let center = &self.centroids[label];
                let dot = embedding
                    .iter()
                    .zip(center)
                    .map(|(a, b)| a * b)
                    .sum::<f64>();
                let similarity = (dot / length).clamp(-1.0, 1.0);
                assessment.similarity = Some(similarity);
                assessment.accepted = [
                    prediction.class_score,
                    prediction.margin,
                    prediction.assertion_score,
                    similarity,
                ]
                .into_iter()
                .zip(gate)
                .all(|(score, floor)| score >= *floor);
                assessment.reason = if assessment.accepted {
                    "calibration_passed"
                } else {
                    "class_calibration_withheld"
                };
            }
        }
        if !assessment.accepted {
            decision.experimental_candidate = None;
            decision.reason = assessment.reason;
        }
        assessment
    }
}
