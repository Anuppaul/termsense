//! Versioned, local diagnostic knowledge. Entries describe hypotheses, not repairs.
use super::Kind;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Knowledge {
    pub id: &'static str,
    pub version: u32,
    pub category: &'static str,
    pub hypotheses: &'static [&'static str],
    pub source: &'static str,
    pub license: &'static str,
}

pub fn lookup(kind: &Kind) -> Vec<Knowledge> {
    let (id, category, hypotheses, source): (_, _, &[&str], _) = match kind {
        Kind::CommandNotFound => (
            "shell.command_not_found",
            "shell",
            &[
                "Executable not installed",
                "PATH does not contain executable directory",
                "Command spelling is incorrect",
            ],
            "https://www.gnu.org/software/bash/manual/html_node/Exit-Status.html",
        ),
        Kind::GitUpstreamMissing => (
            "git.upstream_missing",
            "version_control",
            &["Current branch has no upstream configuration"],
            "https://git-scm.com/docs/git-push",
        ),
        Kind::AptPackageUnavailable => (
            "apt.package_unavailable",
            "package_management",
            &[
                "Package name is incorrect",
                "Local package index is missing or outdated",
                "Required repository is not configured",
                "Package is unavailable for the configured architecture",
            ],
            "https://manpages.debian.org/apt-cache",
        ),
        Kind::PermissionDenied => (
            "system.permission_denied",
            "permissions",
            &[
                "Effective user lacks access",
                "Parent directory traversal is denied",
                "Access control or security policy denies operation",
            ],
            "https://man7.org/linux/man-pages/man2/open.2.html",
        ),
        Kind::DiskFull => (
            "storage.allocation_failed",
            "storage",
            &[
                "Filesystem has insufficient free blocks",
                "Filesystem has insufficient free inodes",
                "Storage allocation limit is reached",
            ],
            "https://man7.org/linux/man-pages/man2/write.2.html",
        ),
        Kind::Success | Kind::ExpectedNonMatch | Kind::Unknown => return Vec::new(),
    };
    vec![Knowledge {
        id,
        version: 1,
        category,
        hypotheses,
        source,
        license: "MIT (original TermSense knowledge text)",
    }]
}
