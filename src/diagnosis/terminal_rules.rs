//! Conservative terminal-only symptom signatures.
//! Kept separate from the frozen training corpus. A match is not a root cause.

pub(super) fn candidates(program: &str, text: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    let mut add = |id| {
        if !found.contains(&id) {
            found.push(id);
        }
    };
    let last = text.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("");
    let python = matches!(program, "python" | "python3");
    let program_prefix = format!("{program}:");
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        let trimmed = lower.trim_start();
        if program == "git" && trimmed.starts_with("fatal:") {
            if trimmed.contains("not a git repository") {
                add("git.repository_missing");
            }
            if trimmed.contains("authentication failed") {
                add("git.authentication_failure");
            }
            if trimmed.contains("refusing to merge unrelated histories") {
                add("git.unrelated_histories");
            }
        }
        if matches!(program, "apt" | "apt-get")
            && trimmed.starts_with("e:")
            && trimmed.contains("no packages found")
        {
            add("apt.package_unavailable");
        }
        if program == "git" && trimmed.starts_with("error:")
            && trimmed.contains("local changes")
            && trimmed.contains("would be overwritten")
        {
            add("git.dirty_worktree");
        }
        if matches!(program, "cat" | "head" | "tail" | "stat" | "wc" | "ls")
            && trimmed.starts_with(program_prefix.as_str())
        {
            if trimmed.ends_with("not a directory") {
                add("filesystem.not_directory");
            }
            if trimmed.ends_with("is a directory") {
                add("filesystem.is_directory");
            }
            if trimmed.ends_with("too many levels of symbolic links") {
                add("filesystem.symlink_loop");
            }
            if trimmed.ends_with("file name too long") {
                add("filesystem.name_too_long");
            }
        }
        if program == "node" && line.starts_with("TypeError:") {
            add("node.type_error");
        }
    }
    // Only the terminal exception line is used for these Python rules;
    // source lines and historical exceptions are not treated as current errors.
    if python {
        if last.starts_with("SyntaxError:") || last.starts_with("IndentationError:")
            || last.starts_with("TabError:")
        {
            add("python.syntax_error");
        } else if last.starts_with("TypeError:") {
            add("python.type_error");
        } else if last.starts_with("ValueError:") {
            add("python.value_error");
        } else if last.starts_with("ImportError:") && last.contains("cannot import name") {
            if last.contains("partially initialized module") {
                add("python.circular_import");
            } else {
                add("python.import_symbol_missing");
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::candidates;

    #[test]
    fn program_scope_and_terminal_exception_are_required() {
        assert!(candidates("cat", "TypeError: example").is_empty());
        assert!(candidates("python3", "TypeError: old\nRuntimeError: current").is_empty());
        assert_eq!(candidates("python3", "Traceback\nValueError: bad"), ["python.value_error"]);
        assert_eq!(candidates("git", "fatal: not a git repository"), ["git.repository_missing"]);
    }

    #[test]
    fn distinguish_missing_symbol_from_circular_import() {
        assert_eq!(candidates("python3", "ImportError: cannot import name x"), ["python.import_symbol_missing"]);
        assert_eq!(candidates("python3", "ImportError: cannot import name x from partially initialized module y"), ["python.circular_import"]);
    }
}
