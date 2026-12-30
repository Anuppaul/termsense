//! Choices with side effects or external trust requirements. Construct a
//! complete argv from a narrow grammar. Never accept shell fragments.
use super::super::repair_local::filesystem::ObservationError;
use super::{operand, simple, Recovery, ScopedPath};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn field(script: &str) -> Option<(&str, &str)> {
    let (var, rest) = script.strip_prefix("BEGIN { ")?.split_once("=-")?;
    let (number, reference) = rest.split_once("; print $")?;
    (simple(var)
        && !var.as_bytes()[0].is_ascii_digit()
        && digits(number)
        && reference.strip_suffix(" }")? == var)
        .then_some((var, number))
}

fn call(script: &str) -> Option<(&str, &str)> {
    let (name, arg) = script
        .strip_prefix("BEGIN { print ")?
        .strip_suffix(") }")?
        .split_once('(')?;
    (simple(name) && digits(arg) && arg.len() <= 12).then_some((name, arg))
}

fn copy(args: &[String]) -> Option<(&str, &str, &str)> {
    let [input, output, option, tail @ ..] = args else {
        return None;
    };
    let src = input.strip_prefix("if=")?;
    let dest = output.strip_prefix("of=")?;
    (operand(src)
        && operand(dest)
        && src != dest
        && (tail.is_empty() || matches!(tail, [s] if s == "status=none")))
    .then_some((src, dest, option))
}

// Only one GET URL and explicitly reviewed transport flags. Preserve the
// origin; do not accept credentials, redirects, query strings or proxy settings.
pub(super) fn endpoint(args: &[String]) -> Option<(&str, &str, Option<&str>, &str)> {
    let (url, flags) = args.split_last()?;
    let mut flags = flags.iter();
    while let Some(flag) = flags.next() {
        match flag.as_str() {
            "--fail" | "-f" | "--silent" | "-s" | "--show-error" | "-S" | "--fail-with-body" => {}
            "--noproxy" if flags.next()?.as_str() == "*" => {}
            "--connect-timeout" | "--max-time"
                if flags
                    .next()?
                    .parse::<u32>()
                    .is_ok_and(|n| (1..=300).contains(&n)) => {}
            _ => return None,
        }
    }
    let (scheme, address) = url.split_once("://")?;
    let (authority, route) = address.split_once('/').unwrap_or((address, ""));
    let (host, port) = authority
        .split_once(':')
        .map_or((authority, None), |(host, port)| (host, Some(port)));
    if !matches!(scheme, "http" | "https")
        || !valid_host(host)
        || port.is_some_and(|p| !digits(p))
        || !valid_route(route)
    {
        return None;
    }
    Some((scheme, host, port, route))
}

fn valid_host(host: &str) -> bool {
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        return ip.is_loopback();
    }
    // Reject ambiguous numeric IP spellings and local/private DNS suffixes.
    let Some((_, tld)) = host.rsplit_once('.') else {
        return false;
    };
    host.len() <= 253
        && tld.len() >= 2
        && tld.bytes().all(|b| b.is_ascii_alphabetic())
        && !matches!(
            tld.to_ascii_lowercase().as_str(),
            "local" | "localhost" | "internal" | "lan" | "home" | "test" | "invalid" | "onion"
        )
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn valid_route(route: &str) -> bool {
    route.is_empty() || (operand(route) && !route.contains(' '))
}

pub(super) fn keys(issue: &str, args: &[String]) -> &'static [&'static str] {
    match (issue, args) {
        ("awk.negative_index", [s]) if field(s).is_some() => &["field"],
        ("awk.undefined_function", [s]) if call(s).is_some() => &["builtin"],
        ("archive.output_exists", _) => &["stream"],
        ("unzip.destination", _) => &["new-directory"],
        ("openssl.trust_file", [_, _, _, cert]) if operand(cert) => &["approved-ca"],
        ("make.target", _) => &["reviewed-target"],
        ("dd.block_size", _) if copy(args).is_some_and(|(_, _, s)| s.starts_with("bs=")) => {
            &["bytes", "new-output"]
        }
        ("dd.output_exists", _) if copy(args).is_some() => &["new-output"],
        ("ln.destination", _) => &["new-link"],
        ("sha256sum.manifest", [check, strict, _]) if check == "-c" && strict == "--strict" => {
            &["trusted-manifest"]
        }
        ("patch.format" | "patch.missing", _) => &["reviewed-patch"],
        ("curl.connection" | "curl.port", _) if endpoint(args).is_some() => &["port"],
        ("curl.http_not_found", _) if endpoint(args).is_some() => &["route"],
        _ => &[],
    }
}

fn regular(root: &Path, path: &str) -> Option<()> {
    if !operand(path) {
        return None;
    }
    let file = ScopedPath::open(root, Path::new(path)).ok()?;
    let meta = file.metadata().ok()?;
    (meta.is_file() && meta.nlink() == 1 && file.effective_access(libc::R_OK).ok()?).then_some(())
}

// A native conflict alone cannot distinguish a file from a directory or
// symlink. Attribute it to the output operand only for two regular files.
pub(super) fn occupied(ctx: &super::ErrorContext, issue: &str, root: &Path) -> Option<String> {
    let args = ctx.argv.as_slice();
    let (input, output) = match (issue, args) {
        ("archive.output_exists", [_, src]) => {
            let suffix = match ctx.executable.as_str() {
                "gzip" => "gz",
                "bzip2" => "bz2",
                _ => return None,
            };
            (src.as_str(), format!("{src}.{suffix}"))
        }
        ("dd.output_exists", _) => {
            let (src, dest, _) = copy(args)?;
            (src, dest.to_owned())
        }
        ("ln.destination", [src, dest]) => (src.as_str(), dest.clone()),
        _ => return None,
    };
    if input == output {
        return None;
    }
    regular(root, input)?;
    regular(root, &output)?;
    Some(output)
}

