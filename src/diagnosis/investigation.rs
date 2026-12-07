//! Passive local observations and fixed, non-executed diagnostic suggestions.
use serde::Serialize;
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::Path;

#[derive(Default)]
pub(super) struct Investigation {
    pub observations: Vec<&'static str>,
    pub command: Option<String>,
    pub advice: Option<&'static str>,
    pub risk: Option<&'static str>,
    path_state: Option<PathState>,
}

#[derive(Serialize)]
pub struct DiagnosticStep {
    stage: &'static str,
    command: Option<String>,
    interpretation: &'static str,
}

impl Investigation {
    pub fn steps(&self, id: &str, program: &str) -> Vec<DiagnosticStep> {
        let Some(command) = self.command.as_ref() else {
            return Vec::new();
        };
        let check = |stage, command, interpretation| DiagnosticStep {
            stage,
            command: Some(command),
            interpretation,
        };
        let mut steps = match id {
            "storage.allocation_failed" => vec![
                check(
                    "check_free_blocks",
                    "df -h .".to_owned(),
                    "Check available blocks on the failing write's filesystem. Use the destination directory if it differs from the current directory.",
                ),
                check(
                    "check_free_inodes",
                    "df -i .".to_owned(),
                    "Check the same filesystem for free inodes even if it has free blocks. If both are available, check allocation limits and quotas.",
                ),
            ],
            "python.module_missing" => vec![
                check(
                    "identify_environment",
                    format!("{program} -c 'import sys; print(sys.executable); print(sys.prefix)'"),
                    "Compare the interpreter and environment with the failed invocation and the project's intended environment.",
                ),
                check(
                    "check_import",
                    command.clone(),
                    "A missing top-level import spec supports an import-path problem. A present spec leaves submodule availability and import-time errors open. If the module name could not be identified, check the pip environment instead.",
                ),
            ],
            "apt.package_unavailable" => vec![check(
                "check_package_candidate",
                command.clone(),
                "Compare the requested package with the configured sources and available candidates. The installed-package database alone cannot establish repository availability.",
            )],
            "docker.daemon_unavailable" => vec![check(
                "identify_endpoint_context",
                command.clone(),
                "Compare the reported context and any endpoint override with the failing command before checking the intended daemon.",
            )],
            "filesystem.path_missing" => vec![match self.path_state {
                Some(PathState::Present) => DiagnosticStep {
                    stage: "compare_failure_context",
                    command: None,
                    interpretation: "The target exists now. Compare the failing invocation's working directory, path and timing with this inspection.",
                },
                Some(PathState::MissingEntry) => check(
                    "check_directory_entry",
                    command.clone(),
                    "The parent directory exists. Verify the target spelling, case and expected directory entry.",
                ),
                Some(PathState::SymbolicLink) => check(
                    "inspect_link_target",
                    command.clone(),
                    "Check where the symbolic link points and whether its destination exists.",
                ),
                _ => check(
                    "inspect_path_components",
                    command.clone(),
                    "Check the working directory and parent components. A failed metadata lookup can also reflect limited access.",
                ),
            }],
            _ => vec![check(
                "collect_evidence",
                command.clone(),
                self.advice.unwrap_or(
                    "Compare the observed result with the reported symptom in the same environment.",
                ),
            )],
        };
        steps.push(DiagnosticStep {
            stage: "verify",
            command: None,
            interpretation: "After a user-selected change and a safe repeat of the original operation, compare the before and after observations with verify-outcome.",
        });
        steps
    }
}

#[derive(Clone, Copy)]
enum PathState {
    SymbolicLink,
    Present,
    MissingEntry,
    WrongParentType,
    MissingParent,
    ParentUnavailable,
    TargetUnavailable,
}

impl PathState {
    fn observation(self) -> &'static str {
        match self {
            PathState::SymbolicLink => "Target is a symbolic link; its destination may be missing.",
            PathState::Present => "Target exists at inspection time; it may have changed.",
            PathState::MissingEntry => "Parent directory exists; target was not found.",
            PathState::WrongParentType => "Parent exists but is not a directory.",
            PathState::MissingParent => "Parent path was not found.",
            PathState::ParentUnavailable => "Parent path could not be inspected.",
            PathState::TargetUnavailable => "Target metadata could not be inspected.",
        }
    }
}

// A bounded number of metadata lookups, never rerun the failed command.
// This is a post-failure snapshot, not proof of the historical cause.
fn missing_path_state(program: &str, arguments: &[OsString]) -> Option<PathState> {
    if !supports_path_operand(program) {
        return None;
    }
    let [operand] = arguments else {
        return None;
    };
    let name = operand.to_str()?;
    if name.is_empty() || name.starts_with('-') || name.len() > 4096 {
        return None;
    }
    let path = Path::new(name);
    if path.starts_with("/proc") || path.starts_with("/sys") || path.starts_with("/dev") {
        return None;
    }
    let parent = path.parent()?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let observation = match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => PathState::SymbolicLink,
        Ok(_) => PathState::Present,
        Err(error) if error.kind() == ErrorKind::NotADirectory => PathState::WrongParentType,
        Err(error) if error.kind() == ErrorKind::NotFound => match std::fs::metadata(parent) {
            Ok(metadata) if metadata.is_dir() => PathState::MissingEntry,
            Ok(_) => PathState::WrongParentType,
            Err(error) if error.kind() == ErrorKind::NotFound => PathState::MissingParent,
            Err(_) => PathState::ParentUnavailable,
        },
        Err(_) => PathState::TargetUnavailable,
    };
    Some(observation)
}

fn env_present(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|value| !value.is_empty())
}

