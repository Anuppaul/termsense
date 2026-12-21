//! Manual diagnostic argv composed only from known read-only operations and
//! narrow operands tied to the captured failure.
use crate::diagnosis::dynamic_reason::{ErrorCategory, ErrorContext, NativeFinding};
use serde::Serialize;
use std::net::Ipv4Addr;

const ORIGINAL_CONTEXT: &[&str] =
    &["Run from the working directory and runtime used by the failed invocation."];
const SHELL_CONTEXT: &[&str] =
    &["Run in the intended shell with the same PATH as the failed invocation."];
const NETWORK_CONTEXT: &[&str] =
    &["Run in the original network namespace. Keep returned local network details private."];

#[derive(Debug, Serialize)]
pub(in crate::diagnosis) struct DiagnosticCommand {
    pub(in crate::diagnosis) argv: Vec<String>,
    pub(in crate::diagnosis) purpose: &'static str,
    pub(in crate::diagnosis) prerequisites: &'static [&'static str],
}

impl DiagnosticCommand {
    fn new(argv: &[&str], purpose: &'static str, prerequisites: &'static [&'static str]) -> Self {
        Self {
            argv: argv.iter().map(|argument| (*argument).into()).collect(),
            purpose,
            prerequisites,
        }
    }

    pub(in crate::diagnosis) fn display(&self) -> String {
        self.argv
            .iter()
            .map(|argument| {
                if !argument.is_empty()
                    && argument
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"_-+.@/:=".contains(&byte))
                {
                    argument.clone()
                } else {
                    format!("'{}'", argument.replace('\'', "'\\''"))
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn literal_name(value: &str, punctuation: &[u8]) -> bool {
    value.len() <= 128
        && value
            .as_bytes()
            .first()
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || punctuation.contains(&byte))
}

fn python_name(program: &str) -> bool {
    matches!(program, "python" | "python3")
        || program.strip_prefix("python3.").is_some_and(|minor| {
            (1..=3).contains(&minor.len()) && minor.bytes().all(|byte| byte.is_ascii_digit())
        })
}

fn git_config_check(arguments: &[String], stderr: &str) -> Option<DiagnosticCommand> {
    let (config, operation, mode, key, source) = match arguments {
        [config, operation, mode, key] => (config, operation, mode, key, None),
        [config, flag, source, operation, mode, key]
            if flag == "--file" && super::safe_resource(source) =>
        {
            (config, operation, mode, key, Some(source.as_str()))
        }
        _ => return None,
    };
    if config != "config"
        || !matches!(
            (operation.as_str(), mode.as_str()),
            ("--int" | "--type=int", "--get")
                | ("--get", "--int" | "--type=int")
                | ("get", "--type=int")
        )
        || !key.contains('.')
        || !literal_name(key, b"_.-")
        || !key.split('.').all(|part| literal_name(part, b"_-"))
    {
        return None;
    }
    let mut named = stderr.lines().take(48).filter_map(|line| {
        let (_, detail) = line
            .strip_prefix("fatal: bad numeric config value ")?
            .rsplit_once(" for '")?;
        let (observed_key, tail) = detail.split_once('\'')?;
        match source {
            Some(source)
                if tail
                    .strip_prefix(" in file ")
                    .and_then(|body| body.strip_suffix(": invalid unit"))
                    == Some(source) =>
            {
                Some(observed_key)
            }
            None if tail.starts_with(':') => Some(observed_key),
            _ => None,
        }
    });
    if named.next() != Some(key) || named.next().is_some() {
        return None;
    }
    let pattern = format!("^{}$", key.replace('.', "\\."));
    let mut argv = vec!["git", "--no-pager", "config"];
    if let Some(file) = source {
        argv.extend(["--file", file]);
    }
    argv.extend(["--show-origin", "--name-only", "--get-regexp", &pattern]);
    Some(DiagnosticCommand::new(
        &argv,
        "Locate the matching Git configuration key and its source without printing its value.",
        ORIGINAL_CONTEXT,
    ))
}

fn environment_check(program: &str, stderr: &str) -> Option<DiagnosticCommand> {
    let key = stderr
        .lines()
        .rfind(|line| !line.trim().is_empty())?
        .strip_prefix("KeyError: '")?
        .strip_suffix('\'')?;
    if !python_name(program)
        || key.is_empty()
        || key.len() > 128
        || !key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return None;
    }
    Some(DiagnosticCommand::new(
        &[program, "-I", "-S", "-B", "-c", "import os, sys; print('present' if sys.argv[1] in os.environ else 'absent')", key],
        "Check only whether the reported environment key is present. The check prints no environment values.",
        &["Run through the same launcher or process environment used by the failed Python invocation."],
    ))
}

fn curl_endpoint(arguments: &[String]) -> Option<(&str, u16)> {
    let url = match arguments {
        [url] => url,
        [separator, url] if separator == "--" => url,
        _ => return None,
    };
    if url.len() > 4096 {
        return None;
    }
    let (scheme, tail) = url.split_once("://")?;
    let default_port = match scheme {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    let authority = tail.split(['/', '?', '#']).next()?;
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, port.parse::<u16>().ok().filter(|port| *port != 0)?),
        None => (authority, default_port),
    };
    if !literal_name(host, b".-")
        || !host.split('.').all(|label| {
            label.len() <= 63
                && literal_name(label, b"-")
                && label
                    .as_bytes()
                    .last()
                    .is_some_and(|byte| byte.is_ascii_alphanumeric())
        })
    {
        return None;
    }
    Some((host, port))
}

fn network_check(arguments: &[String], finding: NativeFinding) -> Option<DiagnosticCommand> {
    let (host, port) = curl_endpoint(arguments)?;
    if finding == NativeFinding::EndpointNameUnresolved {
        return Some(DiagnosticCommand::new(
            &["getent", "-s", "files", "hosts", host],
            "Check local hosts-file resolution for the reported hostname. This check does not query DNS.",
            NETWORK_CONTEXT,
        ));
    }
    let address = host.parse::<Ipv4Addr>().ok()?;
    if address.is_loopback() {
        let filter = format!(":{port}");
        Some(DiagnosticCommand::new(
            &["ss", "-H", "-ltn", "sport", "=", &filter],
            "Check for a local TCP listener on the original loopback endpoint's port.",
            NETWORK_CONTEXT,
        ))
    } else {
        Some(DiagnosticCommand::new(
            &["ip", "route", "get", host],
            "Inspect the kernel's route for the reported IPv4 destination without contacting it.",
            NETWORK_CONTEXT,
        ))
    }
}

pub(in crate::diagnosis) fn diagnostic_command(
    context: &ErrorContext,
    stderr: &str,
) -> Option<DiagnosticCommand> {
    use NativeFinding as Native;
    if !(1..=128).contains(&context.status) || context.argv.len() > 64 || stderr.len() > 32 * 1024 {
        return None;
    }
    let program = context.executable.as_str();
    match context.native_finding {
        Some(Native::GitRepositoryMissing)
            if program == "git" && context.argv.first().is_some_and(|arg| !arg.starts_with('-')) =>
        {
            Some(DiagnosticCommand::new(
                &["pwd", "-P"],
                "Compare the physical working directory with the intended checkout.",
                ORIGINAL_CONTEXT,
            ))
        }
        Some(Native::ChildExecutable) => {
            let [flag, script] = context.argv.as_slice() else { return None };
            let name = script.strip_prefix("exec ")?;
            if flag != "-c" || !literal_name(name, b"_-+.") {
                return None;
            }
            Some(DiagnosticCommand::new(
                &["command", "-v", name],
                "Check how the original shell resolves the reported child executable.",
                SHELL_CONTEXT,
            ))
        }
        Some(Native::NumericConfiguration) if program == "git" => git_config_check(&context.argv, stderr),
        Some(Native::EnvironmentKey) => environment_check(program, stderr),
        Some(Native::PackageMetadataNotFound) if matches!(program, "pkg-config" | "pkgconf") => {
            let mut names = stderr.lines().take(48).filter_map(|line| line.strip_prefix("Package '")?.strip_suffix("' not found"));
            let package = names.next()?;
            if names.next().is_some() || !literal_name(package, b"_+.-") || !context.argv.iter().any(|argument| argument == package) { return None; }
            Some(DiagnosticCommand::new(&[program, "--print-errors", "--exists", "--", package], "Check whether the named package metadata resolves in the original environment.", ORIGINAL_CONTEXT))
        }
        Some(Native::ServiceUnitMissing) if program == "systemctl" => {
            let [_, unit] = context.argv.as_slice() else { return None };
            if !unit.ends_with(".service") || !literal_name(unit, b"_.@-") {
                return None;
            }
            Some(DiagnosticCommand::new(
                &["systemctl", "--no-pager", "list-unit-files", "--", unit],
                "Check systemd's installed unit files for the exact reported service name.",
                &["Run against the same systemd manager and host as the original invocation."],
            ))
        }
        Some(finding @ (Native::EndpointNameUnresolved | Native::EndpointRefused | Native::EndpointTimedOut))
            if program == "curl" => network_check(&context.argv, finding),
        _ if context.category == ErrorCategory::InvalidSubcommand && program == "openssl" => {
            Some(DiagnosticCommand::new(&["openssl", "list", "-commands"], "List the subcommands supported by the installed OpenSSL executable.", ORIGINAL_CONTEXT))
        }
        _ if context.category == ErrorCategory::VersionIncompatible => {
            let argv: &[&str] = match program {
                "curl" | "git" | "gcc" | "g++" | "clang" | "clang++" => &[program, "--version"],
                "openssl" => &[program, "version"],
                _ if python_name(program) => &[program, "-I", "-S", "-B", "--version"],
                _ => return None,
            };
            Some(DiagnosticCommand::new(argv, "Identify the runtime version for comparison against the reported requirement.", ORIGINAL_CONTEXT))
        }
        _ if context.category == ErrorCategory::DependencyUnavailable && python_name(program) => {
            Some(DiagnosticCommand::new(
                &["command", "-v", program],
                "Check which Python executable the current shell resolves before comparing it with the project environment.",
                SHELL_CONTEXT,
            ))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnosis::dynamic_reason;
    use std::process::Command;

    fn from_failure(
        tool: &str,
        argv: &[&str],
        stderr: &str,
        status: i32,
    ) -> Option<DiagnosticCommand> {
        let argv = argv
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect::<Vec<_>>();
        let evidence = dynamic_reason::analyze(tool, &argv, stderr, status, None, None);
        diagnostic_command(&evidence, stderr)
    }

    #[test]
    fn missing_child_checks_resolution_without_replaying_the_shell_script() {
        let error = "sh: 1: exec: project-worker: not found";
        let check = from_failure("sh", &["-c", "exec project-worker"], error, 127).unwrap();
        assert_eq!(check.argv, ["command", "-v", "project-worker"]);
        assert!(from_failure(
            "sh",
            &["-c", "exec project-worker; touch marker"],
            error,
            127
        )
        .is_none());
    }

    #[test]
    fn numeric_git_config_check_prints_origin_and_key_without_value() {
        let check = from_failure(
            "git",
            &["config", "--int", "--get", "project.count"],
            "fatal: bad numeric config value 'private-value' for 'project.count': invalid unit",
            128,
        )
        .unwrap();
        assert_eq!(
            check.argv,
            [
                "git",
                "--no-pager",
                "config",
                "--show-origin",
                "--name-only",
                "--get-regexp",
                "^project\\.count$"
            ]
        );
        assert!(!check.display().contains("private-value"));
        let output = Command::new(&check.argv[0])
            .args(["-c", "project.count=must-stay-private"])
            .args(&check.argv[1..])
            .output()
            .unwrap();
        assert!(output.status.success());
        let printed = String::from_utf8(output.stdout).unwrap();
        assert!(printed.contains("project.count"));
        assert!(!printed.contains("must-stay-private"));
    }

    #[test]
    fn unit_lookup_preserves_only_the_bound_literal_unit() {
        let error = "Unit sample-worker.service could not be found.";
        let check =
            from_failure("systemctl", &["status", "sample-worker.service"], error, 4).unwrap();
        assert_eq!(
            check.argv,
            [
                "systemctl",
                "--no-pager",
                "list-unit-files",
                "--",
                "sample-worker.service"
            ]
        );
        assert!(from_failure(
            "systemctl",
            &["status", "-bad.service"],
            "Unit -bad.service could not be found.",
            4
        )
        .is_none());
    }

    #[test]
    fn name_resolution_check_keeps_only_the_host_and_uses_local_files() {
        let check = from_failure(
            "curl",
            &["https://api.example.test/private?access_token=hidden"],
            "curl: (6) Could not resolve host: api.example.test",
            6,
        )
        .unwrap();
        assert_eq!(
            check.argv,
            ["getent", "-s", "files", "hosts", "api.example.test"]
        );
        assert!(from_failure(
            "curl",
            &["https://user:password@api.example.test/private"],
            "curl: (6) Could not resolve host: api.example.test",
            6
        )
        .is_none());
    }

    #[test]
    fn loopback_check_keeps_just_the_port_as_a_local_socket_filter() {
        let check = from_failure(
            "curl",
            &["http://127.0.0.1:47891/path?private=token"],
            "curl: (7) Failed to connect to 127.0.0.1 port 47891: Connection refused",
            7,
        )
        .unwrap();
        assert_eq!(check.argv, ["ss", "-H", "-ltn", "sport", "=", ":47891"]);
    }

    #[test]
    fn environment_check_does_not_print_the_variable_value() {
        let key = "TERMSENSE_DIAGNOSTIC_TEST_VALUE";
        let check = from_failure(
            "python3",
            &["private-entry.py"],
            "Traceback (most recent call last):\n  File \"<frozen os>\", line 717, in __getitem__\nKeyError: 'TERMSENSE_DIAGNOSTIC_TEST_VALUE'",
            1,
        )
        .unwrap();
        assert_eq!(check.argv.last().map(String::as_str), Some(key));
        let output = Command::new(&check.argv[0])
            .env(key, "must-stay-private")
            .args(&check.argv[1..])
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"present\n");
    }

    #[test]
    fn version_check_replaces_all_original_operands_and_flags() {
        let check = from_failure(
            "curl",
            &["--config", "private.cfg"],
            "curl: incompatible version of the TLS backend",
            2,
        )
        .unwrap();
        assert_eq!(check.argv, ["curl", "--version"]);
        assert!(from_failure(
            "./curl",
            &["--config", "private.cfg"],
            "curl: incompatible version of the TLS backend",
            2,
        )
        .is_none());
    }
}
