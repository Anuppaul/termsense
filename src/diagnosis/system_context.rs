//! Local system metadata only. Never source os-release as a shell script.
use serde::Serialize;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

const MAX_METADATA: usize = 64 * 1024;

#[derive(Serialize)]
pub struct SystemContext {
    pub(crate) os: Option<String>,
    pub(crate) os_version: Option<String>,
    package_manager_family: Option<&'static str>,
    architecture: Option<&'static str>,
    kernel_release: Option<String>,
    source: &'static str,
    network_used: bool,
}

fn read_bounded(reader: impl Read) -> Result<String, String> {
    let mut bytes = Vec::new();
    reader
        .take((MAX_METADATA + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "Unable to read system metadata".to_string())?;
    if bytes.len() > MAX_METADATA {
        return Err("System metadata exceeds 64 KiB".into());
    }
    String::from_utf8(bytes).map_err(|_| "System metadata is not UTF-8".into())
}

fn field_value(raw: &str, allow_spaces: bool, limit: usize) -> Option<String> {
    let raw = raw.trim();
    let value = if raw.starts_with('"') {
        raw.strip_prefix('"')?.strip_suffix('"')?
    } else if raw.starts_with('\'') {
        raw.strip_prefix('\'')?.strip_suffix('\'')?
    } else {
        raw
    };
    if value.is_empty()
        || value.len() > limit
        || !value.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(b, b'.' | b'_' | b'-')
                || (allow_spaces && b == b' ')
        })
    {
        return None;
    }
    Some(value.to_owned())
}

// A conflicting duplicate or malformed occurrence invalidates the field.
// Repeated identical assignments are harmless; no other fields are exported.
fn field(text: &str, key: &str, allow_spaces: bool, limit: usize) -> Option<String> {
    let mut found: Option<String> = None;
    for line in text.lines() {
        let Some((name, raw)) = line.trim().split_once('=') else {
            continue;
        };
        if name != key {
            continue;
        }
        let value = field_value(raw, allow_spaces, limit)?;
        if found.as_ref().is_some_and(|previous| previous != &value) {
            return None;
        }
        found = Some(value);
    }
    found
}

pub(super) fn family(id: &str) -> Option<&'static str> {
    match id {
        "debian" | "ubuntu" | "linuxmint" | "pop" | "raspbian" | "kali" => Some("apt"),
        "fedora" | "rhel" | "centos" | "rocky" | "almalinux" => Some("dnf"),
        "arch" | "manjaro" | "endeavouros" => Some("pacman"),
        "opensuse" | "opensuse-leap" | "opensuse-tumbleweed" | "sles" | "suse" => Some("zypper"),
        "alpine" => Some("apk"),
        _ => None,
    }
}

fn parse(text: &str, source: &'static str) -> SystemContext {
    let os = field(text, "ID", false, 64);
    let os_version = os
        .as_ref()
        .and_then(|_| field(text, "VERSION_ID", false, 64));
    let package_manager_family = os.as_deref().and_then(|id| {
        family(id).or_else(|| {
            let like = field(text, "ID_LIKE", true, 256)?;
            let mut families = like.split_whitespace().filter_map(family);
            let first = families.next()?;
            families.all(|other| other == first).then_some(first)
        })
    });
    SystemContext {
        os,
        os_version,
        package_manager_family,
        architecture: None,
        kernel_release: None,
        source,
        network_used: false,
    }
}

pub fn fixture() -> Result<SystemContext, String> {
    let text = read_bounded(io::stdin().lock())?;
    Ok(parse(&text, "fixture"))
}

fn local_os_release() -> Result<String, String> {
    match File::open(Path::new("/etc/os-release")) {
        Ok(file) => read_bounded(file),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            match File::open(Path::new("/usr/lib/os-release")) {
                Ok(file) => read_bounded(file),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
                Err(_) => Err("Unable to open system metadata".into()),
            }
        }
        Err(_) => Err("Unable to open system metadata".into()),
    }
}

pub fn local() -> Result<SystemContext, String> {
    let mut context = parse(&local_os_release()?, "local");
    context.architecture = Some(std::env::consts::ARCH);
    context.kernel_release = File::open("/proc/sys/kernel/osrelease")
        .ok()
        .and_then(|file| read_bounded(file).ok())
        .and_then(|text| field_value(text.trim(), false, 256))
        .filter(|value| !value.is_empty());
    Ok(context)
}
