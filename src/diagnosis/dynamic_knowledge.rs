//! Passive discovery from the installed Debian package database and packaged manuals.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CString;
use std::fs::{self, DirBuilder, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const MAX_PATH_BYTES: usize = 65_536;
const MAX_PATH_ENTRIES: usize = 128;
const MAX_PACKAGE_OUTPUT: usize = 2 * 1024 * 1024;
const MAX_MANUAL: usize = 512 * 1024;
const MAX_DOCUMENTATION: usize = 24;
const MAX_OPTIONS: usize = 1024;
const MAX_SUBCOMMANDS: usize = 512;
const MAX_CACHE_ENTRY: usize = 512 * 1024;
const DISCOVERY_DEADLINE: Duration = Duration::from_millis(450);
const CACHE_SCHEMA: u8 = 5;
const PACKAGE_STATUS: &str = "/var/lib/dpkg/status";
const PACKAGE_INFO: &str = "/var/lib/dpkg/info";
const QUERY: &str = "/usr/bin/dpkg-query";
const GZIP: &str = "/usr/bin/gzip";

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ArgumentRequirement {
    None,
    Required,
    Optional,
    Unknown,
}

#[derive(Default)]
struct Manual {
    options: BTreeMap<String, ArgumentRequirement>,
    option_descriptions: BTreeMap<String, String>,
    subcommands: BTreeSet<String>,
    subcommand_descriptions: BTreeMap<String, String>,
    synopsis: Vec<String>,
}

fn roff_text(input: &str) -> String {
    let mut rendered = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            if ch != '"' {
                rendered.push(ch);
            }
            continue;
        }
        match chars.next() {
            Some('-') => rendered.push('-'),
            Some(' ') | Some('~') | Some('0') => rendered.push(' '),
            Some('f') => match chars.next() {
                Some('[') => {
                    for ch in chars.by_ref() {
                        if ch == ']' {
                            break;
                        }
                    }
                }
                Some('(') => {
                    chars.next();
                    chars.next();
                }
                _ => {}
            },
            Some('(') => {
                let pair = (chars.next(), chars.next());
                if matches!(pair, (Some('m' | 'h'), Some('i' | 'y'))) {
                    rendered.push('-');
                }
            }
            Some('[') => {
                for ch in chars.by_ref() {
                    if ch == ']' {
                        break;
                    }
                }
            }
            Some('&' | ',' | '/' | ':' | '%' | 'c' | 'p' | 'e') | None => {}
            Some('"') => break,
            Some(_) => rendered.push(' '),
        }
    }
    rendered.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn macro_parts(line: &str) -> Option<(&str, &str)> {
    let request = line.strip_prefix('.')?.trim_start();
    let end = request.find(char::is_whitespace).unwrap_or(request.len());
    Some((&request[..end], request[end..].trim_start()))
}

fn styled_tag(line: &str) -> Option<String> {
    match macro_parts(line) {
        None => Some(roff_text(line)),
        Some((
            "B" | "I" | "R" | "BR" | "BI" | "IR" | "RB" | "RI" | "IB" | "Sy" | "Cm" | "Ic" | "Nm",
            args,
        )) => Some(roff_text(args)),
        Some(("Fl", args)) => Some(roff_text(&format!("-{args}"))),
        _ => None,
    }
}

fn declaration(argument: &str) -> Option<(&str, ArgumentRequirement)> {
    let argument = argument.trim_start_matches([' ', '[', '{']);
    let tail = argument.strip_prefix('-')?;
    let long = tail.starts_with('-');
    let name = if long { &tail[1..] } else { tail };
    let length = name
        .bytes()
        .take_while(|byte| byte.is_ascii_alphanumeric() || (long && matches!(byte, b'-' | b'_')))
        .count();
    if length == 0
        || (!long && length != 1)
        || length > 64
        || !name.as_bytes()[0].is_ascii_alphanumeric()
    {
        return None;
    }
    let end = length + if long { 2 } else { 1 };
    let suffix = argument[end..].trim();
    let requirement = match suffix.as_bytes().first() {
        None | Some(b']' | b'}' | b'.' | b';') => ArgumentRequirement::None,
        Some(b'[') => ArgumentRequirement::Optional,
        Some(b'=' | b'<') => ArgumentRequirement::Required,
        Some(first) if first.is_ascii_alphabetic() => ArgumentRequirement::Required,
        _ => ArgumentRequirement::Unknown,
    };
    Some((&argument[..end], requirement))
}

fn alias_declarations(tag: &str) -> impl Iterator<Item = &str> {
    tag.split([',', '|']).flat_map(|part| {
        let starts =
            std::iter::once(0).chain(part.char_indices().filter_map(|(offset, separator)| {
                if !separator.is_whitespace() {
                    return None;
                }
                let next = offset + separator.len_utf8();
                let name = part.get(next..)?.strip_prefix('-')?;
                let initial = name.strip_prefix('-').unwrap_or(name).as_bytes().first()?;
                (initial.is_ascii_alphabetic() && declaration(&part[next..]).is_some())
                    .then_some(next)
            }));
        starts
            .clone()
            .zip(starts.skip(1).chain(std::iter::once(part.len())))
            .map(move |(start, end)| &part[start..end])
    })
}