fn unused(root: &Path, name: &str) -> Option<()> {
    if !operand(name) {
        return None;
    }
    let path = ScopedPath::open(root, Path::new(name)).ok()?;
    let parent = path.parent_path().ok()?;
    (matches!(path.metadata(), Err(ObservationError::Missing))
        && parent.metadata().ok()?.is_dir()
        && parent.effective_access(libc::W_OK | libc::X_OK).ok()?)
    .then_some(())
}

pub(super) fn edit(
    plan: &Recovery,
    argv: &mut Vec<String>,
    values: &[&str],
    root: Option<&Path>,
) -> Option<&'static str> {
    let value = *values.first()?;
    let effect = match plan.issue {
        "awk.negative_index"
            if digits(value) && (1..=32767).contains(&value.parse::<u32>().ok()?) =>
        {
            let (var, _) = field(&argv[0])?;
            if matches!(
                var,
                "NF" | "NR"
                    | "FNR"
                    | "FS"
                    | "RS"
                    | "OFS"
                    | "ORS"
                    | "ARGC"
                    | "ARGV"
                    | "ENVIRON"
                    | "FILENAME"
                    | "SUBSEP"
                    | "OFMT"
                    | "CONVFMT"
            ) {
                return None;
            }
            argv[0] = format!("BEGIN {{ {var}={value}; print ${var} }}");
            "Use the confirmed positive field index. BEGIN runs before a record is read, so the value may be empty."
        }
        "awk.undefined_function" if matches!(value, "int" | "sqrt" | "sin" | "cos" | "length") => {
            let (_, arg) = call(&argv[0])?;
            argv[0] = format!("BEGIN {{ print {value}({arg}) }}");
            "Apply the selected AWK built-in to the original numeric literal. Confirm its meaning."
        }
        "archive.output_exists" if value == "stdout" => {
            argv[0] = "-c".into();
            "Send compressed bytes to a binary-safe consumer. Do not print them to a terminal or redirect over an existing file."
        }
        "unzip.destination" if value != argv[2] => {
            regular(root?, &argv[0])?;
            unused(root?, value)?;
            argv[2] = value.into();
            argv.insert(0, "-n".into());
            "Extract a reviewed archive into a new directory, skipping existing files. Check member paths and available space first."
        }
        "openssl.trust_file" if value != argv[3] && value != argv[2] => {
            regular(root?, &argv[3])?;
            regular(root?, value)?;
            argv[2] = value.into();
            "Use this operator-approved CA bundle for one verification. Independently confirm its provenance and contents first."
        }
        "make.target" if operand(value) && !value.contains([' ', '/']) => {
            argv[0] = value.into();
            "Build the selected target. Review all recipes and included files first because Make can execute arbitrary project commands."
        }
        "dd.block_size" | "dd.output_exists" => {
            let (src, old, _) = copy(argv)?;
            let dest = *values.last()?;
            if dest == old || dest == src {
                return None;
            }
            regular(root?, src)?;
            unused(root?, dest)?;
            argv[1] = format!("of={dest}");
            if plan.issue == "dd.block_size" {
                if !digits(value) || !(1..=16777216).contains(&value.parse::<u32>().ok()?) {
                    return None;
                }
                argv[2] = format!("bs={value}");
                argv.insert(3, "conv=excl".into());
            }
            "Copy to a new file with exclusive creation. Check free space and input identity before writing."
        }
        "ln.destination" if value != argv[1] => {
            regular(root?, &argv[0])?;
            unused(root?, value)?;
            argv[1] = value.into();
            argv.insert(0, "-T".into());
            "Create a hard link at the new name without replacing an existing entry or treating a directory as a target."
        }
        "sha256sum.manifest" if value != argv[2] => {
            regular(root?, value)?;
            argv[2] = value.into();
            "Check files against the independently authenticated manifest. Review its paths before reading any listed files."
        }
        "patch.format" | "patch.missing" if value != argv[2] && value != argv[1] => {
            regular(root?, &argv[1])?;
            regular(root?, value)?;
            argv[2] = value.into();
            argv.insert(1, "--dry-run".into());
            "Check the reviewed patch against the selected file without applying it."
        }
        "curl.connection" | "curl.port" | "curl.http_not_found" => {
            let (scheme, host, port, route) = endpoint(argv)?;
            let new_url = if plan.issue == "curl.http_not_found" {
                let new_route = value.strip_prefix('/')?;
                if !valid_route(new_route)
                    || port.is_some_and(|p| !p.parse::<u16>().is_ok_and(|n| n > 0))
                {
                    return None;
                }
                let authority = port.map_or_else(|| host.to_owned(), |p| format!("{host}:{p}"));
                format!("{scheme}://{authority}{value}")
            } else {
                let number = value.parse::<u16>().ok()?;
                let default = if scheme == "https" { 443 } else { 80 };
                let original = port.map_or(Some(default), |p| p.parse::<u16>().ok());
                if !digits(value) || number == 0 || original == Some(number) {
                    return None;
                }
                let suffix = argv.last()?.split_once("://")?.1.contains('/');
                format!(
                    "{scheme}://{host}:{number}{}{route}",
                    if suffix { "/" } else { "" }
                )
            };
            *argv.last_mut()? = new_url;
            "Request the confirmed host and route only after reviewing the service identity, curl configuration and transport options. Confirm the expected status and content."
        }
        _ => return None,
    };
    Some(effect)
}
