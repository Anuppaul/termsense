//! Passive evidence for dependencies in a scoped project runtime.

use super::dynamic_reason::{ErrorCategory, ErrorContext};
use super::repair_local::filesystem::{ObservationError, ScopedPath};
use serde::Serialize;
use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Serialize)]
pub(super) struct RuntimeEvidence {
    pub(super) module: String,
    pub(super) evidence: Vec<RuntimeFact>,
    pub(super) repair: Option<InterpreterRepair>,
    pub(super) missing_evidence: Vec<&'static str>,
}

#[derive(Debug, Serialize)]
pub(super) struct RuntimeFact {
    pub(super) kind: RuntimeFactKind,
    pub(super) source: String,
    pub(super) observation: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum RuntimeFactKind {
    NativeMissingModule,
    ScopedInterpreter,
    RequirementConstraint,
    InstalledModule,
}

#[derive(Debug, Serialize)]
pub(super) struct InterpreterRepair {
    pub(super) interpreter: String,
    pub(super) argv: Vec<String>,
    pub(super) prerequisites: &'static [&'static str],
    pub(super) expected_effect: String,
    pub(super) possible_side_effects: &'static [&'static str],
    pub(super) verification: String,
    pub(super) documentation: &'static str,
}

pub(super) fn observe(
    context: &ErrorContext,
    stderr: &str,
    resolved_executable: Option<&Path>,
    observation_root: Option<&Path>,
    deadline: Instant,
) -> Option<RuntimeEvidence> {
    let (module, trace) = native_failure(context, stderr)?;
    let mut report = RuntimeEvidence {
        module: module.into(),
        evidence: vec![RuntimeFact {
            kind: RuntimeFactKind::NativeMissingModule,
            source: "captured stderr from the failed invocation".into(),
            observation: format!("Python reported No module named '{module}'."),
        }],
        repair: None,
        missing_evidence: Vec::new(),
    };
    match project_repair(
        context,
        module,
        trace,
        resolved_executable,
        observation_root,
        deadline,
        &mut report.evidence,
    ) {
        Ok(repair) => report.repair = Some(repair),
        Err(missing) => report.missing_evidence.push(missing),
    }
    Some(report)
}

const MODULE_PREFIX: &str = "ModuleNotFoundError: No module named '";
const TRACEBACK: &str = "Traceback (most recent call last):";
const ENVIRONMENT: &str =
    "A unique scoped virtual environment using the resolved Python executable";
const IMPORT_PATHS: &str = "Static, unambiguous import paths for the scoped virtual environment";
const REQUIREMENT: &str =
    "An exact project dependency pin and matching installed distribution metadata";
const PAYLOAD: &str = "A uniquely owned and readable module in the scoped virtual environment";
const TIME_BUDGET: &str = "Completed scoped dependency observations within the time budget";

fn identifier(name: &str) -> bool {
    name.as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn python_name(name: &str) -> bool {
    matches!(name, "python" | "python3") || name.strip_prefix("python3.").is_some_and(decimal)
}

fn native_failure<'a>(context: &ErrorContext, stderr: &'a str) -> Option<(&'a str, &'a str)> {
    if !(1..128).contains(&context.status)
        || context.category != ErrorCategory::DependencyUnavailable
        || !python_name(Path::new(&context.executable).file_name()?.to_str()?)
        || stderr.len() > 16 * 1024
    {
        return None;
    }
    let (trace, error) = stderr.trim_end().rsplit_once('\n')?;
    let module = error.strip_prefix(MODULE_PREFIX)?.strip_suffix('\'')?;
    (module.len() <= 128
        && module.split('.').all(identifier)
        && trace.lines().next() == Some(TRACEBACK)
        && !trace
            .lines()
            .skip(1)
            .any(|line| line.starts_with(MODULE_PREFIX) || line == TRACEBACK))
    .then_some((module, trace))
}