fn record_option(manual: &mut Manual, tag: &str) -> Vec<String> {
    if !tag.trim_start().starts_with(['-', '[', '{']) {
        return Vec::new();
    }
    let declarations = alias_declarations(tag)
        .filter_map(declaration)
        .take(16)
        .collect::<Vec<_>>();
    let mut explicit = declarations.iter().filter_map(|&(name, requirement)| {
        (!matches!(requirement, ArgumentRequirement::None)).then_some((name, requirement))
    });
    let shared = explicit
        .next()
        .filter(|&(_, requirement)| explicit.all(|(_, other)| other == requirement))
        .map(|(_, requirement)| requirement);
    let mut names = Vec::new();
    for (name, mut requirement) in declarations {
        if requirement == ArgumentRequirement::None {
            requirement = shared.unwrap_or(requirement);
        }
        if manual.options.len() < MAX_OPTIONS {
            manual
                .options
                .entry(name.to_owned())
                .and_modify(|previous| {
                    if *previous != requirement {
                        *previous = ArgumentRequirement::Unknown;
                    }
                })
                .or_insert(requirement);
            names.push(name.to_owned());
        }
    }
    names
}

fn record_subcommand(manual: &mut Manual, tag: &str) -> Option<String> {
    let word = tag.split_whitespace().next()?;
    let name = word.trim_end_matches(',');
    if valid_name(name)
        && name.as_bytes()[0].is_ascii_lowercase()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
        && manual.subcommands.len() < MAX_SUBCOMMANDS
    {
        manual.subcommands.insert(name.to_owned());
        return Some(name.to_owned());
    }
    None
}

fn append_description(saved: &mut String, description: &str) {
    if saved.len() < 500 {
        if !saved.is_empty() {
            saved.push(' ');
        }
        saved.extend(description.chars().take(500 - saved.len()));
    }
}

fn parse_manual(text: &str) -> Manual {
    let mut manual = Manual::default();
    let mut heading = String::new();
    let mut tag_pending = false;
    let mut paragraph_start = false;
    let mut described = Vec::new();
    let mut described_command = None;
    let mut lines = text.lines().filter(|line| line.len() < 4096).peekable();
    while let Some(line) = lines.next() {
        let request = macro_parts(line);
        match request {
            Some(("SH" | "Sh", title)) => {
                heading = roff_text(title).to_ascii_uppercase();
                described.clear();
                described_command = None;
                tag_pending = false;
                paragraph_start = false;
                continue;
            }
            Some(("TP" | "TQ" | "HP", _)) => {
                described.clear();
                described_command = None;
                tag_pending = true;
                continue;
            }
            Some(("PP" | "P" | "LP" | "Pp" | "SS" | "Ss", _)) => {
                described.clear();
                described_command = None;
                paragraph_start = true;
                tag_pending = false;
                continue;
            }
            _ => {}
        }
        let commands = (heading.contains("COMMANDS") || heading == "SUBCOMMANDS")
            && !heading.contains("SYNOPSIS")
            && !heading.contains("ALIASES");
        let declarations = !matches!(
            heading.as_str(),
            "EXAMPLES" | "EXAMPLE" | "SYNOPSIS" | "NAME"
        );
        let tag = match request {
            Some(("IP", args)) => {
                let label = if let Some(quoted) = args.strip_prefix('"') {
                    quoted.split_once('"').map_or(quoted, |(label, _)| label)
                } else {
                    args.split_whitespace().next().unwrap_or_default()
                };
                Some(roff_text(label))
            }
            Some(("It", args)) => {
                let (style, value) = args.split_once(' ').unwrap_or((args, ""));
                match style {
                    "Fl" => Some(roff_text(&format!("-{}", value.replace(" Ar ", " ")))),
                    "Cm" | "Ic" | "Sy" => Some(roff_text(value)),
                    _ => None,
                }
            }
            _ if tag_pending || (commands && paragraph_start) => styled_tag(line),
            _ => None,
        };
        if let Some(tag) = tag.filter(|tag| !tag.is_empty()) {
            if declarations {
                described = record_option(&mut manual, &tag);
            }
            let command_tag = tag_pending
                || matches!(request, Some(("It" | "IP", _)))
                || lines
                    .peek()
                    .and_then(|line| macro_parts(line))
                    .is_some_and(|(request, _)| request == "RS");
            if commands && command_tag {
                described_command = record_subcommand(&mut manual, &tag);
            }
            tag_pending = false;
        } else if let Some(description) =
            styled_tag(line).filter(|line| !line.is_empty() && !tag_pending)
        {
            for name in &described {
                let saved = manual.option_descriptions.entry(name.clone()).or_default();
                append_description(saved, &description);
            }
            if let Some(name) = &described_command {
                let saved = manual
                    .subcommand_descriptions
                    .entry(name.clone())
                    .or_default();
                append_description(saved, &description);
            }
        }
        if heading == "SYNOPSIS" && manual.synopsis.len() < 24 {
            if let Some(line) =
                styled_tag(line).filter(|line| !line.is_empty() && line.len() <= 400)
            {
                manual.synopsis.push(line);
            }
        }
        if !matches!(request, Some(("SS" | "Ss" | "", _))) {
            paragraph_start = false;
        }
    }
    manual
}

