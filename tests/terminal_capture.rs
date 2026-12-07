//! Contract tests for opt-in command capture. No shell hook or install required.
use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_termsense"))
        .arg("run")
        .arg("--")
        .args(args)
        .output()
        .expect("launch TermSense")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn successful_command_preserves_output_and_stays_quiet() {
    let output = run(&[
        "/bin/bash",
        "-c",
        "printf 'hello'; printf 'Permission denied\\n' >&2",
    ]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"hello");
    assert_eq!(output.stderr, b"Permission denied\n");
}

#[test]
fn argument_is_not_reinterpreted_by_a_shell() {
    let value = "space ; $(printf injected) && *";
    let output = run(&["/usr/bin/printf", "%s", value]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, value.as_bytes());
    assert!(output.stderr.is_empty());
}

#[test]
fn failure_preserves_status_and_displays_possible_diagnosis() {
    let output = run(&[
        "/bin/bash",
        "-c",
        "printf 'Permission denied\\n' >&2; exit 42",
    ]);
    assert_eq!(output.status.code(), Some(42));
    assert!(output.stdout.is_empty());
    let text = stderr(&output);
    assert!(text.starts_with("Permission denied\n"));
    assert_eq!(text.matches("Permission denied").count(), 1);
    assert!(text.contains("TermSense:"));
    assert!(text.contains("system.permission_denied"));
    assert!(text.contains("not confirmed"));
}

#[test]
fn missing_path_uses_existing_knowledge_retrieval() {
    let output = run(&["/bin/cat", "/proc/self/termsense-fixture-missing-91ab"]);
    assert_eq!(output.status.code(), Some(1));
    let text = stderr(&output);
    assert!(text.contains("TermSense:"));
    assert!(text.contains("filesystem.path_missing"));
    assert!(text.contains("not confirmed"));
}

#[test]
fn explicit_ls_explains_missing_path_without_repeating_the_operand() {
    let path = "/proc/self/termsense-private-directory-f908";
    let native = Command::new("ls")
        .env("LC_ALL", "C")
        .arg(path)
        .output()
        .unwrap();
    let captured = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .env("LC_ALL", "C")
        .env_remove("TERMSENSE_EXPERIMENTAL")
        .args(["run", "--", "ls", path])
        .output()
        .unwrap();
    assert_eq!(captured.status, native.status);
    assert_eq!(captured.stdout, native.stdout);
    let added = captured
        .stderr
        .strip_prefix(native.stderr.as_slice())
        .unwrap();
    let diagnosis = std::str::from_utf8(added).unwrap();
    assert!(
        diagnosis.contains("could not locate the requested path"),
        "{diagnosis}"
    );
    assert!(diagnosis.contains("working directory"), "{diagnosis}");
    assert!(!diagnosis.contains(path));
    assert!(!diagnosis.contains("filesystem.path_missing"));
}

#[test]
fn automatic_diagnostics_ignore_ambient_context_and_experimental_flags() {
    let root = std::env::temp_dir().join(format!("termsense-auto-context-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let path = root.join("missing-device");
    let tool = root.join("lsblk");
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(
        &tool,
        "#!/bin/sh\nprintf 'lsblk: %s: not a block device\\n' \"$1\" >&2\nexit 32\n",
    )
    .unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700)).unwrap();
    let invoke = |automatic: bool| {
        Command::new(env!("CARGO_BIN_EXE_termsense"))
            .env(
                "TERMSENSE_AUTO_DIAGNOSIS",
                if automatic { "1" } else { "0" },
            )
            .env("TERMSENSE_EXPERIMENTAL", "1")
            .env("TERMSENSE_INTERPRET", "1")
            .env("TERMSENSE_CONTEXT_ROOT", &root)
            .args(["run", "--"])
            .arg(&tool)
            .arg(&path)
            .output()
            .unwrap()
    };
    let automatic = invoke(true);
    assert_eq!(automatic.status.code(), Some(32));
    let text = stderr(&automatic);
    assert!(
        text.contains("TermSense: The storage inventory rejected"),
        "{text}"
    );
    assert!(!text.contains("Current local observation"), "{text}");
    assert!(!text.contains("storage.device_missing"), "{text}");
    let explicit = invoke(false);
    std::fs::remove_dir_all(root).unwrap();
    assert_eq!(explicit.status.code(), Some(32));
    assert!(stderr(&explicit).contains("Current local observation: the operand is absent"));
}

