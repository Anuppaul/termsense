//! Execution and bounded stderr capture for one external command.
use super::reasoning::{self, Outcome};
use std::ffi::OsString;
use std::io::{self, IsTerminal, Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Child, ChildStderr, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const MAX_CAPTURE: usize = 64 * 1024;
const DRAIN_GRACE: Duration = Duration::from_secs(1);

struct Capture {
    bytes: Vec<u8>,
    complete: bool,
}

fn forward(mut input: impl Read) -> Capture {
    let mut bytes = Vec::new();
    let mut complete = true;
    let mut output_ok = true;
    let mut chunk = [0_u8; 8192];
    loop {
        let n = match input.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => {
                complete = false;
                break;
            }
        };
        // Forward even after the diagnostic buffer fills. Never replay captured
        // output, and never stop draining simply because diagnosis is impossible.
        if output_ok && io::stderr().write_all(&chunk[..n]).is_err() {
            output_ok = false;
            complete = false;
        }
        let keep = n.min(MAX_CAPTURE - bytes.len());
        bytes.extend_from_slice(&chunk[..keep]);
        if keep != n {
            complete = false;
        }
    }
    Capture { bytes, complete }
}

fn color_enabled() -> bool {
    if std::env::var_os("NO_COLOR").is_some() {
        return false;
    }
    match std::env::var("TERMSENSE_COLOR").as_deref() {
        Ok("never") => false,
        Ok("always") => true,
        _ => std::env::var("TERM").as_deref() != Ok("dumb") && io::stderr().is_terminal(),
    }
}

pub(super) fn line(message: &str) {
    // Do not replace the child exit status if the diagnostic output cannot
    // be written (for example, the caller closed stderr).
    if color_enabled() {
        let color = if message.starts_with("TermSense:") {
            "\x1b[1;36m"
        } else {
            "\x1b[36m"
        };
        let _ = writeln!(io::stderr(), "{color}{message}\x1b[0m");
    } else {
        let _ = writeln!(io::stderr(), "{message}");
    }
}

fn next_check(id: &str) -> &'static str {
    match id {
        "shell.command_not_found" => "Check executable spelling, installation and PATH.",
        "git.repository_missing" => {
            "Check whether the working directory belongs to a Git repository."
        }
        "git.authentication_failure" => {
            "Check remote authentication and repository access; do not expose credentials."
        }
        "git.unrelated_histories" => {
            "Inspect commit ancestry before merging independent histories."
        }
        "git.dirty_worktree" => {
            "Inspect local changes before switching or merging; do not discard them automatically."
        }
        "python.syntax_error" => "Inspect the reported line, indentation and Python version.",
        "python.type_error" => "Inspect the reported operand, argument or object type.",
        "python.value_error" => "Inspect the invalid value and the operation’s expected input.",
        "python.import_symbol_missing" => "Check the module origin and exported symbol.",
        "python.circular_import" => {
            "Inspect the import dependency cycle and local module shadowing."
        }
        "node.type_error" => "Inspect the failing stack frame and runtime value type.",
        "filesystem.not_directory" => "Inspect whether a parent path component is a directory.",
        "filesystem.is_directory" => "Check whether the target is a directory instead of a file.",
        "filesystem.symlink_loop" => {
            "Inspect the symbolic-link chain without following it indefinitely."
        }
        "filesystem.name_too_long" => "Check path and component length limits.",
        "git.upstream_missing" => "Check the current branch and configured upstream remote.",
        "apt.package_unavailable" => {
            "Check package spelling, configured repositories and local indexes."
        }
        "system.permission_denied" => {
            "Check effective identity, resource permissions and access policy."
        }
        "storage.allocation_failed" => "Check available filesystem blocks, inodes and quotas.",
        "filesystem.path_missing" => {
            "Check the working directory, path spelling and parent directories."
        }
        "filesystem.read_only" => "Check the affected mount and its read-only flags.",
        "network.dns_resolution" => "Check hostname spelling and resolver configuration.",
        "network.connection_refused" => {
            "Check destination address, port and listener availability."
        }
        "network.connection_timeout" => {
            "Check the connection phase, routing and endpoint availability."
        }
        "python.module_missing" => "Check the active interpreter and dependency environment.",
        "python.externally_managed" => {
            "Check the interpreter management policy and virtual environment."
        }
        "docker.daemon_unavailable" => "Check Docker context, endpoint and daemon availability.",
        "node.port_in_use" => "Check which process is listening on the requested address.",
        "node.module_missing" => "Check module resolution and installed dependencies.",
        "systemd.unit_missing" => "Check unit spelling and available unit definitions.",
        _ => "Inspect the matching symptom and command context.",
    }
}

