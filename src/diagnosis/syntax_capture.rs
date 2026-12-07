//! Opt-in capture for bounded command shapes likely to fail in a native parser.
use super::command_typo::single_edit;
use std::ffi::{OsStr, OsString};
use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const CONFIG_LIMIT: u64 = 64 * 1024;

fn near(entered: &str, valid: &[&str]) -> bool {
    !valid.contains(&entered)
        && valid
            .iter()
            .any(|word| single_edit(entered.as_bytes(), word.as_bytes()).is_some())
}

fn path_has(name: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(name).exists()))
}

fn read_config(path: &Path) -> Result<Option<String>, ()> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(()),
    };
    if !file.metadata().map_err(|_| ())?.is_file() {
        return Err(());
    }
    let mut text = String::new();
    file.take(CONFIG_LIMIT + 1)
        .read_to_string(&mut text)
        .map_err(|_| ())?;
    if text.len() as u64 > CONFIG_LIMIT {
        return Err(());
    }
    Ok(Some(text))
}

fn cargo_builtin_or_alias(verb: &str) -> Option<bool> {
    // Native built-ins one edit from a schema entry should stay native.
    if matches!(verb, "rustc" | "run" | "b") || path_has(&format!("cargo-{verb}")) {
        return Some(true);
    }
    let alias_var = format!(
        "CARGO_ALIAS_{}",
        verb.to_ascii_uppercase().replace('-', "_")
    );
    if std::env::var_os(alias_var).is_some() {
        return Some(true);
    }
    let home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cargo")))?;
    let cwd = std::env::current_dir().ok()?;
    for dir in std::iter::once(home).chain(cwd.ancestors().map(|path| path.join(".cargo"))) {
        for name in ["config", "config.toml"] {
            if let Some(config) = read_config(&dir.join(name)).ok()? {
                // Leave possible aliases and config imports for Cargo to resolve.
                if (config.contains("alias") && config.contains(verb)) || config.contains("include")
                {
                    return Some(true);
                }
            }
        }
    }
    Some(false)
}

fn docker_plugin(verb: &str) -> Option<bool> {
    let config = std::env::var_os("DOCKER_CONFIG")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".docker")))?;
    let plugin = format!("docker-{verb}");
    let mut dirs = vec![config.join("cli-plugins")];
    dirs.extend(
        [
            "/usr/local/lib/docker/cli-plugins",
            "/usr/local/libexec/docker/cli-plugins",
            "/usr/lib/docker/cli-plugins",
            "/usr/libexec/docker/cli-plugins",
        ]
        .map(PathBuf::from),
    );
    if let Some(config) = read_config(&config.join("config.json")).ok()? {
        let config: serde_json::Value = serde_json::from_str(&config).ok()?;
        if let Some(extra) = config.get("cliPluginsExtraDirs") {
            for entry in extra.as_array()? {
                dirs.push(PathBuf::from(entry.as_str()?));
            }
        }
    }
    Some(dirs.iter().any(|dir| dir.join(&plugin).exists()) || path_has(&plugin))
}

fn git_native(executable: &OsStr, prefix: &[&str], verb: &str) -> Option<bool> {
    // Only run the second, read-only process for the distribution Git binary.
    // A custom PATH wrapper gets the original invocation once with native fds.
    let installed = std::fs::canonicalize("/usr/bin/git").ok()?;
    if std::fs::canonicalize(executable).ok()? != installed {
        return None;
    }
    // Unlike parsing .git/config ourselves, this respects Git's included
    // configuration, local aliases and external commands at the chosen -C.
    let list = super::external_probe::bounded_output(
        Command::new(executable)
            .args(prefix)
            .arg("--list-cmds=builtins,alias,others")
            .env("LC_ALL", "C"),
        32 * 1024,
        Duration::from_millis(120),
    )
    .ok()?;
    let list = std::str::from_utf8(&list).ok()?;
    Some(list.lines().any(|word| word == verb))
}

fn option_token(value: &str) -> bool {
    if matches!(value, "--help" | "--version" | "--list") {
        return false;
    }
    value.strip_prefix("--").is_some_and(|long| {
        (2..=64).contains(&long.len())
            && long.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

pub(super) fn eligible(executable: &OsStr, program: &str, args: &[OsString]) -> bool {
    if !Path::new(executable).is_absolute() || args.len() > 4 {
        return false;
    }
    let Some(args) = args
        .iter()
        .map(|arg| arg.to_str())
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    if matches!(
        program,
        "git" | "python" | "python3" | "ls" | "cargo" | "docker" | "systemctl"
    ) && match args.as_slice() {
        [arg] => option_token(arg),
        ["--color=auto", arg] | ["--color=auto", "-F", arg] if program == "ls" => option_token(arg),
        _ => false,
    } {
        return true;
    }
    match (program, args.as_slice()) {
        ("git", [verb]) if near(verb, &["status", "branch"]) => {
            git_native(executable, &[], verb) == Some(false)
        }
        ("git", ["-C", path, verb]) if near(verb, &["status", "branch"]) => {
            // Git lists commands only if the same directory and config load.
            git_native(executable, &["-C", path], verb) == Some(false)
        }
        ("cargo", [verb]) if near(verb, &["build"]) => cargo_builtin_or_alias(verb) == Some(false),
        ("systemctl", [verb]) => near(verb, &["status"]),
        ("docker", [verb, "ls"]) if near(verb, &["container"]) => {
            docker_plugin(verb) == Some(false)
        }
        _ => false,
    }
}
