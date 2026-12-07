//! Experimental CPU-only inference for TermSense's V1 subword model.
//! The artifact contains only fixed-size little-endian float32 arrays.
use serde::{Deserialize, Serialize};
use std::io::{ErrorKind, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
const BUCKETS: usize = 4096;
pub const WIDTH: usize = 32;
const CLASSES: usize = 17;
const EXPANDED_CLASSES: usize = 123;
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
    artifact: std::borrow::Cow<'static, [u8]>,
    labels: Labels,
}

enum Labels {
    Legacy(Vec<Entry>),
    Expanded,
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

#[derive(Debug, PartialEq, Eq)]
struct Features {
    buckets: [u64; BUCKETS / u64::BITS as usize],
    count: usize,
}

impl Features {
    fn insert(&mut self, hash: u32) {
        let id = hash as usize % BUCKETS;
        let (word, bit) = (id / u64::BITS as usize, id % u64::BITS as usize);
        let mask = 1u64 << bit;
        self.count += usize::from(self.buckets[word] & mask == 0);
        self.buckets[word] |= mask;
    }

    fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.buckets
            .iter()
            .copied()
            .enumerate()
            .flat_map(|(word, mut bits)| {
                std::iter::from_fn(move || {
                    if bits == 0 {
                        return None;
                    }
                    let offset = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    Some(word * u64::BITS as usize + offset)
                })
            })
    }
}

fn feature_ids(program: &str, text: &str) -> Features {
    use super::feature_hash::{hash, hash_ascii_lower};

    // ASCII input matches the training tokenizer. Word and bigram hashes
    // consume the entire token. Only marked character n-grams use a prefix.
    let mut words = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .take(512)
        .peekable();
    let mut features = Features {
        buckets: [0; BUCKETS / u64::BITS as usize],
        count: 0,
    };
    if words.peek().is_none() {
        return features;
    }
    features.insert(hash_ascii_lower(&[b"p:", program.as_bytes()]));
    let mut marked = [0; 130];
    marked[0] = b'^';
    let mut feature = *b"c:     ";
    let mut previous = None;
    for word in words.map(str::as_bytes) {
        features.insert(hash_ascii_lower(&[b"w:", word]));
        if let Some(previous) = previous {
            features.insert(hash_ascii_lower(&[b"b:", previous, b"_", word]));
        }
        previous = Some(word);
        let prefix = &word[..word.len().min(128)];
        let end = prefix.len() + 1;
        marked[1..end].copy_from_slice(prefix);
        marked[1..end].make_ascii_lowercase();
        marked[end] = b'$';
        for n in [3, 4, 5] {
            for part in marked[..=end].windows(n) {
                feature[2..n + 2].copy_from_slice(part);
                features.insert(hash(&feature[..n + 2]));
            }
        }
    }
    features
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
) -> Option<(&'a str, Features)> {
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
    (ids.count != 0).then_some((name, ids))
}

impl Model {
    fn validate_weights(bytes: &[u8]) -> bool {
        // Keep the little-endian bytes authenticated by the digest as the
        // backing store. The reduction lets the compiler check lanes together.
        !bytes[8..]
            .as_chunks::<4>()
            .0
            .iter()
            .fold(false, |invalid, raw| {
                // IEEE-754 non-finite values sort above finite magnitudes in
                // this representation, including both signs of NaN.
                let magnitude = u32::from_le_bytes(*raw) & 0x7fff_ffff;
                invalid | (magnitude > 100.0f32.to_bits())
            })
    }