fn diagnostic_text(text: &str) -> Option<std::borrow::Cow<'_, str>> {
    let mut remaining = text;
    let visible = if text.contains('\x1b') {
        let mut plain = String::with_capacity(text.len());
        while let Some((before, after)) = remaining.split_once('\x1b') {
            let parameters = after.strip_prefix('[')?;
            let end = parameters
                .bytes()
                .take(65)
                .position(|byte| !byte.is_ascii_digit() && !matches!(byte, b';' | b':'))?;
            remaining = parameters[end..].strip_prefix('m')?;
            plain.push_str(before);
        }
        plain.push_str(remaining);
        std::borrow::Cow::Owned(plain)
    } else {
        std::borrow::Cow::Borrowed(text)
    };
    let mut characters = visible.chars().peekable();
    while let Some(ch) = characters.next() {
        if ch == '\r' && characters.peek() == Some(&'\n') {
            continue;
        }
        if ch.is_control() && !matches!(ch, '\n' | '\t') {
            return None;
        }
    }
    Some(visible)
}

fn utf8_arguments(arguments: &[OsString]) -> Option<Vec<String>> {
    arguments
        .iter()
        .map(|argument| argument.to_str().map(str::to_owned))
        .collect()
}

fn render_structured(program: &str, arguments: &[OsString], status: u8, text: &str) {
    use super::local_snapshot::scoped::State;
    let arguments = utf8_arguments(arguments);
    let mut report = super::interpretation::analyze(
        program,
        i32::from(status),
        text,
        true,
        arguments.as_deref().unwrap_or_default(),
    );
    if report.reason == "expected_non_match" {
        return;
    }
    if let (Some(root), Some(arguments)) = (std::env::var_os("TERMSENSE_CONTEXT_ROOT"), arguments) {
        report.inspect_authorized(program, text, &arguments, std::path::Path::new(&root));
    }
    if let Some(symptom) = report.symptom {
        line(&format!(
            "TermSense experimental observed symptom: {symptom}"
        ));
    }
    if let Some(diagnostic) = report.diagnostic {
        line(&format!(
            "  Possible diagnosis: {diagnostic} (cause unverified)."
        ));
        if let Some(cause) = report.possible_causes.first() {
            line(&format!("  Possible cause: {cause}"));
        }
    } else {
        line("TermSense experimental: insufficient evidence for a unique diagnosis.");
    }
    if let Some(observation) = report.local_observation {
        let observed = match observation.state {
            State::Absent => "the operand is absent",
            State::RegularFile => "the operand is a regular file",
            State::BlockDevice => "the operand is a block device",
            State::OtherFileType => "the operand has a different filesystem type",
            State::DanglingDeviceLink => "the device link has an unavailable target",
            State::DanglingUnitLink => "the unit link has an unavailable target",
            State::ResolvedUnitLink => "the unit link currently resolves",
            State::PermissionDenied => "access to the metadata was denied",
            State::Unavailable => "the metadata check was inconclusive",
        };
        line(&format!("  Current local observation: {observed}."));
    }
    if let Some(check) = report.verification_requirement {
        line(&format!("  Manual verification: {check}"));
    }
}

pub(super) fn terminal_width() -> usize {
    use std::os::fd::AsRawFd;
    let stderr = io::stderr();
    if stderr.is_terminal() {
        let mut size = std::mem::MaybeUninit::<libc::winsize>::uninit();
        // SAFETY: TIOCGWINSZ writes a winsize to the supplied pointer on success.
        if unsafe { libc::ioctl(stderr.as_raw_fd(), libc::TIOCGWINSZ, size.as_mut_ptr()) } == 0 {
            let columns = usize::from(unsafe { size.assume_init() }.ws_col);
            if columns != 0 {
                return columns;
            }
        }
    }
    usize::MAX
}

pub(super) fn human_line(prefix: &str, message: &str, width: usize) {
    let mut row = prefix.to_owned();
    let mut has_word = false;
    for word in message.split_whitespace() {
        if has_word && row.chars().count() + word.chars().count() + 1 > width {
            line(&row);
            row.clear();
            row.push_str("  ");
        }
        if !row.ends_with(' ') {
            row.push(' ');
        }
        row.push_str(word);
        has_word = true;
    }
    line(&row);
}

// Quote only bounded printable local operands. Never interpolate captured text
// into shell syntax, never evaluate the generated commands.
pub(super) fn shell_word(value: &str) -> Option<String> {
    if value.is_empty()
        || value.len() > 512
        || value.chars().any(|c| {
            c.is_control()
                || matches!(c,
            '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' |
            '\u{2060}'..='\u{206f}' | '\u{feff}')
        })
    {
        return None;
    }
    Some(format!("'{}'", value.replace('\'', "'\\''")))
}

