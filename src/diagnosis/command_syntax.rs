//! Command-specific syntax diagnostics for verified external invocations.

use super::command_typo::{single_edit, Edit};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum RejectionKind {
    Option,
    Subcommand,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Correction {
    pub(super) replacement: &'static str,
    pub(super) reason: &'static str,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Rejection {
    pub(super) index: usize,
    pub(super) kind: RejectionKind,
    pub(super) correction: Option<Correction>,
}

// Only skip arguments whose top-level grammar is known. A script, separator,
// or unrecognized flag stops traversal rather than exposing later operands.
pub(super) fn top_level_index(program: &str, arguments: &[String]) -> Option<usize> {
    let mut index = usize::from(
        program == "cargo"
            && arguments
                .first()
                .is_some_and(|arg| arg.starts_with('+') && arg.len() > 1),
    );
    while let Some(argument) = arguments.get(index).map(String::as_str) {
        index += match (program, argument) {
            (_, "--" | "-") | ("python" | "python3", "-c" | "-m") => return None,
            ("git", "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace")
            | (
                "docker",
                "--context" | "-c" | "--host" | "-H" | "--config" | "--log-level" | "-l",
            )
            | ("python" | "python3", "-W" | "-X") => 2,
            (
                "git",
                "-p" | "--paginate" | "-P" | "--no-pager" | "--no-optional-locks" | "--bare",
            )
            | ("docker", "--debug" | "-D" | "--tls" | "--tlsverify")
            | ("systemctl", "--user" | "--system" | "--no-pager" | "--no-ask-password")
            | ("python" | "python3", "-I" | "-B" | "-E" | "-s" | "-S" | "-u") => 1,
            ("git", arg)
                if ["--git-dir=", "--work-tree=", "--namespace="]
                    .iter()
                    .any(|prefix| arg.starts_with(prefix)) =>
            {
                1
            }
            ("docker", arg)
                if ["--context=", "--host=", "--config=", "--log-level="]
                    .iter()
                    .any(|prefix| arg.starts_with(prefix)) =>
            {
                1
            }
            ("python" | "python3", arg) if arg.starts_with("-W") || arg.starts_with("-X") => 1,
            _ => return Some(index),
        };
    }
    None
}

enum Hint<'a> {
    Absent,
    Candidate(&'a str),
    Ambiguous,
}

impl Hint<'_> {
    fn permits(&self, candidate: &str) -> bool {
        match self {
            Self::Absent => true,
            Self::Candidate(hint) => *hint == candidate,
            Self::Ambiguous => false,
        }
    }
}

fn exact_index(arguments: &[String], token: &str) -> Option<usize> {
    let mut positions = arguments
        .iter()
        .take_while(|argument| argument.as_str() != "--")
        .enumerate()
        .filter(|(_, argument)| argument.as_str() == token)
        .map(|(index, _)| index);
    let first = positions.next()?;
    positions.next().is_none().then_some(first)
}

fn usage_for(stderr: &str, program: &str) -> bool {
    stderr.lines().skip(1).any(|line| {
        line.strip_prefix("usage: ")
            .or_else(|| line.strip_prefix("Usage: "))
            .and_then(|usage| usage.split_ascii_whitespace().next())
            .is_some_and(|program_in_usage| program_in_usage.rsplit('/').next() == Some(program))
    })
}

fn native_hint<'a>(stderr: &'a str, prefix: &str, suffix: char) -> Hint<'a> {
    let mut hints = stderr
        .lines()
        .skip(1)
        .filter_map(|line| line.trim().strip_prefix(prefix));
    match (hints.next(), hints.next()) {
        (None, _) => Hint::Absent,
        (Some(candidate), None) => candidate
            .strip_suffix(suffix)
            .map_or(Hint::Ambiguous, Hint::Candidate),
        _ => Hint::Ambiguous,
    }
}

fn git_hint(stderr: &str) -> Hint<'_> {
    let mut lines = stderr.lines().skip(1);
    match lines.find(|line| line.starts_with("The most similar command")) {
        Some("The most similar command is") => lines
            .next()
            .map(|candidate| Hint::Candidate(candidate.trim()))
            .unwrap_or(Hint::Ambiguous),
        Some(_) => Hint::Ambiguous,
        None => Hint::Absent,
    }
}