fn decimal(value: &str) -> bool {
    !value.is_empty() && value.len() <= 3 && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn project_path(root: &Path, path: &Path) -> Option<ScopedPath> {
    ScopedPath::open_python_project(root, path).ok()
}

fn text(root: &Path, path: &Path) -> Option<String> {
    project_path(root, path)?.read_project_metadata().ok()
}

fn display_path(path: &Path) -> Option<&str> {
    path.to_str()
        .filter(|value| value.is_ascii() && !value.bytes().any(|byte| byte.is_ascii_control()))
}

fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn import_statement(source: &str, line: usize, module: &str) -> Option<()> {
    let statement = format!("import {module}");
    let mut lines = source.lines();
    for _ in 1..line {
        let prefix = lines.next()?.trim();
        if !prefix.is_empty() && !prefix.starts_with('#') {
            return None;
        }
    }
    (lines.next()? == statement).then_some(())
}

fn direct_import(context: &ErrorContext, trace: &str, root: &Path, module: &str) -> Option<()> {
    let mut trace_lines = trace.lines().skip(1);
    let frame = trace_lines.next()?.strip_prefix("  File \"")?;
    let (file, line) = frame.split_once("\", line ")?;
    let line: usize = line.strip_suffix(", in <module>")?.parse().ok()?;
    if !(1..=128).contains(&line) || !identifier(module) || context.argv.len() > 64 {
        return None;
    }
    let mut arguments = context.argv.iter();
    let mut isolated = false;
    let first = loop {
        match arguments.next()?.as_str() {
            "-I" if !isolated => isolated = true,
            "-B" => (),
            first => break first,
        }
    };
    if !isolated
        || ["LD_AUDIT", "LD_PRELOAD"]
            .iter()
            .any(|name| std::env::var_os(name).is_some())
    {
        return None;
    }
    if first == "-c" && file == "<string>" && trace_lines.next().is_none() {
        return import_statement(arguments.next()?, line, module);
    }
    let script = Path::new(first);
    if first.starts_with('-') || script.extension()?.to_str()? != "py" {
        return None;
    }
    let absolute = if script.is_absolute() {
        script.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(script)
    };
    if file != display_path(&absolute)?
        || trace_lines.next()?.trim() != format!("import {module}")
        || trace_lines.next().is_some()
    {
        return None;
    }
    import_statement(&text(root, &absolute)?, line, module)
}

fn key_values(text: &str, separator: char) -> Option<BTreeMap<&str, &str>> {
    let mut properties = BTreeMap::new();
    for line in text.lines().take_while(|line| !line.is_empty()) {
        let (key, value) = line.split_once(separator)?;
        if properties.insert(key.trim(), value.trim()).is_some() {
            return None;
        }
    }
    Some(properties)
}

fn distribution_matches(metadata: &str, normalized: &str, version: &str) -> bool {
    let mut installed_name = None;
    let mut installed_version = None;
    for line in metadata.lines().take_while(|line| !line.is_empty()) {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key.eq_ignore_ascii_case("Name") {
            if installed_name.replace(value.trim()).is_some() {
                return false;
            }
        } else if key.eq_ignore_ascii_case("Version")
            && installed_version.replace(value.trim()).is_some()
        {
            return false;
        }
    }
    installed_name.and_then(normalized_distribution).as_deref() == Some(normalized)
        && installed_version == Some(version)
}

struct Environment {
    interpreter: PathBuf,
    configuration: PathBuf,
    site: PathBuf,
    major_minor: String,
}

fn environment(root: &Path, base: &Path) -> Option<Environment> {
    let major_minor = base.file_name()?.to_str()?.strip_prefix("python")?;
    if !major_minor.strip_prefix("3.").is_some_and(decimal) {
        return None;
    }
    let mut observed = None;
    for name in [".venv", "venv"] {
        let candidate = root.join(name);
        match project_path(root, &candidate)?.metadata() {
            Err(ObservationError::Missing) => (),
            Ok(metadata) if metadata.is_dir() && observed.is_none() => observed = Some(candidate),
            _ => return None,
        }
    }
    let observed = observed?;
    let configuration = observed.join("pyvenv.cfg");
    let content = text(root, &configuration)?;
    let properties = key_values(&content, '=')?;
    let version = properties.get("version")?;
    if properties.get("include-system-site-packages") != Some(&"false")
        || !version
            .strip_prefix(major_minor)?
            .strip_prefix('.')
            .is_some_and(decimal)
        || Path::new(properties.get("home")?) != base.parent()?
        || properties
            .get("executable")
            .is_some_and(|expected| Path::new(expected) != base)
    {
        return None;
    }
    let bin = observed.join("bin");
    let interpreter = bin.join("python3");
    let target = project_path(root, &interpreter)?.link_target().ok()?;
    if target != base
        && (target != Path::new(&format!("python{major_minor}"))
            || project_path(root, &bin.join(target))?.link_target().ok()? != base)
    {
        return None;
    }
    Some(Environment {
        interpreter,
        configuration,
        site: observed.join(format!("lib/python{major_minor}/site-packages")),
        major_minor: major_minor.into(),
    })
}

fn normalized_distribution(name: &str) -> Option<String> {
    if name.len() > 128
        || !name.as_bytes().first()?.is_ascii_alphanumeric()
        || !name.as_bytes().last()?.is_ascii_alphanumeric()
    {
        return None;
    }
    let mut normalized = String::with_capacity(name.len());
    for character in name.chars() {
        match character {
            'A'..='Z' | 'a'..='z' | '0'..='9' => normalized.push(character.to_ascii_lowercase()),
            '-' | '_' | '.' if !normalized.ends_with('_') => normalized.push('_'),
            '-' | '_' | '.' => (),
            _ => return None,
        }
    }
    Some(normalized)
}

fn pins(requirements: &str) -> Option<BTreeMap<String, (&str, &str)>> {
    let mut result = BTreeMap::new();
    for line in requirements.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, version) = line.split_once("==")?;
        let name = name.trim();
        let version = version.trim();
        if version.len() > 64
            || !version.as_bytes().first()?.is_ascii_digit()
            || !version
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'+' | b'!'))
            || result.len() == 32
            || result
                .insert(normalized_distribution(name)?, (name, version))
                .is_some()
        {
            return None;
        }
    }
    Some(result)
}