#[derive(Deserialize, Serialize)]
pub(super) struct CommandKnowledge {
    pub(super) requested: String,
    pub(super) executable: PathBuf,
    pub(super) package: Option<String>,
    pub(super) version: Option<String>,
    pub(super) upstream_version: Option<String>,
    pub(super) official_root: Option<String>,
    pub(super) official_source: Option<String>,
    pub(super) documentation: Vec<PathBuf>,
    pub(super) completion_definitions: Vec<PathBuf>,
    pub(super) options: BTreeMap<String, ArgumentRequirement>,
    pub(super) option_sources: BTreeMap<String, PathBuf>,
    pub(super) option_descriptions: BTreeMap<String, String>,
    pub(super) subcommands: BTreeSet<String>,
    pub(super) subcommand_sources: BTreeMap<String, PathBuf>,
    pub(super) subcommand_descriptions: BTreeMap<String, String>,
    pub(super) synopsis: Vec<String>,
    #[serde(skip)]
    pub(super) cache_hit: bool,
}

impl CommandKnowledge {
    pub(super) fn identity(requested: &str, executable: PathBuf) -> Self {
        Self {
            requested: requested.to_owned(),
            executable,
            package: None,
            version: None,
            upstream_version: None,
            official_root: None,
            official_source: None,
            documentation: Vec::new(),
            completion_definitions: Vec::new(),
            options: BTreeMap::new(),
            option_sources: BTreeMap::new(),
            option_descriptions: BTreeMap::new(),
            subcommands: BTreeSet::new(),
            subcommand_sources: BTreeMap::new(),
            subcommand_descriptions: BTreeMap::new(),
            synopsis: Vec::new(),
            cache_hit: false,
        }
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['-', '.'])
        && name.len() <= 255
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+' | b'.' | b'@'))
}

pub(super) fn executable(path: &Path) -> bool {
    if !fs::metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.mode() & 0o111 != 0)
    {
        return false;
    }
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // The access check uses the same process credentials as ordinary PATH lookup.
    unsafe { libc::access(path.as_ptr(), libc::X_OK) == 0 }
}

fn resolve(program: &str) -> Option<(PathBuf, PathBuf)> {
    if program.is_empty() || program.len() > 4096 || program.chars().any(char::is_control) {
        return None;
    }
    let path = Path::new(program);
    let selected = if program.contains('/') {
        let path = if path.is_absolute() {
            path.to_owned()
        } else {
            std::env::current_dir().ok()?.join(path)
        };
        executable(&path).then_some(path)?
    } else {
        if !valid_name(program) {
            return None;
        }
        let search_path = std::env::var_os("PATH")?;
        if search_path.as_bytes().len() > MAX_PATH_BYTES {
            return None;
        }
        let directory = std::env::current_dir().ok();
        std::env::split_paths(&search_path)
            .take(MAX_PATH_ENTRIES)
            .filter_map(|entry| {
                if entry.is_absolute() {
                    Some(entry)
                } else {
                    directory.as_ref().map(|cwd| cwd.join(entry))
                }
            })
            .map(|entry| entry.join(path))
            .find(|path| executable(path))?
    };
    let canonical = fs::canonicalize(&selected).ok()?;
    Some((selected, canonical))
}

fn trusted_metadata(metadata: &Metadata) -> bool {
    metadata.uid() == 0 && (metadata.is_symlink() || metadata.mode() & 0o022 == 0)
}

fn root_controlled(path: &Path) -> bool {
    path.is_absolute()
        && path
            .ancestors()
            .all(|path| fs::symlink_metadata(path).is_ok_and(|meta| trusted_metadata(&meta)))
}

fn open_trusted(path: &Path) -> Option<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    let metadata = file.metadata().ok()?;
    (metadata.is_file() && trusted_metadata(&metadata)).then_some(file)
}

fn bounded_child(child: &mut Child, limit: usize, deadline: Instant) -> Option<Vec<u8>> {
    let mut reader = child.stdout.take()?;
    let fd = reader.as_raw_fd();
    // Keep reads bounded by the shared deadline even when the pipe writer stalls.
    if unsafe { libc::fcntl(fd, libc::F_SETFL, libc::O_NONBLOCK) } == -1 {
        return None;
    }
    let mut data = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        let remaining = deadline.checked_duration_since(Instant::now())?;
        let mut poll = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut poll, 1, remaining.as_millis() as i32 + 1) };
        if ready == 0 {
            return None;
        }
        if ready < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return None;
        }
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) if data.len() + count <= limit => data.extend_from_slice(&buffer[..count]),
            Ok(_) => return None,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                ) => {}
            Err(_) => return None,
        }
    }
    loop {
        if let Some(status) = child.try_wait().ok()? {
            return status.success().then_some(data);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn run_metadata_tool(
    program: &str,
    args: &[&str],
    input: Stdio,
    limit: usize,
    deadline: Instant,
) -> Option<String> {
    let path = Path::new(program);
    let canonical = fs::canonicalize(path).ok()?;
    if Instant::now() >= deadline || !root_controlled(path) || !root_controlled(&canonical) {
        return None;
    }
    let mut child = Command::new(canonical)
        .args(args)
        .env_clear()
        .env("LC_ALL", "C")
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let output = bounded_child(&mut child, limit, deadline);
    if output.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    String::from_utf8(output?).ok()
}

fn query(args: &[&str], limit: usize, deadline: Instant) -> Option<String> {
    let mut trusted_args = vec!["--admindir=/var/lib/dpkg"];
    trusted_args.extend(args);
    run_metadata_tool(QUERY, &trusted_args, Stdio::null(), limit, deadline)
}

pub(super) fn termsense_debian_version() -> Option<String> {
    let report = query(
        &[
            "--show",
            "--showformat=${db:Status-Status} ${Version}",
            "termsense",
        ],
        1024,
        Instant::now() + Duration::from_millis(500),
    )?;
    let version = report.trim().strip_prefix("installed ")?;
    (!version.is_empty()
        && version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".+:~-".contains(&byte)))
    .then(|| version.to_owned())
}

fn package_name(name: &str) -> bool {
    name.split(':').count() <= 2
        && name.split(':').all(|part| {
            !part.is_empty()
                && part.len() <= 255
                && part.as_bytes()[0].is_ascii_alphanumeric()
                && part.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'+' | b'.' | b'-')
                })
        })
}

