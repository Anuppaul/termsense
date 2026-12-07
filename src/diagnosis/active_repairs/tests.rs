use super::*;
use crate::diagnosis::{dynamic_knowledge, dynamic_reason};
use std::fs;
use std::os::unix::fs::{symlink, DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let dir = std::env::temp_dir().join(format!(
                "termsense-active-action-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => return Self(dir),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("could not create scratch directory: {error}"),
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn copy_failure(input: &Path, output: &Path) -> (ErrorContext, String, CommandKnowledge) {
    let program = "/usr/bin/cp";
    let argv: Vec<_> = [input, output]
        .map(|path| path.to_str().unwrap().to_owned())
        .into();
    let result = Command::new(program)
        .args(&argv)
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    assert!(!result.status.success());
    let stderr = String::from_utf8(result.stderr).unwrap();
    let knowledge = dynamic_knowledge::discover(program).expect("packaged cp");
    assert!(knowledge.package.is_some(), "expected a trusted package");
    let context = dynamic_reason::analyze(program, &argv, &stderr, 1, None, None);
    (context, stderr, knowledge)
}

#[test]
fn reports_an_exact_json_syntax_repair_without_editing_the_file() {
    let work = Scratch::new();
    let config = work.0.join("settings.json");
    let original = b"{\n  \"label\": \"keep this ,}\",\n}\n";
    fs::write(&config, original).unwrap();
    let path = config.to_str().unwrap();
    let stderr = format!("config-reader: failed to parse JSON configuration {path}: invalid JSON");
    let context = dynamic_reason::analyze("config-reader", &[path.into()], &stderr, 1, None, None);
    let mut knowledge =
        CommandKnowledge::identity("config-reader", "/usr/bin/config-reader".into());
    knowledge.package = Some("config-reader".into());
    knowledge.version = Some("1.0".into());
    assert!(for_failure(&context, &stderr, Some(&knowledge), None).is_none());
    let action = for_failure(&context, &stderr, Some(&knowledge), Some(&work.0)).unwrap();
    let serialized = serde_json::to_value(action).unwrap();
    assert_eq!(serialized["kind"], "remove_json_trailing_comma");
    assert_eq!(serialized["line"], 2);
    assert_eq!(fs::read(&config).unwrap(), original);
    fs::write(&config, b"{\"label\": [1,],}").unwrap();
    assert!(for_failure(&context, &stderr, Some(&knowledge), Some(&work.0)).is_none());
}

#[test]
fn recommends_creating_only_the_confirmed_missing_output_parent() {
    let work = Scratch::new();
    let input = work.0.join("source");
    let parent = work.0.join("destination");
    let output = parent.join("file");
    fs::write(&input, b"original").unwrap();
    let (context, stderr, knowledge) = copy_failure(&input, &output);
    let action = for_failure(&context, &stderr, Some(&knowledge), Some(&work.0))
        .expect("confirmed missing output parent");
    let serialized = serde_json::to_value(action).unwrap();
    assert_eq!(serialized["kind"], "create_output_parent");
    assert_eq!(serialized["target"], parent.to_str().unwrap());
    assert_eq!(serialized["output"], output.to_str().unwrap());
    assert!(!parent.exists());
    fs::create_dir(&parent).unwrap();
    assert!(Command::new("/usr/bin/cp")
        .arg(&input)
        .arg(&output)
        .status()
        .unwrap()
        .success());
    assert_eq!(fs::read(output).unwrap(), b"original");
}

#[test]
fn preserves_documented_install_modes_when_the_output_parent_is_missing() {
    let work = Scratch::new();
    let source = work.0.join("input");
    let parent = work.0.join("output");
    let destination = parent.join("file");
    fs::write(&source, b"contents").unwrap();
    let program = "/usr/bin/install";
    let args: Vec<String> = [
        "-m",
        "0640",
        "--verbose",
        "--",
        source.to_str().unwrap(),
        destination.to_str().unwrap(),
    ]
    .map(str::to_owned)
    .into();
    let result = Command::new(program)
        .args(&args)
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    let stderr = String::from_utf8(result.stderr).unwrap();
    let context = dynamic_reason::analyze(program, &args, &stderr, 1, None, None);
    let knowledge = dynamic_knowledge::discover(program).expect("packaged install");
    let action = for_failure(&context, &stderr, Some(&knowledge), Some(&work.0))
        .unwrap_or_else(|| panic!("bound install failure: {stderr}"));
    let graph = crate::diagnosis::active_investigation::investigate(
        &context,
        &stderr,
        Some(&knowledge),
        Some(&work.0),
        std::time::Instant::now() + std::time::Duration::from_secs(1),
        None,
    );
    assert!(action.corroborated_by(&graph));
    let data = serde_json::to_value(&action).unwrap();
    assert_eq!(data["kind"], "create_output_parent");
    assert_eq!(data["output"], destination.to_str().unwrap());
    assert_eq!(
        data["argv"],
        serde_json::json!([vec![program.to_owned()], args].concat())
    );
    assert!(!parent.exists());
    fs::create_dir(&parent).unwrap();
    let argv: Vec<String> = serde_json::from_value(data["argv"].clone()).unwrap();
    assert!(Command::new(&argv[0])
        .args(&argv[1..])
        .output()
        .unwrap()
        .status
        .success());
    assert_eq!(fs::read(&destination).unwrap(), b"contents");
    assert_eq!(
        fs::metadata(&destination).unwrap().permissions().mode() & 0o777,
        0o640
    );
}

#[test]
fn install_parent_repair_rejects_unbound_modes_and_unverified_sources() {
    let work = Scratch::new();
    let outside = Scratch::new();
    let source = work.0.join("source");
    let outside_source = outside.0.join("source");
    let output = work.0.join("missing/file");
    fs::write(&source, b"readable input").unwrap();
    fs::write(&outside_source, b"outside scope").unwrap();
    let program = "/usr/bin/install";
    let knowledge = dynamic_knowledge::discover(program).expect("packaged install");
    let stderr = format!(
        "install: cannot create regular file '{}': No such file or directory",
        output.display()
    );
    let diagnose = |flags: &[&str], input: &Path| {
        let args = flags
            .iter()
            .copied()
            .chain([input.to_str().unwrap(), output.to_str().unwrap()])
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let context = dynamic_reason::analyze(program, &args, &stderr, 1, None, None);
        for_failure(&context, &stderr, Some(&knowledge), Some(&work.0))
    };
    assert!(diagnose(&["--mode=u=rw,go=r"], &source).is_some());
    for mode in [
        &["-d"][..],
        &["-D"],
        &["-t", "other"],
        &["--strip"],
        &["-m", "4755"],
        &["--mode=u+s"],
    ] {
        assert!(diagnose(mode, &source).is_none(), "{mode:?}");
    }
    assert!(diagnose(&["-m", "0644"], &outside_source).is_none());
    let linked = work.0.join("linked");
    symlink(&outside_source, &linked).unwrap();
    assert!(diagnose(&["-m", "0644"], &linked).is_none());
    assert!(!output.parent().unwrap().exists());
}

#[test]
fn abstains_when_output_parent_is_unscoped_ambiguous_or_changed() {
    let work = Scratch::new();
    let input = work.0.join("source");
    let parent = work.0.join("destination");
    let output = parent.join("file");
    fs::write(&input, b"original").unwrap();
    let (context, stderr, knowledge) = copy_failure(&input, &output);
    assert!(for_failure(&context, &stderr, Some(&knowledge), None).is_none());
    assert!(for_failure(&context, &stderr, None, Some(&work.0)).is_none());
    let contradictory = format!(
        "{stderr}cp: cannot open '{}' for reading: No such file or directory\n",
        output.display()
    );
    assert!(for_failure(&context, &contradictory, Some(&knowledge), Some(&work.0)).is_none());
    let outside = Scratch::new();
    symlink(outside.0.join("uncreated"), &parent).unwrap();
    assert!(for_failure(&context, &stderr, Some(&knowledge), Some(&work.0)).is_none());
    fs::remove_file(&parent).unwrap();
    fs::create_dir(&parent).unwrap();
    assert!(for_failure(&context, &stderr, Some(&knowledge), Some(&work.0)).is_none());
    let output = work.0.join("missing/chain/file");
    let (context, stderr, knowledge) = copy_failure(&input, &output);
    assert!(for_failure(&context, &stderr, Some(&knowledge), Some(&work.0)).is_none());
}

#[test]
fn recommends_only_owner_read_for_a_verified_owned_unreadable_input() {
    // Root may read mode-000 files and does not exercise this unprivileged case.
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let work = Scratch::new();
    let input = work.0.join("private");
    let output = work.0.join("copy");
    fs::write(&input, b"original").unwrap();
    fs::set_permissions(&input, fs::Permissions::from_mode(0o200)).unwrap();
    let (context, stderr, knowledge) = copy_failure(&input, &output);
    let action = for_failure(&context, &stderr, Some(&knowledge), Some(&work.0))
        .expect("confirmed owner read access mismatch");
    let serialized = serde_json::to_value(action).unwrap();
    assert_eq!(serialized["kind"], "restore_owner_read");
    assert_eq!(serialized["target"], input.to_str().unwrap());
    assert_eq!(
        fs::metadata(&input).unwrap().permissions().mode() & 0o777,
        0o200
    );
    assert!(!output.exists());
    let other_name = work.0.join("another-name");
    fs::hard_link(&input, &other_name).unwrap();
    assert!(for_failure(&context, &stderr, Some(&knowledge), Some(&work.0)).is_none());
    fs::remove_file(other_name).unwrap();
    let metadata = fs::metadata(&input).unwrap();
    let original = metadata.permissions().mode();
    fs::set_permissions(&input, fs::Permissions::from_mode(original | 0o400)).unwrap();
    assert_eq!(
        fs::metadata(&input).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(Command::new("/usr/bin/cp")
        .arg(&input)
        .arg(&output)
        .status()
        .unwrap()
        .success());
    assert_eq!(fs::read(output).unwrap(), b"original");
    assert!(for_failure(&context, &stderr, Some(&knowledge), Some(&work.0)).is_none());
}
