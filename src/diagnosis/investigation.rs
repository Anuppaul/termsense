//! Passive local observations and fixed, non-executed diagnostic suggestions.
use std::ffi::OsString;
use std::path::Path;

#[derive(Default)]
pub(super) struct Investigation {
    pub observations: Vec<&'static str>,
    pub command: Option<String>,
    pub advice: Option<&'static str>,
    pub risk: Option<&'static str>,
}

fn env_present(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|value| !value.is_empty())
}

fn git_observation() -> &'static str {
    if ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_CEILING_DIRECTORIES"]
        .iter().any(|name| env_present(name))
    {
        return "Git environment overrides are present; repository discovery is uncertain.";
    }
    let Ok(cwd) = std::env::current_dir() else {
        return "Working directory could not be inspected.";
    };
    for directory in cwd.ancestors().take(32) {
        match std::fs::symlink_metadata(directory.join(".git")) {
            Ok(_) => return "A .git marker exists in the directory ancestry; validity is not established.",
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return "Repository marker inspection was incomplete.",
        }
    }
    "No .git marker found in the inspected directory ancestry; bare repositories and discovery overrides may differ."
}

fn package_name(arguments: &[OsString]) -> Option<&str> {
    let [operation, name] = arguments else { return None; };
    if operation != "show" { return None; }
    let name = name.to_str()?;
    if (2..=255).contains(&name.len()) && name.as_bytes()[0].is_ascii_alphanumeric()
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.'))
    {
        Some(name)
    } else {
        None
    }
}

fn package_observation(arguments: &[OsString]) -> &'static str {
    let Some(name) = package_name(arguments) else {
        return "No single supported package operand identified.";
    };
    let state = super::package_context::inspect(name, false)
        .ok().and_then(|value| serde_json::to_value(value).ok());
    match state.as_ref().and_then(|v| v["state"].as_str()) {
        Some("installed") => "The package is recorded as installed in the local dpkg database.",
        Some("not_installed") => "The local dpkg record does not establish a fully installed package.",
        Some("not_found") => "No matching installed-package record was found; repository availability remains unknown.",
        _ => "Local package database state could not be established.",
    }
}

fn docker_observation() -> &'static str {
    use std::os::unix::fs::FileTypeExt;
    if env_present("DOCKER_HOST") || env_present("DOCKER_CONTEXT") {
        return "Docker endpoint overrides are present; default socket inspection is not applicable.";
    }
    match std::fs::symlink_metadata("/var/run/docker.sock") {
        Ok(m) if m.file_type().is_socket() => "A default Docker socket exists; daemon reachability and selected context are not established.",
        Ok(_) => "The default Docker socket path exists but is not a directly observed socket.",
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "Default Docker socket was not found; rootless or remote contexts may differ.",
        Err(_) => "Default Docker socket metadata could not be inspected.",
    }
}

// Reject controls, including Unicode format characters, rather than printing
// untrusted terminal data. Shell quoting is single-argument POSIX quoting.
fn quote(value: &str) -> Option<String> {
    if value.is_empty() || value.len() > 1024 || !value.is_ascii()
        || value.bytes().any(|b| b.is_ascii_control())
    {
        return None;
    }
    Some(format!("'{}'", value.replace('\'', "'\\''")))
}

fn module_name(text: &str) -> Option<&str> {
    let line = text.lines().rev().find(|line| !line.trim().is_empty())?;
    let name = line.strip_prefix("ModuleNotFoundError: No module named '")?.strip_suffix('\'')?;
    if name.len() > 128 || !name.split('.').all(|part| {
        part.as_bytes().first().is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    }) {
        return None;
    }
    Some(name)
}

fn file_operand(program: &str, arguments: &[OsString]) -> Option<String> {
    if !matches!(program, "cat" | "head" | "tail" | "stat" | "wc" | "ls") {
        return None;
    }
    let [operand] = arguments else { return None; };
    let operand = operand.to_str()?;
    if operand.starts_with('-') { return None; }
    quote(operand)
}

