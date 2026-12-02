//! Native read-only probe planning and execution using fixed local metadata.
//! No shell, external programs, raw environment values or repair actions.
use serde::Serialize;
use std::path::Path;

#[derive(Serialize)]
pub struct Probe {
    pub name: &'static str,
    pub observation: &'static str,
}
fn push(out: &mut Vec<Probe>, name: &'static str, observation: &'static str) {
    out.push(Probe { name, observation });
}
pub fn inspect(issue: &str) -> Vec<Probe> {
    let mut out = Vec::new();
    match issue {
        "python.module_missing" | "python.externally_managed" => {
            push(
                &mut out,
                "environment_marker",
                if std::env::var_os("VIRTUAL_ENV").is_some()
                    || std::env::var_os("CONDA_PREFIX").is_some()
                {
                    "Environment marker present; interpreter membership not established."
                } else {
                    "No conventional virtual environment marker detected."
                },
            );
            push(
                &mut out,
                "dependency_manifest",
                if ["pyproject.toml", "requirements.txt", "Pipfile"]
                    .iter()
                    .any(|p| Path::new(p).is_file())
                {
                    "A conventional dependency manifest exists in the current directory."
                } else {
                    "No conventional dependency manifest detected in the current directory."
                },
            );
        }
        "docker.daemon_unavailable" => {
            use std::os::unix::fs::FileTypeExt;
            push(
                &mut out,
                "default_socket",
                match std::fs::symlink_metadata("/var/run/docker.sock") {
                    Ok(m) if m.file_type().is_socket() => {
                        "Default Docker socket exists; connectivity and access not tested."
                    }
                    Ok(_) => "Default Docker endpoint is not a directly observed socket.",
                    Err(_) => "Default Docker socket could not be observed.",
                },
            );
            push(
                &mut out,
                "endpoint_override",
                if std::env::var_os("DOCKER_HOST").is_some()
                    || std::env::var_os("DOCKER_CONTEXT").is_some()
                {
                    "Docker endpoint override marker present; default socket may be irrelevant."
                } else {
                    "No conventional Docker endpoint override marker detected."
                },
            );
        }
        "node.module_missing" => {
            push(
                &mut out,
                "dependency_manifest",
                if Path::new("package.json").is_file() {
                    "package.json detected."
                } else {
                    "package.json not detected in current directory."
                },
            );
            push(
                &mut out,
                "dependency_directory",
                if Path::new("node_modules").is_dir() {
                    "node_modules directory detected; individual dependency availability unknown."
                } else {
                    "node_modules directory not detected in current directory."
                },
            );
        }
        "systemd.unit_missing" => {
            push(
                &mut out,
                "manager_marker",
                if Path::new("/run/systemd/system").is_dir() {
                    "Systemd runtime directory detected; manager connectivity unknown."
                } else {
                    "Systemd runtime directory not detected."
                },
            );
        }
        _ => {}
    }
    out
}
