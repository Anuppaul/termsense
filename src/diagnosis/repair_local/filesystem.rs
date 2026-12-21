//! Scoped Linux observations anchored to open descriptors.
use std::ffi::{CStr, CString};
use std::fs::{File, Metadata};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Component, Path, PathBuf};
use std::ptr::NonNull;

const STRICT: u64 = libc::RESOLVE_BENEATH | libc::RESOLVE_NO_SYMLINKS | libc::RESOLVE_NO_XDEV;
const PATH_FLAGS: i32 = libc::O_PATH | libc::O_CLOEXEC;
const DIR_FLAGS: i32 = PATH_FLAGS | libc::O_DIRECTORY;
const MAX_DIRECTORY_ENTRIES: usize = 192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::diagnosis) enum ObservationError {
    Unauthorized,
    Missing,
    NotDirectory,
    Permission,
    Ambiguous,
    Unavailable,
}

impl From<io::Error> for ObservationError {
    fn from(error: io::Error) -> Self {
        match error.raw_os_error() {
            Some(libc::ENOENT) => Self::Missing,
            Some(libc::ENOTDIR) => Self::NotDirectory,
            Some(libc::EACCES | libc::EPERM) => Self::Permission,
            _ => Self::Unavailable,
        }
    }
}

fn open(dir: RawFd, path: &Path, flags: i32, resolve: u64) -> io::Result<File> {
    let name = CString::new(path.as_os_str().as_bytes())?;
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = flags as u64;
    how.resolve = resolve;
    // SAFETY: the NUL-terminated path and open options remain live for the syscall.
    let result = unsafe {
        libc::syscall(
            libc::SYS_openat2,
            dir,
            name.as_ptr(),
            &how,
            size_of::<libc::open_how>(),
        )
    };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful openat2 returns a new owned descriptor.
    Ok(unsafe { File::from_raw_fd(result as RawFd) })
}

