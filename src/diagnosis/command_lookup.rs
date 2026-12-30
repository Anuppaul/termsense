//! Recover split executable names before giving generic PATH advice.
//! Automatic search uses only catalog phrases. Other names require explicit review.
use super::command_typo;
use super::terminal_capture::line;
use serde::Serialize;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

pub(super) struct Tool {
    pub(super) name: &'static str,
    pub(super) query: &'static str,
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

pub(super) fn search_topic(query: &str) -> Option<&'static Tool> {
    let lower = query.to_ascii_lowercase();
    let words = lower.strip_suffix(" command not found").unwrap_or(&lower);
    if !words.split_whitespace().all(part) {
        return None;
    }
    let key = compact(words);
    TOOLS.iter().find(|tool| compact(tool.name) == key)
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
        if i == 0 && first.contains(['-', '_', '.']) {
            let parts: Vec<_> = prefix[0].split(['-', '_', '.']).collect();
            if parts.len() <= 4 && parts.iter().all(|s| !s.is_empty()) {
                for separator in ["-", "_", ".", ""] {
                    variants.push(parts.join(separator));
                }
            }
        }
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

// Keep the detailed native typo message in the hook. Reuse its evidence
// criteria for JSON and manual lookups as well.
fn inspect_name(words: &[OsString]) -> Lookup {
    let result = find(words);
    if result.reason != "unresolved" {
        return result;
    }
    let Some(name) = words.first().and_then(|word| word.to_str()) else {
        return result;
    };
    let path = std::env::var_os("PATH").unwrap_or_default();
    let Some(fix) = command_typo::resolve(name, &words[1..], &path) else {
        return result;
    };
    let mut matched = Lookup::matched(fix.command, true, 1, words);
    matched.reason = "typo";
    if fix.context.is_some() && matched.omitted_arguments {
        matched
            .suggested_argv
            .push(words[1].to_string_lossy().into_owned());
        matched.omitted_arguments = false;
    }
    matched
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
    let result = inspect_name(words);
    result.candidate.as_ref()?;
    Some(result)
}

fn explain(result: &Lookup, search: bool) {
    let Some(name) = &result.candidate else {
        return;
    };
    let change = match result.reason {
        "missing" => "The spelling matches the documented command.",
        "typo" => "A nearby executable spelling matches the local evidence.",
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
    let result = inspect_name(words);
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
            _ if search => search_name(words),
            _ => line("TermSense: no supported spelling found. Check PATH and the tool's installation instructions."),
        }
    }
}

fn mentions(text: &str, name: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric() && !"-_.".contains(c))
        .any(|word| word.trim_end_matches('.') == name)
}

pub(super) fn topic_matches(query: &str, title: &str) -> bool {
    let Some((name, rest)) = query.split_once(" command not found ") else {
        return true;
    };
    !TOOLS.iter().any(|tool| tool.name == name) || rest.is_empty() || mentions(title, name)
}

// Only an explicit fix --search can reach this path. Never truncate a real
// command line into a guessed public name or silently include options.
fn public_parts(words: &[OsString]) -> Option<Vec<String>> {
    if !(2..=3).contains(&words.len()) {
        return None;
    }
    words
        .iter()
        .map(|word| {
            let word = word.to_str()?;
            ((2..=16).contains(&word.len()) && word.bytes().all(|b| b.is_ascii_alphabetic()))
                .then(|| word.to_ascii_lowercase())
        })
        .collect()
}

fn consensus(
    parts: &[String],
    provider: super::research::Provider,
    report: &serde_json::Value,
) -> Option<(String, Vec<String>)> {
    use std::collections::{BTreeMap, BTreeSet};
    let mut names = BTreeMap::<String, BTreeSet<String>>::new();
    for item in report["results"].as_array()?.iter().take(5) {
        let url = item["url"].as_str()?;
        let kind = item["source_type"].as_str()?;
        if !super::research_assessment::canonical_source(provider, url, kind) {
            continue;
        }
        let title = item["title"].as_str()?.to_ascii_lowercase();
        let body = item["evidence"].as_str()?;
        // One question can have several slugs. Count the question ID once.
        let link = if kind == "question" {
            url.split('/').take(5).collect::<Vec<_>>().join("/")
        } else {
            url.to_string()
        };
        for separator in ["-", "_", ".", ""] {
            let name = parts.join(separator);
            if mentions(&title, &name) && mentions(body, &name) {
                names.entry(name).or_default().insert(link.clone());
            }
        }
    }
    if names.len() != 1 {
        return None;
    }
    let (name, links) = names.pop_first()?;
    (links.len() >= 2).then(|| (name, links.into_iter().take(2).collect()))
}

fn search_name(words: &[OsString]) {
    let Some(parts) = public_parts(words) else {
        line("TermSense: supply only two or three public name parts, without arguments.");
        return;
    };
    let query = format!("{} command not found", parts.join("-"));
    let Some((provider, report)) = super::terminal_research::reviewed_name(&query) else {
        line("TermSense: no search evidence available. Check research policy and connectivity.");
        return;
    };
    let Some((name, links)) = consensus(&parts, provider, &report) else {
        line("TermSense: no unique spelling supported by two distinct sources.");
        return;
    };
    line(&format!(
        "TermSense: possible spelling from public reports: {name}"
    ));
    line(&format!("  Verify locally (manual): command -v -- {name}"));
    for link in links {
        line(&format!("  Source: {link}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnosis::research::Provider::AskUbuntu;
    use serde_json::json;

    #[test]
    fn public_lookup_requires_distinct_sources_and_unambiguous_spelling() {
        let parts = public_parts(&["Example".into(), "Tool".into()]).unwrap();
        let item = |id: &str, name: &str| {
            json!({
                "url": format!("https://askubuntu.com/questions/{id}"),
                "source_type": "question",
                "title": format!("{name} command not found"),
                "evidence": format!("Using {name} on Linux"),
            })
        };
        let lookup = |a: &serde_json::Value, b: &serde_json::Value| {
            consensus(&parts, AskUbuntu, &json!({"results": [a, b]}))
        };
        let first = item("1", "example-tool");
        let second = item("2", "example-tool");
        assert_eq!(lookup(&first, &second).unwrap().0, "example-tool");
        assert!(lookup(&first, &item("1/alias", "example-tool")).is_none());
        assert!(lookup(&first, &item("2", "other-example-tool")).is_none());
        assert!(lookup(&first, &item("3", "exampletool")).is_none());
        assert!(public_parts(&["secret".into(), "--token".into()]).is_none());
        assert!(public_parts(&["/tmp/example".into(), "tool".into()]).is_none());
    }
}
