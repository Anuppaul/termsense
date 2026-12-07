use std::io::Write;
use std::process::{Command, Stdio};

fn interpret(program: &str, status: &str, stderr: &str, flags: &[&str]) -> serde_json::Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["interpret", program, "--status", status])
        .args(flags)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stderr.as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}

#[test]
fn compiler_code_is_line_bound_without_requiring_exact_message() {
    let report = interpret(
        "rustc",
        "1",
        "warning: old example\nerror[E0597]: value lifetime ended early",
        &[],
    );
    assert_eq!(report["diagnostic"], "rust.borrow_conflict");
    assert_eq!(report["observations"][0]["line"], 2);
    assert_eq!(report["observations"][0]["identifier"], "E0597");
    assert_eq!(report["cause_confirmed"], false);
    assert_eq!(report["repair_executed"], false);
    assert_eq!(report["production_override"], false);
    assert_eq!(report["neural_inference_used"], false);
}

#[test]
fn traceback_code_lines_and_chain_context_do_not_confirm_a_cause() {
    let trace = "Traceback (most recent call last):\n  File \"runner.py\", line 3\n    # TypeError: displayed source\nModuleNotFoundError: No module named 'private_module'";
    let report = interpret("python3", "1", trace, &[]);
    assert_eq!(report["diagnostic"], "python.module_missing");
    assert_eq!(report["observations"][0]["line"], 4);
    assert!(report["possible_causes"].as_array().unwrap().len() >= 3);
    assert!(!report.to_string().contains("private_module"));

    let chain = format!("{trace}\n\nDuring handling of the above exception, another exception occurred:\n\nTraceback (most recent call last):\n  File \"runner.py\", line 8\nRuntimeError: command wrapper failed");
    let report = interpret("python3", "1", &chain, &[]);
    assert!(report["diagnostic"].is_null());
    assert_eq!(report["reason"], "exception_chain_requires_context");
}

#[test]
fn narrower_scope_and_status_reject_spoofed_or_ambiguous_input() {
    for (program, status, stderr, flags) in [
        ("git", "1", "error[E0597]: lifetime", &[][..]),
        (
            "curl",
            "6",
            "curl: (22) HTTP response was rejected",
            &[][..],
        ),
        ("curl", "7", "curl: (7) Couldn't connect to server", &[][..]),
        (
            "rustc",
            "1",
            "example:\n```text\nerror[E0597]: borrowed value\n```",
            &[][..],
        ),
        (
            "rustc",
            "1",
            "error[E0597]: borrowed value",
            &["--incomplete"][..],
        ),
        (
            "rustc",
            "1",
            "error[E0597]: borrowed value\nerror[E0308]: wrong type",
            &[][..],
        ),
        ("python3", "1", "    TypeError: displayed source", &[][..]),
    ] {
        let report = interpret(program, status, stderr, flags);
        assert!(report["diagnostic"].is_null(), "{program}: {report}");
    }
}

#[test]
fn unknown_structured_error_suppresses_lexical_promotion() {
    let report = interpret(
        "python3",
        "1",
        "RuntimeError: previous TypeError: unsupported operand",
        &[],
    );
    assert!(report["diagnostic"].is_null());
    assert_eq!(report["observations"][0]["identifier"], "RuntimeError");
}

#[test]
fn supported_git_and_wget_formats_use_structured_assertions() {
    let git = interpret(
        "git",
        "128",
        "fatal: Not a valid object name refs/heads/other",
        &[],
    );
    assert_eq!(git["diagnostic"], "git.reference_missing");
    assert_eq!(git["supporting_lines"][0], 1);
    let wget = interpret(
        "wget",
        "8",
        "HTTP request sent, awaiting response... 404 Not Found\nERROR 404: Not Found.",
        &[],
    );
    assert_eq!(wget["diagnostic"], "network.http_error");
    assert_eq!(wget["observations"][0]["identifier"], "404");
}

