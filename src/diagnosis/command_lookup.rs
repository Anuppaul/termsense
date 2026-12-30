//! Recover split executable names before giving generic PATH advice.
//! Search uses only catalog phrases. No argv text becomes a provider query.
use super::command_typo;
use super::terminal_capture::line;
use serde::Serialize;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

pub(super) struct Tool {
    name: &'static str,
    query: &'static str,
    pub(super) url: &'static str,
    pub(super) markers: &'static [&'static str],
    pub(super) guidance: &'static str,
}

macro_rules! tool {
    ($name:literal, $url:literal, $marker:literal, $guidance:literal) => {
        Tool {
            name: $name,
            query: concat!($name, " command not found Linux"),
            url: $url,
            markers: &[$name, $marker],
            guidance: $guidance,
        }
    };
}

static TOOLS: &[Tool] = &[
    tool!("nvidia-smi", "https://docs.nvidia.com/deploy/nvidia-smi/index.html", "system management interface",
        "Use nvidia-smi for the GPU summary or nvidia-smi -L to list GPUs. If it is missing, check the NVIDIA driver utilities for your distribution and driver version."),
    tool!("systemctl", "https://www.freedesktop.org/software/systemd/man/latest/systemctl.html", "system and service manager",
        "Use systemctl as one word. Check whether this environment runs systemd before inspecting services."),
    tool!("journalctl", "https://www.freedesktop.org/software/systemd/man/latest/journalctl.html", "systemd journal",
        "Use journalctl as one word to inspect the systemd journal. Check journal access for the current user."),
    tool!("kubectl", "https://kubernetes.io/docs/reference/kubectl/", "command line tool",
        "Use kubectl as one word. Check the client installation before checking the cluster context."),
    tool!("lspci", "https://manpages.debian.org/bookworm/pciutils/lspci.8.en.html", "list all pci devices",
        "Use lspci as one word to list PCI devices. Check the pciutils package if it is absent."),
];

pub(super) fn public_tool(query: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|tool| tool.query == query)
}

#[derive(Serialize)]
pub(super) struct Lookup {
    candidate: Option<String>,
    installed: bool,
    reason: &'static str,
    suggested_argv: Vec<String>,
    omitted_arguments: bool,
    query: Option<&'static str>,
    reference: Option<&'static str>,
    network_used: bool,
    repair_executed: bool,
}

impl Lookup {
    fn empty(reason: &'static str) -> Self {
        Self {
            candidate: None,
            installed: false,
            reason,
            suggested_argv: Vec::new(),
            omitted_arguments: false,
            query: None,
            reference: None,
            network_used: false,
            repair_executed: false,
        }
    }

    fn matched(name: String, installed: bool, used: usize, words: &[OsString]) -> Self {
        let tool = TOOLS.iter().find(|tool| tool.name == name);
        let rest = &words[used..];
        let mut argv = vec![name.clone()];
        if let [arg] = rest {
            if matches!(arg.to_str(), Some("--help" | "--version"))
                || (name == "nvidia-smi"
                    && matches!(arg.to_str(), Some("-L" | "--list-gpus" | "-q")))
            {
                argv.push(arg.to_string_lossy().into_owned());
            }
        }
        let reason = if words[0] == OsStr::new(&name) {
            "missing"
        } else if used > 1 {
            "split"
        } else if words[0]
            .to_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(&name))
        {
            "case"
        } else {
            "separator"
        };
        Self {
            candidate: Some(name),
            installed,
            reason,
            omitted_arguments: argv.len() != rest.len() + 1,
            suggested_argv: argv,
            query: tool.map(|item| item.query),
            reference: tool.map(|item| item.url),
            network_used: false,
            repair_executed: false,
        }
    }
}

fn compact(name: &str) -> String {
    name.bytes()
        .filter(u8::is_ascii_alphanumeric)
        .map(|b| char::from(b.to_ascii_lowercase()))
        .collect()
}