fn ownership_name(path: &Path, deadline: Instant) -> Result<Option<String>, ()> {
    let name = path.to_str().ok_or(())?;
    if !path.is_absolute() || name.contains(['*', '?', '[', ']', '\\', '\n', '\r']) {
        return Err(());
    }
    let Some(output) = query(&["-S", "--", name], 8192, deadline) else {
        return Ok(None);
    };
    let mut owners = BTreeSet::new();
    for line in output.lines() {
        let (owner, claimed_path) = line.split_once(": ").ok_or(())?;
        // Diversions and multiple owners leave the relationship ambiguous.
        if !package_name(owner) || claimed_path != name {
            return Err(());
        }
        owners.insert(owner);
    }
    if owners.len() <= 1 {
        Ok(owners.pop_first().map(str::to_owned))
    } else {
        Err(())
    }
}

fn owner(canonical: &Path, deadline: Instant) -> Option<String> {
    if let Some(package) = ownership_name(canonical, deadline).ok()? {
        return Some(package);
    }
    // A merged /usr installation may retain historical paths in the dpkg catalog.
    let legacy = Path::new("/").join(canonical.strip_prefix("/usr").ok()?);
    if !root_controlled(&legacy) || fs::canonicalize(&legacy).ok()? != canonical {
        return None;
    }
    ownership_name(&legacy, deadline).ok().flatten()
}

fn upstream_release(version: &str) -> Option<String> {
    let version = version.split_once(':').map_or(version, |(_, rest)| rest);
    let version = version
        .rsplit_once('-')
        .map_or(version, |(upstream, _)| upstream);
    let version = version
        .split_once("+really")
        .map_or(version, |(_, actual)| actual);
    let version = [version.find("+dfsg"), version.find("+ds")]
        .into_iter()
        .flatten()
        .min()
        .map_or(version, |end| &version[..end]);
    (!version.is_empty() && version.as_bytes()[0].is_ascii_digit()).then(|| version.to_owned())
}

fn trusted_homepage(homepage: &str) -> Option<String> {
    if let Some(slug) = homepage.strip_prefix("ftp://ftp.gnu.org/gnu/") {
        let slug = slug.trim_end_matches('/');
        return valid_name(slug).then(|| format!("https://www.gnu.org/software/{slug}/"));
    }
    if homepage.len() > 1024 || homepage.contains(['\\', '#', '?']) {
        return None;
    }
    let url = if let Some(path) = homepage.strip_prefix("http://") {
        format!("https://{path}")
    } else {
        homepage.to_owned()
    };
    let uri: ureq::http::Uri = url.parse().ok()?;
    let authority = uri.authority()?;
    let host = authority.host();
    if uri.scheme_str() != Some("https")
        || authority.as_str().contains('@')
        || authority.port_u16().is_some_and(|port| port != 443)
        || !host.contains('.')
        || host.parse::<std::net::IpAddr>().is_ok()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
    {
        return None;
    }
    Some(url)
}

fn installed_metadata(
    package: &str,
    knowledge: &mut CommandKnowledge,
    deadline: Instant,
) -> Option<()> {
    let metadata = query(
        &[
            "-W",
            "-f=${db:Status-Status}\\t${db:Status-Eflag}\\t${Version}\\t${Homepage}\\n",
            "--",
            package,
        ],
        4096,
        deadline,
    )?;
    let mut fields = metadata.strip_suffix('\n')?.split('\t');
    if fields.next()? != "installed" || fields.next()? != "ok" {
        return None;
    }
    let version = fields.next()?;
    let homepage = fields.next()?;
    if fields.next().is_some()
        || version.is_empty()
        || version.len() > 512
        || !version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.' | b':' | b'~'))
        || homepage.chars().any(char::is_control)
    {
        return None;
    }
    knowledge.package = Some(package.to_owned());
    knowledge.version = Some(version.to_owned());
    knowledge.upstream_version = upstream_release(version);
    knowledge.official_root = trusted_homepage(homepage);
    knowledge.official_source = knowledge
        .official_root
        .as_ref()
        .map(|_| "installed_package_homepage".to_owned());
    Some(())
}

fn manual_name(path: &Path, command: &str) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let plain = name.strip_suffix(".gz").unwrap_or(name);
    let Some((stem, section)) = plain.rsplit_once('.') else {
        return false;
    };
    matches!(section, "1" | "6" | "8")
        && stem == command
        && path
            .parent()
            .is_some_and(|dir| dir.parent() == Some(Path::new("/usr/share/man")))
        && path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|dir| dir == format!("man{section}").as_str())
}