fn git_directory_options(args: &[String]) -> Option<String> {
    let mut words = Vec::new();
    let mut args = args.iter().map(String::as_str);
    while let Some(flag) = args.next() {
        match flag {
            "-C" | "--git-dir" | "--work-tree" => {
                words.push(flag.to_owned());
                let value = args.next()?;
                words.push(if value.is_empty() {
                    "''".into()
                } else {
                    shell_word(value)?
                });
            }
            "--no-pager"
            | "--no-optional-locks"
            | "--no-replace-objects"
            | "--literal-pathspecs" => {}
            flag if flag.starts_with("--git-dir=") || flag.starts_with("--work-tree=") => {
                words.push(shell_word(flag)?);
            }
            _ => break,
        }
    }
    (!words.is_empty()).then(|| words.join(" "))
}

fn local_actions(program: &str, issue: &str, args: &[String], text: &str) -> Vec<String> {
    let mut actions = Vec::new();
    match issue {
        "git.repository_missing" if program == "git" => {
            if let Some(options) = git_directory_options(args) {
                actions.push(format!("git {options} rev-parse --show-toplevel"));
                actions.push("Verify that the selected directory or repository metadata path is the one you intended. Once the check resolves your repository, retry the original command.".into());
                return actions;
            }
            actions.push("git rev-parse --show-toplevel".into());
            actions.push("If it fails, change into the existing repository and retry git status; do not run git init unless creating a new repository is intended.".into());
        }
        "python.module_missing" if matches!(program, "python" | "python3") => {
            actions.push(format!("{program} -c 'import sys; print(sys.executable)'"));
            actions.push(format!("{program} -m pip --version"));
            actions.push(format!(
                "{program} -c 'import sys; print(sys.prefix); print(sys.base_prefix)'"
            ));
            let module = text.lines().rev().find_map(|line| {
                let name = line
                    .trim()
                    .strip_prefix("ModuleNotFoundError: No module named '")?
                    .strip_suffix('\'')?;
                (!name.is_empty()
                    && name.len() <= 128
                    && name.split('.').all(|part| {
                        !part.is_empty()
                            && part.as_bytes()[0].is_ascii_alphabetic()
                            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    }))
                .then_some(name)
            });
            if let Some(module) = module {
                actions.push(format!("Missing import: {module}. Identify the distribution that actually provides this import in the project's dependency file or official documentation."));
            }
            actions.push("Activate the intended virtual environment and install the verified project dependency there if it is missing. An import name is not necessarily a pip package name; do not guess.".into());
        }
        "filesystem.path_missing" if program == "ls" => {
            let args = match args {
                [flag, rest @ ..] if flag == "--color=auto" => rest,
                _ => args,
            };
            let operand = match args {
                [path] if !path.starts_with('-') => Some(path.as_str()),
                [flag, path] if flag == "--" => Some(path.as_str()),
                _ => None,
            };
            if let Some(path) = operand {
                if let Some(quoted) = shell_word(path) {
                    actions.push(format!("ls -ld -- {quoted}"));
                    if let Some(parent) = Path::new(path).parent().and_then(Path::to_str) {
                        let parent = if parent.is_empty() { "." } else { parent };
                        if let Some(quoted_parent) = shell_word(parent) {
                            actions.push(format!("ls -la -- {quoted_parent}"));
                        }
                    }
                    actions.push("If the parent exists, select the correct filename or directory from its listing. Create a new directory only if you intended to create one.".into());
                }
            }
            if actions.is_empty() {
                actions.push("pwd".into());
                actions.push("ls -la".into());
                actions.push("Locate the intended path and retry using its actual name.".into());
            }
        }
        "git.upstream_missing" => {
            actions.push("git branch -vv".into());
            actions.push("git remote -v".into());
            actions.push(
                "Choose the intended remote and branch before setting upstream tracking.".into(),
            );
        }
        "apt.package_unavailable" => {
            actions.push("apt-cache policy".into());
            actions.push("Verify the package name and configured distribution repositories before installing.".into());
        }
        "docker.daemon_unavailable" => {
            actions.push("docker context show".into());
            actions.push("docker context ls".into());
            actions.push(
                "Confirm the intended Docker endpoint and daemon before changing services.".into(),
            );
        }
        "storage.allocation_failed" => {
            actions.push("df -h .".into());
            actions.push("df -i .".into());
            actions.push(
                "Check the affected filesystem and quotas before deleting or moving data.".into(),
            );
        }
        _ => {}
    }
    actions
}

/// Called after the native shell's command-not-found handler has run.
pub fn shell_missing(command: &[OsString]) {
    if std::env::var_os("TERMSENSE_BYPASS").as_deref() == Some(std::ffi::OsStr::new("1"))
        || std::env::var_os("TERMSENSE_OUTPUT").as_deref() == Some(std::ffi::OsStr::new("quiet"))
        || !super::terminal_research::is_foreground_terminal()
    {
        return;
    }
    explain_missing(command);
}

