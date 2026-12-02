use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Output, Stdio};

fn digest(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[test]
fn explicitly_pinned_ood_report_can_only_withhold_expanded_consensus() {
    let root = std::env::temp_dir().join(format!("termsense-ood-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let model = root.join("model");
    let calibration = root.join("calibration.json");
    let catalog: Value = serde_json::from_str(include_str!(
        "../benchmarks/diagnosis/data/knowledge-draft-v2.json"
    ))
    .unwrap();
    let mut labels: Vec<_> = catalog["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["id"].as_str().unwrap())
        .collect();
    labels.sort_unstable();
    let label = "git.repository_missing";
    let class = labels.binary_search(&label).unwrap() + 1;
    let mut weights = vec![0.0_f32; 4096 * 32 + 32 * 123 + 123 + 32 + 1];
    for bucket in weights[..4096 * 32].as_chunks_mut::<32>().0 {
        bucket[0] = 1.0;
    }
    weights[(4096 + 123) * 32 + class] = 12.0;
    *weights.last_mut().unwrap() = 12.0;
    let mut artifact = b"TSNV2F32".to_vec();
    artifact.extend(weights.into_iter().flat_map(f32::to_le_bytes));
    std::fs::write(&model, &artifact).unwrap();
    let model_digest = digest(&artifact);

    let run = |pin: &str| -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
            .args(["neural-expanded", "git", "--status", "1", "--model"])
            .arg(&model)
            .args(["--sha256", &model_digest, "--calibration"])
            .arg(&calibration)
            .args(["--calibration-sha256", pin])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"fatal: not a git repository")
            .unwrap();
        child.wait_with_output().unwrap()
    };
    let cases = [
        (1.0, json!({(label): [0.6, 0.15, 0.7, 0.9]}), Some(label)),
        (-1.0, json!({(label): [0.6, 0.15, 0.7, 0.9]}), None),
        (1.0, json!({(label): [1.0, 0.15, 0.7, 0.9]}), None),
        (1.0, json!({}), None),
    ];
    use std::os::unix::fs::PermissionsExt;
    let git = root.join("git");
    std::fs::write(
        &git,
        "#!/bin/sh\nprintf 'fatal: not a git repository\\n' >&2\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o700)).unwrap();
    let run_capture = |pin: &str| {
        Command::new(env!("CARGO_BIN_EXE_termsense"))
            .args(["run", "--"])
            .arg(&git)
            .env("TERMSENSE_EXPERIMENTAL", "1")
            .env("TERMSENSE_EXPANDED_MODEL", &model)
            .env("TERMSENSE_EXPANDED_MODEL_SHA256", &model_digest)
            .env("TERMSENSE_EXPANDED_CALIBRATION", &calibration)
            .env("TERMSENSE_EXPANDED_CALIBRATION_SHA256", pin)
            .output()
            .unwrap()
    };
    for (direction, gates, expected) in cases {
        let mut centroid = [0.0; 32];
        centroid[0] = direction;
        let report = json!({
            "schema_version": 1,
            "model_sha256": model_digest,
            "dataset_sha256": "a".repeat(64),
            "production_approved": false,
            "gates": gates,
            "centroids": {(label): centroid},
        });
        let bytes = serde_json::to_vec(&report).unwrap();
        std::fs::write(&calibration, &bytes).unwrap();
        let output = run(&digest(&bytes));
        assert!(output.status.success(), "{:?}", output);
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            result["consensus"]["experimental_candidate"].as_str(),
            expected
        );
        assert_eq!(result["consensus"]["production_approved"], false);
        assert_eq!(result["ood"]["accepted"], expected.is_some());
        let captured = run_capture(&digest(&bytes));
        assert_eq!(captured.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&captured.stderr);
        assert!(stderr.contains("possible issue: git.repository_missing"));
        assert_eq!(
            stderr.contains("Calibrated V2 experimental candidate"),
            expected.is_some()
        );
    }
    assert!(!run(&"0".repeat(64)).status.success());
    let capture = run_capture(&"0".repeat(64));
    assert_eq!(capture.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&capture.stderr);
    assert!(stderr.contains("possible issue: git.repository_missing"));
    assert!(stderr.contains("Calibrated V2 experimental inference unavailable"));
    let mut report: Value = serde_json::from_slice(&std::fs::read(&calibration).unwrap()).unwrap();
    report["model_sha256"] = json!("0".repeat(64));
    let bytes = serde_json::to_vec(&report).unwrap();
    std::fs::write(&calibration, &bytes).unwrap();
    let output = run(&digest(&bytes));
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("provenance mismatch"));
    std::fs::remove_dir_all(root).unwrap();
}