fn git_observation() -> &'static str {
    if [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_CEILING_DIRECTORIES",
    ]
    .iter()
    .any(|name| env_present(name))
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
    let [operation, name] = arguments else {
        return None;
    };
    if operation != "show" {
        return None;
    }
    let name = name.to_str()?;
    if (2..=255).contains(&name.len())
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.')
        })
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
        .ok()
        .and_then(|value| serde_json::to_value(value).ok());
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
    if value.is_empty()
        || value.len() > 1024
        || !value.is_ascii()
        || value.bytes().any(|b| b.is_ascii_control())
    {
        return None;
    }
    Some(format!("'{}'", value.replace('\'', "'\\''")))
}

fn module_name(text: &str) -> Option<&str> {
    let line = text.lines().rev().find(|line| !line.trim().is_empty())?;
    let name = line
        .strip_prefix("ModuleNotFoundError: No module named '")?
        .strip_suffix('\'')?;
    if name.len() > 128
        || !name.split('.').all(|part| {
            part.as_bytes()
                .first()
                .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
    {
        return None;
    }
    Some(name)
}

fn file_operand(program: &str, arguments: &[OsString]) -> Option<String> {
    if !supports_path_operand(program) {
        return None;
    }
    let [operand] = arguments else {
        return None;
    };
    let operand = operand.to_str()?;
    if operand.starts_with('-') {
        return None;
    }
    quote(operand)
}

fn supports_path_operand(program: &str) -> bool {
    matches!(
        program,
        "cat" | "head" | "tail" | "stat" | "wc" | "ls" | "du" | "df"
    )
}

pub(super) fn inspect_with_context(
    id: &str,
    program: &str,
    arguments: &[OsString],
    text: &str,
    local_context: bool,
) -> Investigation {
    let mut result = Investigation::default();
    match id {
        "git.repository_missing"
        | "git.upstream_missing"
        | "git.dirty_worktree"
        | "git.unrelated_histories" => {
            if local_context {
                result.observations.push(git_observation());
            }
            result.command = Some(
                match id {
                    "git.upstream_missing" => "git branch -vv",
                    "git.dirty_worktree" => "git status --short",
                    _ => "git rev-parse --show-toplevel",
                }
                .to_owned(),
            );
        }
        "python.module_missing"
        | "python.import_symbol_missing"
        | "python.circular_import"
        | "python.externally_managed" => {
            if local_context {
                result.observations.push(if env_present("VIRTUAL_ENV") || env_present("CONDA_PREFIX") {
                "A virtual-environment marker is set; the actual interpreter environment is not verified."
            } else {
                "No VIRTUAL_ENV or CONDA_PREFIX marker is set; the actual interpreter environment remains unknown."
            });
            }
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
            if local_context {
                result.observations.push(package_observation(arguments));
            }
            result.command = Some(match package_name(arguments) {
                Some(name) => format!("apt-cache policy -- '{name}'"),
                None => "apt-cache policy".to_owned(),
            });
            result.advice = Some("Check the exact package candidate and repository configuration before refreshing indexes or installing.");
            result.risk = Some("Repository or package changes modify system state.");
        }
        "docker.daemon_unavailable" => {
            if local_context {
                result.observations.push(docker_observation());
            }
            result.command = Some("docker context show".to_owned());
        }
        "systemd.unit_missing" => {
            if local_context {
                result.observations.push(if Path::new("/run/systemd/system").is_dir() {
                "A systemd runtime directory exists; manager reachability is not verified."
            } else {
                "The conventional systemd runtime directory was not detected; manager state is uncertain."
            });
            }
            result.command = Some("systemctl --no-pager list-unit-files".to_owned());
        }
        "storage.allocation_failed" => result.command = Some("df -h . && df -i .".to_owned()),
        "filesystem.read_only" => result.command = Some("findmnt -T .".to_owned()),
        "filesystem.path_missing" | "filesystem.not_directory" => {
            result.command = Some(
                file_operand(program, arguments)
                    .map(|operand| format!("namei -l -- {operand}"))
                    .unwrap_or_else(|| "pwd".to_owned()),
            );
            result.advice = Some("Correct the path or restore the intended file only after verifying the directory structure.");
            result.risk =
                Some("Path verification is non-repair; creating or replacing files changes state.");
        }
        "node.module_missing" => result.command = Some("node --version".to_owned()),
        "node.port_in_use" => result.command = Some("ss -ltn".to_owned()),
        "shell.command_not_found" => result.command = Some("printf '%s\\n' \"$PATH\"".to_owned()),
        _ => {}
    }
    if local_context && id == "filesystem.path_missing" {
        result.path_state = missing_path_state(program, arguments);
        if let Some(state) = result.path_state {
            result.observations.push(state.observation());
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn package_operand_is_strict() {
        assert_eq!(
            package_name(&["show".into(), "python3".into()]),
            Some("python3")
        );
        for name in ["-x", "a;echo", "x/y", "x=1", "x:amd64", "UPPER"] {
            assert_eq!(package_name(&["show".into(), name.into()]), None);
        }
    }
    #[test]
    fn python_suggestion_uses_known_interpreter_only() {
        assert_eq!(
            inspect_with_context("python.module_missing", "python3", &[], "", false)
                .command
                .as_deref(),
            Some("python3 -m pip --version")
        );
        assert!(
            inspect_with_context("python.module_missing", "arbitrary;command", &[], "", false)
                .command
                .is_none()
        );
    }
    #[test]
    fn dynamic_entities_are_constrained() {
        assert_eq!(
            module_name("ModuleNotFoundError: No module named 'a.b'"),
            Some("a.b")
        );
        assert_eq!(
            module_name("ModuleNotFoundError: No module named 'a;whoami'"),
            None
        );
        assert_eq!(
            module_name("ModuleNotFoundError: No module named '_a'"),
            Some("_a")
        );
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