fn explain_missing(command: &[OsString]) {
    line("TermSense: Command not found.");
    if super::command_lookup::render(command) {
        return;
    }
    let program = command.first().and_then(|name| name.to_str());
    let width = terminal_width();
    if let Some((entered, correction)) = program.and_then(|name| {
        let path = std::env::var_os("PATH")?;
        super::command_typo::resolve(name, &command[1..], &path)
            .map(|correction| (name, correction))
    }) {
        line("  Likely cause: Typographical error.");
        line(&format!("  Entered command: {entered}"));
        line(&format!("  Suggested command: {}", correction.command));
        line("  Evidence:");
        if correction.transposition {
            line("    - Adjacent character transposition detected.");
        } else {
            line("    - Command names differ by one character edit.");
        }
        line(&format!(
            "    - {} is executable on PATH.",
            correction.command
        ));
        let mut suggestion = correction.command;
        if let Some((context, argument)) = correction.context.zip(command.get(1)) {
            let argument = argument.to_string_lossy();
            line(&format!("    - {argument:?} is a {context}."));
            suggestion.push(' ');
            suggestion.push_str(&argument);
        }
        line("  Suggested solution:");
        line(&format!("    {suggestion}"));
        return;
    }
    human_line(
        "  ",
        "Check the spelling, PATH and whether the command is installed.",
        width,
    );
    if let Some(name) = program.and_then(shell_word) {
        line(&format!("  Verify (manual): command -v -- {name}"));
        line(&format!("  Verify (manual): type -a -- {name}"));
        human_line("  Next:", "If neither finds the command, check the intended command's spelling or official installation instructions. Ubuntu's similarly named suggestions are not verified replacements.", width);
    }
    if (2..=3).contains(&command.len()) {
        line(
            "  For a split public name, review a search with: termsense fix --search -- WORD WORD",
        );
    }
    super::terminal_research::run_query(
        "Linux shell command not found",
        Some("shell.command_not_found"),
        width,
        None,
    );
}

fn render_model_free(
    program: &str,
    arguments: &[OsString],
    status: u8,
    text: &str,
    automatic: bool,
) {
    let started = (automatic
        && std::env::var_os("TERMSENSE_RESEARCH_TIMINGS").as_deref()
            == Some(std::ffi::OsStr::new("1")))
    .then(std::time::Instant::now);
    let arguments = utf8_arguments(arguments);
    let report = super::interpretation::analyze(
        program,
        i32::from(status),
        text,
        true,
        arguments.as_deref().unwrap_or_default(),
    );
    if report.reason == "expected_non_match" {
        return;
    }
    let width = terminal_width();
    let (symptom, check) = match report.diagnostic.as_deref() {
        Some("filesystem.path_missing") => (
            "The command could not locate the requested path or one of its parent directories.",
            Some("Verify the working directory, path spelling, parent directories, and any symbolic link targets."),
        ),
        Some("git.repository_missing") => (
            "Git could not find a repository from the requested directory.",
            Some("Verify the current directory or the directory supplied with Git's -C option. Run git status from the intended repository."),
        ),
        Some("python.module_missing") => (
            "The selected Python interpreter reported that a module was unavailable.",
            Some("Verify the active virtual environment. Pass -c 'import sys; print(sys.executable)' to the same Python command to check its interpreter."),
        ),
        _ => (
            report.symptom.unwrap_or("Insufficient evidence to explain this failure."),
            report.verification_requirement,
        ),
    };
    human_line("TermSense: ", symptom, width);
    if let Some(check) = check {
        human_line("  Check: ", check, width);
    }
    if automatic {
        if let Some(issue) = report.diagnostic.as_deref() {
            for action in local_actions(
                program,
                issue,
                arguments.as_deref().unwrap_or_default(),
                text,
            ) {
                // Preserve shell quoting and literal whitespace in copied commands.
                line(&format!("  Next: {action}"));
            }
        }
        let verification = (report.diagnostic.as_deref() == Some("git.repository_missing"))
            .then(|| git_directory_options(arguments.as_deref().unwrap_or_default()))
            .flatten()
            .map(|options| format!("git {options} rev-parse --show-toplevel"));
        super::terminal_research::run(
            program,
            text,
            &report,
            width,
            started.map(|start| start.elapsed()),
            verification.as_deref(),
        );
    }
}