fn part(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

fn on_path(dirs: &[PathBuf], name: &str) -> bool {
    dirs.iter()
        .any(|dir| command_typo::executable(&dir.join(name)))
}

// Keep work bounded regardless of PATH size. Only the executable prefix is
// considered. A set of plausible names is not a license to pick the first.
fn find(words: &[OsString]) -> Lookup {
    let unknown = || Lookup::empty("unresolved");
    let Some(first) = words.first().and_then(|s| s.to_str()).filter(|s| part(s)) else {
        return unknown();
    };
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<_> = std::env::split_paths(&path).take(65).collect();
    if dirs.len() > 64 {
        return unknown();
    }
    if on_path(&dirs, first) {
        return Lookup::empty("already_executable");
    }
    let mut prefix = Vec::new();
    let mut found = None;
    let mut catalog = None;
    for (i, word) in words.iter().take(4).enumerate() {
        let Some(raw) = word.to_str() else { break };
        let token = if i == 1 && raw == "-smi" && first.eq_ignore_ascii_case("nvidia") {
            "smi"
        } else {
            raw
        };
        if !part(token) || (i > 0 && token.len() < 2) {
            break;
        }
        prefix.push(token.to_ascii_lowercase());
        let joined = prefix.concat();
        if joined.len() > 64 {
            break;
        }
        let key = compact(&joined);
        if let Some(tool) = TOOLS.iter().find(|t| compact(t.name) == key) {
            catalog = Some((tool, i + 1));
        }
        let mut variants = vec![joined];
        if i > 0 {
            for separator in ["-", "_", "."] {
                variants.push(prefix.join(separator));
            }
        }
        if let Some((tool, n)) = catalog {
            if n == i + 1 {
                variants.push(tool.name.to_owned());
            }
        }
        variants.sort_unstable();
        variants.dedup();
        for name in variants {
            if name.len() < 4 || name == first || !on_path(&dirs, &name) {
                continue;
            }
            if found.is_some() {
                return Lookup::empty("ambiguous");
            }
            found = Some((name, i + 1));
        }
    }
    if let Some((name, n)) = found {
        if catalog.is_some_and(|(tool, _)| tool.name != name) {
            return Lookup::empty("ambiguous");
        }
        return Lookup::matched(name, true, n, words);
    }
    if let Some((tool, n)) = catalog {
        return Lookup::matched(tool.name.into(), false, n, words);
    }
    unknown()
}

pub(super) fn from_failure(status: u8, words: &[OsString], stderr: &str) -> Option<Lookup> {
    let name = words.first()?.to_str()?;
    if status != 127 || !part(name) {
        return None;
    }
    let text = stderr.strip_suffix('\n').unwrap_or(stderr);
    if text != format!("bash: {name}: command not found")
        && text != format!("zsh: command not found: {name}")
        && text != format!("fish: Unknown command: {name}")
        && text != format!("{name}: command not found")
    {
        return None;
    }
    let result = find(words);
    result.candidate.as_ref()?;
    Some(result)
}

fn explain(result: &Lookup, search: bool) {
    let Some(name) = &result.candidate else {
        return;
    };
    let change = match result.reason {
        "missing" => "The spelling matches the documented command.",
        "case" => "Linux command names are case-sensitive. Use the spelling shown below.",
        "split" if name.contains('-') => {
            "Use a hyphen instead of a space and keep the command lowercase."
        }
        "split" => {
            "The shell split one executable name into separate words. Use the spelling below."
        }
        _ => "Check the punctuation and case in the executable name.",
    };
    line(&format!("  Likely cause: {change}"));
    line(&format!("  Suggested command: {name}"));
    if result.installed {
        line("  Evidence: an executable with this name is on PATH.");
    } else {
        line("  This command was not found on PATH. Check its installation before retrying.");
    }
    line(&format!("  Verify (manual): command -v -- {name}"));
    if result.omitted_arguments {
        line("  Additional arguments omitted. Review them separately before use.");
    } else if result.reason != "missing" {
        line(if result.installed {
            "  Suggested solution:"
        } else {
            "  After installation (manual):"
        });
        line(&format!("    {}", result.suggested_argv.join(" ")));
    }
    if let Some(tool) = result.query.and_then(public_tool) {
        if !result.installed {
            super::terminal_capture::human_line(
                "  Next:",
                tool.guidance,
                super::terminal_capture::terminal_width(),
            );
            line(&format!("  Reference (built in): {}", tool.url));
        }
        if search {
            super::terminal_research::run_query(
                tool.query,
                Some("shell.command_not_found"),
                super::terminal_capture::terminal_width(),
                None,
            );
        }
    }
}

pub(super) fn render(words: &[OsString]) -> bool {
    let result = find(words);
    if result.candidate.is_none() {
        return false;
    }
    explain(&result, !result.installed);
    true
}

pub fn inspect(words: &[OsString], json: bool, search: bool) {
    let result = find(words);
    if json {
        println!(
            "{}",
            serde_json::to_string(&result).expect("serializable command lookup")
        );
    } else if result.candidate.is_some() {
        explain(&result, search);
    } else {
        match result.reason {
            "already_executable" => line("TermSense: the executable already exists. Check its arguments or required interpreter."),
            "ambiguous" => line("TermSense: multiple command spellings match. No unique correction."),
            _ => line("TermSense: no supported spelling found. Check PATH and the tool's installation instructions."),
        }
    }
}
