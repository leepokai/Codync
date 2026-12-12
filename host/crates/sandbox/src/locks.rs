//! Locked paths a kernel can't keep read-only inside a writable root (Landlock only adds access), kept by
//! copying them before the tree starts and putting them back afterwards.
//!
//! Nothing here follows a symlink: a locked folder the tree swapped for a link is removed, not written through.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The most a snapshot holds; a bigger locked tree makes [`crate::wrap`] fail rather than go unguarded.
const MAX_BYTES: u64 = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 4000;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Entry {
    Missing,
    File { bytes: Vec<u8>, mode: u32 },
    Link(PathBuf),
    Dir { mode: u32, children: Vec<(std::ffi::OsString, Entry)> },
}

/// What every locked path held when the tree started.
#[derive(Debug, Default)]
pub struct Snapshot {
    roots: Vec<(PathBuf, Entry)>,
}

struct Budget {
    bytes: u64,
    entries: usize,
}

impl Snapshot {
    /// Copies `paths` (missing ones too, as missing).
    pub fn take(paths: &[PathBuf]) -> Result<Self, crate::Error> {
        let mut budget = Budget { bytes: 0, entries: 0 };
        let roots = paths
            .iter()
            .map(|path| Ok((path.clone(), read(path, &mut budget)?)))
            .collect::<Result<Vec<_>, crate::Error>>()?;
        Ok(Self { roots })
    }

    /// Puts every locked path back as it was; returns the ones the tree had changed.
    pub fn restore(&self) -> Vec<PathBuf> {
        let mut changed = Vec::new();
        for (path, before) in &self.roots {
            let mut budget = Budget { bytes: 0, entries: 0 };
            let now = read(path, &mut budget).ok();
            if now.as_ref() == Some(before) {
                continue;
            }
            changed.push(path.clone());
            if let Err(e) = remove(path).and_then(|()| write(path, before)) {
                tracing::error!(path = %path.display(), error = format!("{e:#}"), "restoring a locked path failed");
            }
        }
        changed
    }

    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }
}

fn read(path: &Path, budget: &mut Budget) -> Result<Entry, crate::Error> {
    budget.entries += 1;
    if budget.entries > MAX_ENTRIES {
        return Err(crate::Error::LockedTooLarge(path.to_path_buf()));
    }
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Entry::Missing),
        Err(e) => return Err(crate::Error::Io(path.to_path_buf(), e)),
    };
    let io = |e| crate::Error::Io(path.to_path_buf(), e);
    if meta.file_type().is_symlink() {
        return Ok(Entry::Link(fs::read_link(path).map_err(io)?));
    }
    let mode = mode(&meta);
    if meta.is_dir() {
        let mut children = Vec::new();
        for child in fs::read_dir(path).map_err(io)? {
            let child = child.map_err(io)?;
            children.push((child.file_name(), read(&child.path(), budget)?));
        }
        children.sort_by(|a, b| a.0.cmp(&b.0));
        return Ok(Entry::Dir { mode, children });
    }
    budget.bytes += meta.len();
    if budget.bytes > MAX_BYTES {
        return Err(crate::Error::LockedTooLarge(path.to_path_buf()));
    }
    Ok(Entry::File { bytes: fs::read(path).map_err(io)?, mode })
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn write(path: &Path, entry: &Entry) -> io::Result<()> {
    match entry {
        Entry::Missing => Ok(()),
        Entry::Link(target) => link(target, path),
        Entry::File { bytes, mode } => {
            fs::write(path, bytes)?;
            set_mode(path, *mode)
        }
        Entry::Dir { mode, children } => {
            fs::create_dir(path)?;
            for (name, child) in children {
                write(&path.join(name), child)?;
            }
            set_mode(path, *mode)
        }
    }
}

#[cfg(unix)]
fn mode(meta: &fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode()
}

#[cfg(not(unix))]
fn mode(_: &fs::Metadata) -> u32 {
    0
}

#[cfg_attr(not(unix), expect(clippy::unnecessary_wraps, reason = "fails on Unix"))]
fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
        Ok(())
    }
}

fn link(target: &Path, path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, path)
    }
    #[cfg(not(unix))]
    {
        let _ = (target, path);
        Err(io::Error::new(io::ErrorKind::Unsupported, "symlinks are restored on Unix only"))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codync-sandbox-locks-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("scratch folder");
        dir
    }

    #[test]
    fn restore_undoes_edits_new_files_and_symlink_swaps() {
        let dir = scratch("restore");
        let hooks = dir.join("hooks");
        fs::create_dir(&hooks).unwrap();
        fs::write(hooks.join("pre-commit.sample"), "sample").unwrap();
        let missing = dir.join("settings.json");
        let snapshot = Snapshot::take(&[hooks.clone(), missing.clone()]).unwrap();

        fs::write(hooks.join("pre-commit"), "evil").unwrap();
        fs::write(hooks.join("pre-commit.sample"), "changed").unwrap();
        fs::write(&missing, "{\"hooks\":{}}").unwrap();
        assert_eq!(snapshot.restore(), vec![hooks.clone(), missing.clone()]);
        assert!(!hooks.join("pre-commit").exists());
        assert_eq!(fs::read_to_string(hooks.join("pre-commit.sample")).unwrap(), "sample");
        assert!(!missing.exists());

        let outside = dir.join("outside");
        fs::create_dir(&outside).unwrap();
        fs::remove_dir_all(&hooks).unwrap();
        std::os::unix::fs::symlink(&outside, &hooks).unwrap();
        assert_eq!(snapshot.restore(), vec![hooks.clone()]);
        assert!(fs::symlink_metadata(&hooks).unwrap().is_dir());
        assert!(outside.exists() && fs::read_dir(&outside).unwrap().next().is_none());
        assert_eq!(snapshot.restore(), Vec::<PathBuf>::new());
        fs::remove_dir_all(&dir).unwrap();
    }
}