fn render_syntax_failure(program: &str, args: &[OsString], status: u8, text: &str) -> bool {
    let Some(args) = utf8_arguments(args) else {
        return false;
    };
    let Some(rejection) = super::command_syntax::analyze(program, &args, status, text) else {
        return false;
    };
    use super::command_syntax::RejectionKind;
    let rejected = match rejection.kind {
        RejectionKind::Option => "an option",
        RejectionKind::Subcommand => "a subcommand",
    };
    line(&format!("TermSense: {program} rejected {rejected}."));
    if let Some(correction) = rejection.correction {
        let words = args.iter().enumerate().map(|(index, value)| {
            let value = if index == rejection.index {
                correction.replacement
            } else {
                value
            };
            // Fish and POSIX shells interpret some backslash sequences in
            // single quotes differently. Withhold a portable copy in that case.
            if value.contains('\\') {
                return None;
            }
            shell_word(value).map(|quoted| {
                if value
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-._/+".contains(&c))
                {
                    value.to_owned()
                } else {
                    quoted
                }
            })
        });
        if let Some(words) = words.collect::<Option<Vec<_>>>() {
            line(&format!("  Evidence: {}", correction.reason));
            line("  Suggested solution:");
            line(&format!("    {program} {}", words.join(" ")));
            return true;
        }
    }
    let width = terminal_width();
    human_line(
        "  Check:",
        "The program rejected the argument, and local evidence did not establish a single correction.",
        width,
    );
    super::terminal_research::run_query(
        super::web_query::query_for_syntax(program, rejection.kind),
        None,
        width,
        None,
    );
    true
}

