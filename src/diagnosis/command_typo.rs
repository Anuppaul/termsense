//! Conservative corrections for the interactive command-not-found hook.
use std::collections::HashSet;
use std::ffi::{CString, OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

const MAX_PATH_DIRS: usize = 64;
const MAX_PATH_ENTRIES: usize = 16_384;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Edit {
    Other,
    Transposition,
}

pub(super) struct Correction {
    pub(super) command: String,
    pub(super) context: Option<&'static str>,
    pub(super) transposition: bool,
}

fn command_name(name: &str) -> bool {
    (3..=64).contains(&name.len())
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'+'))
}

// Damerau–Levenshtein distance specialized to radius one. A second edit
// always exceeds the confidence threshold, so there is no matrix to build.
pub(super) fn single_edit(left: &[u8], right: &[u8]) -> Option<Edit> {
    let prefix = left.iter().zip(right).take_while(|(a, b)| a == b).count();
    let (left, right) = (&left[prefix..], &right[prefix..]);
    match (left, right) {
        ([_, suffix @ ..], other) if suffix == other => Some(Edit::Other),
        (other, [_, suffix @ ..]) if suffix == other => Some(Edit::Other),
        ([_, a @ ..], [_, b @ ..]) if a == b => Some(Edit::Other),
        ([a, b, rest @ ..], [c, d, tail @ ..]) if a == d && b == c && rest == tail => {
            Some(Edit::Transposition)
        }
        _ => None,
    }
}

fn argument_context(command: &str, arguments: &[OsString]) -> Option<&'static str> {
    let [argument] = arguments else {
        return None;
    };
    match (command, argument.to_str()?) {
        ("git", "status" | "log" | "diff" | "show") => Some("valid Git subcommand"),
        ("docker", "ps" | "images" | "version") => Some("valid Docker subcommand"),
        ("systemctl", "status" | "list-units" | "list-unit-files") => {
            Some("valid systemctl subcommand")
        }
        ("cargo", "check" | "metadata") => Some("valid Cargo subcommand"),
        ("apt", "--version") => Some("supported APT option"),
        ("python" | "python3", "--version") => Some("supported Python option"),
        ("cargo", "--version") => Some("supported Cargo option"),
        ("docker", "--version") => Some("supported Docker option"),
        ("git", "--version") => Some("supported Git option"),
        ("systemctl", "--version") => Some("supported systemctl option"),
        _ => None,
    }
}

pub(super) fn executable(path: &Path) -> bool {
    if !fs::metadata(path).is_ok_and(|metadata| metadata.is_file()) {
        return false;
    }
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: the path is NUL-terminated and lives throughout the call.
    unsafe { libc::faccessat(libc::AT_FDCWD, path.as_ptr(), libc::X_OK, libc::AT_EACCESS) == 0 }
}

pub(super) fn resolve(entered: &str, arguments: &[OsString], path: &OsStr) -> Option<Correction> {
    if !command_name(entered) || arguments.len() > 1 {
        return None;
    }
    let mut candidates = HashSet::new();
    let mut best: Option<(Edit, Correction)> = None;
    let mut tied = false;
    let mut scanned = 0;
    for (index, directory) in std::env::split_paths(path).enumerate() {
        if index == MAX_PATH_DIRS {
            return None;
        }
        let directory = if directory.as_os_str().is_empty() {
            Path::new(".")
        } else {
            &directory
        };
        let Ok(entries) = fs::read_dir(directory) else {
            continue;
        };
        for entry in entries {
            scanned += 1;
            if scanned > MAX_PATH_ENTRIES {
                return None;
            }
            let entry = entry.ok()?;
            let name = entry.file_name();
            let Some(name) = name.to_str().filter(|name| command_name(name)) else {
                continue;
            };
            if name == entered && executable(&entry.path()) {
                return None;
            }
            let Some(edit) = single_edit(entered.as_bytes(), name.as_bytes()) else {
                continue;
            };
            let context = argument_context(name, arguments);
            // Require a recognized argument, or a unique transposition when
            // there are no arguments to corroborate the spelling.
            if !(context.is_some() || arguments.is_empty() && edit == Edit::Transposition)
                || candidates.contains(name)
                || !executable(&entry.path())
            {
                continue;
            }
            candidates.insert(name.to_owned());
            match &best {
                Some((rank, _)) if edit < *rank => (),
                Some((rank, _)) if edit == *rank => tied = true,
                _ => {
                    best = Some((
                        edit,
                        Correction {
                            command: name.to_owned(),
                            context,
                            transposition: edit == Edit::Transposition,
                        },
                    ));
                    tied = false;
                }
            }
        }
    }
    if tied {
        return None;
    }
    best.map(|(_, correction)| correction)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn radius_one_handles_all_edit_types_and_rejects_two_edits() {
        assert!(single_edit(b"gti", b"git") == Some(Edit::Transposition));
        for (entered, intended) in [
            ("sytemctl", "systemctl"),
            ("aptt", "apt"),
            ("dcker", "docker"),
        ] {
            assert!(single_edit(entered.as_bytes(), intended.as_bytes()) == Some(Edit::Other));
        }
        assert!(single_edit(b"git", b"git").is_none());
        assert!(single_edit(b"goa", b"git").is_none());
    }

    #[test]
    fn executable_context_confidence_and_ambiguity() {
        let directory = std::env::temp_dir().join(format!("termsense-typo-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(directory.clone());
        let add = |name: &str, mode| {
            let path = directory.join(name);
            fs::write(&path, b"").unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        };
        let path = directory.as_os_str();
        for (entered, expected, argument) in [
            ("gti", "git", "status"),
            ("pyhton3", "python3", "--version"),
            ("doker", "docker", "ps"),
            ("aptt", "apt", "--version"),
            ("sytemctl", "systemctl", "status"),
            ("carog", "cargo", "--version"),
        ] {
            if expected == "python3" {
                add("python-target", 0o755);
                symlink("python-target", directory.join(expected)).unwrap();
            } else {
                add(expected, 0o755);
            }
            let result = resolve(entered, &[argument.into()], path).unwrap();
            assert_eq!(result.command, expected);
        }
        assert!(resolve("gti", &["status; echo TEST".into()], path).is_none());
        assert!(resolve("gti", &["status".into(), "--bogus".into()], path).is_none());
        assert!(resolve("./gti", &["status".into()], path).is_none());
        add("gti", 0o644);
        assert_eq!(
            resolve("gti", &["status".into()], path).unwrap().command,
            "git"
        );
        add("foo", 0o755);
        add("oof", 0o755);
        assert!(resolve("ofo", &[], path).is_none());
        add("gti", 0o755);
        assert!(resolve("gti", &["status".into()], path).is_none());
    }
}
