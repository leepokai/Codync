//! Putting a locked path back while the tree may still be running: every step goes through a folder descriptor
//! opened with `O_NOFOLLOW` from `/` down, so a folder inside the writable root that the tree swapped for a symlink
//! is replaced, never followed, and a swap racing the restore fails it instead of redirecting it outside the roots.

use std::ffi::{CStr, CString, OsStr};
use std::fs::{File, Permissions};
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path};

use crate::locks::Entry;

/// Replaces whatever is at `path` (absolute, resolved, inside `root`) with `entry`. Folders between `root` and the
/// path that are missing are recreated, private to the user (their old permissions aren't kept, so nothing restored
/// inside them becomes readable to others), and anything else there (a symlink the tree made) is replaced; above
/// `root` nothing is changed and a symlink fails the restore.
/// The mode a folder the restore recreates gets.
const PRIVATE_DIR: libc::mode_t = 0o700;

pub(crate) fn restore(root: &Path, path: &Path, entry: &Entry) -> io::Result<()> {
    let name = path.file_name().ok_or_else(|| invalid("a locked path needs a file name"))?;
    let below = path.parent().and_then(|p| p.strip_prefix(root).ok()).ok_or_else(|| invalid("outside its root"))?;
    let mut dir = open_dir(root)?;
    for component in below.components() {
        let Component::Normal(name) = component else { return Err(invalid("a locked path must be resolved")) };
        let name = c_name(name)?;
        match lstat_at(&dir, &name)? {
            Some(st) if is_dir(&st) => {}
            Some(_) => {
                remove_at(&dir, &name)?;
                mkdir_at(&dir, &name, PRIVATE_DIR)?;
            }
            None => mkdir_at(&dir, &name, PRIVATE_DIR)?,
        }
        dir = open_at(&dir, &name, libc::O_RDONLY | libc::O_DIRECTORY)?;
    }
    let name = c_name(name)?;
    remove_at(&dir, &name)?;
    write_at(&dir, &name, entry)
}

/// Opens an existing folder component by component without following a symlink.
fn open_dir(path: &Path) -> io::Result<OwnedFd> {
    // SAFETY: a NUL-terminated literal path; the returned descriptor is checked before use.
    let mut dir = owned(unsafe { libc::open(c"/".as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC) })?;
    for component in path.components() {
        match component {
            Component::RootDir => {}
            Component::Normal(name) => dir = open_at(&dir, &c_name(name)?, libc::O_RDONLY | libc::O_DIRECTORY)?,
            _ => return Err(invalid("a locked path must be absolute and resolved")),
        }
    }
    Ok(dir)
}

fn remove_at(dir: &OwnedFd, name: &CStr) -> io::Result<()> {
    let Some(st) = lstat_at(dir, name)? else { return Ok(()) };
    if is_dir(&st) {
        let sub = open_at(dir, name, libc::O_RDONLY | libc::O_DIRECTORY)?;
        for child in names(&sub)? {
            remove_at(&sub, &child)?;
        }
        // SAFETY: valid descriptor and NUL-terminated name.
        check(unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), libc::AT_REMOVEDIR) })
    } else {
        // SAFETY: valid descriptor and NUL-terminated name.
        check(unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) })
    }
}

fn write_at(dir: &OwnedFd, name: &CStr, entry: &Entry) -> io::Result<()> {
    match entry {
        Entry::Missing => Ok(()),
        Entry::Special => Err(invalid("a special file can't be restored")),
        Entry::Link(target) => {
            let target = c_name(target.as_os_str())?;
            // SAFETY: valid descriptor and NUL-terminated strings.
            check(unsafe { libc::symlinkat(target.as_ptr(), dir.as_raw_fd(), name.as_ptr()) })
        }
        Entry::File { bytes, mode } => {
            let mut file = File::from(open_at(dir, name, libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL)?);
            file.write_all(bytes)?;
            file.set_permissions(Permissions::from_mode(*mode))
        }
        Entry::Dir { mode, children } => {
            mkdir_at(dir, name, 0o700)?;
            let sub = open_at(dir, name, libc::O_RDONLY | libc::O_DIRECTORY)?;
            for (child, entry) in children {
                write_at(&sub, &c_name(child)?, entry)?;
            }
            File::from(sub).set_permissions(Permissions::from_mode(*mode))
        }
    }
}

/// The names in a folder, without `.` and `..`.
fn names(dir: &OwnedFd) -> io::Result<Vec<CString>> {
    // `fdopendir` takes ownership of the descriptor it is given, so it gets a duplicate.
    // SAFETY: valid descriptor.
    let dup = owned(unsafe { libc::fcntl(dir.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) })?;
    let raw = std::os::fd::IntoRawFd::into_raw_fd(dup);
    // SAFETY: `raw` is an open folder descriptor this function owns; on success the stream owns it.
    let stream = unsafe { libc::fdopendir(raw) };
    if stream.is_null() {
        let error = io::Error::last_os_error();
        // SAFETY: `fdopendir` failed, so `raw` is still ours to close.
        unsafe { libc::close(raw) };
        return Err(error);
    }
    let mut out = Vec::new();
    loop {
        // SAFETY: `stream` is open until `closedir` below. A read error also ends the list; the folder is then
        // not empty and removing it fails, so the error still surfaces.
        let entry = unsafe { libc::readdir(stream) };
        if entry.is_null() {
            break;
        }
        // SAFETY: `d_name` is NUL-terminated and lives until the next `readdir`; it is copied right away.
        let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
        if name != c"." && name != c".." {
            out.push(name.to_owned());
        }
    }
    // SAFETY: `stream` is open and closed once.
    unsafe { libc::closedir(stream) };
    Ok(out)
}

fn open_at(dir: &OwnedFd, name: &CStr, flags: libc::c_int) -> io::Result<OwnedFd> {
    // SAFETY: valid descriptor and NUL-terminated name; the mode is only read with `O_CREAT`.
    owned(unsafe {
        libc::openat(dir.as_raw_fd(), name.as_ptr(), flags | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o600 as libc::c_uint)
    })
}

fn mkdir_at(dir: &OwnedFd, name: &CStr, mode: libc::mode_t) -> io::Result<()> {
    // SAFETY: valid descriptor and NUL-terminated name.
    check(unsafe { libc::mkdirat(dir.as_raw_fd(), name.as_ptr(), mode) })
}

fn lstat_at(dir: &OwnedFd, name: &CStr) -> io::Result<Option<libc::stat>> {
    let mut st = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: valid descriptor, NUL-terminated name and a buffer the size of `stat`.
    let ret = unsafe { libc::fstatat(dir.as_raw_fd(), name.as_ptr(), st.as_mut_ptr(), libc::AT_SYMLINK_NOFOLLOW) };
    match check(ret) {
        // SAFETY: `fstatat` succeeded, so it filled the buffer.
        Ok(()) => Ok(Some(unsafe { st.assume_init() })),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn is_dir(st: &libc::stat) -> bool {
    st.st_mode & libc::S_IFMT == libc::S_IFDIR
}

fn c_name(name: &OsStr) -> io::Result<CString> {
    CString::new(name.as_bytes()).map_err(|_| invalid("a path with a NUL byte"))
}

fn owned(fd: libc::c_int) -> io::Result<OwnedFd> {
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a fresh descriptor from a successful call, owned by nobody else.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn check(ret: libc::c_int) -> io::Result<()> {
    if ret < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
