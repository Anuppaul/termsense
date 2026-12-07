use serde_json::{json, Value};
use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::process::{Command, Stdio};

#[test]
fn verified_backup_restores_into_a_new_private_store() {
    let root =
        std::env::temp_dir().join(format!("termsense-memory-recovery-{}", std::process::id()));
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&root)
        .unwrap();
    let store = root.join("store.json");
    let backup = root.join("backup.json");
    let restored = root.join("restored.json");
    let issue = "apt.package_unavailable";
    let source = "https://askubuntu.com/a/17";
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_termsense"))
            .args(args)
            .output()
            .unwrap()
    };
    let s = store.to_str().unwrap();
    let b = backup.to_str().unwrap();
    let r = restored.to_str().unwrap();
    assert!(
        run(&["memory-record", issue, source, "--reviewed", "--store", s])
            .status
            .success()
    );
    let output = run(&["memory-backup", "--store", s, "--output", b]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(run(&["memory-compact", "--store", s]).status.success());
    std::fs::write(&store, b"corrupted fixture").unwrap();
    assert!(!run(&["memory-restore", "--backup", b, "--store", s])
        .status
        .success());
    assert_eq!(std::fs::read(&store).unwrap(), b"corrupted fixture");
    assert!(run(&["memory-restore", "--backup", b, "--store", r])
        .status
        .success());
    let output = run(&["memory-lookup", issue, "--store", r]);
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["source_links"], json!([source]));
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(&restored).unwrap().permissions().mode() & 0o777,
        0o600
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn semantic_search_only_returns_reviewed_symptoms_for_the_same_tool() {
    let root =
        std::env::temp_dir().join(format!("termsense-solution-search-{}", std::process::id()));
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&root)
        .unwrap();
    let store = root.join("store.json");
    let mut entries = Vec::new();
    for (id, program, disposition) in [
        (11, "curl", "reviewed_reference"),
        (12, "wget", "reviewed_reference"),
        (13, "curl", "failed_solution"),
    ] {
        entries.push(json!({
            "issue": "network.dns_resolution",
            "source": format!("https://askubuntu.com/a/{id}"),
            "disposition": disposition,
            "solution": {
                "summary": "Review DNS settings.",
                "symptom_example": "Could not resolve host",
                "steps": ["Review resolver configuration."],
                "verification": "Repeat a read-only lookup.",
                "environment": { "distribution": "ubuntu", "program": program }
            }
        }));
    }
    let contents = serde_json::to_vec(&json!({"schema_version": 1, "entries": entries})).unwrap();
    use std::fs::OpenOptions;
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .write(true)
        .mode(0o600)
        .create_new(true)
        .open(&store)
        .unwrap()
        .write_all(&contents)
        .unwrap();
    let path = root.join("model.tsmodel");
    let mut weights = vec![0.0_f32; 4096 * 32 + 32 * 123 + 123 + 32 + 1];
    for bucket in weights[..4096 * 32].as_chunks_mut::<32>().0 {
        bucket[0] = 1.0;
    }
    let mut artifact = b"TSNV2F32".to_vec();
    artifact.extend(weights.into_iter().flat_map(f32::to_le_bytes));
    std::fs::write(&path, &artifact).unwrap();
    let sha256: String = ring::digest::digest(&ring::digest::SHA256, &artifact)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let input = b"Could not resolve host: private-query-fixture";
    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args([
            "memory-search",
            "curl",
            "--status",
            "6",
            "--sha256",
            &sha256,
            "--model",
        ])
        .arg(&path)
        .arg("--store")
        .arg(&store)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    let matches = result["matches"].as_array().unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0]["source"], "https://askubuntu.com/a/11");
    assert_eq!(result["network_used"], false);
    assert!(!result.to_string().contains("private-query-fixture"));

    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args([
            "troubleshoot",
            "curl",
            "--status",
            "6",
            "--local",
            "--memory",
        ])
        .arg(&store)
        .arg("--memory-model")
        .arg(&path)
        .args(["--memory-model-sha256", &sha256])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.wait_with_output().unwrap();
    std::fs::remove_dir_all(root).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["similar_memory"]["matches"], result["matches"]);
    assert_eq!(report["network_attempted"], false);
}

