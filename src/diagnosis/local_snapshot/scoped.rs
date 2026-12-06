//! Explicit, operand-bound post-failure metadata observations.
use serde::Serialize;
use std::ffi::{CString, OsStr};
use std::fs::{File, Metadata};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    Absent,
    RegularFile,
    BlockDevice,
    OtherFileType,
    DanglingUnitLink,
    DanglingDeviceLink,
    ResolvedUnitLink,
    PermissionDenied,
    Unavailable,
}

#[derive(Serialize)]
pub(crate) struct Observation {
    pub(crate) state: State,
    pub(crate) scope: &'static str,
    pub(crate) relationship: &'static str,
    historical: bool,
}

fn open_metadata(dir: RawFd, path: &Path, flags: i32, resolve: u64) -> io::Result<File> {
    let name = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (libc::O_PATH | libc::O_CLOEXEC | flags) as u64;
    how.resolve = resolve;
    // SAFETY: name is NUL-terminated and how lives for the duration of the syscall.
    let fd = unsafe {
        libc::syscall(
            libc::SYS_openat2,
            dir,
            name.as_ptr(),
            &how,
            size_of::<libc::open_how>(),
        )
    };
    if fd < 0 {
        Err(io::Error::last_os_error())
    } else {
        // SAFETY: a successful openat2 call returns a new owned descriptor.
        Ok(unsafe { File::from_raw_fd(fd as RawFd) })
    }
}

fn plain_path(path: &Path) -> bool {
    path.as_os_str().as_bytes().len() <= 1024
        && path.components().count() <= 24
        && path
            .components()
            .all(|part| matches!(part, Component::RootDir | Component::Normal(_)))
}

fn eligible_root(root: &Path) -> bool {
    root.is_absolute() && root != Path::new("/") && plain_path(root)
}

fn scoped(root: &Path) -> io::Result<File> {
    open_metadata(
        libc::AT_FDCWD,
        root,
        libc::O_DIRECTORY,
        libc::RESOLVE_NO_SYMLINKS,
    )
}

fn state(error: &io::Error) -> State {
    match error.raw_os_error() {
        Some(libc::ENOENT) => State::Absent,
        Some(libc::EACCES | libc::EPERM) => State::PermissionDenied,
        _ => State::Unavailable,
    }
}

const STRICT: u64 = libc::RESOLVE_BENEATH | libc::RESOLVE_NO_SYMLINKS | libc::RESOLVE_NO_XDEV;

fn identify(metadata: &Metadata) -> State {
    let ty = metadata.file_type();
    if ty.is_block_device() {
        State::BlockDevice
    } else if ty.is_file() {
        State::RegularFile
    } else {
        State::OtherFileType
    }
}

pub(crate) fn storage(root: &Path, operand: &str) -> Option<Observation> {
    let path = Path::new(operand);
    if !(eligible_root(root) && plain_path(path) && path.is_absolute()) {
        return None;
    }
    let relative = path
        .strip_prefix(root)
        .ok()
        .filter(|p| !p.as_os_str().is_empty())?;
    let fd = scoped(root);
    let observed = match fd {
        Ok(fd) => inspect_storage(fd.as_raw_fd(), root, relative),
        Err(_) => State::Unavailable,
    };
    let relationship = match observed {
        State::Absent | State::DanglingDeviceLink => "supports_missing_device",
        State::BlockDevice | State::RegularFile | State::OtherFileType => {
            "contradicts_missing_device"
        }
        _ => "inconclusive",
    };
    Some(Observation {
        state: observed,
        scope: "block_device_operand",
        relationship,
        historical: false,
    })
}

const MAX_DEVICE_LINKS: usize = 8;

