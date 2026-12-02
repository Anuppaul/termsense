//! Offline query preview. Never copies raw terminal text into a search query.
use super::retrieval;
use serde::Serialize;
use std::path::Path;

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

pub(super) fn query_for_unknown(program: &str, stderr: &str) -> Option<&'static str> {
    let program = Path::new(program).file_name()?.to_str()?;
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
