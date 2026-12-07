//! Explicitly authorized fixed system probes. No shell or user-provided argv.
use serde::Serialize;
use std::io::{ErrorKind, Read};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const LIMIT: usize = 8192;
const TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Serialize)]
pub struct Evidence {
    pub probe: &'static str,
    pub outcome: &'static str,
    pub version: Option<String>,
    pub observation: &'static str,
}

fn spec(program: &str) -> Option<(&'static str, &'static [&'static str])> {
    match program {
        "python3" => Some(("/usr/bin/python3", &["-I", "-S", "--version"])),
        "git" => Some(("/usr/bin/git", &["--version"])),
        "node" => Some(("/usr/bin/node", &["--version"])),
        "apt" => Some(("/usr/bin/apt", &["--version"])),
        "apt-get" => Some(("/usr/bin/apt-get", &["--version"])),
        "docker" => Some(("/usr/bin/docker", &["--version"])),
        "systemctl" => Some(("/usr/bin/systemctl", &["--version"])),
        _ => None,
    }
}

fn bounded(path: &str, args: &[&str]) -> Result<Vec<u8>, &'static str> {
    bounded_output(
        Command::new(path)
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LC_ALL", "C")
            .current_dir("/"),
        LIMIT,
        TIMEOUT,
    )
}

pub(super) fn bounded_output(
    command: &mut Command,
    limit: usize,
    timeout: Duration,
) -> Result<Vec<u8>, &'static str> {
    let mut child = command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|_| "unavailable")?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    let fd = stdout.as_raw_fd();
    // SAFETY: fd belongs to stdout; fcntl does not transfer its ownership.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    let nonblocking =
        flags >= 0 && unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } >= 0;
    let start = Instant::now();
    let mut bytes = Vec::new();
    let mut buf = [0u8; 1024];
    let result = if !nonblocking {
        Err("io_error")
    } else {
        loop {
            if start.elapsed() >= timeout {
                break Err("timeout");
            }
            match stdout.read(&mut buf) {
                Ok(n) if n > 0 => {
                    if bytes.len() + n > limit {
                        break Err("output_limit");
                    }
                    bytes.extend_from_slice(&buf[..n]);
                    continue;
                }
                Ok(_) => match child.try_wait() {
                    Ok(Some(status)) => {
                        break if status.success() {
                            Ok(bytes)
                        } else {
                            Err("nonzero_exit")
                        }
                    }
                    Ok(None) => {}
                    Err(_) => break Err("io_error"),
                },
                Err(e)
                    if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::Interrupted => {}
                Err(_) => break Err("io_error"),
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    if result.is_err() {
        // The child is in its own process group. The caller supplies a fixed introspection command. Kill the group before reaping the direct child.
        // SAFETY: pid was returned by spawn and fits Linux pid_t.
        unsafe {
            libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL);
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

fn version(program: &str, bytes: &[u8]) -> Option<String> {
    let line = std::str::from_utf8(bytes).ok()?.lines().next()?.trim();
    let prefix = match program {
        "python3" => "Python ",
        "git" => "git version ",
        "node" => "v",
        "apt" | "apt-get" => "apt ",
        "docker" => "Docker version ",
        "systemctl" => "systemd ",
        _ => return None,
    };
    let token = line
        .strip_prefix(prefix)?
        .split_whitespace()
        .next()?
        .trim_end_matches(',');
    if token.is_empty()
        || token.len() > 64
        || !token.as_bytes()[0].is_ascii_digit()
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".+-~:".contains(&b))
    {
        return None;
    }
    Some(token.to_owned())
}

pub fn inspect(program: &str) -> Option<Evidence> {
    let (path, args) = spec(program)?;
    let result = bounded(path, args);
    let (outcome, version) = match result {
        Ok(bytes) => match version(program, &bytes) {
            Some(v) => ("observed", Some(v)),
            None => ("unrecognized_output", None),
        },
        Err(reason) => (reason, None),
    };
    Some(Evidence { probe: "system_binary_version", outcome, version,
        observation: "Version of the fixed system binary only; may differ from the failed executable or virtual environment." })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_fixed_programs_and_args_are_allowed() {
        assert!(spec("python").is_none());
        assert!(spec("/tmp/python3").is_none());
        assert!(spec("python3;id").is_none());
        assert_eq!(spec("python3").unwrap().1, &["-I", "-S", "--version"]);
    }
    #[test]
    fn version_parser_does_not_export_arbitrary_output() {
        assert_eq!(
            version("python3", b"Python 3.14.1\n").as_deref(),
            Some("3.14.1")
        );
        assert!(version("python3", b"Python /private/path\n").is_none());
        assert!(version("git", b"unexpected secret\n").is_none());
    }
    #[test]
    fn output_limit_and_timeout_are_enforced() {
        assert_eq!(bounded("/usr/bin/yes", &[]), Err("output_limit"));
        assert_eq!(bounded("/usr/bin/sleep", &["5"]), Err("timeout"));
    }
}