fn module_payload(
    root: &Path,
    site: &Path,
    names: &[String],
    module: &str,
) -> Option<(PathBuf, String)> {
    let source = format!("{module}.py");
    let mut matching = names
        .iter()
        .filter(|name| *name == module || *name == &source || alternate_import_entry(name, module));
    let match_name = matching.next()?;
    if matching.next().is_some() {
        return None;
    }
    let record_entry = match match_name.as_str() {
        name if name == module => {
            let package = project_path(root, &site.join(module))?;
            if package
                .directory_names()
                .ok()?
                .iter()
                .any(|name| alternate_import_entry(name, "__init__"))
            {
                return None;
            }
            format!("{module}/__init__.py")
        }
        name if name == source => source,
        _ => return None,
    };
    let payload = site.join(&record_entry);
    let scoped = project_path(root, &payload)?;
    let metadata = scoped.metadata().ok()?;
    (metadata.is_file() && metadata.nlink() == 1 && scoped.effective_access(libc::R_OK).ok()?)
        .then_some((payload, record_entry))
}

fn alternate_import_entry(name: &str, stem: &str) -> bool {
    name.strip_prefix(stem).is_some_and(|suffix| {
        suffix == ".pyc" || suffix.starts_with('.') && suffix.ends_with(".so")
    })
}