fn local_path(path: &Path) -> Option<PathBuf> {
    if !root_controlled(path) {
        return None;
    }
    let canonical = fs::canonicalize(path).ok()?;
    let metadata = fs::symlink_metadata(&canonical).ok()?;
    if !root_controlled(&canonical)
        || !metadata.is_file()
        || metadata.size() > MAX_PACKAGE_OUTPUT as u64
    {
        return None;
    }
    Some(canonical)
}

fn load_manual(path: &Path, deadline: Instant) -> Option<String> {
    let file = open_trusted(path)?;
    if path.extension().is_some_and(|extension| extension == "gz") {
        return run_metadata_tool(GZIP, &["-dc"], file.into(), MAX_MANUAL, deadline);
    }
    let mut text = String::new();
    file.take(MAX_MANUAL as u64 + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() <= MAX_MANUAL).then_some(text)
}

fn add_manual(knowledge: &mut CommandKnowledge, source: &Path, text: &str) {
    let manual = parse_manual(text);
    knowledge
        .option_descriptions
        .extend(manual.option_descriptions);
    knowledge
        .subcommand_descriptions
        .extend(manual.subcommand_descriptions);
    for (name, requirement) in manual.options {
        knowledge
            .options
            .entry(name.clone())
            .and_modify(|previous| {
                if *previous != requirement {
                    *previous = ArgumentRequirement::Unknown;
                }
            })
            .or_insert(requirement);
        knowledge
            .option_sources
            .entry(name)
            .or_insert_with(|| source.to_owned());
    }
    for name in manual.subcommands {
        knowledge.subcommands.insert(name.clone());
        knowledge
            .subcommand_sources
            .entry(name)
            .or_insert_with(|| source.to_owned());
    }
    if knowledge.synopsis.is_empty() {
        knowledge.synopsis = manual.synopsis;
    }
}

fn fish_declaration(line: &str, command: &str) -> Option<(Vec<String>, ArgumentRequirement)> {
    let line = line.strip_prefix("complete ")?;
    if line.len() > 4096 || line.contains(['$', '`', ';', '|', '&', '(', ')', '\\']) {
        return None;
    }
    let mut fields = line.split_ascii_whitespace();
    let mut for_command = false;
    let mut options = Vec::new();
    let mut requirement = ArgumentRequirement::Unknown;
    while let Some(field) = fields.next() {
        match field {
            "-c" | "--command" if !for_command => {
                if fields.next()?.trim_matches(['\'', '"']) != command {
                    return None;
                }
                for_command = true;
            }
            "-l" | "--long-option" | "-s" | "--short-option" => {
                let raw = fields.next()?.trim_matches(['\'', '"']);
                let prefix = if matches!(field, "-s" | "--short-option") {
                    "-"
                } else {
                    "--"
                };
                let option = format!("{prefix}{raw}");
                if declaration(&option).is_none_or(|(name, _)| name != option) {
                    return None;
                }
                options.push(option);
            }
            "-r" | "--require-parameter" | "-x" | "--exclusive" => {
                requirement = ArgumentRequirement::Required;
            }
            "-f" | "--no-files" | "-F" | "--force-files" | "-k" | "--keep-order" => {}
            "-d" | "--description" => {
                let first = fields.next()?;
                if let Some(quote @ ('\'' | '"')) = first.chars().next() {
                    if (first.len() == 1 || !first.ends_with(quote))
                        && !fields.by_ref().any(|word| word.ends_with(quote))
                    {
                        return None;
                    }
                }
            }
            _ => return None,
        }
    }
    for_command.then_some((options, requirement))
}

fn parse_fish_completion(text: &str, command: &str) -> BTreeMap<String, ArgumentRequirement> {
    let mut parsed = BTreeMap::new();
    for (options, requirement) in text
        .lines()
        .filter_map(|line| fish_declaration(line, command))
    {
        for option in options {
            if parsed.len() >= MAX_OPTIONS {
                return parsed;
            }
            parsed
                .entry(option)
                .and_modify(|previous| {
                    if *previous != requirement {
                        *previous = ArgumentRequirement::Unknown;
                    }
                })
                .or_insert(requirement);
        }
    }
    parsed
}

