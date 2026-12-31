//! Opening a place the host checked, for an agent held to less than the host: what is opened is where the check
//! looked, even when the agent puts a link in the path meanwhile. Each `path` here is a real one, links resolved
//! (`remote_work::paths::real`), as the check read it.

use anyhow::{Context as _, Result, ensure};
use cap_fs_ext::{DirExt as _, FollowSymlinks, OpenOptionsFollowExt as _, OpenOptionsSyncExt as _};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use std::fs::File;
use std::path::{Component, Path, PathBuf};

/// Opens the plain file at `path`, for reading.
pub(crate) fn file(path: &Path) -> Result<File> {
    let file = crate::chat::files::open_regular(path)?;
    same(&file, path)?;
    Ok(file)
}

/// [`file`] off the async workers, for reading a piece at a time.
pub(crate) async fn stream(path: PathBuf) -> Result<tokio::fs::File> {
    let file = tokio::task::spawn_blocking(move || file(&path)).await??;
    Ok(tokio::fs::File::from_std(file))
}

/// Opens the folder at `path`, made first where it is missing: what is done through it stays in that folder, wherever
/// its path leads later.
pub(crate) fn folder(path: &Path) -> Result<Dir> {
    let there = path.ancestors().find(|above| above.is_dir()).context("no folder above it")?;
    let dir = Dir::open_ambient_dir(there, ambient_authority()).context("opening the folder")?;
    same(&dir.try_clone()?.into_std_file(), there)?;
    let rest = path.strip_prefix(there)?;
    if rest.as_os_str().is_empty() {
        return Ok(dir);
    }
    dir.create_dir_all(rest).context("making the folder")?;
    let dir = dir.open_dir(rest).context("opening the folder")?;
    same(&dir.try_clone()?.into_std_file(), path)?;
    Ok(dir)
}

/// The folder `path` in `root`, none of it a link (`root` itself may be reached through one); `make`: made where it is
/// missing.
pub(crate) fn inside(root: &Path, path: &Path, make: bool) -> std::io::Result<Dir> {
    let mut dir = Dir::open_ambient_dir(root, ambient_authority())?;
    for part in path.components().filter(|part| *part != Component::CurDir) {
        let Component::Normal(name) = part else { return Err(std::io::ErrorKind::InvalidInput.into()) };
        if make && dir.symlink_metadata(name).is_err() {
            dir.create_dir(name)?;
        }
        dir = dir.open_dir_nofollow(name)?;
    }
    Ok(dir)
}

/// Opens the plain file `name` of the open folder `dir`, never a link, as `options` say.
pub(crate) fn plain(dir: &Dir, name: &Path, options: &mut OpenOptions) -> std::io::Result<File> {
    let file = dir.open_with(name, options.follow(FollowSymlinks::No).nonblock(true))?.into_std();
    if file.metadata()?.is_file() { Ok(file) } else { Err(std::io::Error::other("not a plain file")) }
}

/// Fails unless `file` is what was at the real path `path`.
fn same(file: &File, path: &Path) -> Result<()> {
    let at = place(file).context("finding where the opened file is")?;
    ensure!(at == path, "{} changed while it was opened; try again", path.display());
    Ok(())
}

/// Where the system says `file` is.
#[cfg(target_os = "macos")]
fn place(file: &File) -> std::io::Result<PathBuf> {
    use std::os::unix::ffi::OsStringExt as _;
    let path = rustix::fs::getpath(file)?;
    Ok(PathBuf::from(std::ffi::OsString::from_vec(path.into_bytes())))
}

#[cfg(target_os = "linux")]
fn place(file: &File) -> std::io::Result<PathBuf> {
    use std::os::fd::AsRawFd as _;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

#[cfg(windows)]
fn place(file: &File) -> std::io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt as _;
    use std::os::windows::io::AsRawHandle as _;
    use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;
    let mut path = vec![0u16; 32_768];
    let room = u32::try_from(path.len()).unwrap_or(u32::MAX);
    // SAFETY: the handle is open for as long as `file` is, and `path` holds `room` units.
    let len = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), path.as_mut_ptr(), room, 0) };
    if len == 0 || len >= room {
        return Err(std::io::Error::last_os_error());
    }
    path.truncate(len as usize);
    Ok(dunce::simplified(Path::new(&std::ffi::OsString::from_wide(&path))).to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codync-opened-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(dir.join("in")).expect("made");
        std::fs::write(dir.join("in/a.txt"), "a").expect("written");
        dunce::canonicalize(dir).expect("real")
    }

    #[test]
    fn a_checked_place_opens_and_a_missing_folder_is_made() {
        let base = base();
        assert!(file(&base.join("in/a.txt")).is_ok());
        folder(&base.join("in/new/deep")).expect("made").write("b.txt", "b").expect("written");
        assert!(base.join("in/new/deep/b.txt").exists());
        std::fs::remove_dir_all(base).expect("cleaned");
    }

    /// As if the path had been checked while `in` was a folder, and is a link by the time it is opened.
    #[cfg(unix)]
    #[test]
    fn a_place_that_became_a_link_since_its_check_is_not_opened() {
        use std::os::unix::fs::symlink;
        let base = base();
        std::fs::rename(base.join("in"), base.join("out")).expect("moved");
        symlink(base.join("out"), base.join("in")).expect("linked");
        symlink(base.join("out/a.txt"), base.join("a.txt")).expect("linked");
        for path in ["in/a.txt", "a.txt"] {
            assert!(file(&base.join(path)).is_err(), "{path}");
        }
        for path in ["in", "in/new"] {
            assert!(folder(&base.join(path)).is_err(), "{path}");
        }
        assert!(!base.join("out/new").exists(), "nothing made through the link");
        std::fs::remove_dir_all(base).expect("cleaned");
    }

    /// A folder already open stays the one that was checked.
    #[cfg(unix)]
    #[test]
    fn what_is_written_through_an_open_folder_stays_in_it() {
        let base = base();
        let dir = folder(&base.join("in")).expect("open");
        std::fs::create_dir(base.join("out")).expect("made");
        std::fs::rename(base.join("in"), base.join("moved")).expect("moved");
        std::os::unix::fs::symlink(base.join("out"), base.join("in")).expect("linked");
        dir.write("part", "b").expect("written");
        dir.rename("part", &dir, "b.txt").expect("renamed");
        assert!(base.join("moved/b.txt").exists() && !base.join("out/b.txt").exists());
        std::fs::remove_dir_all(base).expect("cleaned");
    }

    /// A link to a file of the same folder, which a held folder alone would let through.
    #[cfg(unix)]
    #[test]
    fn a_link_in_an_open_folder_is_never_opened_as_a_plain_file() {
        let base = base();
        std::os::unix::fs::symlink("a.txt", base.join("in/part")).expect("linked");
        let dir = folder(&base.join("in")).expect("open");
        assert!(dir.open_with("part", OpenOptions::new().write(true)).is_ok(), "the folder itself follows it");
        assert!(plain(&dir, Path::new("part"), OpenOptions::new().write(true)).is_err());
        assert!(plain(&dir, Path::new("a.txt"), OpenOptions::new().write(true)).is_ok());
        std::fs::remove_dir_all(base).expect("cleaned");
    }
}

/// Nothing calls it, which only a check for Windows sees.
#[cfg(windows)]
fn lint_proof() {}
