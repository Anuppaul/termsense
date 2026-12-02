//! Conservative terminal-only symptom signatures.
//! Kept separate from the frozen training corpus. A match is not a root cause.

pub(super) fn matches(program: &str, text: &str) -> Vec<(&'static str, usize)> {
    let mut found = Vec::new();
    let mut add = |id, line| found.push((id, line));
    let mut last_asserted = None;
    let python = matches!(program, "python" | "python3");
    let program_prefix = format!("{program}:");
    for (index, line) in text.lines().enumerate() {
        if !super::assertion::eligible(line) {
            continue;
        }
        let number = index + 1;
        last_asserted = Some((number, line));
        let lower = line.to_ascii_lowercase();
        let trimmed = lower.trim_start();
        if program == "git" && trimmed.starts_with("fatal:") {
            if trimmed.contains("not a git repository") {
                add("git.repository_missing", number);
            }
            if trimmed.contains("authentication failed") {
                add("git.authentication_failure", number);
            }
            if trimmed.contains("refusing to merge unrelated histories") {
                add("git.unrelated_histories", number);
            }
        }
        if matches!(program, "apt" | "apt-get")
            && trimmed.starts_with("e:")
            && trimmed.contains("no packages found")
        {
            add("apt.package_unavailable", number);
        }
        if program == "git"
            && trimmed.starts_with("error:")
            && trimmed.contains("local changes")
            && trimmed.contains("would be overwritten")
        {
            add("git.dirty_worktree", number);
        }
        if matches!(program, "cat" | "head" | "tail" | "stat" | "wc" | "ls")
            && trimmed.starts_with(program_prefix.as_str())
        {
            if trimmed.ends_with("not a directory") {
                add("filesystem.not_directory", number);
            }
            if trimmed.ends_with("is a directory") {
                add("filesystem.is_directory", number);
            }
            if trimmed.ends_with("too many levels of symbolic links") {
                add("filesystem.symlink_loop", number);
            }
            if trimmed.ends_with("file name too long") {
                add("filesystem.name_too_long", number);
            }
        }
        if program == "node" && line.starts_with("TypeError:") {
            add("node.type_error", number);
        }
    }
    // Only the terminal exception line is used for these Python rules;
    // source lines and historical exceptions are not treated as current errors.
    if let Some((number, last)) = last_asserted.filter(|_| python) {
        if last.starts_with("SyntaxError:")
            || last.starts_with("IndentationError:")
            || last.starts_with("TabError:")
        {
            add("python.syntax_error", number);
        } else if last.starts_with("TypeError:") {
            add("python.type_error", number);
        } else if last.starts_with("ValueError:") {
            add("python.value_error", number);
        } else if last.starts_with("ImportError:") && last.contains("cannot import name") {
            if last.contains("partially initialized module") {
                add("python.circular_import", number);
            } else {
                add("python.import_symbol_missing", number);
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn program_scope_and_terminal_exception_are_required() {
        assert!(matches("cat", "TypeError: example").is_empty());
        assert!(matches("python3", "TypeError: old\nRuntimeError: current").is_empty());
        assert_eq!(
            matches("python3", "Traceback\nValueError: bad"),
            [("python.value_error", 2)]
        );
        assert_eq!(
            matches("git", "fatal: not a git repository"),
            [("git.repository_missing", 1)]
        );
    }

    #[test]
    fn distinguish_missing_symbol_from_circular_import() {
        assert_eq!(
            matches("python3", "ImportError: cannot import name x"),
            [("python.import_symbol_missing", 1)]
        );
        assert_eq!(
            matches(
                "python3",
                "ImportError: cannot import name x from partially initialized module y"
            ),
            [("python.circular_import", 1)]
        );
    }
}
