//! Recognize one ordinary USTAR member in a complete, small archive.
//! Skip only timestamp-only PAX metadata. Never extract or follow entries.
use super::{operand, ScopedPath};
use std::path::Path;

const BLOCK: usize = 512;

fn octal(field: &[u8]) -> Option<usize> {
    let text = std::str::from_utf8(field).ok()?.trim_matches([' ', '\0']);
    if !text.bytes().all(|b| matches!(b, b'0'..=b'7')) {
        return None;
    }
    usize::from_str_radix(text, 8).ok()
}

fn timestamp_records(mut bytes: &[u8]) -> Option<()> {
    if bytes.is_empty() {
        return None;
    }
    while !bytes.is_empty() {
        let space = bytes.iter().position(|b| *b == b' ')?;
        let size = std::str::from_utf8(&bytes[..space]).ok()?.parse().ok()?;
        let record = bytes.get(space + 1..size)?.strip_suffix(b"\n")?;
        let (key, value) = std::str::from_utf8(record).ok()?.split_once('=')?;
        if !matches!(key, "mtime" | "atime" | "ctime")
            || value.is_empty()
            || !value
                .bytes()
                .all(|b| b.is_ascii_digit() || b".-".contains(&b))
        {
            return None;
        }
        bytes = &bytes[size..];
    }
    Some(())
}

fn only_member(mut bytes: &[u8]) -> Option<&str> {
    if !bytes.chunks_exact(BLOCK).remainder().is_empty() {
        return None;
    }
    let mut extended = false;
    loop {
        let header = bytes.get(..BLOCK)?;
        if &header[257..265] != b"ustar\x0000" || header[345..500].iter().any(|b| *b != 0) {
            return None;
        }
        let sum: usize = header
            .iter()
            .enumerate()
            .map(|(i, &b)| {
                if (148..156).contains(&i) {
                    32
                } else {
                    b as usize
                }
            })
            .sum();
        if octal(&header[148..156])? != sum {
            return None;
        }
        let size = octal(&header[124..136])?;
        let data = bytes.get(BLOCK..)?;
        let content = data.get(..size)?;
        bytes = data.get(size.next_multiple_of(BLOCK)..)?;
        match header[156] {
            b'x' if !extended => {
                timestamp_records(content)?;
                extended = true;
            }
            0 | b'0' if bytes.len() >= 2 * BLOCK && bytes.iter().all(|b| *b == 0) => {
                let name = header[..100].split(|b| *b == 0).next()?;
                let name = std::str::from_utf8(name).ok()?;
                return operand(name).then_some(name);
            }
            _ => return None,
        }
    }
}

pub(super) fn candidate(root: &Path, name: &str) -> Option<String> {
    let file = ScopedPath::open(root, Path::new(name)).ok()?;
    let (bytes, length) = file.read_small_tar().ok()?;
    only_member(&bytes[..length]).map(str::to_owned)
}