fn render(
    executable: &std::ffi::OsStr,
    program: &str,
    arguments: &[OsString],
    status: u8,
    capture: Capture,
    syntax: bool,
    observation_root: Option<&Path>,
) {
    if !capture.complete {
        line("TermSense: incomplete stderr; diagnosis withheld.");
        return;
    }
    let Ok(text) = std::str::from_utf8(&capture.bytes) else {
        line("TermSense: stderr is not valid UTF-8; diagnosis withheld.");
        return;
    };
    let text = if program == "curl" && matches!(status, 3 | 7 | 22) {
        super::recovery::curl_diagnostic(text).unwrap_or(text)
    } else {
        text
    };
    let Some(visible) = diagnostic_text(text) else {
        line("TermSense: unsupported terminal controls; diagnosis withheld.");
        return;
    };
    let text = visible.as_ref();
    if (syntax
        || (executable == std::ffi::OsStr::new(program)
            && arguments.len() == 1
            && arguments[0]
                .to_str()
                .is_some_and(|arg| arg.starts_with("--"))))
        && render_syntax_failure(program, arguments, status, text)
    {
        return;
    }
    let advanced = std::env::var("TERMSENSE_EXPERIMENTAL").as_deref() == Ok("1");
    let automatic = syntax
        || std::env::var("TERMSENSE_AUTO_DIAGNOSIS").as_deref() == Ok("1")
        || (!advanced
            && super::terminal_research::is_foreground_terminal()
            && super::research_policy::web_enabled());
    if !advanced
        && executable.to_str().is_some_and(|executable| {
            let parser_rejection = automatic
                && utf8_arguments(arguments).is_some_and(|argv| {
                    use super::dynamic_reason::ErrorCategory;
                    let context = super::dynamic_reason::analyze(
                        executable,
                        &argv,
                        text,
                        i32::from(status),
                        None,
                        None,
                    );
                    matches!(
                        context.category,
                        ErrorCategory::InvalidOption | ErrorCategory::InvalidSubcommand
                    ) && context.rejected_argument.is_some()
                });
            let normal = observation_root.is_some()
                || parser_rejection
                || super::native_diagnostic::detect(program, i32::from(status), text).is_some()
                || super::repair_web::externally_managed(executable, arguments, status, text);
            (normal || super::recovery::supported(program))
                && super::dynamic_engine::render(
                    executable,
                    arguments,
                    status,
                    text,
                    observation_root,
                    !normal,
                )
        })
    {
        return;
    }
    if automatic || (!advanced && program == "ls") {
        render_model_free(program, arguments, status, text, automatic);
        return;
    }
    if advanced && std::env::var("TERMSENSE_INTERPRET").as_deref() == Ok("1") {
        render_structured(program, arguments, status, text);
        return;
    }
    let model = if advanced {
        super::model_discovery::discover()
    } else {
        None
    };
    let memory = if advanced {
        super::memory::configured_path()
    } else {
        None
    };
    let unified = advanced.then(|| {
        super::troubleshoot::run(
            program,
            i32::from(status),
            text,
            true,
            arguments,
            super::troubleshoot::Options {
                model: model.as_deref().filter(|p| p.is_absolute()),
                local: true,
                approve_probes: std::env::var("TERMSENSE_PROBES").as_deref() == Ok("1"),
                memory: memory.as_deref(),
                memory_model: None,
                provider: super::research::Provider::AskUbuntu,
                approved_query: None,
            },
        )
    });
    let fallback;
    let report = if let Some(unified) = &unified {
        unified
            .local_snapshot
            .as_ref()
            .map_or(&unified.diagnosis, |s| &s.diagnosis)
    } else {
        fallback = reasoning::analyze(program, i32::from(status), text, true, arguments, true);
        &fallback
    };
    if !advanced
        && matches!(
            report.outcome,
            Outcome::Unknown | Outcome::KnowledgeUnavailable
        )
        && executable.to_str().is_some_and(|executable| {
            super::dynamic_engine::render(
                executable,
                arguments,
                status,
                text,
                observation_root,
                false,
            )
        })
    {
        return;
    }
    match report.outcome {
        Outcome::Success | Outcome::ExpectedNonMatch => {}
        Outcome::Incomplete => line("TermSense: incomplete stderr; diagnosis withheld."),
        Outcome::AmbiguousStatus => {
            line("TermSense: ambiguous exit status; insufficient evidence.")
        }
        Outcome::KnowledgeUnavailable => {
            line("TermSense: knowledge unavailable; insufficient evidence.")
        }
        Outcome::ConflictingEvidence | Outcome::Unknown => {
            line("TermSense: insufficient evidence for a unique diagnosis.");
            if report.outcome == Outcome::ConflictingEvidence {
                line("  Conflicting symptom candidates; recommendations withheld.");
            }
            line("  For additional evidence, use the manual research-preview command with sanitized error text; network research requires approval.");
        }
        Outcome::PossibleIssue => {
            let Some(id) = report.selected_issue.as_deref() else {
                return;
            };
            line(&format!("TermSense: possible issue: {id} (not confirmed)."));
            let compact = std::env::var("TERMSENSE_OUTPUT").as_deref() == Ok("compact");
            if let Some(guide) = report.native_guidance {
                line(&format!("  {}", guide.symptom));
                if compact {
                    line(&format!("  Check: {}", guide.check));
                }
            } else {
                line(&format!("  {}", next_check(id)));
            }
            if !compact {
                for observation in &report.observations {
                    line(&format!("  Local check (current state): {observation}"));
                }
            }
            for command in &report.diagnostic_commands {
                line(&format!("  Diagnostic command (manual): {command}"));
                if !compact {
                    line("  Review before running; no repair executed.");
                }
            }
            if !compact {
                if let Some(advice) = report.conditional_advice {
                    line(&format!("  Possible next step: {advice}"));
                }
            }
            if let Some(risk) = report.risk {
                line(&format!("  Risk: {risk}"));
            }
        }
    }
    if let Some(unified) = unified {
        match super::neural_ood::terminal_candidate(program, i32::from(status), text) {
            Ok(Some(candidate)) => line(&format!(
                "  Calibrated V2 experimental candidate: {candidate} (unverified)."
            )),
            Ok(None) => {}
            Err(_) => line("  Calibrated V2 experimental inference unavailable."),
        }
        if let Some(hybrid) = &unified.hybrid {
            if hybrid.agreement == "conflicting_channels" {
                line("  Experimental evidence disagrees; production diagnosis unchanged.");
            } else if let Some(candidate) = &hybrid.experimental_candidate {
                line(&format!(
                    "  Experimental draft and neural agreement: {candidate} (unverified)."
                ));
            } else if let Some(candidate) = hybrid.draft.unique_id() {
                line(&format!(
                    "  Experimental draft candidate: {candidate} (unreviewed)."
                ));
            }
            if hybrid.neural.is_some() {
                line("  Native CPU model evaluated; experimental scores are not proof.");
            }
        }
        if let Some(snapshot) = &unified.local_snapshot {
            if std::env::var("TERMSENSE_OUTPUT").as_deref() != Ok("compact") {
                for probe in &snapshot.probes {
                    line(&format!(
                        "  Investigation ({}): {}",
                        probe.name, probe.observation
                    ));
                }
            }
            if snapshot.system.is_some() {
                line("  Local system metadata inspected.");
            }
            if snapshot
                .executable
                .as_ref()
                .and_then(|v| v["resolution"].as_str())
                == Some("executable_candidate")
            {
                line("  Executable candidate detected; actual version not verified.");
            }
        }
        if let Some(probe) = &unified.external_probe {
            if let Some(version) = &probe.version {
                line(&format!(
                    "  System binary version: {version} (may differ from failed executable)."
                ));
            } else {
                line(&format!("  System version probe: {}.", probe.outcome));
            }
        }
        if let Some(memory) = &unified.memory {
            if !memory.source_links.is_empty() {
                line("  Previously user-reviewed references (not verified fixes):");
                for source in &memory.source_links {
                    line(&format!("    {source}"));
                }
            }
        }
        for warning in &unified.warnings {
            line(&format!("  {warning}"));
        }
        if let Some(query) = &unified.research_query {
            line(&format!("  Research query (approval required): {query}"));
        }
    }
}

pub fn run(args: &[OsString], observation_root: Option<&Path>) -> u8 {
    run_with_capture(args, false, observation_root)
}

pub fn run_automatic_syntax(args: &[OsString]) -> u8 {
    run_with_capture(args, true, None)
}

