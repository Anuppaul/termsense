//! Offline query preview. Never copies raw terminal text into a search query.
use super::retrieval;
use serde::Serialize;
use std::path::Path;

// Changing or broadening the public phrase catalog invalidates old grants.
pub(super) const PUBLIC_SCOPE_VERSION: u32 = 2;

#[derive(Serialize)]
pub struct Preview {
    query: Option<&'static str>,
    requires_approval: bool,
    network_used: bool,
}

pub fn preview(program: &str, output: &str) -> Result<Preview, String> {
    let result = retrieval::retrieve(program, output)?;
    let program = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    // Only fixed, public phrases may leave this module. Even executable
    // names are never interpolated into queries.
    let query = match result.candidates.as_slice() {
        [candidate] => query_for_issue(program, &candidate.id),
        _ => None,
    };
    Ok(Preview {
        query,
        requires_approval: true,
        network_used: false,
    })
}

// Unified troubleshooting has already checked all production channels for conflicts.
// Do not reclassify raw stderr or derive a query from experimental evidence.
pub(super) fn query_for_issue(program: &str, issue: &str) -> Option<&'static str> {
    let program = Path::new(program)
        .file_name()
        .and_then(|p| p.to_str())
        .unwrap_or("");
    match (program, issue) {
        ("curl", "network.dns_resolution") => Some("curl could not resolve host"),
        ("apt" | "apt-get", "apt.package_unavailable") => Some("apt unable to locate package"),
        ("git", "git.upstream_missing") => Some("git no upstream branch"),
        (_, "network.dns_resolution") => Some("Linux DNS resolution failure"),
        (_, "network.connection_refused") => Some("Linux connection refused"),
        (_, "network.connection_timeout") => Some("Linux connection timed out"),
        (_, "python.module_missing") => Some("Python ModuleNotFoundError"),
        (_, "python.externally_managed") => Some("Python externally managed environment"),
        (_, "docker.daemon_unavailable") => Some("Docker cannot connect to daemon"),
        (_, "node.port_in_use") => Some("Node.js EADDRINUSE"),
        (_, "node.module_missing") => Some("Node.js cannot find module"),
        (_, "systemd.unit_missing") => Some("systemd unit not found"),
        (_, "filesystem.path_missing") => Some("Linux no such file or directory"),
        (_, "filesystem.read_only") => Some("Linux read-only file system"),
        (_, "system.permission_denied") => Some("Linux permission denied"),
        (_, "storage.allocation_failed") => Some("Linux no space left on device"),
        (_, "shell.command_not_found") => Some("Linux shell command not found"),
        ("git", "git.repository_missing") => Some("git not a git repository"),
        ("git", "git.authentication_failure") => Some("git authentication failed"),
        ("git", "git.dirty_worktree") => Some("git local changes would be overwritten"),
        ("git", "git.unrelated_histories") => Some("git refusing to merge unrelated histories"),
        ("python" | "python3", "python.circular_import") => {
            Some("Python partially initialized module circular import")
        }
        ("python" | "python3", "python.import_symbol_missing") => {
            Some("Python ImportError cannot import name")
        }
        _ => None,
    }
}

pub(super) fn query_for_automatic(
    program: &str,
    stderr: &str,
    local: &super::interpretation::Report,
) -> Option<&'static str> {
    let name = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    match local.diagnostic.as_deref() {
        Some("rust.type_mismatch") if matches!(name, "cargo" | "rustc") => {
            Some(rust_error_query(stderr).unwrap_or("Rust compiler type mismatch"))
        }
        Some(issue) => query_for_issue(program, issue).or_else(|| {
            (matches!(name, "cargo" | "rustc") && issue.starts_with("rust."))
                .then(|| rust_error_query(stderr))
                .flatten()
        }),
        None if matches!(
            local.reason,
            "no_asserted_signature" | "no_interpretable_evidence"
        ) =>
        {
            query_for_unknown(program, stderr)
        }
        None if local.reason == "unsupported_or_inconsistent_diagnostic"
            && local.symptom.is_none() =>
        {
            query_for_unknown(program, stderr)
        }
        _ => None,
    }
}