fn subcommand_error<'a>(
    program: &str,
    status: u8,
    stderr: &'a str,
    line: &'a str,
) -> Option<(&'a str, Hint<'a>)> {
    match (program, status) {
        ("git", 1) => Some((
            line.strip_prefix("git: '")?
                .strip_suffix("' is not a git command. See 'git --help'.")?,
            git_hint(stderr),
        )),
        ("docker", 1) => Some((
            line.strip_prefix("docker: unknown command: docker ")
                .or_else(|| {
                    line.strip_prefix("docker: '")?
                        .strip_suffix("' is not a docker command.")
                })?,
            Hint::Absent,
        )),
        ("cargo", 101) => Some((
            line.strip_prefix("error: no such command: `")?
                .strip_suffix('`')?,
            native_hint(stderr, "help: a command with a similar name exists: `", '`'),
        )),
        ("systemctl", 1) => {
            let verb = line.strip_prefix("Unknown command verb '")?;
            if let Some((token, candidate)) = verb.split_once("', did you mean '") {
                Some((token, Hint::Candidate(candidate.strip_suffix("'?")?)))
            } else {
                Some((verb.strip_suffix("'.")?, Hint::Absent))
            }
        }
        _ => None,
    }
}

fn option_error<'a>(
    program: &str,
    status: u8,
    stderr: &'a str,
    line: &'a str,
) -> Option<(&'a str, Hint<'a>)> {
    match (program, status) {
        ("git", 129) if usage_for(stderr, program) => {
            Some((line.strip_prefix("unknown option: ")?, Hint::Absent))
        }
        ("python" | "python3", 2) if usage_for(stderr, program) => {
            let token = line
                .strip_prefix("Unknown option: ")
                .or_else(|| line.strip_prefix("unknown option "))?;
            Some((token, Hint::Absent))
        }
        ("cargo", 1 | 101) | ("ls", 2) if usage_for(stderr, program) => Some((
            line.strip_prefix("error: unexpected argument '")?
                .strip_suffix("' found")?,
            native_hint(stderr, "tip: a similar argument exists: '", '\''),
        )),
        ("ls", 2) => {
            let try_help = stderr
                .lines()
                .nth(1)
                .is_some_and(|line| line == "Try 'ls --help' for more information.");
            if !try_help {
                return None;
            }
            if let Some((token, _)) = line
                .strip_prefix("ls: option '")
                .and_then(|entry| entry.split_once("' is ambiguous; possibilities: "))
            {
                return Some((token, Hint::Ambiguous));
            }
            Some((
                line.strip_prefix("ls: unrecognized option '")?
                    .strip_suffix('\'')?,
                Hint::Absent,
            ))
        }
        ("systemctl", 1) => Some((
            line.strip_prefix("systemctl: unrecognized option '")?
                .strip_suffix('\'')?,
            Hint::Absent,
        )),
        ("docker", 1 | 125) if usage_for(stderr, program) => {
            Some((line.strip_prefix("unknown flag: ")?, Hint::Absent))
        }
        _ => None,
    }
}

// Alternatives are included even when TermSense has no suitable local
// solution for them. A second schema match must never be silently discarded.
fn unique_edit(
    token: &str,
    candidates: &'static [&'static str],
    hint: &Hint<'_>,
) -> Option<Correction> {
    if candidates.contains(&token) {
        return None;
    }
    let mut matches = candidates.iter().filter_map(|candidate| {
        single_edit(token.as_bytes(), candidate.as_bytes()).map(|edit| (*candidate, edit))
    });
    let (replacement, edit) = matches.next()?;
    if matches.next().is_some() || !hint.permits(replacement) {
        return None;
    }
    Some(Correction {
        replacement,
        reason: match edit {
            Edit::Transposition => "Adjacent character transposition in the rejected token.",
            Edit::Other => {
                "The rejected token differs from the known syntax by one character edit."
            }
        },
    })
}

fn subcommand_correction(
    program: &str,
    token: &str,
    tail: &[String],
    hint: &Hint<'_>,
) -> Option<Correction> {
    let candidates: &[_] = match program {
        "git" => &[
            "branch", "status", "stash", "stage", "switch", "show", "blame",
        ],
        "docker" => &["container", "context", "config"],
        "cargo" => &[
            "build", "b", "bench", "check", "clean", "fix", "run", "test",
        ],
        "systemctl" => &["status", "start", "stop", "show", "restart"],
        _ => return None,
    };
    let correction = unique_edit(token, candidates, hint)?;
    match (program, correction.replacement) {
        ("git", "status") | ("cargo", "build") | ("systemctl", "status") => Some(correction),
        ("git", "branch") if tail.is_empty() => Some(correction),
        ("docker", "container") => {
            let (subcommand, flags) = tail.split_first()?;
            let listing = matches!(subcommand.as_str(), "ls" | "list" | "ps");
            let known_switches = flags.iter().all(|flag| {
                matches!(
                    flag.as_str(),
                    "-a" | "--all"
                        | "-q"
                        | "--quiet"
                        | "-s"
                        | "--size"
                        | "-l"
                        | "--latest"
                        | "--no-trunc"
                )
            });
            (listing && known_switches).then_some(correction)
        }
        _ => None,
    }
}