fn run_with_capture(args: &[OsString], syntax: bool, observation_root: Option<&Path>) -> u8 {
    let Some((executable, arguments)) = args.split_first() else {
        line("TermSense: no executable supplied.");
        return 2;
    };
    let program = Path::new(executable)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    if syntax
        && (!super::terminal_research::is_foreground_terminal()
            || !super::syntax_capture::eligible(executable, program, arguments))
    {
        return exec_native(args, Some(program));
    }
    let mut command = Command::new(executable);
    if syntax {
        use std::os::unix::process::CommandExt;
        command.arg0(program);
    }
    let mut child = match command
        .args(arguments)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(error)
            if error.kind() == io::ErrorKind::NotFound
                && !program.is_empty()
                && executable.as_os_str() == std::ffi::OsStr::new(program)
                && !std::env::var_os("PATH").is_some_and(|path| {
                    std::env::split_paths(&path)
                        .take(64)
                        .any(|dir| dir.join(program).exists())
                }) =>
        {
            explain_missing(args);
            return 127;
        }
        Err(error) => return execution_error(error),
    };
    let stderr = child.stderr.take().expect("stderr was configured as piped");
    let result = if std::env::var("TERMSENSE_CAPTURE_ENGINE").as_deref() == Ok("pidfd") {
        match EventCapture::prepare(&child, &stderr) {
            Some(event) => event.run(child, stderr),
            None => threaded_capture(child, stderr),
        }
    } else {
        threaded_capture(child, stderr)
    };
    let Ok((status, capture)) = result else {
        line("TermSense: unable to obtain child exit status.");
        return 125;
    };
    let code = exit_code(&status);
    if let Some(capture) = capture {
        if code != 0 && status.signal().is_none() {
            render(
                executable,
                program,
                arguments,
                code,
                capture,
                syntax,
                observation_root,
            );
        }
    }
    finish_status(status)
}

fn threaded_capture(
    mut child: Child,
    stderr: ChildStderr,
) -> io::Result<(ExitStatus, Option<Capture>)> {
    let (tx, rx) = mpsc::sync_channel(1);
    let reader = std::thread::Builder::new()
        .name("termsense-stderr".into())
        .spawn(move || {
            let _ = tx.send(forward(stderr));
        });
    if reader.is_err() {
        return child.wait().map(|status| (status, None));
    }
    let status = child.wait()?;
    Ok((status, rx.recv_timeout(DRAIN_GRACE).ok()))
}

// Experimental event path. A potentially backpressured terminal or output
// pipe retains the existing reader thread so child-exit observation is not
// coupled to a blocking stderr write. Regular files and /dev/null are the
// initial benchmark scope; slow filesystems can still block writes.
struct EventCapture {
    pidfd: std::os::fd::OwnedFd,
}

impl EventCapture {
    fn prepare(child: &Child, stderr: &ChildStderr) -> Option<Self> {
        use std::os::fd::{AsRawFd, FromRawFd};
        use std::os::unix::fs::{FileTypeExt, MetadataExt};

        let output = std::fs::metadata("/proc/self/fd/2").ok()?;
        if !output.is_file()
            && !(output.file_type().is_char_device()
                && std::fs::metadata("/dev/null").ok()?.rdev() == output.rdev())
        {
            return None;
        }
        // SAFETY: pidfd_open takes a live child PID and zero flags. A
        // successful syscall returns a newly owned descriptor.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, child.id(), 0u32) };
        if fd < 0 {
            return None;
        }
        // SAFETY: the successful syscall returned a fresh descriptor.
        let pidfd = unsafe { std::os::fd::OwnedFd::from_raw_fd(fd as i32) };
        // SAFETY: stderr owns a live read descriptor. Only the parent read
        // end is changed, not the child's write end.
        let flags = unsafe { libc::fcntl(stderr.as_raw_fd(), libc::F_GETFL) };
        if flags < 0
            || unsafe { libc::fcntl(stderr.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) }
                < 0
        {
            return None;
        }
        Some(Self { pidfd })
    }