#[test]
fn filesystem_diagnostics_require_program_owned_operations() {
    for (program, status, text, label, identifier) in [
        (
            "ls",
            "2",
            "ls: cannot access 'relative/item': No such file or directory",
            Some("filesystem.path_missing"),
            "ENOENT",
        ),
        (
            "cat",
            "1",
            "/usr/bin/cat: relative/item: Permission denied",
            Some("system.permission_denied"),
            "EACCES",
        ),
        (
            "stat",
            "1",
            "stat: cannot statx 'relative/item': Not a directory",
            Some("filesystem.not_directory"),
            "ENOTDIR",
        ),
        (
            "head",
            "1",
            "head: cannot open 'relative/item' for reading: No such file or directory",
            Some("filesystem.path_missing"),
            "ENOENT",
        ),
        (
            "tail",
            "1",
            "tail: error reading 'relative/item': Is a directory",
            Some("filesystem.is_directory"),
            "EISDIR",
        ),
        (
            "ls",
            "2",
            "ls: cannot access 'relative/item': Too many levels of symbolic links",
            Some("filesystem.symlink_loop"),
            "ELOOP",
        ),
        (
            "ls",
            "2",
            "ls: cannot access 'relative/item': Operation not supported",
            None,
            "EOPNOTSUPP",
        ),
        (
            "head",
            "1",
            "head: invalid number of lines: 'bad-count'",
            None,
            "invalid_filesystem_argument",
        ),
    ] {
        let report = interpret(program, status, text, &[]);
        assert_eq!(report["diagnostic"].as_str(), label, "{program}: {report}");
        assert_eq!(
            report["observations"][0]["identifier"], identifier,
            "{program}: {report}"
        );
        assert_eq!(report["cause_confirmed"], false, "{program}: {report}");
        assert!(!report.to_string().contains("relative/item"));
    }

    for text in [
        "ls: trace: No such file or directory",
        "/usr/bin/cat: cannot access 'relative/item': No such file or directory",
        "No such file or directory",
        "ls: cannot access 'first': No such file or directory\nls: cannot access 'second': Permission denied",
    ] {
        let report = interpret("ls", "2", text, &[]);
        assert!(report["diagnostic"].is_null(), "{report}");
    }
}

#[test]
fn uutils_ls_diagnostics_agree_with_their_os_error_fields() {
    for (text, expected, identifier) in [
        (
            "ls: cannot open file 'private/file': Permission denied",
            "system.permission_denied",
            "EACCES",
        ),
        (
            r#"ls: unknown io error: 'private/file', 'Os { code: 40, kind: FilesystemLoop, message: "Too many levels of symbolic links" }'"#,
            "filesystem.symlink_loop",
            "ELOOP",
        ),
        (
            r#"ls: unknown io error: "private/file', 'tail", 'Os { code: 40, kind: FilesystemLoop, message: "Too many levels of symbolic links" }'"#,
            "filesystem.symlink_loop",
            "ELOOP",
        ),
        (
            r#"ls: unknown io error: 'private/file', 'Os { code: 36, kind: InvalidFilename, message: "File name too long" }'"#,
            "filesystem.name_too_long",
            "ENAMETOOLONG",
        ),
    ] {
        let report = interpret("ls", "2", text, &[]);
        assert_eq!(report["diagnostic"], expected, "{report}");
        assert_eq!(
            report["observations"][0]["identifier"], identifier,
            "{report}"
        );
        assert_eq!(report["cause_confirmed"], false);
        assert!(!report.to_string().contains("private/file"));
    }

    for text in [
        r#"ls: unknown io error: 'private/file', 'Os { code: 40, kind: InvalidFilename, message: "File name too long" }'"#,
        r#"ls: unknown io error: 'private/file', 'Os { code: 36, kind: InvalidFilename, message: "Too many levels of symbolic links" }'"#,
        r#"ls: unknown io error: 'private/file', 'Os { code: 36, kind: InvalidFilename, message: "File name too long" }' extra"#,
        r#"ls: unknown io error: '', 'Os { code: 40, kind: FilesystemLoop, message: "Too many levels of symbolic links" }'"#,
        r#"ls: unknown io error: 'private/file', 'unrelated', 'Os { code: 40, kind: FilesystemLoop, message: "Too many levels of symbolic links" }'"#,
    ] {
        let report = interpret("ls", "2", text, &[]);
        assert!(report["diagnostic"].is_null(), "{report}");
        assert!(!report.to_string().contains("private/file"));
        let mixed = format!("ls: cannot access 'other/file': No such file or directory\n{text}");
        let report = interpret("ls", "2", &mixed, &[]);
        assert!(report["diagnostic"].is_null(), "{report}");
    }
}

#[test]
fn reviewed_local_state_and_optional_models_are_explicit() {
    let invalid = Command::new(env!("CARGO_BIN_EXE_termsense"))
        .args(["interpret", "python3", "--status", "1", "--embedded"])
        .output()
        .unwrap();
    assert!(!invalid.status.success());
    let report = interpret(
        "/usr/bin/python3.11",
        "1",
        "ModuleNotFoundError: No module named 'not-found'",
        &["--arg=-I"],
    );
    assert_eq!(report["diagnostic"], "python.module_missing");
    assert_eq!(report["argument_context"], "isolated_interpreter_requested");
    assert!(report["reviewed_references"].as_array().unwrap().is_empty());
    assert_eq!(report["subprocesses_executed"], false);
    assert_eq!(report["network_used"], false);
}

