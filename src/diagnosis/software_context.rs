//! Inspect executable metadata without launching programs or disclosing paths.
use serde::Serialize;
use std::os::unix::fs::PermissionsExt;

#[derive(Serialize)]
pub struct SoftwareContext<'a> {
    program: &'a str,
    resolution: &'static str,
    version: Option<String>,
    executed: bool,
    network_used: bool,
}

pub fn inspect(program: &str) -> Result<SoftwareContext<'_>, String> {
    if program.is_empty()
        || program.len() > 255
        || program.starts_with('-')
        || matches!(program, "." | "..")
        || !program
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+'))
    {
        return Err("Expected a single executable name, not a path or shell expression".into());
    }

    let mut resolution = "path_unavailable";
    if let Some(path) = std::env::var_os("PATH") {
        use std::os::unix::ffi::OsStrExt;
        if path.as_os_str().as_bytes().len() > 65536 {
            return Err("PATH exceeds inspection limit".into());
        }
        resolution = "not_found";
        for (index, dir) in std::env::split_paths(&path).enumerate() {
            if index >= 256 {
                resolution = "inspection_incomplete";
                break;
            }
            if !dir.is_absolute() {
                continue;
            }
            match std::fs::metadata(dir.join(program)) {
                Ok(metadata)
                    if metadata.is_file() && metadata.permissions().mode() & 0o111 != 0 =>
                {
                    resolution = "executable_candidate";
                    break;
                }
                Ok(_) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => resolution = "inspection_incomplete",
            }
        }
    }

    Ok(SoftwareContext {
        program,
        resolution,
        version: None,
        executed: false,
        network_used: false,
    })
}