    fn run(
        self,
        mut child: Child,
        mut stderr: ChildStderr,
    ) -> io::Result<(ExitStatus, Option<Capture>)> {
        use std::os::fd::AsRawFd;
        let mut capture = Capture {
            bytes: Vec::new(),
            complete: true,
        };
        let mut output_ok = true;
        let mut chunk = [0_u8; 8192];
        let mut exited = None;
        let mut deadline: Option<Instant> = None;
        loop {
            // Recompute the deadline even during continuous descendant output.
            let timeout = if let Some(end) = deadline {
                let remaining = end.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Ok((exited.expect("deadline follows exit"), None));
                }
                remaining.as_millis().max(1) as i32
            } else {
                -1
            };
            let mut fds = [
                libc::pollfd {
                    fd: stderr.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: if exited.is_some() {
                        -1
                    } else {
                        self.pidfd.as_raw_fd()
                    },
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            // SAFETY: poll receives two initialized descriptors and a bounded
            // timeout (or -1 while the original child is alive).
            let ready = unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout) };
            if ready < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                drop(stderr);
                return match exited {
                    Some(status) => Ok((status, None)),
                    None => child.wait().map(|status| (status, None)),
                };
            }
            if fds[1].revents != 0 && exited.is_none() {
                exited = Some(child.wait()?);
                deadline = Some(Instant::now() + DRAIN_GRACE);
            }
            if fds[0].revents == 0 {
                continue;
            }
            match stderr.read(&mut chunk) {
                Ok(0) => {
                    let status = match exited {
                        Some(status) => status,
                        None => child.wait()?,
                    };
                    return Ok((status, Some(capture)));
                }
                Ok(n) => {
                    if output_ok && io::stderr().write_all(&chunk[..n]).is_err() {
                        output_ok = false;
                        capture.complete = false;
                    }
                    let keep = n.min(MAX_CAPTURE - capture.bytes.len());
                    capture.bytes.extend_from_slice(&chunk[..keep]);
                    if keep != n {
                        capture.complete = false;
                    }
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                    ) => {}
                Err(_) => {
                    capture.complete = false;
                    drop(stderr);
                    let status = match exited {
                        Some(status) => status,
                        None => child.wait()?,
                    };
                    return Ok((status, Some(capture)));
                }
            }
        }
    }
}

pub fn run_passthrough(args: &[OsString]) -> u8 {
    exec_native(args, None)
}

fn exec_native(args: &[OsString], arg0: Option<&str>) -> u8 {
    use std::os::unix::process::CommandExt;
    let Some((executable, arguments)) = args.split_first() else {
        line("TermSense: no executable supplied.");
        return 2;
    };
    let mut command = Command::new(executable);
    if let Some(name) = arg0 {
        command.arg0(name);
    }
    execution_error(command.args(arguments).exec())
}

fn execution_error(error: io::Error) -> u8 {
    if error.kind() == io::ErrorKind::NotFound {
        line("TermSense: executable or required interpreter not found (exit 127).");
        line("  Check: command spelling, PATH and interpreter availability.");
        127
    } else {
        line("TermSense: could not execute command (exit 126).");
        126
    }
}

fn exit_code(status: &std::process::ExitStatus) -> u8 {
    let value = status
        .code()
        .or_else(|| status.signal().map(|signal| 128 + signal))
        .unwrap_or(125);
    u8::try_from(value).unwrap_or(125)
}

fn finish_status(status: std::process::ExitStatus) -> u8 {
    if let Some(signal) = status.signal() {
        // SAFETY: signal originated from waitpid. The mask is initialized
        // before use and only the calling thread's mask is changed.
        unsafe {
            let mut mask = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
            if libc::sigemptyset(mask.as_mut_ptr()) == 0 {
                let mut mask = mask.assume_init();
                if libc::sigaddset(&mut mask, signal) == 0 {
                    let handler = libc::signal(signal, libc::SIG_DFL);
                    if (signal == libc::SIGKILL || handler != libc::SIG_ERR)
                        && libc::pthread_sigmask(libc::SIG_UNBLOCK, &mask, std::ptr::null_mut())
                            == 0
                    {
                        libc::raise(signal);
                    }
                }
            }
        }
    }
    exit_code(&status)
}

#[cfg(test)]
mod local_action_tests {
    use super::*;

    #[test]
    fn git_uses_original_directory_not_the_current_one() {
        let args = vec!["-C".into(), "/tmp".into(), "status".into()];
        let actions = local_actions("git", "git.repository_missing", &args, "");
        assert_eq!(actions[0], "git -C '/tmp' rev-parse --show-toplevel");
    }

    #[test]
    fn missing_path_suggests_parent_listing_without_creating_it() {
        let args = vec!["/nonexistent_directory_123".into()];
        let actions = local_actions("ls", "filesystem.path_missing", &args, "");
        assert_eq!(actions[0], "ls -ld -- '/nonexistent_directory_123'");
        assert_eq!(actions[1], "ls -la -- '/'");
    }

    #[test]
    fn python_does_not_guess_a_package_from_import_name() {
        let actions = local_actions(
            "python3",
            "python.module_missing",
            &[],
            "ModuleNotFoundError: No module named 'nonexistent_module_123'",
        );
        assert!(actions
            .iter()
            .any(|a| a.contains("Missing import: nonexistent_module_123")));
        assert!(!actions
            .iter()
            .any(|a| a.contains("pip install nonexistent_module_123")));
    }

    #[test]
    fn shell_operands_are_quoted_and_control_characters_rejected() {
        assert_eq!(shell_word("a'b").as_deref(), Some("'a'\\''b'"));
        assert!(shell_word("a\nb").is_none());
        assert!(shell_word("a\x1b[2J").is_none());
    }
}
