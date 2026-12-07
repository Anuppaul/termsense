use super::dynamic_knowledge::{executable, termsense_debian_version};
use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

fn identity(path: &Path) -> Option<(u64, u64)> {
    let metadata = path.metadata().ok()?;
    Some((metadata.dev(), metadata.ino()))
}

pub fn report_installations() {
    let active = std::env::current_exe().ok();
    if let Some(path) = &active {
        println!("  Active binary: {path:?}");
    } else {
        println!("  Active binary: unavailable");
    }

    let debian = Path::new("/usr/bin/termsense");
    let version = termsense_debian_version();
    let installed = version.is_some() && executable(debian);
    if let Some(version) = version {
        let state = if installed {
            ""
        } else {
            ", missing or not executable"
        };
        println!("  Debian-installed binary: {debian:?} (version {version}{state})");
    } else {
        println!("  Debian-installed binary: not detected");
    }
    let debian_id = installed.then(|| identity(debian)).flatten();

    let path = std::env::var_os("PATH");
    let cwd = std::env::current_dir().ok();
    let mut seen = HashSet::new();
    let matches: Vec<_> = path
        .iter()
        .flat_map(std::env::split_paths)
        .filter_map(|dir| {
            if dir.is_absolute() {
                Some(dir)
            } else {
                cwd.as_ref().map(|cwd| cwd.join(dir))
            }
        })
        .map(|dir| dir.join("termsense"))
        .filter(|path| executable(path))
        .filter_map(|path| identity(&path).map(|id| (path, id)))
        .filter(|(_, id)| seen.insert(*id))
        .collect();
    if let Some((first, first_id)) = matches.first() {
        println!("  PATH first match: {first:?}");
        if debian_id.is_some_and(|id| id != *first_id && seen.contains(&id)) {
            println!("  PATH shadowing: {first:?} precedes {debian:?}");
        }
        for (path, _) in &matches[1..] {
            println!("  Later PATH match: {path:?}");
        }
    } else {
        println!("  PATH first match: none");
    }
    if debian_id.is_some_and(|id| !seen.contains(&id)) {
        println!("  Debian-installed binary is outside PATH");
    }
    seen.extend(debian_id);
    seen.extend(active.and_then(|path| identity(&path)));
    if seen.len() > 1 {
        println!(
            "  Duplicate installations: {} distinct binaries detected",
            seen.len()
        );
    }
}