#[test]
fn reviewed_solution_round_trips_with_its_legacy_reference() {
    let root =
        std::env::temp_dir().join(format!("termsense-solution-memory-{}", std::process::id()));
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&root)
        .unwrap();
    let store = root.join("store.json");
    let issue = "apt.package_unavailable";
    let source = "https://askubuntu.com/a/123";
    let knowledge = json!({
        "summary": "Inspect the APT candidate and the configured repository.",
        "steps": ["Identify the requested package.", "Compare the available candidate with the expected release."],
        "verification": "Repeat the original read-only package query.",
        "environment": {"distribution": "ubuntu", "distribution_version": "24.04", "program": "apt", "program_version": "2.7.14"}
    });
    let other_source = "https://askubuntu.com/a/124";
    for link in [source, other_source] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
            .args([
                "memory-record",
                issue,
                link,
                "--reviewed",
                "--solution-stdin",
                "--store",
            ])
            .arg(&store)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(knowledge.to_string().as_bytes())
            .unwrap();
        let recorded = child.wait_with_output().unwrap();
        assert!(
            recorded.status.success(),
            "{}",
            String::from_utf8_lossy(&recorded.stderr)
        );
    }
    let disk: Value = serde_json::from_slice(&std::fs::read(&store).unwrap()).unwrap();
    assert_eq!(disk["solutions"].as_object().unwrap().len(), 1);
    let lookup = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["memory-lookup", issue, "--store"])
        .arg(&store)
        .output()
        .unwrap();
    let mut inspect = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["memory-lookup", issue, "--environment-stdin", "--store"])
        .arg(&store)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    inspect.stdin.take().unwrap().write_all(
        br#"{"distribution":"ubuntu","distribution_version":"26.04","program":"apt","program_version":"2.7.14"}"#
    ).unwrap();
    let changed_env = inspect.wait_with_output().unwrap();
    assert!(
        changed_env.status.success(),
        "{}",
        String::from_utf8_lossy(&changed_env.stderr)
    );
    let changed: Value = serde_json::from_slice(&changed_env.stdout).unwrap();
    assert_eq!(
        changed["reviewed_solutions"][0]["environment_status"],
        "review_required"
    );
    let mark = |result: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_termsense"))
            .args([
                "memory-record",
                issue,
                source,
                "--reviewed",
                result,
                "--store",
            ])
            .arg(&store)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let failed = mark("--failed");
    assert_eq!(
        failed["reviewed_solutions"][0]["sources"],
        json!([other_source])
    );
    let succeeded = mark("--succeeded");
    let revision = succeeded["reviewed_solutions"][0]["revision"]
        .as_str()
        .unwrap();
    let mut revised = knowledge.clone();
    revised["verification"] = json!("Confirm the expected package candidate is listed.");
    let update = |revision: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
            .args([
                "memory-record",
                issue,
                source,
                "--reviewed",
                "--solution-stdin",
                "--expect-solution-sha256",
                revision,
                "--store",
            ])
            .arg(&store)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(revised.to_string().as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    let result_update = update(revision);
    assert!(
        result_update.status.success(),
        "{}",
        String::from_utf8_lossy(&result_update.stderr)
    );
    let updated: Value = serde_json::from_slice(&result_update.stdout).unwrap();
    assert_eq!(updated["reviewed_solutions"][0]["solution"], revised);
    let retry = update(revision);
    assert!(!retry.status.success());
    assert!(String::from_utf8_lossy(&retry.stderr).contains("revision"));
    std::fs::remove_dir_all(root).unwrap();
    assert!(lookup.status.success());
    let result: Value = serde_json::from_slice(&lookup.stdout).unwrap();
    assert_eq!(result["source_links"], json!([source, other_source]));
    assert_eq!(result["reviewed_solutions"][0]["source"], source);
    assert_eq!(
        result["reviewed_solutions"][0]["sources"],
        json!([source, other_source])
    );
    assert_eq!(result["reviewed_solutions"].as_array().unwrap().len(), 1);
    assert_eq!(result["reviewed_solutions"][0]["solution"], knowledge);
    assert_eq!(result["production_approved"], false);
    assert_eq!(result["repair_executed"], false);
    assert_eq!(succeeded["reviewed_solutions"][0]["solution"], knowledge);
    assert_eq!(succeeded["source_outcomes"][0]["failed_attempts"], 1);
    assert_eq!(succeeded["source_outcomes"][0]["successful_attempts"], 1);
    assert_eq!(succeeded["source_outcomes"][0]["latest"], "succeeded");
}