fn fs_type(file: &File) -> Option<i128> {
    let mut stats = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the descriptor is live and stats points to writable storage.
    if unsafe { libc::fstatfs(file.as_raw_fd(), stats.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: successful fstatfs initialized stats.
    Some(unsafe { stats.assume_init() }.f_type.into())
}

fn local_filesystem(file: &File) -> bool {
    fs_type(file).is_some_and(|kind| {
        [
            libc::BTRFS_SUPER_MAGIC.into(),
            libc::EXT4_SUPER_MAGIC.into(),
            libc::F2FS_SUPER_MAGIC.into(),
            libc::OVERLAYFS_SUPER_MAGIC.into(),
            libc::TMPFS_MAGIC.into(),
            libc::XFS_SUPER_MAGIC.into(),
        ]
        .contains(&kind)
    })
}

fn same_file(left: &Metadata, right: &Metadata) -> bool {
    (left.dev(), left.ino()) == (right.dev(), right.ino())
}

fn unchanged(left: &Metadata, right: &Metadata) -> bool {
    same_file(left, right)
        && left.len() == right.len()
        && left.mtime() == right.mtime()
        && left.mtime_nsec() == right.mtime_nsec()
        && left.ctime() == right.ctime()
        && left.ctime_nsec() == right.ctime_nsec()
}

fn bounded_path(path: &Path) -> bool {
    let bytes = path.as_os_str().as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 512
        && !bytes.contains(&0)
        && path.components().count() <= 24
        && path.components().all(|part| {
            matches!(
                part,
                Component::RootDir | Component::Normal(_) | Component::CurDir
            )
        })
}

fn local_relative(
    root: &Path,
    operand: &Path,
    allow_project_venv: bool,
) -> Result<PathBuf, ObservationError> {
    if !root.is_absolute()
        || root == Path::new("/")
        || !bounded_path(root)
        || !bounded_path(operand)
    {
        return Err(ObservationError::Unauthorized);
    }
    let absolute = if operand.is_absolute() {
        operand.to_path_buf()
    } else {
        std::env::current_dir()?.join(operand)
    };
    let relative = absolute
        .strip_prefix(root)
        .ok()
        .filter(|path| bounded_path(path) && path.file_name().is_some())
        .ok_or(ObservationError::Unauthorized)?;
    if relative
        .components()
        .enumerate()
        .any(|(index, part)| {
            !matches!(part, Component::Normal(name) if !name.as_bytes().starts_with(b".") || (allow_project_venv && index == 0 && name == ".venv"))
        })
    {
        return Err(ObservationError::Unauthorized);
    }
    Ok(relative.to_path_buf())
}

pub(in crate::diagnosis) struct ScopedPath {
    root: File,
    relative: PathBuf,
}

impl ScopedPath {
    pub(in crate::diagnosis) fn open(
        root: &Path,
        operand: &Path,
    ) -> Result<Self, ObservationError> {
        Self::open_with_scope(root, operand, false)
    }

    pub(in crate::diagnosis) fn open_python_project(
        root: &Path,
        operand: &Path,
    ) -> Result<Self, ObservationError> {
        Self::open_with_scope(root, operand, true)
    }

    fn open_with_scope(
        root: &Path,
        operand: &Path,
        allow_project_venv: bool,
    ) -> Result<Self, ObservationError> {
        let relative = local_relative(root, operand, allow_project_venv)?;
        let root = open(libc::AT_FDCWD, root, DIR_FLAGS, libc::RESOLVE_NO_SYMLINKS)
            .map_err(|_| ObservationError::Unauthorized)?;
        if !local_filesystem(&root) {
            return Err(ObservationError::Unavailable);
        }
        Ok(Self { root, relative })
    }

    fn entry(&self) -> Result<File, ObservationError> {
        Ok(open(
            self.root.as_raw_fd(),
            &self.relative,
            PATH_FLAGS,
            STRICT,
        )?)
    }

    fn parent(&self) -> Result<File, ObservationError> {
        let parent = self
            .relative
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        Ok(open(self.root.as_raw_fd(), parent, DIR_FLAGS, STRICT)?)
    }

    pub(in crate::diagnosis) fn metadata(&self) -> Result<Metadata, ObservationError> {
        Ok(self.entry()?.metadata()?)
    }

    pub(in crate::diagnosis) fn parent_path(&self) -> Result<Self, ObservationError> {
        let parent = self
            .relative
            .parent()
            .filter(|_| self.relative != Path::new("."))
            .ok_or(ObservationError::Unauthorized)?;
        Ok(Self {
            root: self.root.try_clone()?,
            relative: if parent.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                parent.to_path_buf()
            },
        })
    }

    pub(in crate::diagnosis) fn effective_access(
        &self,
        mode: i32,
    ) -> Result<bool, ObservationError> {
        effective_access(&self.entry()?, mode)
    }

    pub(super) fn sibling(&self, name: &Path) -> Result<Self, ObservationError> {
        if !matches!(
            (name.components().next(), name.components().nth(1)),
            (Some(Component::Normal(_)), None)
        ) {
            return Err(ObservationError::Unauthorized);
        }
        Ok(Self {
            root: self.root.try_clone()?,
            relative: self.relative.with_file_name(name),
        })
    }

    pub(super) fn alternative(
        &self,
        matches_name: impl Fn(&str) -> bool,
    ) -> Result<String, ObservationError> {
        let parent = self.parent()?;
        let parent_id = parent.metadata()?;
        let mut entries = Directory::open(&parent)?;
        let mut candidate = None;
        for _ in 0..MAX_DIRECTORY_ENTRIES {
            let Some(name) = entries.next()? else {
                let (name, pinned, candidate_id) = candidate.ok_or(ObservationError::Missing)?;
                let current_parent = self.parent()?;
                if !unchanged(&parent_id, &current_parent.metadata()?)
                    || !matches!(self.entry(), Err(ObservationError::Missing))
                {
                    return Err(ObservationError::Unavailable);
                }
                let current = open(
                    current_parent.as_raw_fd(),
                    Path::new(&name),
                    PATH_FLAGS,
                    STRICT,
                )?;
                let current_id = current.metadata()?;
                if unchanged(&candidate_id, &current_id)
                    && current_id.nlink() == 1
                    && readable(&pinned)
                {
                    return Ok(name);
                }
                return Err(ObservationError::Unavailable);
            };
            let Ok(name) = name.to_str() else {
                continue;
            };
            if !matches_name(name) {
                continue;
            }
            if candidate.is_some() {
                return Err(ObservationError::Ambiguous);
            }
            // An unsafe matching entry also prevents inferring a unique safe choice.
            let file = open(parent.as_raw_fd(), Path::new(name), PATH_FLAGS, STRICT)?;
            let metadata = file.metadata()?;
            if !metadata.is_file() || metadata.nlink() != 1 || !readable(&file) {
                return Err(ObservationError::Unavailable);
            }
            candidate = Some((name.to_owned(), file, metadata));
        }
        Err(ObservationError::Unavailable)
    }

    pub(in crate::diagnosis) fn read_header(&self) -> Result<([u8; 512], usize), ObservationError> {
        self.read_prefix::<512>(false)
    }

    pub(in crate::diagnosis) fn read_small_file(
        &self,
    ) -> Result<([u8; 512], usize), ObservationError> {
        self.read_prefix::<512>(true)
    }

    pub(in crate::diagnosis) fn read_small_tar(
        &self,
    ) -> Result<([u8; 16384], usize), ObservationError> {
        self.read_prefix::<16384>(true)
    }

    pub(in crate::diagnosis) fn read_project_metadata(&self) -> Result<String, ObservationError> {
        let (bytes, length) = self.read_prefix::<16384>(true)?;
        String::from_utf8(bytes[..length].to_vec()).map_err(|_| ObservationError::Unavailable)
    }

    fn read_prefix<const N: usize>(
        &self,
        require_complete: bool,
    ) -> Result<([u8; N], usize), ObservationError> {
        let pinned = self.entry()?;
        let before = pinned.metadata()?;
        // SAFETY: geteuid takes no arguments and has no memory effects.
        let uid = unsafe { libc::geteuid() };
        if !before.is_file() || before.nlink() != 1 || before.uid() != uid {
            return Err(ObservationError::Unavailable);
        }

        // The numeric proc descriptor reopens the selected inode. Opening the
        // original filename with read access could open a substituted device.
        let proc_dir = open(libc::AT_FDCWD, Path::new("/proc/self/fd"), DIR_FLAGS, 0)?;
        if fs_type(&proc_dir) != Some(libc::PROC_SUPER_MAGIC.into()) {
            return Err(ObservationError::Unavailable);
        }
        let file = open(
            proc_dir.as_raw_fd(),
            Path::new(&pinned.as_raw_fd().to_string()),
            libc::O_RDONLY | libc::O_NOATIME | libc::O_CLOEXEC | libc::O_NONBLOCK,
            0,
        )?;
        if !same_file(&before, &file.metadata()?) {
            return Err(ObservationError::Unavailable);
        }
        let mut bytes = [0; N];
        if require_complete && before.len() >= bytes.len() as u64 {
            return Err(ObservationError::Unavailable);
        }
        let length = file.read_at(&mut bytes, 0)?;
        let after = self.metadata()?;
        if !unchanged(&before, &after)
            || after.nlink() != 1
            || (require_complete && length as u64 != before.len())
        {
            return Err(ObservationError::Unavailable);
        }
        Ok((bytes, length))
    }

    pub(in crate::diagnosis) fn directory_names(&self) -> Result<Vec<String>, ObservationError> {
        let parent = self.entry()?;
        let before = parent.metadata()?;
        let mut entries = Directory::open(&parent)?;
        let mut names = Vec::new();
        while let Some(name) = entries.next()? {
            if matches!(name.to_bytes(), b"." | b"..") {
                continue;
            }
            if names.len() == MAX_DIRECTORY_ENTRIES {
                return Err(ObservationError::Unavailable);
            }
            names.push(
                name.to_str()
                    .map_err(|_| ObservationError::Unavailable)?
                    .to_owned(),
            );
        }
        if !unchanged(&before, &self.metadata()?) {
            return Err(ObservationError::Unavailable);
        }
        Ok(names)
    }

    pub(in crate::diagnosis) fn link_target(&self) -> Result<PathBuf, ObservationError> {
        let link = open(
            self.root.as_raw_fd(),
            &self.relative,
            PATH_FLAGS | libc::O_NOFOLLOW,
            STRICT,
        )?;
        let before = link.metadata()?;
        if !before.is_symlink() || before.nlink() != 1 {
            return Err(ObservationError::Unavailable);
        }
        let mut bytes = [0; 512];
        // SAFETY: an empty name reads the pinned symlink opened with O_PATH and
        // O_NOFOLLOW, and bytes is a live buffer of the supplied length.
        let length = unsafe {
            libc::readlinkat(
                link.as_raw_fd(),
                c"".as_ptr(),
                bytes.as_mut_ptr().cast(),
                bytes.len(),
            )
        };
        let current = open(
            self.root.as_raw_fd(),
            &self.relative,
            PATH_FLAGS | libc::O_NOFOLLOW,
            STRICT,
        )?;
        if !(1..bytes.len() as isize).contains(&length) || !unchanged(&before, &current.metadata()?)
        {
            return Err(ObservationError::Unavailable);
        }
        Ok(PathBuf::from(std::ffi::OsStr::from_bytes(
            &bytes[..length as usize],
        )))
    }

    pub(super) fn capacity(&self) -> Result<(u64, u64), ObservationError> {
        let stats = self.filesystem_stats()?;
        Ok((available_bytes(&stats), convert_u64(stats.f_favail)))
    }

    pub(in crate::diagnosis) fn capacity_observation(
        &self,
    ) -> Result<(u64, Option<u64>), ObservationError> {
        let stats = self.filesystem_stats()?;
        let inodes = (stats.f_files != 0 && stats.f_favail <= stats.f_files)
            .then(|| convert_u64(stats.f_favail));
        Ok((available_bytes(&stats), inodes))
    }

    fn filesystem_stats(&self) -> Result<libc::statvfs, ObservationError> {
        let file = match self.entry() {
            Ok(file) => file,
            Err(ObservationError::Missing) => self.parent()?,
            Err(error) => return Err(error),
        };
        let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        // SAFETY: the descriptor is live and stats points to writable storage.
        if unsafe { libc::fstatvfs(file.as_raw_fd(), stats.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error().into());
        }
        // SAFETY: successful fstatvfs initialized stats.
        Ok(unsafe { stats.assume_init() })
    }
}

fn available_bytes(stats: &libc::statvfs) -> u64 {
    convert_u64(stats.f_bavail).saturating_mul(convert_u64(stats.f_frsize))
}

fn convert_u64(value: impl Into<u64>) -> u64 {
    value.into()
}

fn readable(file: &File) -> bool {
    effective_access(file, libc::R_OK) == Ok(true)
}

fn effective_access(file: &File, mode: i32) -> Result<bool, ObservationError> {
    // SAFETY: the empty NUL-terminated path addresses the pinned descriptor.
    let result = unsafe {
        libc::syscall(
            libc::SYS_faccessat2,
            file.as_raw_fd(),
            c"".as_ptr(),
            mode,
            libc::AT_EMPTY_PATH | libc::AT_EACCESS,
        )
    };
    if result == 0 {
        return Ok(true);
    }
    let error = ObservationError::from(io::Error::last_os_error());
    match error {
        ObservationError::Permission => Ok(false),
        _ => Err(error),
    }
}

struct Directory(NonNull<libc::DIR>);

impl Directory {
    fn open(parent: &File) -> io::Result<Self> {
        let file = open(
            parent.as_raw_fd(),
            Path::new("."),
            libc::O_RDONLY | libc::O_NOATIME | libc::O_DIRECTORY | libc::O_CLOEXEC,
            STRICT,
        )?;
        // SAFETY: file is a live descriptor for a readable directory.
        let directory = unsafe { libc::fdopendir(file.as_raw_fd()) };
        let directory = NonNull::new(directory).ok_or_else(io::Error::last_os_error)?;
        let _ = file.into_raw_fd(); // Ownership transferred on successful fdopendir.
        Ok(Self(directory))
    }

    fn next(&mut self) -> io::Result<Option<&CStr>> {
        // SAFETY: errno is thread-local. readdir borrows our live directory
        // stream, and its result is valid until the next call or close.
        unsafe {
            *libc::__errno_location() = 0;
            let pointer = libc::readdir(self.0.as_ptr());
            if pointer.is_null() {
                let errno = *libc::__errno_location();
                return if errno == 0 {
                    Ok(None)
                } else {
                    Err(io::Error::from_raw_os_error(errno))
                };
            }
            Ok(Some(CStr::from_ptr((*pointer).d_name.as_ptr())))
        }
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        // SAFETY: the stream and its descriptor are owned by this object.
        unsafe { libc::closedir(self.0.as_ptr()) };
    }
}
