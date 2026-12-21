use super::checks::Authority;
use super::hypotheses::Cause;
use super::*;
use crate::diagnosis::dynamic_reason::analyze;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

struct Workspace(PathBuf);

impl Workspace {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "termsense-investigate-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn observe(
        &self,
        relative: &str,
        error: &str,
        authorized: bool,
        budget: usize,
    ) -> InvestigationReport {
        let path = self.0.join(relative).display().to_string();
        let stderr = format!("data-reader: cannot read '{path}': {error}");
        let context = analyze("data-reader", &[path], &stderr, 2, None, None);
        run(
            &context,
            &stderr,
            None,
            authorized.then_some(self.0.as_path()),
            Instant::now() + Duration::from_secs(1),
            budget,
            None,
        )
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn missing_entry_is_distinguished_from_missing_parent() {
    let root = Workspace::new();
    let report = root.observe("data.csv", "No such file or directory", true, 4);
    assert_eq!(
        report.supported_cause(),
        Some(Cause::MissingEntry.description())
    );
    assert!(report
        .hypotheses
        .iter()
        .any(|node| node.cause == Cause::MissingParent
            && node.confidence == Confidence::Contradicted
            && !node.contradicting_observations.is_empty()));
    assert_eq!(report.trace.len(), 2);
}

#[test]
fn missing_parent_is_supported_only_when_the_parent_probe_runs() {
    let root = Workspace::new();
    let report = root.observe("absent/data.csv", "No such file or directory", true, 1);
    assert_eq!(report.stop_reason, StopReason::ObservationBudget);
    assert_eq!(report.supported_cause(), None);
    let report = root.observe("absent/data.csv", "No such file or directory", true, 4);
    assert_eq!(
        report.supported_cause(),
        Some(Cause::MissingParent.description())
    );
}

#[test]
fn unauthorized_and_symlinked_targets_do_not_establish_absence() {
    let root = Workspace::new();
    symlink("/proc/self/fd/4242", root.0.join("input")).unwrap();
    let denied = root.observe("input", "No such file or directory", false, 4);
    assert_eq!(denied.supported_cause(), None);
    assert!(denied
        .trace
        .iter()
        .all(|item| item.authority != Authority::ScopedFilesystem));
    let scoped = root.observe("input", "No such file or directory", true, 4);
    assert_eq!(scoped.supported_cause(), None);
    assert!(scoped
        .trace
        .iter()
        .all(|item| item.result != Outcome::Absent));
}

#[test]
fn a_present_entry_contradicts_current_absence_without_inventing_a_cause() {
    let root = Workspace::new();
    fs::write(root.0.join("input"), b"fixture").unwrap();
    let report = root.observe("input", "No such file or directory", true, 4);
    assert_eq!(report.supported_cause(), None);
    assert!(report.hypotheses.iter().any(
        |node| node.cause == Cause::MissingEntry && node.confidence == Confidence::Contradicted
    ));
    assert_eq!(report.trace.len(), 1);
}

#[test]
fn a_matching_header_does_not_prove_input_validity() {
    let root = Workspace::new();
    fs::write(root.0.join("input"), b"\x1f\x8b\x08").unwrap();
    let report = root.observe("input", "not in gzip format", true, 4);
    assert_eq!(report.supported_cause(), None);
    assert!(report.hypotheses.iter().any(
        |node| node.cause == Cause::InvalidContent && node.confidence == Confidence::Unresolved
    ));
}

#[test]
fn repeated_native_diagnostics_do_not_supply_independent_support() {
    let stderr = "demo: connection refused\ndemo: connection refused\ndemo: connection refused";
    let context = analyze("demo", &[], stderr, 1, None, None);
    let report = investigate(
        &context,
        stderr,
        None,
        None,
        Instant::now() + Duration::from_secs(1),
        None,
    );
    assert_eq!(report.supported_cause(), None);
    assert!(report
        .hypotheses
        .iter()
        .all(|node| node.supporting_observations.is_empty()));
}

#[test]
fn a_non_directory_component_is_distinct_from_an_absent_parent() {
    let root = Workspace::new();
    fs::write(root.0.join("ordinary-file"), b"fixture").unwrap();
    let report = root.observe("ordinary-file/input", "Not a directory", true, 4);
    assert_eq!(
        report.supported_cause(),
        Some(Cause::NonDirectoryComponent.description())
    );
    assert_eq!(report.trace.len(), 1);
}

#[test]
fn an_input_directory_is_distinct_from_invalid_file_content() {
    let root = Workspace::new();
    fs::create_dir(root.0.join("input")).unwrap();
    let report = root.observe("input", "Is a directory", true, 4);
    assert_eq!(
        report.supported_cause(),
        Some(Cause::UnexpectedDirectory.description())
    );
    assert!(report
        .hypotheses
        .iter()
        .any(|node| node.cause == Cause::InvalidContent
            && node.confidence == Confidence::Contradicted));
}

#[test]
fn an_expired_deadline_prevents_filesystem_observation() {
    let root = Workspace::new();
    let path = root.0.join("input").display().to_string();
    let stderr = format!("data-reader: cannot read '{path}': No such file or directory");
    let context = analyze("data-reader", &[path], &stderr, 2, None, None);
    let report = investigate(
        &context,
        &stderr,
        None,
        Some(root.0.as_path()),
        Instant::now(),
        None,
    );
    assert_eq!(report.stop_reason, StopReason::Deadline);
    assert!(report.trace.is_empty());
    assert!(report
        .pending_checks
        .iter()
        .all(|check| check.reason == PendingReason::Deadline));
}

#[test]
fn a_format_mismatch_is_supported_by_the_header_without_running_the_input() {
    let root = Workspace::new();
    fs::write(root.0.join("input"), b"%PDF-1.7\n").unwrap();
    let report = root.observe("input", "not in gzip format", true, 4);
    assert_eq!(
        report.supported_cause(),
        Some(Cause::IncompatibleFormat.description())
    );
    assert!(report
        .trace
        .iter()
        .any(|item| matches!(item.result, Outcome::FileFormat { .. })));
}

#[test]
fn malformed_json_configuration_is_observed_only_under_filesystem_scope() {
    let root = Workspace::new();
    fs::write(root.0.join("config.json"), b"{\"port\":}").unwrap();
    let diagnostic = "malformed JSON configuration";
    assert_eq!(
        root.observe("config.json", diagnostic, false, 4)
            .supported_cause(),
        None
    );
    let report = root.observe("config.json", diagnostic, true, 4);
    assert_eq!(
        report.supported_cause(),
        Some(Cause::InvalidJsonConfiguration.description())
    );
}

#[test]
fn syntactically_valid_json_does_not_establish_configuration_validity() {
    let root = Workspace::new();
    fs::write(root.0.join("config.json"), b"{\"port\":true}").unwrap();
    let report = root.observe("config.json", "malformed JSON configuration", true, 4);
    assert_eq!(report.supported_cause(), None);
    assert!(report
        .hypotheses
        .iter()
        .any(|node| node.cause == Cause::InvalidJsonConfiguration
            && node.confidence == Confidence::Contradicted));
    assert!(report
        .hypotheses
        .iter()
        .any(|node| node.cause == Cause::InvalidConfiguration
            && node.confidence == Confidence::Unresolved));
}

#[test]
fn existing_resource_is_distinguished_from_service_and_port_conflicts() {
    let root = Workspace::new();
    fs::write(root.0.join("input"), b"fixture").unwrap();
    let report = root.observe("input", "File exists (EEXIST)", true, 4);
    assert_eq!(
        report.supported_cause(),
        Some(Cause::ExistingResource.description())
    );
    assert_eq!(report.trace.len(), 1);
}

#[test]
fn follow_up_requires_authorized_and_complete_path_evidence() {
    let root = Workspace::new();
    let error = "No such file or directory";
    let observe = |name, grant, budget| root.observe(name, error, grant, budget);
    let entry = observe("notes", true, 4).filesystem_follow_up().unwrap();
    let absent = observe("missing/notes", true, 4);
    let parent = absent.filesystem_follow_up().unwrap();
    assert_ne!(entry, parent);
    assert!(entry.0.contains("final name"));
    assert!(parent.0.contains("directory chain"));
    assert!(observe("notes", false, 4).filesystem_follow_up().is_none());
    assert!(observe("notes", true, 1).filesystem_follow_up().is_none());
    fs::write(root.0.join("notes"), "present").unwrap();
    assert!(observe("notes", true, 4).filesystem_follow_up().is_none());
}
