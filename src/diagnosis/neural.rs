//! Experimental CPU-only inference for TermSense's V1 subword model.
//! The artifact contains only fixed-size little-endian float32 arrays.
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
const BUCKETS: usize = 4096;
pub const WIDTH: usize = 32;
const CLASSES: usize = 17;
const FLOATS: usize = BUCKETS * WIDTH + WIDTH * CLASSES + CLASSES + WIDTH + 1;
const MAGIC: &[u8; 8] = b"TSNV1F32";
const SIZE: usize = 8 + FLOATS * 4;

#[derive(Deserialize)]
struct Corpus {
    entries: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    id: String,
    programs: Vec<String>,
}
pub struct Model {
    weights: Vec<f32>,
    entries: Vec<Entry>,
    gate: Option<[f64; 3]>,
}
#[derive(Serialize)]
pub struct Prediction {
    pub candidate: Option<String>,
    pub top_label: Option<String>,
    pub class_score: f64,
    pub margin: f64,
    pub assertion_score: f64,
    pub feature_count: usize,
    pub reason: &'static str,
    pub experimental: bool,
}

fn feature_ids(program: &str, text: &str) -> Vec<usize> {
    // ASCII input matches the training tokenizer exactly. Non-ASCII input
    // is withheld by predict, rather than silently changing tokenization.
    let words: Vec<_> = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(512)
        .map(str::to_ascii_lowercase)
        .collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut seen = [false; BUCKETS];
    let mut add = |key: &[u8]| {
        seen[super::feature_hash::hash(key) as usize % BUCKETS] = true;
    };
    add(format!("p:{}", program.to_ascii_lowercase()).as_bytes());
    let mut marked = [0; 130];
    marked[0] = b'^';
    let mut feature = *b"c:     ";
    for word in &words {
        add(format!("w:{word}").as_bytes());
        let prefix = &word.as_bytes()[..word.len().min(128)];
        let end = prefix.len() + 1;
        marked[1..end].copy_from_slice(prefix);
        marked[end] = b'$';
        for n in [3, 4, 5] {
            for part in marked[..=end].windows(n) {
                feature[2..n + 2].copy_from_slice(part);
                add(&feature[..n + 2]);
            }
        }
    }
    for pair in words.windows(2) {
        add(format!("b:{}_{}", pair[0], pair[1]).as_bytes());
    }
    seen.iter()
        .enumerate()
        .filter_map(|(i, yes)| yes.then_some(i))
        .collect()
}

// Every model has an unknown class and at least one known class. Iterate in
// class order so equal scores retain the lower class index.
fn top_two(scores: &[f64]) -> (usize, usize) {
    let (mut best, mut second) = (0, 1);
    if scores[second].total_cmp(&scores[best]).is_gt() {
        std::mem::swap(&mut best, &mut second);
    }
    for (index, score) in scores.iter().enumerate().skip(2) {
        if score.total_cmp(&scores[best]).is_gt() {
            second = best;
            best = index;
        } else if score.total_cmp(&scores[second]).is_gt() {
            second = index;
        }
    }
    (best, second)
}

fn inference_input<'a>(
    program: &'a str,
    status: i32,
    text: &str,
    complete: bool,
) -> Option<(&'a str, Vec<usize>)> {
    if !complete
        || !(1..=128).contains(&status)
        || text.len() > 65536
        || !text.is_ascii()
        || !program.is_ascii()
        || program.len() > 255
    {
        return None;
    }
    let name = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    let ids = feature_ids(name, text);
    (!ids.is_empty()).then_some((name, ids))
}