    fn weights(&self) -> &[[u8; 4]] {
        self.artifact[8..].as_chunks::<4>().0
    }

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
        if !Self::validate_weights(&bytes) {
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
            artifact: bytes.into(),
            labels: Labels::Legacy(corpus.entries),
        })
    }

    /// Explicit experimental V2 evaluation only. Never used by auto-discovery.
    /// The caller supplies the reviewed artifact digest, independently of its report.
    pub fn load_expanded(path: &Path, expected: &str) -> Result<Self, String> {
        const V2_SIZE: usize =
            8 + (BUCKETS * WIDTH + WIDTH * EXPANDED_CLASSES + EXPANDED_CLASSES + WIDTH + 1) * 4;
        if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Expected an explicit SHA-256 digest".into());
        }
        let mut file = std::fs::OpenOptions::new()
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
        let mut bytes = vec![0; V2_SIZE];
        file.read_exact(&mut bytes)
            .map_err(|_| "Cannot read expanded artifact")?;
        match file.read_exact(&mut [0; 1]) {
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => {}
            Err(_) => return Err("Cannot read expanded artifact".into()),
            Ok(()) => return Err("Invalid V2 artifact format".into()),
        }
        if !bytes.starts_with(b"TSNV2F32") {
            return Err("Invalid V2 artifact format".into());
        }
        let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
        let hex = b"0123456789abcdef";
        if !digest
            .as_ref()
            .iter()
            .zip(expected.as_bytes().as_chunks::<2>().0)
            .all(|(&byte, pair)| {
                hex[usize::from(byte >> 4)].eq_ignore_ascii_case(&pair[0])
                    && hex[usize::from(byte & 15)].eq_ignore_ascii_case(&pair[1])
            })
        {
            return Err("V2 digest mismatch".into());
        }
        if !Self::validate_weights(&bytes) {
            return Err("Invalid V2 weights".into());
        }
        // V2 class indices use the same sorted catalog as the consensus gate.
        if super::draft_knowledge::model_class_count() != EXPANDED_CLASSES {
            return Err("Incompatible V2 label catalog".into());
        }
        // A digest identifies bytes; it does not establish diagnostic accuracy.
        // Until a reviewed calibration/validation gate is admitted, scores only.
        Ok(Self {
            artifact: bytes.into(),
            labels: Labels::Expanded,
        })
    }

    /// This path trusts the authenticated executable and its build inputs.
    /// It never admits an external file or enables automatic inference.
    #[cfg(feature = "embedded-model")]
    pub fn load_embedded(expected: &str) -> Result<Self, String> {
        if !expected.eq_ignore_ascii_case(env!("TERMSENSE_COMPILED_MODEL_SHA256")) {
            return Err("Embedded V2 digest mismatch".into());
        }
        if super::draft_knowledge::model_class_count() != EXPANDED_CLASSES {
            return Err("Incompatible V2 label catalog".into());
        }
        Ok(Self {
            artifact: std::borrow::Cow::Borrowed(include_bytes!(concat!(
                env!("OUT_DIR"),
                "/embedded-v2.tsmodel"
            ))),
            labels: Labels::Expanded,
        })
    }

    pub fn predict(&self, program: &str, status: i32, text: &str, complete: bool) -> Prediction {
        self.predict_with_embedding(program, status, text, complete)
            .0
    }

    pub fn has_label(&self, label: &str) -> bool {
        match &self.labels {
            Labels::Legacy(entries) => entries
                .binary_search_by(|entry| entry.id.as_str().cmp(label))
                .is_ok(),
            Labels::Expanded => super::draft_knowledge::has_model_label(label),
        }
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

    fn embed(&self, ids: &Features) -> [f64; WIDTH] {
        let mut hidden = [0.0f64; WIDTH];
        let embeddings = self.weights().as_chunks::<WIDTH>().0;
        for id in ids.iter() {
            for (slot, weight) in hidden.iter_mut().zip(embeddings[id]) {
                *slot += f64::from(f32::from_le_bytes(weight));
            }
        }
        hidden.map(|value| (value / ids.count as f64).tanh())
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
        result.feature_count = ids.count;
        let hidden = self.embed(&ids);
        let offset = BUCKETS * WIDTH;
        let classes = match &self.labels {
            Labels::Legacy(entries) => entries.len() + 1,
            Labels::Expanded => EXPANDED_CLASSES,
        };
        let bias = offset + WIDTH * classes;
        let assertion = bias + classes;
        let weights = self.weights();
        let mut score_buffer = [0.0f64; EXPANDED_CLASSES];
        let scores = &mut score_buffer[..classes];
        // Visit contiguous class weights for each hidden lane. Each class
        // still sums in hidden-lane order and applies its bias last.
        for (row, h) in weights[offset..bias].chunks_exact(classes).zip(hidden) {
            for (score, weight) in scores.iter_mut().zip(row) {
                *score += h * f64::from(f32::from_le_bytes(*weight));
            }
        }
        for (score, weight) in scores.iter_mut().zip(&weights[bias..assertion]) {
            *score += f64::from(f32::from_le_bytes(*weight));
        }
        let max = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        for score in scores.iter_mut() {
            *score = (*score - max).exp();
        }
        let sum: f64 = scores.iter().sum();
        for score in scores.iter_mut() {
            *score /= sum;
        }
        let (best, second) = top_two(scores);
        let logit = f64::from(f32::from_le_bytes(weights[assertion + WIDTH]))
            + hidden
                .iter()
                .enumerate()
                .map(|(j, h)| h * f64::from(f32::from_le_bytes(weights[assertion + j])))
                .sum::<f64>();
        result.class_score = scores[best];
        result.margin = scores[best] - scores[second];
        result.assertion_score = 1.0 / (1.0 + (-logit.clamp(-30.0, 30.0)).exp());
        result.top_label = Some(if best == 0 {
            "__unknown__".into()
        } else {
            match &self.labels {
                Labels::Legacy(entries) => entries[best - 1].id.clone(),
                Labels::Expanded => super::draft_knowledge::model_label(best - 1).to_owned(),
            }
        });
        result.reason = "threshold_or_scope";
        let Labels::Legacy(entries) = &self.labels else {
            result.reason = "expanded_model_unapproved_scores_only";
            return (result, hidden);
        };
        if best != 0 {
            let entry = &entries[best - 1];
            if result.class_score >= 0.60
                && result.margin >= 0.15
                && result.assertion_score >= 0.70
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
    fn lowercase_segment_hash_matches_contiguous_hash_at_block_boundaries() {
        use super::super::feature_hash::{hash, hash_ascii_lower};
        for count in [0, 1, 61, 62, 63, 64, 125, 126, 127, 65536] {
            let word = vec![b'A'; count];
            for suffix in [b"".as_slice(), b"_Z"] {
                let segments: &[&[u8]] = &[b"w:", &[], &word, suffix];
                let contiguous = segments.concat().to_ascii_lowercase();
                assert_eq!(hash_ascii_lower(segments), hash(&contiguous));
            }
        }
    }

    #[test]
    fn weight_validation_rejects_non_finite_and_out_of_range_values() {
        let mut bytes = b"TSNV2F32".to_vec();
        for value in [-100.0_f32, -0.0, 0.0, 100.0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        assert!(Model::validate_weights(&bytes));
        for value in [
            100.01_f32,
            -100.01,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
            -f32::NAN,
        ] {
            let mut invalid = bytes.clone();
            invalid.extend_from_slice(&value.to_le_bytes());
            assert!(!Model::validate_weights(&invalid));
        }
    }
    #[test]
    fn fixed_model_size_and_bounded_features() {
        assert_eq!(FLOATS, 131666);
        assert!(feature_ids("cat", "").count == 0);
        assert!(feature_ids("cat", "Permission denied").count < BUCKETS);
        assert_eq!(
            feature_ids("cat", "Permission denied"),
            feature_ids("CAT", "permission denied")
        );
    }

    #[test]
    fn window_features_match_python_at_token_length_and_count_limits() {
        let text = format!("{}BZZ {}", "A".repeat(127), "xy ".repeat(520));
        let ids = feature_ids("Git", &text);
        assert_eq!(ids.count, 20);
        let bytes: Vec<_> = ids.iter().flat_map(|i| (i as u32).to_le_bytes()).collect();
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
