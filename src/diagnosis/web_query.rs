//! Offline query preview. Never copies raw terminal text into a search query.
use super::retrieval;
use serde::Serialize;
use std::path::Path;

#[derive(Serialize)]
pub struct Preview {
    query: Option<&'static str>,
    #[serde(skip)]
    issue: Option<String>,
    requires_approval: bool,
    network_used: bool,
}

impl Preview {
    pub(super) fn issue_id(&self) -> Option<&str> { self.issue.as_deref() }
    pub(super) fn public_query(&self) -> Option<&'static str> { self.query }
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
        [candidate] => match (program, candidate.id.as_str()) {
            ("curl", "network.dns_resolution") => Some("curl could not resolve host"),
            ("apt" | "apt-get", "apt.package_unavailable") => {
                Some("apt unable to locate package")
            }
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
            _ => None,
        },
        _ => None,
    };
    let issue = match result.candidates.as_slice() {
        [candidate] => Some(candidate.id.clone()),
        _ => None,
    };
    Ok(Preview {
        query,
        issue,
        requires_approval: true,
        network_used: false,
    })
}
