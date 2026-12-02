//! Passive, bounded inspection of the Debian package status database.
use serde::Serialize;
use std::io::{self, Read};

const MAX_DATABASE: usize = 64 * 1024 * 1024;

#[derive(Serialize)]
pub struct PackageContext<'a> {
    package: &'a str,
    state: &'static str,
    version: Option<String>,
    source: &'static str,
    executed: bool,
    network_used: bool,
}

fn valid_package(name: &str) -> bool {
    (2..=255).contains(&name.len())
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.')
        })
}

fn valid_version(version: &str) -> bool {
    if version.is_empty() || version.len() > 512 {
        return false;
    }
    let upstream = if let Some((epoch, rest)) = version.split_once(':') {
        if epoch.is_empty() || !epoch.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        rest
    } else {
        version
    };
    upstream.as_bytes().first().is_some_and(u8::is_ascii_digit)
        && upstream
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-' | b'~' | b':'))
}

#[derive(Default)]
struct Record<'a> {
    package: Option<&'a str>,
    status: Option<&'a str>,
    version: Option<&'a str>,
    matches_target: bool,
    invalid: bool,
}

fn assign<'a>(field: &mut Option<&'a str>, value: &'a str) -> bool {
    if field.is_some_and(|previous| previous != value) {
        return false;
    }
    *field = Some(value);
    true
}

#[derive(Default)]
struct Summary<'a> {
    found: bool,
    invalid: bool,
    ambiguous: bool,
    version: Option<&'a str>,
}

impl<'a> Summary<'a> {
    fn record(&mut self, record: Record<'a>) {
        if !record.matches_target {
            return;
        }
        self.found = true;
        if record.invalid {
            self.invalid = true;
            return;
        }
        let Some(status) = record.status else {
            self.invalid = true;
            return;
        };
        let mut parts = status.split_ascii_whitespace();
        let (Some(want), Some(error), Some(state), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            self.invalid = true;
            return;
        };
        if !matches!(want, "unknown" | "install" | "hold" | "deinstall" | "purge")
            || !matches!(error, "ok" | "reinstreq")
        {
            self.invalid = true;
            return;
        }
        if state != "installed" || error != "ok" {
            return;
        }
        let Some(version) = record.version.filter(|version| valid_version(version)) else {
            self.invalid = true;
            return;
        };
        if !assign(&mut self.version, version) {
            self.ambiguous = true;
        }
    }
}

fn parse<'a>(package: &'a str, text: &str, source: &'static str) -> PackageContext<'a> {
    let mut summary = Summary::default();
    let mut record = Record::default();
    let mut relevant_field = false;
    for line in text.lines() {
        if line.is_empty() {
            summary.record(std::mem::take(&mut record));
            relevant_field = false;
            continue;
        }
        if line.starts_with([' ', '\t']) {
            // Continuation lines belong to the preceding field. Only
            // single-line scalar metadata is accepted for fields we use.
            record.invalid |= relevant_field;
            continue;
        }
        relevant_field = false;
        let Some((key, raw)) = line.split_once(':') else {
            record.invalid = true;
            continue;
        };
        let value = raw.trim_matches([' ', '\t']);
        match key.to_ascii_lowercase().as_str() {
            "package" => {
                record.matches_target |= value == package;
                record.invalid |= !assign(&mut record.package, value);
                relevant_field = true;
            }
            "status" => {
                record.invalid |= !assign(&mut record.status, value);
                relevant_field = true;
            }
            "version" => {
                record.invalid |= !assign(&mut record.version, value);
                relevant_field = true;
            }
            _ => {}
        }
    }
    summary.record(record);
    let (state, version) = if summary.invalid {
        ("invalid_metadata", None)
    } else if summary.ambiguous {
        ("ambiguous", None)
    } else if let Some(version) = summary.version {
        ("installed", Some(version.to_owned()))
    } else if summary.found {
        ("not_installed", None)
    } else {
        ("not_found", None)
    };
    PackageContext {
        package,
        state,
        version,
        source,
        executed: false,
        network_used: false,
    }
}

fn read_database(reader: impl Read) -> Result<String, String> {
    let mut bytes = Vec::new();
    reader
        .take((MAX_DATABASE + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "Unable to read package metadata".to_string())?;
    if bytes.len() > MAX_DATABASE {
        return Err("Package metadata exceeds 64 MiB".into());
    }
    String::from_utf8(bytes).map_err(|_| "Package metadata is not UTF-8".into())
}

pub fn inspect(package: &str, fixture: bool) -> Result<PackageContext<'_>, String> {
    if !valid_package(package) {
        return Err("Expected a valid Debian package name".into());
    }
    if fixture {
        let text = read_database(io::stdin().lock())?;
        return Ok(parse(package, &text, "fixture"));
    }
    match std::fs::File::open("/var/lib/dpkg/status") {
        Ok(file) => {
            let text = read_database(file)?;
            Ok(parse(package, &text, "local"))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(PackageContext {
            package,
            state: "database_unavailable",
            version: None,
            source: "local",
            executed: false,
            network_used: false,
        }),
        Err(_) => Err("Unable to open package metadata".into()),
    }
}