fn link_target(link: &File) -> Option<PathBuf> {
    let mut stats = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: statfs points to writable storage and the descriptor is live.
    if unsafe { libc::fstatfs(link.as_raw_fd(), stats.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: successful fstatfs initialized the result.
    if unsafe { stats.assume_init() }.f_type == libc::PROC_SUPER_MAGIC {
        return None;
    }
    let mut target = [0u8; 1025];
    // SAFETY: the empty path addresses the pinned symlink. The buffer is writable.
    let size = unsafe {
        libc::readlinkat(
            link.as_raw_fd(),
            c"".as_ptr(),
            target.as_mut_ptr().cast(),
            target.len(),
        )
    };
    if !(1..=1024).contains(&size) {
        return None;
    }
    let target = PathBuf::from(OsStr::from_bytes(&target[..size as usize]));
    plain_path(&target).then_some(target)
}

fn inspect_storage(dir: RawFd, root: &Path, operand: &Path) -> State {
    let mut path = operand.to_path_buf();
    let mut links = Vec::new();
    let result = loop {
        let (fd, metadata) = match open_metadata(dir, &path, libc::O_NOFOLLOW, STRICT)
            .and_then(|fd| fd.metadata().map(|metadata| (fd, metadata)))
        {
            Ok(found) => found,
            Err(error) => {
                break match state(&error) {
                    State::Absent if !links.is_empty() => State::DanglingDeviceLink,
                    other => other,
                }
            }
        };
        if !metadata.is_symlink() {
            break identify(&metadata);
        }
        let identity = (metadata.dev(), metadata.ino());
        if links.len() == MAX_DEVICE_LINKS || links.iter().any(|(_, _, seen)| *seen == identity) {
            return State::Unavailable;
        }
        let Some(target) = link_target(&fd) else {
            return State::Unavailable;
        };
        let next = if target.is_absolute() {
            let Ok(relative) = target.strip_prefix(root) else {
                return State::Unavailable;
            };
            relative.to_path_buf()
        } else {
            path.parent().unwrap_or(Path::new("")).join(target)
        };
        if next.as_os_str().is_empty() || !plain_path(&next) {
            return State::Unavailable;
        }
        links.push((path, fd, identity));
        path = next;
    };
    // Retain the original descriptors and check that the names still refer
    // to them. Every target lookup independently enforces the same boundary.
    if links.iter().any(|(name, _, identity)| {
        !open_metadata(dir, name, libc::O_NOFOLLOW, STRICT)
            .and_then(|file| file.metadata())
            .is_ok_and(|metadata| (metadata.dev(), metadata.ino()) == *identity)
    }) {
        State::Unavailable
    } else {
        result
    }
}

pub(crate) fn unit(root: &Path, name: &str) -> Option<Observation> {
    if !eligible_root(root) || !valid_unit(name) {
        return None;
    }
    let observed = scoped(root).map_or(State::Unavailable, |fd| inspect_unit(fd.as_raw_fd(), name));
    let relationship = match observed {
        State::DanglingUnitLink => "supports_missing_unit_target",
        State::ResolvedUnitLink | State::RegularFile => "contradicts_missing_unit_target",
        _ => "inconclusive",
    };
    Some(Observation {
        state: observed,
        scope: "offline_systemd_unit",
        relationship,
        historical: false,
    })
}

fn valid_unit(name: &str) -> bool {
    let Some((stem, kind)) = name.rsplit_once('.') else {
        return false;
    };
    !stem.is_empty()
        && name.len() <= 255
        && matches!(
            kind,
            "service"
                | "socket"
                | "target"
                | "timer"
                | "path"
                | "mount"
                | "automount"
                | "swap"
                | "slice"
                | "scope"
                | "device"
        )
        && stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'@' | b':'))
}

fn inspect_unit(dir: RawFd, name: &str) -> State {
    let relative = Path::new("etc/systemd/system").join(name);
    let metadata =
        || open_metadata(dir, &relative, libc::O_NOFOLLOW, STRICT).and_then(|fd| fd.metadata());
    let before = match metadata() {
        Ok(before) => before,
        Err(error) => return state(&error),
    };
    if !before.is_symlink() {
        return identify(&before);
    }
    let observed = match open_metadata(
        dir,
        &relative,
        0,
        libc::RESOLVE_IN_ROOT | libc::RESOLVE_NO_MAGICLINKS | libc::RESOLVE_NO_XDEV,
    ) {
        Ok(_) => State::ResolvedUnitLink,
        Err(error) if state(&error) == State::Absent => State::DanglingUnitLink,
        Err(error) => state(&error),
    };
    match metadata() {
        Ok(after) if (before.dev(), before.ino()) == (after.dev(), after.ino()) => observed,
        _ => State::Unavailable,
    }
}