fn collect_local(knowledge: &mut CommandKnowledge, package: &str, deadline: Instant) -> Option<()> {
    let file_list = query(&["-L", "--", package], MAX_PACKAGE_OUTPUT, deadline)?;
    let paths: BTreeSet<_> = file_list.lines().map(Path::new).collect();
    let requested = Path::new(&knowledge.requested)
        .file_name()?
        .to_str()?
        .to_owned();
    let canonical = knowledge.executable.file_name()?.to_str()?.to_owned();
    let selected = [requested.as_str(), canonical.as_str()]
        .into_iter()
        .find_map(|command| {
            paths
                .iter()
                .copied()
                .find(|path| manual_name(path, command))
        });
    if let Some(manual) = selected {
        if let Some(real) = local_path(manual).filter(|real| paths.contains(real.as_path())) {
            knowledge.documentation.push(real.clone());
            let text = load_manual(&real, deadline)?;
            add_manual(knowledge, &real, &text);
        }
    }
    for path in &paths {
        if Instant::now() >= deadline {
            return None;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if path.starts_with("/usr/share/doc")
            && knowledge.documentation.len() < MAX_DOCUMENTATION
            && (name.starts_with("README") || name.ends_with(".html") || name == "copyright")
        {
            if let Some(real) = local_path(path) {
                if !knowledge.documentation.contains(&real) && paths.contains(real.as_path()) {
                    knowledge.documentation.push(real);
                }
            }
        } else if knowledge.completion_definitions.len() < MAX_DOCUMENTATION
            && (path.starts_with("/usr/share/bash-completion/completions")
                || path.starts_with("/usr/share/zsh/vendor-completions")
                || path.starts_with("/usr/share/fish/vendor_completions.d"))
            && (name == requested
                || name == format!("_{requested}")
                || name == format!("{requested}.fish"))
        {
            if let Some(real) = local_path(path).filter(|real| paths.contains(real.as_path())) {
                if path.starts_with("/usr/share/fish/vendor_completions.d") {
                    if let Some(text) = load_manual(&real, deadline) {
                        for (option, requirement) in parse_fish_completion(&text, &requested) {
                            if let std::collections::btree_map::Entry::Vacant(entry) =
                                knowledge.options.entry(option.clone())
                            {
                                entry.insert(requirement);
                                knowledge.option_sources.insert(option, real.clone());
                            }
                        }
                    }
                }
                knowledge.completion_definitions.push(real);
            }
        }
    }
    Some(())
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
struct Fingerprint {
    device: u64,
    inode: u64,
    size: u64,
    mode: u32,
    modified: (i64, i64),
    changed: (i64, i64),
}

fn fingerprint(path: &Path) -> Option<Fingerprint> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if !trusted_metadata(&metadata) || metadata.is_symlink() {
        return None;
    }
    Some(Fingerprint {
        device: metadata.dev(),
        inode: metadata.ino(),
        size: metadata.size(),
        mode: metadata.mode(),
        modified: (metadata.mtime(), metadata.mtime_nsec()),
        changed: (metadata.ctime(), metadata.ctime_nsec()),
    })
}

struct Cache {
    path: PathBuf,
    identity: Vec<Fingerprint>,
}

#[derive(Deserialize, Serialize)]
struct Cached {
    schema: u8,
    identity: Vec<Fingerprint>,
    sources: Vec<Fingerprint>,
    knowledge: CommandKnowledge,
}

fn private_directory(path: &Path) -> bool {
    match DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(_) => return false,
    }
    fs::symlink_metadata(path).is_ok_and(|metadata| {
        // Cache integrity relies on filesystem isolation from other users.
        metadata.is_dir()
            && metadata.uid() == unsafe { libc::geteuid() }
            && metadata.mode() & 0o077 == 0
    })
}

fn source_fingerprints(knowledge: &CommandKnowledge) -> Option<Vec<Fingerprint>> {
    knowledge
        .documentation
        .iter()
        .chain(&knowledge.completion_definitions)
        .map(|path| fingerprint(path))
        .collect()
}

fn executable_fingerprints(path: &Path) -> Option<Vec<Fingerprint>> {
    [path, Path::new(PACKAGE_STATUS), Path::new(PACKAGE_INFO)]
        .into_iter()
        .map(fingerprint)
        .collect()
}

fn default_cache_base() -> Option<PathBuf> {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|root| root.join(".cache"))
        })
}

impl Cache {
    fn open(knowledge: &CommandKnowledge, base: &Path) -> Option<Self> {
        let identity = executable_fingerprints(&knowledge.executable)?;
        fs::create_dir_all(base).ok()?;
        let directory = base.join("termsense-command-knowledge");
        if !private_directory(&directory) {
            return None;
        }
        // Fixed buckets cap disk usage. Collisions miss and atomically replace their slot.
        let name = Path::new(&knowledge.requested).file_name()?.to_str()?;
        if !valid_name(name) {
            return None;
        }
        let digest = ring::digest::digest(&ring::digest::SHA256, name.as_bytes());
        let slot = digest.as_ref()[0] % 64;
        Some(Self {
            path: directory.join(format!("{slot:02x}.json")),
            identity,
        })
    }