#[test]
fn expected_grep_nonmatch_is_quiet() {
    let output = run(&["/bin/grep", "missing", "/dev/null"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
}

#[test]
fn unknown_failure_does_not_invent_a_cause() {
    let output = run(&[
        "/bin/bash",
        "-c",
        "printf 'unclassified fixture failure\\n' >&2; exit 7",
    ]);
    assert_eq!(output.status.code(), Some(7));
    let text = stderr(&output);
    assert!(text.starts_with("unclassified fixture failure\n"));
    assert!(text.contains("TermSense:"));
    assert!(text.contains("insufficient evidence"));
}

#[test]
fn oversized_stderr_is_forwarded_but_not_classified() {
    let output = run(&[
        "/bin/bash",
        "-c",
        "printf 'Permission denied\\n%065537d\\n' 0 >&2; exit 1",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let text = stderr(&output);
    assert!(text.starts_with("Permission denied\n"));
    assert!(text.len() > 65536);
    assert!(text.contains("incomplete"));
    assert!(!text.contains("system.permission_denied"));
}

#[test]
fn missing_executable_reports_shell_compatible_status() {
    let output = run(&["/proc/self/termsense-executable-missing-91ab"]);
    assert_eq!(output.status.code(), Some(127));
    assert!(stderr(&output).contains("TermSense:"));
}

#[test]
fn descendant_holding_stderr_does_not_delay_parent_past_the_drain_window() {
    use std::process::Stdio;
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let output = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["run", "--", "/bin/bash", "-c", "sleep 3 & exit 7"])
        .stdout(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(7));
    assert!(start.elapsed() < Duration::from_millis(2500));
    assert!(output.stderr.is_empty());
}

#[test]
fn interactive_passthrough_preserves_stderr_and_exit_status() {
    let output = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args([
            "run",
            "--passthrough",
            "--",
            "/bin/sh",
            "-c",
            "printf 'Permission denied\n' >&2; exit 9",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(9));
    assert_eq!(output.stderr, b"Permission denied\n");
}

#[test]
fn capture_preserves_actual_signal_termination() {
    use std::os::unix::process::ExitStatusExt;
    for (signal_name, signal) in [("TERM", libc::SIGTERM), ("INT", libc::SIGINT)] {
        let script = format!("printf 'Permission denied\\n' >&2; kill -{signal_name} $$");
        let output = run(&["/bin/sh", "-c", &script]);
        assert_eq!(output.status.signal(), Some(signal));
        assert_eq!(output.stderr, b"Permission denied\n");
    }
    let explicit = run(&["/bin/sh", "-c", "exit 143"]);
    assert_eq!(explicit.status.code(), Some(143));
}

#[test]
fn color_is_ignored_for_analysis_but_cursor_controls_withhold_diagnosis() {
    let colored = run(&[
        "/bin/sh",
        "-c",
        "printf '\\033[31mPermission denied\\033[0m\\n' >&2; exit 1",
    ]);
    assert!(colored
        .stderr
        .starts_with(b"\x1b[31mPermission denied\x1b[0m\n"));
    assert!(stderr(&colored).contains("system.permission_denied"));
    let rewritten = run(&[
        "/bin/sh",
        "-c",
        "printf 'Permission denied\\033[2K\\n' >&2; exit 1",
    ]);
    assert!(rewritten.stderr.starts_with(b"Permission denied\x1b[2K\n"));
    assert!(stderr(&rewritten).contains("diagnosis withheld"));
    assert!(!stderr(&rewritten).contains("system.permission_denied"));
}

#[test]
fn quiet_mode_preserves_native_error_without_diagnostic_output() {
    let output = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .env("TERMSENSE_OUTPUT", "quiet")
        .args([
            "run",
            "--",
            "/bin/sh",
            "-c",
            "printf 'Permission denied\n' >&2; exit 1",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stderr, b"Permission denied\n");
}

#[test]
fn forced_color_is_limited_to_termsense_output() {
    let output = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .env("TERMSENSE_COLOR", "always")
        .env_remove("NO_COLOR")
        .args([
            "run",
            "--",
            "/bin/bash",
            "-c",
            "printf 'Permission denied\\n' >&2; exit 42",
        ])
        .output()
        .expect("launch TermSense");
    assert_eq!(output.status.code(), Some(42));
    let text = stderr(&output);
    assert!(text.starts_with("Permission denied\n"));
    assert!(text.contains("\x1b[1;36mTermSense:"));
    assert!(text.contains("\x1b[36m  Check effective identity"));
    assert!(text.ends_with("\x1b[0m\n"));
}

#[test]
fn automatic_color_is_plain_when_stderr_is_piped() {
    let output = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .env("TERMSENSE_COLOR", "auto")
        .args([
            "run",
            "--",
            "/bin/cat",
            "/proc/self/termsense-fixture-missing-91ab",
        ])
        .output()
        .expect("launch TermSense");
    assert_eq!(output.status.code(), Some(1));
    let text = stderr(&output);
    assert!(text.contains("TermSense:"));
    assert!(!text.contains('\x1b'));
}

#[test]
fn git_repository_missing_and_python_exceptions_are_recognized() {
    // Actual local Git is not required for renderer contracts.
    // A fixture with the real basename exercises program scoping.
    let root = std::env::temp_dir().join(format!("termsense-rules-{}", std::process::id()));
    std::fs::create_dir(&root).expect("create private fixture directory");
    use std::os::unix::fs::PermissionsExt;
    let cases = [
        (
            "git",
            "fatal: not a git repository",
            "git.repository_missing",
        ),
        (
            "python3",
            "Traceback (most recent call last):\nTypeError: unsupported operand",
            "python.type_error",
        ),
        (
            "node",
            "TypeError: Cannot read properties of null",
            "node.type_error",
        ),
        ("apt", "E: No packages found", "apt.package_unavailable"),
    ];
    for (program, message, expected) in cases {
        let path = root.join(program);
        // Fixed authored fixture strings contain no shell metacharacters except
        // the quoted data; execute no user-supplied source.
        let script = format!("#!/bin/sh\nprintf '%s\\n' '{message}' >&2\nexit 1\n");
        std::fs::write(&path, script).expect("write fixture");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))
            .expect("fixture mode");
        let output = run(&[path.to_str().expect("UTF-8 path")]);
        assert_eq!(output.status.code(), Some(1));
        assert!(
            stderr(&output).contains(expected),
            "{program}: {}",
            stderr(&output)
        );
        assert!(stderr(&output).contains("not confirmed"));
    }
    std::fs::remove_dir_all(root).expect("remove fixture directory");
}

#[test]
fn missing_path_has_read_only_current_state_observation() {
    let path = std::env::temp_dir()
        .join(format!("termsense-missing-parent-{}", std::process::id()))
        .join("missing");
    assert!(!path.exists());
    let output = run(&["/bin/cat", path.to_str().expect("UTF-8 path")]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("Local check (current state): Parent path was not found."));
    assert!(!path.exists());
}

#[test]
fn no_color_disables_automatic_ansi() {
    let output = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .env("TERMSENSE_COLOR", "always")
        .env("NO_COLOR", "1")
        .args([
            "run",
            "--",
            "/bin/cat",
            "/proc/self/termsense-fixture-missing-91ab",
        ])
        .output()
        .expect("launch TermSense");
    assert_eq!(output.status.code(), Some(1));
    assert!(!stderr(&output).contains('\x1b'));
}

#[test]
fn investigation_recommends_manual_commands_without_running_them() {
    let path = std::env::temp_dir().join(format!("termsense-investigation-{}", std::process::id()));
    std::fs::create_dir(&path).expect("create fixture");
    let executable = path.join("python3");
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(&executable, "#!/bin/sh\nprintf '%s\\n' \"ModuleNotFoundError: No module named 'fixture'\" >&2\nexit 1\n").expect("write fixture");
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700))
        .expect("set mode");
    let output = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .env("VIRTUAL_ENV", "/private/termsense-fixture-secret")
        .arg("run")
        .arg("--")
        .arg(&executable)
        .output()
        .expect("run fixture");
    let text = stderr(&output);
    assert_eq!(output.status.code(), Some(1));
    assert!(text.contains("virtual-environment marker is set"));
    assert!(text.contains("Diagnostic command (manual): python3 -c \"import importlib.util; print(importlib.util.find_spec('fixture'))\""));
    assert!(text.contains("Risk: Package installation changes"));
    assert!(text.contains("no repair executed"));
    assert!(!text.contains("/private/termsense-fixture-secret"));
    assert_eq!(text.matches("ModuleNotFoundError").count(), 1);
    std::fs::remove_dir_all(path).expect("remove fixture");
}

// A real regular stderr sink exercises the experimental event path on
// kernels with pidfd support. A pipe intentionally uses the legacy fallback.
fn run_with_sink(engine: &str, script: &str) -> (std::process::ExitStatus, Vec<u8>, Vec<u8>) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "termsense-capture-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .env("TERMSENSE_CAPTURE_ENGINE", engine)
        .env("TERMSENSE_COLOR", "never")
        .env_remove("TERMSENSE_OUTPUT")
        .env_remove("TERMSENSE_EXPERIMENTAL")
        .args(["run", "--", "/bin/sh", "-c", script])
        .stderr(file)
        .output()
        .unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    (output.status, output.stdout, bytes)
}

