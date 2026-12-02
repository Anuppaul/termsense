//! Passive runtime hints. Missing markers never establish a native host.
use serde::{Deserialize, Serialize};
use std::io::{self, Read};
use std::path::Path;

const MAX_METADATA: usize = 64 * 1024;

#[derive(Default, Deserialize)]
struct Metadata {
    kernel_release: Option<String>,
    docker_marker: Option<bool>,
    container_marker: Option<String>,
    podman_marker: Option<bool>,
}

#[derive(Serialize)]
pub struct RuntimeContext {
    wsl: &'static str,
    container: &'static str,
    container_kind: Option<&'static str>,
    source: &'static str,
    network_used: bool,
    executed: bool,
}

fn read_bounded(reader: impl Read) -> Result<String, String> {
    let mut bytes = Vec::new();
    reader
        .take((MAX_METADATA + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "Unable to read runtime metadata".to_string())?;
    if bytes.len() > MAX_METADATA {
        return Err("Runtime metadata exceeds 64 KiB".into());
    }
    String::from_utf8(bytes).map_err(|_| "Runtime metadata is not UTF-8".into())
}

fn read_local(path: &str) -> Option<String> {
    std::fs::File::open(path)
        .ok()
        .and_then(|file| read_bounded(file).ok())
}

fn classify(metadata: Metadata, source: &'static str) -> RuntimeContext {
    let wsl = match metadata.kernel_release.as_deref().map(str::trim) {
        Some(release) if !release.is_empty() => {
            let release = release.to_ascii_lowercase();
            if release.contains("microsoft") || release.contains("wsl") {
                "detected"
            } else {
                "not_detected"
            }
        }
        _ => "unknown",
    };
    let mut kinds = std::collections::BTreeSet::new();
    if metadata.docker_marker == Some(true) {
        kinds.insert("docker");
    }
    if metadata.podman_marker == Some(true) {
        kinds.insert("podman");
    }
    match metadata.container_marker.as_deref().map(str::trim) {
        Some("docker") => {
            kinds.insert("docker");
        }
        Some("podman") => {
            kinds.insert("podman");
        }
        Some("lxc") => {
            kinds.insert("lxc");
        }
        Some("systemd-nspawn") => {
            kinds.insert("systemd-nspawn");
        }
        _ => {}
    }
    RuntimeContext {
        wsl,
        container: if kinds.is_empty() {
            "unknown"
        } else {
            "detected"
        },
        container_kind: if kinds.len() == 1 {
            kinds.first().copied()
        } else {
            None
        },
        source,
        network_used: false,
        executed: false,
    }
}

pub fn inspect(fixture: bool) -> Result<RuntimeContext, String> {
    if fixture {
        let text = read_bounded(io::stdin().lock())?;
        let metadata = serde_json::from_str(&text)
            .map_err(|_| "Invalid runtime metadata schema".to_string())?;
        return Ok(classify(metadata, "fixture"));
    }
    let metadata = Metadata {
        kernel_release: read_local("/proc/sys/kernel/osrelease"),
        docker_marker: Some(Path::new("/.dockerenv").is_file()),
        container_marker: read_local("/run/systemd/container"),
        podman_marker: Some(Path::new("/run/.containerenv").is_file()),
    };
    Ok(classify(metadata, "local"))
}