    fn load(&self, current: &CommandKnowledge) -> Option<CommandKnowledge> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&self.path)
            .ok()?;
        let metadata = file.metadata().ok()?;
        if !metadata.is_file()
            || metadata.uid() != unsafe { libc::geteuid() }
            || metadata.mode() & 0o077 != 0
            || metadata.size() > MAX_CACHE_ENTRY as u64
        {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(MAX_CACHE_ENTRY as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > MAX_CACHE_ENTRY {
            return None;
        }
        let cached: Cached = serde_json::from_slice(&bytes).ok()?;
        if cached.schema != CACHE_SCHEMA
            || cached.identity != self.identity
            || cached.knowledge.executable != current.executable
            || Path::new(&cached.knowledge.requested).file_name()
                != Path::new(&current.requested).file_name()
            || source_fingerprints(&cached.knowledge)? != cached.sources
        {
            return None;
        }
        let mut knowledge = cached.knowledge;
        knowledge.requested = current.requested.clone();
        knowledge.cache_hit = true;
        Some(knowledge)
    }

    fn store(&self, mut knowledge: CommandKnowledge) -> Option<CommandKnowledge> {
        let sources = source_fingerprints(&knowledge)?;
        let identity = executable_fingerprints(&knowledge.executable)?;
        if identity != self.identity {
            return None;
        }
        let original = std::mem::take(&mut knowledge.requested);
        knowledge.requested = Path::new(&original).file_name()?.to_str()?.to_owned();
        let mut record = Cached {
            schema: CACHE_SCHEMA,
            identity,
            sources,
            knowledge,
        };
        let output = serde_json::to_vec(&record).ok()?;
        record.knowledge.requested = original;
        if output.len() > MAX_CACHE_ENTRY {
            return Some(record.knowledge);
        }
        let _ = self.replace(&output);
        Some(record.knowledge)
    }

    fn replace(&self, output: &[u8]) -> io::Result<()> {
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.path.with_extension("lock"))?;
        let metadata = lock.metadata()?;
        if !metadata.is_file()
            || metadata.uid() != unsafe { libc::geteuid() }
            || metadata.mode() & 0o077 != 0
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        // Do not wait for a concurrent writer on the interactive diagnosis path.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let pending = self.path.with_extension("pending");
        match fs::remove_file(&pending) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&pending)?;
        let result = file
            .write_all(output)
            .and_then(|()| fs::rename(&pending, &self.path));
        if result.is_err() {
            let _ = fs::remove_file(&pending);
        }
        result
    }
}

pub(super) fn discover(program: &str) -> Option<CommandKnowledge> {
    discover_with_cache(
        program,
        default_cache_base().as_deref(),
        Instant::now() + DISCOVERY_DEADLINE,
    )
}