impl Model {
    pub fn load(path: &Path) -> Result<Self, String> {
        // Open the actual object without following a final symlink or blocking
        // on a FIFO. Validate the opened descriptor, not a separate path lookup.
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .map_err(|_| "Cannot open model artifact")?;
        let metadata = file
            .metadata()
            .map_err(|_| "Cannot inspect model artifact")?;
        if !metadata.is_file() || metadata.len() != SIZE as u64 {
            return Err("Invalid V1 artifact size or file type".into());
        }
        let mut bytes = Vec::with_capacity(SIZE);
        file.take((SIZE + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| "Cannot read model artifact")?;
        // Pin the V1 artifact verified against the existing Python reference.
        // Arbitrary retrained weights require a reviewed versioned update.
        let expected = super::model_registry::V1.sha256;
        let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
        let actual = digest
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        if actual != expected {
            return Err("Unrecognized V1 model digest; experimental inference withheld".into());
        }
        if bytes.len() != SIZE || !bytes.starts_with(MAGIC) {
            return Err("Invalid V1 model format".into());
        }
        let weights: Vec<f32> = bytes[8..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|v| f32::from_le_bytes(*v))
            .collect();
        if weights.iter().any(|w| !w.is_finite() || w.abs() > 100.0) {
            return Err("Invalid model weight".into());
        }
        let mut corpus: Corpus =
            serde_json::from_str(include_str!("../../knowledge/linux-errors-v1.json"))
                .map_err(|_| "Invalid model label catalog")?;
        corpus.entries.sort_by(|a, b| a.id.cmp(&b.id));
        if corpus.entries.len() != CLASSES - 1 {
            return Err("Incompatible model label count".into());
        }
        Ok(Self {
            weights,
            entries: corpus.entries,
            gate: Some([0.60, 0.15, 0.70]),
        })
    }

    /// Explicit experimental V2 evaluation only. Never used by auto-discovery.
    /// The caller supplies the reviewed artifact digest, independently of its report.
    pub fn load_expanded(path: &Path, expected: &str) -> Result<Self, String> {
        const N: usize = 123;
        const V2_SIZE: usize = 8 + (BUCKETS * WIDTH + WIDTH * N + N + WIDTH + 1) * 4;
        if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Expected an explicit SHA-256 digest".into());
        }
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .map_err(|_| "Cannot open expanded artifact")?;
        let meta = file
            .metadata()
            .map_err(|_| "Cannot inspect expanded artifact")?;
        if !meta.is_file() || meta.len() != V2_SIZE as u64 {
            return Err("Invalid V2 artifact size or type".into());
        }
        let mut bytes = Vec::with_capacity(V2_SIZE);
        file.take((V2_SIZE + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| "Cannot read expanded artifact")?;
        if bytes.len() != V2_SIZE || !bytes.starts_with(b"TSNV2F32") {
            return Err("Invalid V2 artifact format".into());
        }
        let actual = ring::digest::digest(&ring::digest::SHA256, &bytes)
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        if !actual.eq_ignore_ascii_case(expected) {
            return Err("V2 digest mismatch".into());
        }
        let weights: Vec<f32> = bytes[8..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|v| f32::from_le_bytes(*v))
            .collect();
        if weights.iter().any(|w| !w.is_finite() || w.abs() > 100.0) {
            return Err("Invalid V2 weights".into());
        }
        // V2 class indices use the same sorted catalog as the consensus gate.
        let labels = super::draft_knowledge::model_entries()?;
        if labels.len() != N - 1 {
            return Err("Incompatible V2 label catalog".into());
        }
        let entries = labels
            .map(|(id, programs)| Entry {
                id: id.to_owned(),
                programs: programs.to_vec(),
            })
            .collect();
        // A digest identifies bytes; it does not establish diagnostic accuracy.
        // Until a reviewed calibration/validation gate is admitted, scores only.
        Ok(Self {
            weights,
            entries,
            gate: None,
        })
    }

    pub fn predict(&self, program: &str, status: i32, text: &str, complete: bool) -> Prediction {
        self.predict_with_embedding(program, status, text, complete)
            .0
    }

    pub fn has_label(&self, label: &str) -> bool {
        self.entries
            .binary_search_by(|entry| entry.id.as_str().cmp(label))
            .is_ok()
    }

    pub(super) fn unit_embedding(
        &self,
        program: &str,
        status: i32,
        text: &str,
    ) -> Option<[f64; WIDTH]> {
        let (_, ids) = inference_input(program, status, text, true)?;
        let hidden = self.embed(&ids);
        let norm = hidden.iter().map(|x| x * x).sum::<f64>().sqrt();
        (norm > 1e-12).then(|| hidden.map(|x| x / norm))
    }

    fn embed(&self, ids: &[usize]) -> [f64; WIDTH] {
        let mut hidden = [0.0f64; WIDTH];
        for id in ids.iter().copied() {
            for (j, slot) in hidden.iter_mut().enumerate() {
                *slot += f64::from(self.weights[id * WIDTH + j]);
            }
        }
        hidden.map(|value| (value / ids.len() as f64).tanh())
    }

    pub fn predict_with_embedding(
        &self,
        program: &str,
        status: i32,
        text: &str,
        complete: bool,
    ) -> (Prediction, [f64; WIDTH]) {
        let mut result = Prediction {
            candidate: None,
            top_label: None,
            class_score: 0.0,
            margin: 0.0,
            assertion_score: 0.0,
            feature_count: 0,
            reason: "ineligible_input",
            experimental: true,
        };
        let Some((program, ids)) = inference_input(program, status, text, complete) else {
            return (result, [0.0; WIDTH]);
        };
        result.feature_count = ids.len();
        let hidden = self.embed(&ids);
        let offset = BUCKETS * WIDTH;
        let classes = self.entries.len() + 1;
        let bias = offset + WIDTH * classes;
        let assertion = bias + classes;
        let mut scores = vec![0.0f64; classes];
        for (i, score) in scores.iter_mut().enumerate() {
            *score = f64::from(self.weights[bias + i])
                + hidden
                    .iter()
                    .enumerate()
                    .map(|(j, h)| h * f64::from(self.weights[offset + j * classes + i]))
                    .sum::<f64>();
        }
        let max = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        for score in &mut scores {
            *score = (*score - max).exp();
        }
        let sum: f64 = scores.iter().sum();
        for score in &mut scores {
            *score /= sum;
        }
        let (best, second) = top_two(&scores);
        let logit = f64::from(self.weights[assertion + WIDTH])
            + hidden
                .iter()
                .enumerate()
                .map(|(j, h)| h * f64::from(self.weights[assertion + j]))
                .sum::<f64>();
        result.class_score = scores[best];
        result.margin = scores[best] - scores[second];
        result.assertion_score = 1.0 / (1.0 + (-logit.clamp(-30.0, 30.0)).exp());
        result.top_label = Some(if best == 0 {
            "__unknown__".into()
        } else {
            self.entries[best - 1].id.clone()
        });
        result.reason = "threshold_or_scope";
        let Some(gate) = self.gate else {
            result.reason = "expanded_model_unapproved_scores_only";
            return (result, hidden);
        };
        if best != 0 {
            let entry = &self.entries[best - 1];
            if result.class_score >= gate[0]
                && result.margin >= gate[1]
                && result.assertion_score >= gate[2]
                && (entry.programs.is_empty() || entry.programs.iter().any(|p| p == program))
            {
                result.candidate = Some(entry.id.clone());
                result.reason = "experimental_gate_pass";
            }
        }
        (result, hidden)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "runs the release benchmark with an explicitly pinned local artifact"]
    fn benchmark_expanded_warm() {
        use std::hint::black_box;
        use std::time::Instant;
        let path = std::env::var_os("TERMSENSE_BENCH_MODEL").expect("model path");
        let digest = std::env::var("TERMSENSE_BENCH_SHA256").expect("model digest");
        let start = Instant::now();
        let model = Model::load_expanded(Path::new(&path), &digest).unwrap();
        let load_ms = start.elapsed().as_secs_f64() * 1000.0;
        let mut samples = Vec::with_capacity(1000);
        for _ in 0..1000 {
            let start = Instant::now();
            black_box(model.predict(
                black_box("git"),
                128,
                black_box("fatal: not a git repository"),
                true,
            ));
            samples.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        samples.sort_unstable_by(f64::total_cmp);
        println!(
            "samples=1000 load_ms={load_ms:.3} warm_p50_ms={:.3} warm_p95_ms={:.3}",
            samples[499], samples[949]
        );
    }
    #[test]
    fn hash_matches_python_reference() {
        assert_eq!(super::super::feature_hash::hash(b""), 0x46d2e936);
        assert_eq!(super::super::feature_hash::hash(b"abc"), 0xd30171df);
        assert_eq!(super::super::feature_hash::hash(&[b'a'; 64]), 0x0b21aaff);
        assert_eq!(super::super::feature_hash::hash(&[b'a'; 65]), 0x8ed26dd1);
        assert_eq!(super::super::feature_hash::hash(&[b'a'; 200]), 0x16648b3e);
    }
    #[test]
    fn fixed_model_size_and_bounded_features() {
        assert_eq!(FLOATS, 131666);
        assert!(feature_ids("cat", "").is_empty());
        assert!(feature_ids("cat", "Permission denied").len() < BUCKETS);
        assert_eq!(
            feature_ids("cat", "Permission denied"),
            feature_ids("CAT", "permission denied")
        );
    }

    #[test]
    fn window_features_match_python_at_token_length_and_count_limits() {
        let text = format!("{}BZZ {}", "A".repeat(127), "xy ".repeat(520));
        let ids = feature_ids("Git", &text);
        assert_eq!(ids.len(), 20);
        let bytes: Vec<_> = ids
            .into_iter()
            .flat_map(|i| (i as u32).to_le_bytes())
            .collect();
        let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
        let digest: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            digest,
            "794467ebd462b5eb723cec8a61bdfd86290db78ec16aee50140537f0cc504865"
        );
    }

    #[test]
    fn top_two_keeps_lower_indices_for_equal_scores() {
        assert_eq!(top_two(&[0.0, 0.0, 0.0]), (0, 1));
        assert_eq!(top_two(&[0.1, 0.4, 0.1, 0.4, 0.0]), (1, 3));
        assert_eq!(top_two(&[0.1, 0.1, 0.3, 0.2]), (2, 3));
        assert_eq!(top_two(&[0.1, 0.3, 0.1, 0.1]), (1, 0));
    }
}