#[test]
fn experimental_event_capture_matches_threaded_regular_sink() {
    for script in [
        "printf hello; printf 'warning\\n' >&2",
        "printf 'Permission denied\\n' >&2; exit 42",
        "printf '%070000d' 0 >&2; exit 1",
        "printf 'Permission denied\\n' >&2; kill -TERM $$",
        "exec 2>&-; sleep 0.05; exit 7",
        "printf '\\033[2K' >&2; exit 1",
    ] {
        assert_eq!(
            run_with_sink("pidfd", script),
            run_with_sink("threaded", script),
            "{script}"
        );
    }
}

#[test]
fn experimental_event_capture_bounds_descendant_drain() {
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let (status, stdout, stderr) = run_with_sink("pidfd", "sleep 3 >/dev/null & exit 7");
    assert_eq!(status.code(), Some(7));
    assert!(stdout.is_empty());
    assert!(stderr.is_empty());
    assert!(start.elapsed() < Duration::from_millis(2500));
}

#[test]
fn experimental_event_capture_preserves_pipe_fallback() {
    let output = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .env("TERMSENSE_CAPTURE_ENGINE", "pidfd")
        .env_remove("TERMSENSE_OUTPUT")
        .args(["run", "--", "/bin/sh", "-c", "printf '%070000d' 0 >&2"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stderr.len(), 70000);
    assert!(output.stderr.iter().all(|&byte| byte == b'0'));
}

#[test]
fn experimental_event_capture_avoids_reader_thread_when_pidfd_supported() {
    // SAFETY: a successful pidfd_open for the current process creates an
    // independent descriptor, closed immediately after the availability test.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, std::process::id(), 0u32) };
    if fd < 0 {
        return;
    }
    // SAFETY: fd is the successful result of pidfd_open above.
    unsafe { libc::close(fd as i32) };
    if !std::path::Path::new("/proc/self/fd").is_dir() {
        return;
    }
    let script = "sleep 0.1; set -- /proc/$PPID/task/*; printf '%s' \"$#\"";
    let (status, stdout, stderr) = run_with_sink("pidfd", script);
    assert!(status.success());
    assert_eq!(stdout, b"1");
    assert!(stderr.is_empty());
}