pub(super) fn inspect_with_context(id: &str, program: &str, arguments: &[OsString], text: &str, local_context: bool) -> Investigation {
    let mut result = Investigation::default();
    match id {
        "git.repository_missing" | "git.upstream_missing" | "git.dirty_worktree"
        | "git.unrelated_histories" => {
            if local_context { result.observations.push(git_observation()); }
            result.command = Some(match id {
                "git.upstream_missing" => "git branch -vv",
                "git.dirty_worktree" => "git status --short",
                _ => "git rev-parse --show-toplevel",
            }.to_owned());
        }
        "python.module_missing" | "python.import_symbol_missing" | "python.circular_import"
        | "python.externally_managed" => {
            if local_context { result.observations.push(if env_present("VIRTUAL_ENV") || env_present("CONDA_PREFIX") {
                "A virtual-environment marker is set; the actual interpreter environment is not verified."
            } else {
                "No VIRTUAL_ENV or CONDA_PREFIX marker is set; the actual interpreter environment remains unknown."
            }); }
            result.command = match program {
                "python" => Some("python -m pip --version".to_owned()),
                "python3" => Some("python3 -m pip --version".to_owned()),
                _ => None,
            };
            if id == "python.module_missing" && matches!(program, "python" | "python3") {
                if let Some(name) = module_name(text) {
                    // A distribution name is not necessarily the import name.
                    // Inspect only the top-level import spec; dotted find_spec
                    // can import a parent package. This remains manual.
                    let top = name.split('.').next().expect("validated identifier");
                    result.command = Some(format!(
                        "{program} -c \"import importlib.util; print(importlib.util.find_spec('{top}'))\""
                    ));
                }
                result.advice = Some("Confirm the import-to-distribution mapping and project requirements before installing anything in the intended environment.");
                result.risk = Some("Package installation changes the Python environment; no installation command generated.");
            }
        }
        "apt.package_unavailable" => {
            if local_context { result.observations.push(package_observation(arguments)); }
            result.command = Some(match package_name(arguments) {
                Some(name) => format!("apt-cache policy -- '{name}'"),
                None => "apt-cache policy".to_owned(),
            });
            result.advice = Some("Check the exact package candidate and repository configuration before refreshing indexes or installing.");
            result.risk = Some("Repository or package changes modify system state.");
        }
        "docker.daemon_unavailable" => {
            if local_context { result.observations.push(docker_observation()); }
            result.command = Some("docker context show".to_owned());
        }
        "systemd.unit_missing" => {
            if local_context { result.observations.push(if Path::new("/run/systemd/system").is_dir() {
                "A systemd runtime directory exists; manager reachability is not verified."
            } else {
                "The conventional systemd runtime directory was not detected; manager state is uncertain."
            }); }
            result.command = Some("systemctl --no-pager list-unit-files".to_owned());
        }
        "storage.allocation_failed" => result.command = Some("df -h . && df -i .".to_owned()),
        "filesystem.read_only" => result.command = Some("findmnt -T .".to_owned()),
        "filesystem.path_missing" | "filesystem.not_directory" => {
            result.command = Some(file_operand(program, arguments)
                .map(|operand| format!("namei -l -- {operand}"))
                .unwrap_or_else(|| "pwd".to_owned()));
            result.advice = Some("Correct the path or restore the intended file only after verifying the directory structure.");
            result.risk = Some("Path verification is non-repair; creating or replacing files changes state.");
        }
        "node.module_missing" => result.command = Some("node --version".to_owned()),
        "node.port_in_use" => result.command = Some("ss -ltn".to_owned()),
        "shell.command_not_found" => result.command = Some("printf '%s\\n' \"$PATH\"".to_owned()),
        _ => {}
    }
    if local_context && id == "filesystem.path_missing" {
        if let Some(observation) = super::terminal_capture::missing_path_observation(program, arguments) {
            result.observations.push(observation);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn package_operand_is_strict() {
        assert_eq!(package_name(&["show".into(), "python3".into()]), Some("python3"));
        for name in ["-x", "a;echo", "x/y", "x=1", "x:amd64", "UPPER"] {
            assert_eq!(package_name(&["show".into(), name.into()]), None);
        }
    }
    #[test]
    fn python_suggestion_uses_known_interpreter_only() {
        assert_eq!(inspect_with_context("python.module_missing", "python3", &[], "", false).command.as_deref(), Some("python3 -m pip --version"));
        assert!(inspect_with_context("python.module_missing", "arbitrary;command", &[], "", false).command.is_none());
    }
    #[test]
    fn dynamic_entities_are_constrained() {
        assert_eq!(module_name("ModuleNotFoundError: No module named 'a.b'"), Some("a.b"));
        assert_eq!(module_name("ModuleNotFoundError: No module named 'a;whoami'"), None);
        assert_eq!(module_name("ModuleNotFoundError: No module named '_a'"), Some("_a"));
        assert_eq!(quote("a'b").as_deref(), Some("'a'\\''b'"));
        assert!(quote("a\nb").is_none());
        assert!(file_operand("cat", &["-x".into()]).is_none());
    }
    #[test]
    fn unsupported_issue_has_no_invented_action() {
        let report = inspect_with_context("unknown", "custom", &[], "", false);
        assert!(report.observations.is_empty());
        assert!(report.command.is_none());
    }
}
