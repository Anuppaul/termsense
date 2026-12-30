//! Conditional manual remedies. Never substitute shell arguments from the web.
//! Each card requires the selected diagnostic AND its specific reference page.
use super::web_discovery::OfficialDoc;
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct Resolution {
    pub issue: &'static str,
    pub check: &'static str,
    pub action: &'static str,
    pub verify: &'static str,
    #[serde(skip)]
    aliases: &'static [&'static str],
    #[serde(skip)]
    pub doc: OfficialDoc,
}

macro_rules! card {
    ($id:literal, $aliases:expr, $url:literal, $markers:expr, $check:literal, $action:literal, $verify:literal) => {
        Resolution {
            issue: $id,
            aliases: $aliases,
            check: $check,
            action: $action,
            verify: $verify,
            doc: OfficialDoc {
                url: $url,
                markers: $markers,
                guidance: $action,
                verification: Some($check),
            },
        }
    };
}

static CARDS: &[Resolution] = &[
    card!("python.module_missing", &["modulenotfounderror", "no module named", "python module missing", "python venv"],
        "https://docs.python.org/3/library/venv.html", &["virtual environment", "sys.prefix", "sys.base_prefix"],
        "python3 -c 'import sys; print(sys.executable, sys.prefix, sys.base_prefix)'",
        "Use the same interpreter as the failed command. If the project has a virtual environment, select its interpreter. If a dependency is missing there, install the distribution specified by the project into that environment.",
        "Compare python3 -m pip --version with the interpreter path. Retry the import in that environment."),
    card!("apt.package_unavailable", &["unable to locate package", "apt package unavailable"],
        "https://manpages.debian.org/bookworm/apt/apt-cache.8.en.html", &["apt-cache", "policy", "package cache"],
        "apt-cache policy",
        "On Debian or Ubuntu, confirm the exact package name and release. If the configured repository publishes it but the index is stale, refresh the package lists using your normal package manager.",
        "Use apt-cache policy with the exact package name. Confirm a candidate version from the intended source before installing."),
    card!("docker.daemon_unavailable", &["cannot connect to the docker daemon", "docker cannot connect to daemon"],
        "https://docs.docker.com/reference/cli/docker/context/show/", &["docker context show", "current context"],
        "docker context show",
        "Compare the active context with docker context ls. If the endpoint is wrong, select the intended existing context. If it is right, check daemon availability on that host.",
        "Run docker info and confirm that the intended server responds."),
    card!("storage.allocation_failed", &["no space left on device", "enospc"],
        "https://manpages.debian.org/bookworm/coreutils/df.1.en.html", &["--inodes", "--human-readable"],
        "df -h . && df -i .",
        "Run these checks on the affected filesystem. If space or inodes are exhausted, choose a destination with capacity or arrange more space. If both have room, check the applicable quota.",
        "Confirm available blocks and inodes on the destination before retrying the write."),
    card!("filesystem.path_missing", &["no such file or directory", "enoent"],
        "https://manpages.debian.org/bookworm/manpages/path_resolution.7.en.html", &["pathname", "enoent", "symbolic link"],
        "pwd",
        "For a relative path, start in the intended directory. Inspect the parent directory and any symlink target. Correct the first missing path component or restore the required input.",
        "Check that the intended path resolves before repeating the operation."),
    card!("system.permission_denied", &["permission denied", "eacces"],
        "https://manpages.debian.org/bookworm/manpages-dev/access.2.en.html", &["eacces", "search permission"],
        "id",
        "For a local file, inspect ownership and search permission on every parent directory. Use an authorized account or ask the owner for the minimum required access.",
        "Verify that the original user can reach the intended file and has the required access."),
    card!("filesystem.read_only", &["read-only file system", "erofs"],
        "https://manpages.debian.org/bookworm/util-linux/findmnt.8.en.html", &["findmnt", "--target"],
        "findmnt -T .",
        "Check the mount containing the actual destination. If it is intentionally read-only, use a writable destination. Investigate an unexpected change to read-only mode with the administrator.",
        "Confirm the destination and mount options before attempting another write."),
    card!("network.dns_resolution", &["could not resolve host", "temporary failure in name resolution", "dns resolution failure"],
        "https://www.freedesktop.org/software/systemd/man/latest/resolvectl.html", &["resolvectl", "dns", "status"],
        "resolvectl status",
        "Check the hostname first. On systems using systemd-resolved, inspect the DNS servers for the active interface and reconnect the intended network or VPN if its resolver is missing.",
        "Check that the intended host resolves on that network before reconnecting."),
    card!("network.connection_refused", &["connection refused", "econnrefused"],
        "https://manpages.debian.org/bookworm/iproute2/ss.8.en.html", &["--listening", "--tcp"],
        "ss -ltn",
        "For a TCP service, check the listening address and port on the server. Correct a mismatched client endpoint or restore the intended service with its operator.",
        "Confirm the service listens on the expected interface and port before reconnecting."),
    card!("node.port_in_use", &["eaddrinuse", "address already in use"],
        "https://manpages.debian.org/bookworm/iproute2/ss.8.en.html", &["--listening", "--processes"],
        "ss -ltnp",
        "For a local TCP server, identify the listener on the requested port. If another service owns it, choose a free port in the application configuration and update its clients.",
        "Check the new listener and verify that the application starts without EADDRINUSE."),
    card!("systemd.unit_missing", &["systemd unit not found", "unit could not be found"],
        "https://www.freedesktop.org/software/systemd/man/latest/systemctl.html", &["list-unit-files", "--user"],
        "systemctl list-unit-files",
        "Check the installed unit name and suffix. Use systemctl --user list-unit-files if the service belongs to your user session. Select the correct manager and exact unit.",
        "Check the intended unit with systemctl status in the same manager."),
    card!("node.module_missing", &["err_module_not_found", "node.js cannot find module"],
        "https://nodejs.org/api/modules.html", &["node_modules", "require.resolve"],
        "node --version",
        "Check the import path and the package declared in the project manifest. Restore missing dependencies using the project's lockfile and approved package manager.",
        "Verify module resolution from the same project directory and runtime.")
];

pub(super) fn for_issue(issue: &str) -> Option<&'static Resolution> {
    CARDS.iter().find(|card| card.issue == issue)
}

pub(super) fn from_query(query: &str) -> Option<&'static Resolution> {
    let text = query.to_lowercase();
    let mut matches = CARDS.iter().filter(|card| {
        card.aliases
            .iter()
            .any(|alias| super::research_assessment::contains_phrase(&text, alias))
    });
    let selected = matches.next()?;
    matches.next().is_none().then_some(selected)
}

pub(super) fn display(issue: Option<&str>, doc: OfficialDoc, width: usize) -> bool {
    let Some(card) = issue
        .and_then(for_issue)
        .filter(|card| card.doc.url == doc.url)
    else {
        return false;
    };
    super::terminal_capture::line(&format!("  Check (manual): {}", card.check));
    super::terminal_capture::human_line("  Conditional solution:", card.action, width);
    super::terminal_capture::human_line("  Verify:", card.verify, width);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn avoid_ambiguous_or_incidental_topics() {
        assert!(from_query("permission denied and no space left on device").is_none());
        assert!(from_query("WRONG_ENOSPC").is_none());
        for card in CARDS {
            assert_eq!(from_query(card.aliases[0]).unwrap().issue, card.issue);
            assert!(card.doc.url.starts_with("https://"));
        }
    }
}