fn option_correction(
    program: &str,
    token: &str,
    tail: &[String],
    hint: &Hint<'_>,
) -> Option<Correction> {
    if program == "ls" {
        // "--al" is also close to "--all" and can be ambiguous on some
        // implementations. Only an explicit native recommendation establishes
        // that the user can repeat the shorter grouped form.
        return (token == "--al" && matches!(hint, Hint::Candidate("-al"))).then_some(Correction {
            replacement: "-al",
            reason: "The installed ls explicitly suggests the grouped -a and -l options.",
        });
    }
    if !tail.is_empty() {
        return None;
    }
    let candidates: &[_] = match program {
        "git" => &["--help", "--version", "--bare", "--exec-path", "--no-pager"],
        "cargo" => &[
            "--version",
            "--help",
            "--verbose",
            "--list",
            "--quiet",
            "--frozen",
            "--locked",
            "--offline",
        ],
        "python" | "python3" => &[
            "--version",
            "--help",
            "--help-env",
            "--help-xoptions",
            "--help-all",
        ],
        _ => return None,
    };
    unique_edit(token, candidates, hint)
        .filter(|correction| matches!(correction.replacement, "--version" | "--help"))
}

pub(super) fn analyze(
    program: &str,
    arguments: &[String],
    status: u8,
    stderr: &str,
) -> Option<Rejection> {
    let line = stderr.lines().next()?;
    let top = top_level_index(program, arguments)?;
    if let Some((token, hint)) = subcommand_error(program, status, stderr, line) {
        if arguments[top] != token || token.starts_with('-') {
            return None;
        }
        return Some(Rejection {
            index: top,
            kind: RejectionKind::Subcommand,
            correction: subcommand_correction(program, token, &arguments[top + 1..], &hint),
        });
    }
    let (token, hint) = option_error(program, status, stderr, line)?;
    if !token.starts_with('-') {
        return None;
    }
    let index = if matches!(program, "ls" | "cargo" | "docker") {
        exact_index(&arguments[top..], token)? + top
    } else {
        (arguments[top] == token).then_some(top)?
    };
    Some(Rejection {
        index,
        kind: RejectionKind::Option,
        correction: (index == top)
            .then(|| option_correction(program, token, &arguments[index + 1..], &hint))
            .flatten(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(argv: &[&str]) -> Vec<String> {
        argv.iter().map(|argument| (*argument).to_owned()).collect()
    }

    #[test]
    fn confirmed_subcommands_replace_only_the_rejected_token() {
        for (program, argv, status, stderr, index, replacement) in [
            (
                "git",
                &["stats"][..],
                1,
                "git: 'stats' is not a git command. See 'git --help'.\n\nThe most similar command is\n\tstatus\n",
                0,
                "status",
            ),
            (
                "git",
                &["-C", "/tmp", "-C", "directory with spaces", "brach"][..],
                1,
                "git: 'brach' is not a git command. See 'git --help'.\n\nThe most similar command is\n\tbranch\n",
                4,
                "branch",
            ),
            (
                "docker",
                &["--context", "example", "contaner", "ls", "-a"][..],
                1,
                "docker: unknown command: docker contaner\n\nRun 'docker --help' for more information\n",
                2,
                "container",
            ),
            (
                "cargo",
                &["+stable", "bild", "--locked"][..],
                101,
                "error: no such command: `bild`\n\nhelp: a command with a similar name exists: `build`\n",
                1,
                "build",
            ),
            (
                "systemctl",
                &["--user", "stats", "example.service"][..],
                1,
                "Unknown command verb 'stats', did you mean 'status'?\n",
                1,
                "status",
            ),
        ] {
            let result = analyze(program, &arguments(argv), status, stderr).unwrap();
            assert_eq!(result.kind, RejectionKind::Subcommand);
            assert_eq!(result.index, index, "{program} {argv:?}");
            assert_eq!(result.correction.unwrap().replacement, replacement);
        }
    }

    #[test]
    fn confirmed_long_options_and_short_group_have_distinct_evidence() {
        for (program, argv, status, stderr, replacement) in [
            (
                "python3",
                &["--versoin"][..],
                2,
                "Unknown option: --versoin\nusage: /usr/bin/python3 [option] ... [-c cmd | -m mod | file | -] [arg] ...\n",
                "--version",
            ),
            (
                "python3",
                &["--versoin"][..],
                2,
                "unknown option --versoin\nusage: python3 [option] ... [-c cmd | -m mod | file | -] [arg] ...\n",
                "--version",
            ),
            (
                "git",
                &["--hlep"][..],
                129,
                "unknown option: --hlep\nusage: git [-v | --version] [-h | --help]\n",
                "--help",
            ),
            (
                "cargo",
                &["--versoin"][..],
                1,
                "error: unexpected argument '--versoin' found\n\n  tip: a similar argument exists: '--version'\n\nUsage: cargo [+toolchain] [OPTIONS] [COMMAND]\n",
                "--version",
            ),
            (
                "ls",
                &["--al", "--", "--al"][..],
                2,
                "error: unexpected argument '--al' found\n\ntip: a similar argument exists: '-al'\n\nUsage: ls [OPTION]... [FILE]...\n",
                "-al",
            ),
        ] {
            let result = analyze(program, &arguments(argv), status, stderr).unwrap();
            assert_eq!(result.kind, RejectionKind::Option);
            assert_eq!(result.index, 0);
            assert_eq!(result.correction.unwrap().replacement, replacement);
        }
    }

    #[test]
    fn ambiguity_conflicting_native_hints_and_novel_tokens_defer_to_research() {
        for (program, argv, status, stderr) in [
            (
                "git",
                &["stase"][..],
                1,
                "git: 'stase' is not a git command. See 'git --help'.\n",
            ),
            (
                "git",
                &["totally-new"][..],
                1,
                "git: 'totally-new' is not a git command. See 'git --help'.\n",
            ),
            (
                "systemctl",
                &["stats"][..],
                1,
                "Unknown command verb 'stats', did you mean 'start'?\n",
            ),
            (
                "ls",
                &["--al"][..],
                2,
                "error: unexpected argument '--al' found\n\ntip: a similar argument exists: '--all'\n\nUsage: ls [OPTION]... [FILE]...\n",
            ),
            (
                "ls",
                &["--al"][..],
                2,
                "ls: option '--al' is ambiguous; possibilities: '--all' '--almost-all'\nTry 'ls --help' for more information.\n",
            ),
            (
                "cargo",
                &["check", "--totally-new"][..],
                1,
                "error: unexpected argument '--totally-new' found\n\nUsage: cargo check [OPTIONS]\n",
            ),
            (
                "python3",
                &["--totally-new"][..],
                2,
                "Unknown option: --totally-new\nusage: python3 [option] ... [-c cmd | -m mod | file | -] [arg] ...\n",
            ),
        ] {
            let result = analyze(program, &arguments(argv), status, stderr).unwrap();
            assert!(result.correction.is_none(), "{program} {argv:?}");
        }
    }

    #[test]
    fn malformed_suffixes_do_not_establish_an_actionable_subcommand() {
        for (program, argv, status, stderr) in [
            (
                "docker",
                &["contaner", "ls", "unexpected-operand"][..],
                1,
                "docker: unknown command: docker contaner",
            ),
            (
                "git",
                &["brach", "-D", "example"][..],
                1,
                "git: 'brach' is not a git command. See 'git --help'.",
            ),
        ] {
            let result = analyze(program, &arguments(argv), status, stderr).unwrap();
            assert!(result.correction.is_none(), "{program} {argv:?}");
        }
    }

    #[test]
    fn success_non_native_messages_and_positional_tokens_supply_no_confirmation() {
        const GIT: &str = "git: 'stats' is not a git command. See 'git --help'.";
        const PYTHON: &str = "Unknown option: --versoin\nusage: python3 [option] ... [-c cmd | -m mod | file | -] [arg] ...";
        const LS: &str = "ls: unrecognized option '--al'\nTry 'ls --help' for more information.";
        for (program, argv, status, stderr) in [
            ("git", &["stats"][..], 0, GIT),
            ("git", &["status"][..], 1, GIT),
            ("git", &["-C", "stats"][..], 1, GIT),
            (
                "git",
                &["-c", "alias.stats=status", "status", "stats"][..],
                1,
                GIT,
            ),
            ("git", &["status", "--", "stats"][..], 1, GIT),
            (
                "git",
                &["stats"][..],
                1,
                "hook failed\ngit: 'stats' is not a git command. See 'git --help'.",
            ),
            ("git", &["stats"][..], 1, "plugin stats failed"),
            ("custom", &["stats"][..], 1, GIT),
            ("python3", &["script.py", "--versoin"][..], 2, PYTHON),
            ("python3", &["-m", "--versoin"][..], 2, PYTHON),
            ("python3", &["-W", "--versoin"][..], 2, PYTHON),
            ("python3", &["--versoin"][..], 1, PYTHON),
            (
                "python3",
                &["--versoin"][..],
                2,
                "Unknown option: --versoin",
            ),
            ("ls", &["--", "--al"][..], 2, LS),
            (
                "ls",
                &["--color", "--al"][..],
                2,
                "ls: invalid argument '--al' for '--color'\n",
            ),
        ] {
            assert!(
                analyze(program, &arguments(argv), status, stderr).is_none(),
                "{program} {argv:?}"
            );
        }
    }
}
