use super::*;
use crate::diagnosis::dynamic_reason;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "termsense-runtime-evidence-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

struct PythonFailure {
    project: Project,
    base: PathBuf,
    candidate: PathBuf,
    site: PathBuf,
    stderr: String,
    context: ErrorContext,
}

impl PythonFailure {
    fn new() -> Self {
        Self::with_flags(&["-I", "-B"])
    }

    fn with_flags(flags: &[&str]) -> Self {
        let project = Project::new();
        let base = fs::canonicalize("/usr/bin/python3").unwrap();
        let env = project.0.join(".venv");
        let output = Command::new(&base)
            .args(["-I", "-B", "-m", "venv", "--without-pip", "--symlinks"])
            .arg(&env)
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        let candidate = env.join("bin/python3");
        let output = Command::new(&candidate)
            .args([
                "-I",
                "-B",
                "-c",
                "import sysconfig; print(sysconfig.get_path('purelib'))",
            ])
            .output()
            .unwrap();
        assert!(output.status.success());
        let site = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
        let module = "termsense_runtime_fixture";
        let payload = format!("{module}.py");
        fs::write(site.join(&payload), "value = 87123\n").unwrap();
        let metadata = site.join("test_distribution-2.1.dist-info");
        fs::create_dir(&metadata).unwrap();
        fs::write(
            metadata.join("METADATA"),
            "Metadata-Version: 2.1\nName: test-distribution\nVersion: 2.1\nClassifier: First\nClassifier: Second\n\n",
        )
        .unwrap();
        fs::write(metadata.join("RECORD"), format!("{payload},,\n")).unwrap();
        fs::write(
            project.0.join("requirements.txt"),
            "test-distribution==2.1\n",
        )
        .unwrap();

        let script = project.0.join("run.py");
        fs::write(&script, format!("import {module}\nprint({module}.value)\n")).unwrap();
        let mut argv: Vec<String> = flags.iter().map(|flag| (*flag).into()).collect();
        argv.push(script.to_str().unwrap().into());
        let output = Command::new(&base).args(&argv).output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        let stderr = String::from_utf8(output.stderr).unwrap();
        let context = dynamic_reason::analyze("python3", &argv, &stderr, 1, None, None);
        Self {
            project,
            base,
            candidate,
            site,
            stderr,
            context,
        }
    }

    fn observe(&self) -> RuntimeEvidence {
        observe(
            &self.context,
            &self.stderr,
            Some(&self.base),
            Some(&self.project.0),
            Instant::now() + Duration::from_secs(1),
        )
        .expect("bound native error")
    }
}

#[test]
fn existing_project_interpreter_replays_the_same_import_successfully() {
    let fixture = PythonFailure::new();
    let result = fixture.observe();
    let repair = result.repair.unwrap_or_else(|| {
        panic!(
            "verified interpreter replacement: {:?}\n{}",
            result.missing_evidence, fixture.stderr
        )
    });
    assert_eq!(Path::new(&repair.interpreter), fixture.candidate);
    assert!(result
        .evidence
        .iter()
        .any(|fact| fact.observation.contains("test-distribution==2.1")));
    let output = Command::new(&repair.interpreter)
        .args(&repair.argv)
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(output.stdout, b"87123\n");
}

#[test]
fn reports_native_failure_without_repair_when_import_paths_are_dynamic() {
    let fixture = PythonFailure::new();
    fs::write(
        fixture.site.join("override.pth"),
        "import sys; sys.path.clear()\n",
    )
    .unwrap();
    let result = fixture.observe();
    assert_eq!(result.module, "termsense_runtime_fixture");
    assert!(result.repair.is_none());
}

#[test]
fn plain_scoped_script_reports_native_failure_without_interpreter_replacement() {
    let fixture = PythonFailure::with_flags(&[]);
    let result = fixture.observe();
    assert!(result.repair.is_none());
    assert!(result.evidence.iter().any(|fact| {
        matches!(fact.kind, RuntimeFactKind::NativeMissingModule)
            && fact.observation.contains("termsense_runtime_fixture")
    }));
    assert!(!result.missing_evidence.is_empty());
}

#[test]
fn mismatched_project_pin_blocks_interpreter_replacement() {
    let fixture = PythonFailure::new();
    fs::write(
        fixture.project.0.join("requirements.txt"),
        "test-distribution==9.9\n",
    )
    .unwrap();
    let result = fixture.observe();
    assert!(result.repair.is_none());
    assert!(result
        .evidence
        .iter()
        .any(|fact| matches!(fact.kind, RuntimeFactKind::ScopedInterpreter)));
    assert!(!result
        .evidence
        .iter()
        .any(|fact| matches!(fact.kind, RuntimeFactKind::RequirementConstraint)));
}

#[test]
fn competing_package_initializer_blocks_interpreter_replacement() {
    let fixture = PythonFailure::new();
    let package = fixture.site.join("termsense_runtime_fixture");
    fs::create_dir(&package).unwrap();
    fs::rename(
        fixture.site.join("termsense_runtime_fixture.py"),
        package.join("__init__.py"),
    )
    .unwrap();
    fs::write(
        fixture.site.join("test_distribution-2.1.dist-info/RECORD"),
        "termsense_runtime_fixture/__init__.py,,\n",
    )
    .unwrap();
    assert!(fixture.observe().repair.is_some());

    fs::write(package.join("__init__.abi3.so"), "unused fixture").unwrap();
    assert!(fixture.observe().repair.is_none());
}