fn project_repair(
    context: &ErrorContext,
    module: &str,
    trace: &str,
    resolved_executable: Option<&Path>,
    observation_root: Option<&Path>,
    deadline: Instant,
    evidence: &mut Vec<RuntimeFact>,
) -> Result<InterpreterRepair, &'static str> {
    if Instant::now() >= deadline {
        return Err(TIME_BUDGET);
    }
    let root = observation_root.ok_or(ENVIRONMENT)?;
    direct_import(context, trace, root, module)
        .ok_or("A direct top-level import in the scoped script or isolated Python invocation")?;
    let environment =
        environment(root, resolved_executable.ok_or(ENVIRONMENT)?).ok_or(ENVIRONMENT)?;
    let interpreter = display_path(&environment.interpreter).ok_or(ENVIRONMENT)?;
    let site = display_path(&environment.site).ok_or(ENVIRONMENT)?;
    evidence.push(RuntimeFact {
        kind: RuntimeFactKind::ScopedInterpreter,
        source: display_path(&environment.configuration).ok_or(ENVIRONMENT)?.into(),
        observation: format!("The project has an isolated Python {} virtual environment. Its scoped interpreter link points to the resolved Python executable.", environment.major_minor),
    });

    let names = project_path(root, &environment.site)
        .and_then(|path| path.directory_names().ok())
        .filter(|names| {
            !names.iter().any(|name| {
                name.ends_with(".pth")
                    || name.starts_with("sitecustomize")
                    || name.starts_with("usercustomize")
            })
        })
        .ok_or(IMPORT_PATHS)?;
    let (payload, record_entry) =
        module_payload(root, &environment.site, &names, module).ok_or(PAYLOAD)?;
    let requirement_path = root.join("requirements.txt");
    let requirements = text(root, &requirement_path).ok_or(REQUIREMENT)?;
    let mut ownership = None;
    for (normalized, (name, version)) in pins(&requirements).ok_or(REQUIREMENT)? {
        if Instant::now() >= deadline {
            return Err(TIME_BUDGET);
        }
        let expected = format!("{normalized}-{version}.dist-info");
        if !names.contains(&expected) {
            continue;
        }
        let directory = environment.site.join(&expected);
        let record = directory.join("RECORD");
        let Some(contents) = text(root, &record) else {
            continue;
        };
        if !contents.lines().any(|line| {
            line.split(',').next() == Some(&record_entry) && line.split(',').count() == 3
        }) {
            continue;
        }
        if ownership.is_some()
            || names.iter().any(|item| {
                item != &expected
                    && item.ends_with(".dist-info")
                    && item.starts_with(&format!("{normalized}-"))
            })
        {
            return Err(REQUIREMENT);
        }
        let metadata_path = directory.join("METADATA");
        let metadata = text(root, &metadata_path).ok_or(REQUIREMENT)?;
        if !distribution_matches(&metadata, &normalized, version) {
            return Err(REQUIREMENT);
        }
        ownership = Some((name, version, record));
    }
    let (name, version, record) = ownership.ok_or(REQUIREMENT)?;
    if Instant::now() >= deadline {
        return Err(TIME_BUDGET);
    }
    let payload = display_path(&payload).ok_or(PAYLOAD)?;
    evidence.push(RuntimeFact {
        kind: RuntimeFactKind::RequirementConstraint,
        source: display_path(&requirement_path).ok_or(REQUIREMENT)?.into(),
        observation: format!("The project specifies {name}=={version}, which matches the installed distribution metadata."),
    });
    evidence.push(RuntimeFact {
        kind: RuntimeFactKind::InstalledModule,
        source: display_path(&record).ok_or(PAYLOAD)?.into(),
        observation: format!(
            "The distribution RECORD lists the directly observed readable import source {payload}."
        ),
    });
    let verification = format!(
        "Run {} -I -S -B -c {} {} {} and confirm it prints {}.",
        quote(interpreter),
        quote("from importlib.machinery import PathFinder; import sys; spec = PathFinder.find_spec(sys.argv[1], [sys.argv[2]]); print(spec.origin if spec else None)"),
        quote(module),
        quote(site),
        payload,
    );
    Ok(InterpreterRepair {
        interpreter: interpreter.into(),
        argv: context.argv.clone(),
        prerequisites: &[
            "Confirm this is the intended project and virtual environment.",
            "Confirm the script, declared dependency, and interpreter are trusted and unchanged before retrying.",
        ],
        expected_effect: format!("The invocation uses the existing project environment where the source for '{module}' matches the declared dependency pin."),
        possible_side_effects: &[
            "Retrying can run the script past the failed import and perform the original operation.",
            "Python can run package initialization when the script imports the module.",
        ],
        verification,
        documentation: "https://docs.python.org/3/library/venv.html#how-venvs-work",
    })
}

#[cfg(test)]
mod tests;