// Only allowlisted compiler error identifiers may influence an external query.
// Arbitrary error codes, identifiers, paths and source fragments stay local.
fn rust_error_query(stderr: &str) -> Option<&'static str> {
    const CODES: &[(&str, &str)] = &[
        ("error[E0308]:", "Rust E0308 mismatched types"),
        ("error[E0271]:", "Rust E0271 type mismatch"),
        ("error[E0382]:", "Rust E0382 use of moved value"),
        ("error[E0432]:", "Rust E0432 unresolved import"),
        ("error[E0425]:", "Rust E0425 cannot find value"),
        ("error[E0502]:", "Rust E0502 conflicting borrows"),
    ];
    let mut selected = None;
    for line in stderr
        .lines()
        .filter(|line| super::assertion::eligible(line))
    {
        for &(marker, query) in CODES {
            if line.trim_start().starts_with(marker) {
                if selected.is_some_and(|old| old != query) {
                    return None;
                }
                selected = Some(query);
            }
        }
    }
    selected
}

pub(super) fn query_for_unknown(program: &str, stderr: &str) -> Option<&'static str> {
    let program = Path::new(program).file_name()?.to_str()?;
    if matches!(program, "cargo" | "rustc") {
        if let Some(query) = rust_error_query(stderr) {
            return Some(query);
        }
    }
    let (marker, query) = match program {
        "git" => ("fatal:", "git fatal error troubleshooting Linux"),
        "apt" | "apt-get" => ("e:", "APT terminal error troubleshooting Linux"),
        "cargo" | "rustc" => ("error:", "Rust compiler diagnostic troubleshooting Linux"),
        "python" | "python3" => (
            "traceback (most recent call last):",
            "Python traceback troubleshooting Linux",
        ),
        "curl" => ("curl: (", "curl command line error troubleshooting Linux"),
        "systemctl" => (
            "failed to ",
            "systemctl operation failure troubleshooting Linux",
        ),
        _ => return None,
    };
    stderr
        .lines()
        .filter(|line| super::assertion::eligible(line))
        .any(|line| line.trim_start().to_ascii_lowercase().starts_with(marker))
        .then_some(query)
}

// Templates use supported tool identity and the native parser's rejection
// category. No token from the command or error is copied to the query.
pub(super) fn query_for_syntax(
    program: &str,
    kind: super::command_syntax::RejectionKind,
) -> &'static str {
    use super::command_syntax::RejectionKind::{Option, Subcommand};
    match (program, kind) {
        ("git", Option) => "git unknown command line option",
        ("git", Subcommand) => "git unknown subcommand",
        ("cargo", Option) => "Cargo unexpected command line argument",
        ("cargo", Subcommand) => "Cargo no such subcommand",
        ("docker", _) => "Docker CLI unknown command or option",
        ("systemctl", _) => "systemctl unknown command verb or option",
        ("python" | "python3", Option) => "Python interpreter unknown command line option",
        ("ls", Option) => "GNU ls unrecognized or ambiguous option",
        _ => "Linux command line unrecognized option or subcommand",
    }
}

// A second fixed query can be used only under broad automatic consent.
// Exact-query and single-provider grants never silently authorize it.
pub(super) fn refined_query(query: &str) -> Option<&'static str> {
    match query {
        "git not a git repository" => {
            Some("git repository root working tree fatal not a git repository")
        }
        "git no upstream branch" => Some("git no upstream branch tracking configuration"),
        "Python ModuleNotFoundError" => {
            Some("Python ModuleNotFoundError virtual environment interpreter")
        }
        "apt unable to locate package" => {
            Some("apt unable to locate package repository package index")
        }
        "Docker cannot connect to daemon" => Some("Docker cannot connect to daemon context socket"),
        "Linux no space left on device" => Some("Linux no space left on device disk inode"),
        "curl could not resolve host" => Some("curl could not resolve host DNS resolver"),
        _ => None,
    }
}