#[test]
fn shell_and_systemd_expose_precise_error_forms() {
    let bash = interpret(
        "bash",
        "1",
        "case: line 4: operand: invalid indirect expansion",
        &[],
    );
    assert_eq!(bash["diagnostic"], "shell.expansion_error");
    assert_eq!(
        bash["observations"][0]["identifier"],
        "invalid_indirect_expansion"
    );
    let systemd = interpret(
        "systemctl",
        "1",
        "Failed to enable unit, file \"ledger.service\": Link has been severed",
        &[],
    );
    assert!(systemd["diagnostic"].is_null());
    assert_eq!(
        systemd["observations"][0]["identifier"],
        "severed_unit_link"
    );
}

#[test]
fn storage_context_is_scoped_exactly_to_the_asserted_operand() {
    let root = std::env::temp_dir().join(format!("termsense-scope-storage-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let missing = root.join("missing");
    let input = format!("lsblk: {}: not a block device", missing.display());
    let arg = format!("--arg={}", missing.display());
    let scope = root.to_str().unwrap();
    let report = interpret("lsblk", "32", &input, &[&arg, "--context-root", scope]);
    assert_eq!(report["diagnostic"], "storage.device_missing");
    assert_eq!(report["local_observation"]["state"], "absent");
    assert_eq!(
        report["symptom"],
        "The storage inventory rejected the operand as a block device."
    );
    assert_eq!(report["missing_evidence"].as_array().unwrap().len(), 1);
    assert_eq!(report["local_observation"]["historical"], false);
    assert!(!report.to_string().contains(scope));
    std::fs::write(&missing, "fixture").unwrap();
    let report = interpret("lsblk", "32", &input, &[&arg, "--context-root", scope]);
    assert!(report["diagnostic"].is_null());
    assert_eq!(report["local_observation"]["state"], "regular_file");
    assert_eq!(report["cause_confirmed"], false);
    let report = interpret(
        "lsblk",
        "32",
        "lsblk: /unrelated: not a block device",
        &[&arg, "--context-root", scope],
    );
    assert!(report["local_observation"].is_null());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn authorized_unit_read_checks_a_dangling_then_resolved_link() {
    use std::os::unix::fs::symlink;
    let root = std::env::temp_dir().join(format!("termsense-scope-unit-{}", std::process::id()));
    let units = root.join("etc/systemd/system");
    std::fs::create_dir_all(&units).unwrap();
    symlink("missing.service", units.join("ledger.service")).unwrap();
    let root_option = format!("--arg=--root={}", root.display());
    let options = [
        &root_option,
        "--arg=enable",
        "--arg=ledger.service",
        "--context-root",
        root.to_str().unwrap(),
    ];
    let input = "Failed to enable unit, file \"ledger.service\": Link has been severed";
    let report = interpret("systemctl", "1", input, &options);
    assert_eq!(report["diagnostic"], "systemd.unit_missing");
    assert_eq!(report["local_observation"]["state"], "dangling_unit_link");
    assert_eq!(report["cause_confirmed"], false);
    std::fs::write(units.join("missing.service"), "[Unit]\n").unwrap();
    let report = interpret("systemctl", "1", input, &options);
    assert!(report["diagnostic"].is_null());
    assert_eq!(report["local_observation"]["state"], "resolved_unit_link");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn experimental_run_preserves_streams_and_exit_status() {
    let binary = env!("CARGO_BIN_EXE_termsense");
    let invoke = |script| {
        Command::new(binary)
            .env("TERMSENSE_EXPERIMENTAL", "1")
            .env("TERMSENSE_INTERPRET", "1")
            .args(["run", "--", "bash", "-c", script])
            .output()
            .unwrap()
    };
    let failed = invoke("printf native; unset absent_pointer; printf '%s' \"${!absent_pointer}\"");
    assert_eq!(failed.status.code(), Some(1));
    assert_eq!(failed.stdout, b"native");
    let stderr = String::from_utf8(failed.stderr).unwrap();
    assert!(
        stderr.starts_with("bash: line 1: absent_pointer: invalid indirect expansion\n"),
        "{stderr}"
    );
    assert!(
        stderr.contains("Possible diagnosis: shell.expansion_error (cause unverified)"),
        "{stderr}"
    );
    let clean = invoke("printf native; printf warning >&2; exit 0");
    assert_eq!(clean.stdout, b"native");
    assert_eq!(clean.stderr, b"warning");
}

#[test]
fn scoped_metadata_rejects_escaping_symlink_ancestors_and_ambiguous_operands() {
    use std::os::unix::fs::symlink;
    let root =
        std::env::temp_dir().join(format!("termsense-scope-boundary-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    symlink("/", root.join("redirect")).unwrap();
    let path = root.join("redirect/nonexistent-termsense-fixture");
    let input = format!("lsblk: {}: not a block device", path.display());
    let argument = format!("--arg={}", path.display());
    let scope = root.to_str().unwrap();
    let report = interpret("lsblk", "32", &input, &[&argument, "--context-root", scope]);
    assert_eq!(report["local_observation"]["state"], "unavailable");
    assert!(report["diagnostic"].is_null());
    let report = interpret(
        "lsblk",
        "32",
        &input,
        &[&argument, &argument, "--context-root", scope],
    );
    assert!(report["local_observation"].is_null());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn shell_related_echo_and_builtin_option_errors() {
    let primary =
        "run: line 2: syntax error near unexpected token `done'\nrun: line 2: `if true; done'\n";
    let report = interpret("bash", "2", primary, &[]);
    assert_eq!(report["diagnostic"], "shell.syntax_error");
    assert_eq!(report["supporting_lines"], serde_json::json!([1]));
    let conflicting = format!("{primary}run: line 3: read: -q: invalid option");
    assert!(interpret("bash", "2", &conflicting, &[])["diagnostic"].is_null());
    for (detail, expected) in [
        ("invalid option", "invalid_builtin_option"),
        (
            "option requires an argument",
            "missing_builtin_option_argument",
        ),
    ] {
        let input = format!("run: line 3: read: -u: {detail}\nread: usage: read [-u fd]");
        let report = interpret("bash", "2", &input, &[]);
        assert_eq!(report["diagnostic"], "shell.argument_error");
        assert_eq!(report["observations"][0]["identifier"], expected);
    }
    assert!(interpret(
        "bash",
        "2",
        "run: line 3: random-tool: -u: invalid option",
        &[]
    )["diagnostic"]
        .is_null());
}

#[test]
fn storage_option_grammar_and_contained_leaf_links() {
    use std::os::unix::fs::symlink;
    let root = std::env::temp_dir().join(format!("termsense-storage-links-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let alias = root.join("alias");
    let operand = format!("--arg={}", alias.display());
    let other = format!("--arg={}/other", root.display());
    let stderr = format!("lsblk: {}: not a block device", alias.display());
    let scope = root.to_str().unwrap();
    symlink("next", &alias).unwrap();
    symlink("target", root.join("next")).unwrap();
    for syntax in [
        vec!["--arg=-Jo", "--arg=+NAME,SIZE", &operand, &other],
        vec!["--arg=-nroNAME,SIZE", &operand],
        vec!["--arg=--output=NAME", "--arg=--json", "--arg=--", &operand],
        vec!["--arg=--output", "--arg=NAME", &operand],
    ] {
        let mut options = vec!["--context-root", scope];
        options.extend(syntax);
        let report = interpret("lsblk", "64", &stderr, &options);
        assert_eq!(report["diagnostic"], "storage.device_missing");
        assert_eq!(report["local_observation"]["state"], "dangling_device_link");
    }
    for syntax in [
        vec!["--arg=-o", &operand],
        vec!["--arg=--sysroot", &other, &operand],
        vec!["--arg=--json=1", &operand],
        vec![&operand, &operand],
    ] {
        let mut options = vec!["--context-root", scope];
        options.extend(syntax);
        assert!(interpret("lsblk", "32", &stderr, &options)["local_observation"].is_null());
    }
    std::fs::write(root.join("target"), "regular").unwrap();
    let options = ["--context-root", scope, &operand];
    let report = interpret("lsblk", "32", &stderr, &options);
    assert_eq!(report["local_observation"]["state"], "regular_file");
    assert!(report["diagnostic"].is_null());
    for target in ["../not-allowed", "/proc/self/fd/0", "alias"] {
        std::fs::remove_file(&alias).unwrap();
        symlink(target, &alias).unwrap();
        let report = interpret("lsblk", "32", &stderr, &options);
        assert_eq!(
            report["local_observation"]["state"], "unavailable",
            "{target}: {report}"
        );
        assert!(report["diagnostic"].is_null());
    }
    std::fs::remove_dir_all(root).unwrap();
}