fn discover_with_cache(
    program: &str,
    cache_base: Option<&Path>,
    deadline: Instant,
) -> Option<CommandKnowledge> {
    let (selected, canonical) = resolve(program)?;
    let mut knowledge = CommandKnowledge::identity(program, canonical);
    if !root_controlled(&selected)
        || !root_controlled(&knowledge.executable)
        || !root_controlled(Path::new(PACKAGE_STATUS))
        || !root_controlled(Path::new(PACKAGE_INFO))
    {
        return Some(knowledge);
    }
    let cache = cache_base.and_then(|directory| Cache::open(&knowledge, directory));
    if let Some(existing) = cache.as_ref().and_then(|cache| cache.load(&knowledge)) {
        return Some(existing);
    }
    let Some(package) = owner(&knowledge.executable, deadline) else {
        return Some(knowledge);
    };
    if installed_metadata(&package, &mut knowledge, deadline).is_none() {
        return Some(knowledge);
    }
    let complete = collect_local(&mut knowledge, &package, deadline).is_some();
    if let Some(cache) = cache.filter(|_| complete) {
        let canonical = knowledge.executable.clone();
        return Some(
            cache
                .store(knowledge)
                .unwrap_or_else(|| CommandKnowledge::identity(program, canonical)),
        );
    }
    Some(knowledge)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "termsense-command-knowledge-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            DirBuilder::new().mode(0o700).create(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn reads_literal_fish_flags_without_evaluating_shell_completion_code() {
        let script = r#"
complete -c example -s A -l archive -r -d 'Use this archive'
complete -c example -s q -l quiet
complete -c another -l unrelated
complete -c example -n '__fish_use_subcommand' -l contextual
complete -c example -l (touch /tmp/marker)
complete -c example -l okay; touch /tmp/marker
"#;
        assert_eq!(
            parse_fish_completion(script, "example"),
            BTreeMap::from([
                ("--archive".into(), ArgumentRequirement::Required),
                ("--quiet".into(), ArgumentRequirement::Unknown),
                ("-A".into(), ArgumentRequirement::Required),
                ("-q".into(), ArgumentRequirement::Unknown),
            ])
        );
    }

    #[test]
    fn derives_a_trusted_upstream_root_from_package_metadata() {
        assert_eq!(
            trusted_homepage("ftp://ftp.gnu.org/gnu/example/").as_deref(),
            Some("https://www.gnu.org/software/example/")
        );
        assert_eq!(
            trusted_homepage("https://example.org/project").as_deref(),
            Some("https://example.org/project")
        );
        assert!(trusted_homepage("ftp://mirror.example.org/example/").is_none());
        assert!(trusted_homepage("https://trusted.org@attacker.example/project").is_none());
        assert!(trusted_homepage("https://127.0.0.1/doc").is_none());
    }

    #[test]
    fn identifies_a_private_executable_without_running_it_or_claiming_same_name_package() {
        let directory = Scratch::new();
        let executable = directory.0.join("sed");
        let marker = directory.0.join("was-executed");
        fs::write(
            &executable,
            format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
        )
        .unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let input = executable.to_str().unwrap();
        let knowledge = discover_with_cache(
            input,
            Some(&directory.0),
            Instant::now() + Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(knowledge.requested, input);
        assert_eq!(knowledge.executable, fs::canonicalize(executable).unwrap());
        assert!(knowledge.package.is_none());
        assert!(knowledge.options.is_empty());
        assert!(!marker.exists());
        assert!(!directory.0.join("termsense-command-knowledge").exists());
    }

    #[test]
    fn recognizes_packaged_option_aliases_without_host_manuals() {
        let manual = parse_manual(
            r#".SH DESCRIPTION
.TP
\fB\-n\fR, \fB\-\-quiet\fR, \fB\-\-silent\fR
Suppress automatic printing.
.TP
.BR \-t ", " \-\-list
List entries.
.TP
\fB\-\-test\fR
Test integrity.
"#,
        );
        for flag in ["-n", "--quiet", "--silent", "--list", "--test"] {
            assert_eq!(manual.options.get(flag), Some(&ArgumentRequirement::None));
            assert!(!manual.option_descriptions[flag].is_empty());
        }
    }

    #[test]
    fn discovers_and_caches_installed_command_capabilities() {
        let directory = Scratch::new();
        for (tool, option) in [("sed", "--quiet"), ("tar", "--list"), ("xz", "--test")] {
            let path = format!("/usr/bin/{tool}");
            if !Path::new(&path).is_file() || !Path::new(QUERY).is_file() {
                continue;
            }
            let manual = format!("/usr/share/man/man1/{tool}.1.gz");
            if !Path::new(&manual).is_file() {
                continue;
            }
            let initial = discover_with_cache(
                &path,
                Some(&directory.0),
                Instant::now() + Duration::from_secs(2),
            )
            .unwrap();
            assert_eq!(initial.requested, path);
            assert!(initial.package.is_some(), "{tool}: package missing");
            assert!(initial.version.is_some(), "{tool}: version missing");
            assert_eq!(
                initial.options.get(option),
                Some(&ArgumentRequirement::None),
                "{tool}: {option} missing or unsafe to classify, version={:?}, docs={:?}, options={}",
                initial.version,
                initial.documentation,
                initial.options.len()
            );
            assert!(!initial.option_descriptions[option].is_empty());
            assert_eq!(initial.option_sources[option], Path::new(&manual));
            assert!(initial.official_root.is_some());
            assert!(!initial.cache_hit);
            let alternate_spelling = format!("/usr/bin/./{tool}");
            let reused = discover_with_cache(
                &alternate_spelling,
                Some(&directory.0),
                Instant::now() + Duration::from_secs(2),
            )
            .unwrap();
            assert!(
                reused.cache_hit,
                "{tool}: packaged knowledge was not reused"
            );
            assert_eq!(reused.requested, alternate_spelling);
            assert_eq!(reused.version, initial.version);

            let cache = Cache::open(&initial, &directory.0).unwrap();
            let mut old_state: Cached =
                serde_json::from_slice(&fs::read(&cache.path).unwrap()).unwrap();
            assert_eq!(old_state.knowledge.requested, tool);
            old_state.identity[1].changed.1 ^= 1;
            cache
                .replace(&serde_json::to_vec(&old_state).unwrap())
                .unwrap();
            assert!(cache.load(&initial).is_none(), "the package status changed");
        }
    }

    #[test]
    fn parses_declared_flags_and_their_arguments_without_collecting_prose_references() {
        let manual = parse_manual(
            r#"
.SH SYNOPSIS
.B toolkit
.RI [ options ]
.SH DESCRIPTION
.TP
.BR \-r ", " \-\-read =\fIFILE\fR
Reads a file. An example references
.B \-\-example-only
but is prose.
.HP
\fB\-\-level\fR[=\fISIZE\fR]
.IP
Optional size.
.SH OPERATIONS
.TP
\fB\-t\fR, \fB\-\-test\fR
Test an input.
"#,
        );
        assert_eq!(
            manual.options.get("--read"),
            Some(&ArgumentRequirement::Required)
        );
        assert_eq!(
            manual.options.get("-r"),
            Some(&ArgumentRequirement::Required)
        );
        assert_eq!(
            manual.options.get("--level"),
            Some(&ArgumentRequirement::Optional)
        );
        assert_eq!(
            manual.options.get("--test"),
            Some(&ArgumentRequirement::None)
        );
        assert!(!manual.options.contains_key("--example-only"));
        assert_eq!(manual.synopsis, ["toolkit", "[ options ]"]);
    }

    #[test]
    fn parses_command_declarations_without_collecting_command_references() {
        let manual = parse_manual(
            r#"
.SH "COMMANDS"
.SS "Service Commands"
.PP
\fBlist\-items\fR [\fIPATTERN\fR...]
.RS 4
This command uses
\fBshow\-internals\fR.
.RE
.TP
.B reload
Reload all items.
"#,
        );
        assert_eq!(
            manual.subcommands,
            BTreeSet::from(["list-items".into(), "reload".into()])
        );
        assert_eq!(
            manual.subcommand_descriptions["reload"],
            "Reload all items."
        );
    }
    #[test]
    fn roff_option_aliases_can_be_separated_by_spaces() {
        let input = r".SH OPTIONS
.TP
.B \-t \-\-test
Check the input integrity.
.TP
.B \-s \-\-size SIZE
Select the size.";
        let parsed = parse_manual(input);
        assert_eq!(
            parsed.options.get("--test"),
            Some(&ArgumentRequirement::None)
        );
        assert_eq!(parsed.options.get("-t"), Some(&ArgumentRequirement::None));
        assert_eq!(
            parsed.options.get("--size"),
            Some(&ArgumentRequirement::Required)
        );
        assert_eq!(
            parsed.options.get("-s"),
            Some(&ArgumentRequirement::Required)
        );
        assert!(parsed.option_descriptions["--test"].contains("integrity"));
    }
}