/// Route a dynamic diagnosis only through an existing authorized fixed query.
/// Families without one can use separately granted official documentation.
pub(super) fn repair_route(
    executable: &str,
    category: super::dynamic_reason::ErrorCategory,
    stderr: &str,
) -> Option<(&'static str, &'static str)> {
    use super::dynamic_reason::ErrorCategory::*;
    let message = stderr.to_ascii_lowercase();
    let issue = match category {
        MissingResource => "filesystem.path_missing",
        PermissionDenied => "system.permission_denied",
        NetworkFailure if message.contains("connection refused") => "network.connection_refused",
        NetworkFailure if message.contains("connection timed out") => "network.connection_timeout",
        NetworkFailure if message.contains("could not resolve host") => "network.dns_resolution",
        ResourceExhausted if message.contains("no space left on device") => {
            "storage.allocation_failed"
        }
        DependencyUnavailable if message.contains("modulenotfounderror") => "python.module_missing",
        ServiceUnavailable if message.contains("unit ") && message.contains("not found") => {
            "systemd.unit_missing"
        }
        ServiceUnavailable if message.contains("connect to the daemon") => {
            "docker.daemon_unavailable"
        }
        _ => return query_for_unknown(executable, stderr).map(|query| (query, "unclassified")),
    };
    query_for_issue("", issue).map(|query| (query, issue))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiler_queries_are_specific_and_never_copy_source_fragments() {
        assert_eq!(
            rust_error_query(
                "error[E0382]: use of moved value: private_identifier\n  --> /private/file.rs"
            ),
            Some("Rust E0382 use of moved value")
        );
        assert!(rust_error_query("error[E9999]: private_identifier").is_none());
        assert!(rust_error_query("error[E0382]: first\nerror[E0432]: second").is_none());
    }

    #[test]
    fn recognized_rust_failures_can_use_the_existing_public_code_catalog() {
        for (stderr, issue, expected) in [
            (
                "error[E0432]: unresolved import `private_project::secret`",
                "rust.unresolved_import",
                "Rust E0432 unresolved import",
            ),
            (
                "error[E0502]: cannot borrow private_value",
                "rust.borrow_conflict",
                "Rust E0502 conflicting borrows",
            ),
        ] {
            let local = super::super::interpretation::analyze("cargo", 101, stderr, true, &[]);
            assert_eq!(local.diagnostic.as_deref(), Some(issue));
            assert_eq!(query_for_automatic("cargo", stderr, &local), Some(expected));
        }
    }

    #[test]
    fn refinement_is_bounded_to_the_fixed_catalog() {
        assert_eq!(
            refined_query("git no upstream branch"),
            Some("git no upstream branch tracking configuration")
        );
        assert!(refined_query("arbitrary private terminal text").is_none());
    }

    #[test]
    fn automatic_query_uses_local_evidence_without_copying_private_operands() {
        let trace = "Traceback (most recent call last):\n  File \"/private/account.py\", line 2\nModuleNotFoundError: No module named 'private_customer_module'";
        let local = super::super::interpretation::analyze("python3", 1, trace, true, &[]);
        assert_eq!(
            query_for_automatic("python3", trace, &local),
            Some("Python ModuleNotFoundError"),
        );
    }

    #[test]
    fn automatic_query_abstains_when_local_evidence_conflicts() {
        let input = "ls: cannot access 'private-a': No such file or directory\nls: cannot access 'private-b': Permission denied";
        let local = super::super::interpretation::analyze("ls", 2, input, true, &[]);
        assert!(query_for_automatic("ls", input, &local).is_none());
    }

    #[test]
    fn automatic_query_can_offer_an_unclassified_lead_without_asserting_a_cause() {
        let input = "fatal: unusual internal failure at /private/repo";
        let local = super::super::interpretation::analyze("git", 128, input, true, &[]);
        assert!(local.diagnostic.is_none());
        assert_eq!(
            query_for_automatic("git", input, &local),
            Some("git fatal error troubleshooting Linux"),
            "{}",
            local.reason,
        );
    }
}
