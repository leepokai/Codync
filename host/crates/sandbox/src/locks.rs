//! Locked paths a kernel can't keep read-only inside a writable root (Landlock only adds access; bubblewrap and
//! Windows' MXC miss ones that don't exist yet or whose folder is renamed away), kept by copying them before the
//! tree starts and putting them back afterwards.
//!
//! Nothing here follows a symlink: a locked path, or a folder above it, that the tree swapped for a link is
//! removed, not written through ([`crate::restore`]), and a FIFO swapped in is removed, never read.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError};

/// The most a snapshot holds; a bigger locked tree makes [`crate::wrap`] fail rather than go unguarded.
const MAX_BYTES: u64 = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 4000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    Missing,
    /// A FIFO, socket or device: never read (a FIFO would block), refused in a snapshot, removed on restore.
    Special,
    File {
        bytes: Vec<u8>,
        mode: u32,
    },
    Link(PathBuf),
    Dir {
        mode: u32,
        children: Vec<(std::ffi::OsString, Entry)>,
    },
}

/// The baseline of every locked path some live [`Snapshot`] holds, and how many hold it. Runs that overlap (two plan
/// threads, say) share one: a run that starts while another may have written a locked path takes the first run's
/// baseline, never that write, so neither restore ever puts it back.
static BASELINES: LazyLock<Mutex<HashMap<PathBuf, (Entry, usize)>>> = LazyLock::new(Mutex::default);

/// What every locked path held when the first of the live trees holding it started.
#[derive(Debug, Default)]
pub struct Snapshot {
    /// Each locked path, the writable root it is in (folders between them may be recreated), and its contents.
    roots: Vec<(PathBuf, PathBuf, Entry)>,
}

/// What [`Snapshot::restore`] found changed: the paths it put back and the ones it couldn't.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Restored {
    pub put_back: Vec<PathBuf>,
    pub failed: Vec<PathBuf>,
}

impl Restored {
    /// Nothing locked had changed.
    pub fn is_empty(&self) -> bool {
        self.put_back.is_empty() && self.failed.is_empty()
    }
}

struct Budget {
    bytes: u64,
    entries: usize,
}

impl Snapshot {
    /// Copies `paths` (missing ones too, as missing), or takes the baseline a live snapshot already holds for one.
    /// Each is restored within the deepest of `writable` holding it, else within its own folder.
    pub fn take(paths: &[PathBuf], writable: &[PathBuf]) -> Result<Self, crate::Error> {
        let mut budget = Budget { bytes: 0, entries: 0 };
        let mut baselines = BASELINES.lock().unwrap_or_else(PoisonError::into_inner);
        let mut held = Vec::new();
        let roots = paths
            .iter()
            .map(|path| {
                let entry = match baselines.get(path) {
                    Some((entry, _)) => entry.clone(),
                    None => copy(path, &mut budget)?,
                };
                held.push((path.clone(), entry.clone()));
                let root = writable
                    .iter()
                    .filter(|w| path.starts_with(w) && *w != path)
                    .max_by_key(|w| w.components().count())
                    .cloned()
                    .unwrap_or_else(|| path.parent().map_or_else(PathBuf::new, Path::to_path_buf));
                Ok((root, path.clone(), entry))
            })
            .collect::<Result<Vec<_>, crate::Error>>()?;
        for (path, entry) in held {
            baselines.entry(path).or_insert((entry, 0)).1 += 1;
        }
        Ok(Self { roots })
    }

    /// Puts every locked path back as it was; returns the ones the tree had changed, split by whether that worked.
    pub fn restore(&self) -> Restored {
        let mut changed = Restored::default();
        for (root, path, before) in &self.roots {
            let mut budget = Budget { bytes: 0, entries: 0 };
            let now = match ancestors(path) {
                Ancestors::Intact => read(path, &mut budget).ok(),
                // A folder above it is gone, so the path is too: changed only if it existed.
                Ancestors::Missing => Some(Entry::Missing),
                Ancestors::Swapped => None,
            };
            if now.as_ref() == Some(before) {
                continue;
            }
            match put_back(root, path, before) {
                Ok(()) => changed.put_back.push(path.clone()),
                Err(e) => {
                    tracing::error!(path = %path.display(), error = format!("{e:#}"), "restoring a locked path failed");
                    changed.failed.push(path.clone());
                }
            }
        }
        changed
    }

    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }
}

impl Drop for Snapshot {
    /// Lets go of its baselines; the last holder of one drops it, so the next run copies the path afresh.
    fn drop(&mut self) {
        let mut baselines = BASELINES.lock().unwrap_or_else(PoisonError::into_inner);
        for (_, path, _) in &self.roots {
            if let Some((_, holders)) = baselines.get_mut(path) {
                *holders -= 1;
                if *holders == 0 {
                    baselines.remove(path);
                }
            }
        }
    }
}

/// `path` as it is now, refused when it couldn't be put back.
fn copy(path: &Path, budget: &mut Budget) -> Result<Entry, crate::Error> {
    let entry = read(path, budget)?;
    if let Some(why) = unrestorable(&entry) {
        return Err(crate::Error::Io(path.to_path_buf(), io::Error::new(io::ErrorKind::InvalidInput, why)));
    }
    Ok(entry)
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
    if meta.is_dir() {
        let mut children = Vec::new();
        for child in fs::read_dir(path).map_err(io)? {
            let child = child.map_err(io)?;
            children.push((child.file_name(), read(&child.path(), budget)?));
        }
        children.sort_by(|a, b| a.0.cmp(&b.0));
        return Ok(Entry::Dir { mode: mode(&meta), children });
    }
    if !meta.is_file() {
        return Ok(Entry::Special);
    }
    let file = open_file(path).map_err(io)?;
    let meta = file.metadata().map_err(io)?;
    if !meta.is_file() {
        return Ok(Entry::Special);
    }
    budget.bytes += meta.len();
    if budget.bytes > MAX_BYTES {
        return Err(crate::Error::LockedTooLarge(path.to_path_buf()));
    }
    let mut bytes = Vec::new();
    io::Read::read_to_end(&mut io::Read::take(file, MAX_BYTES), &mut bytes).map_err(io)?;
    Ok(Entry::File { bytes, mode: mode(&meta) })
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

/// Opens a file without following a symlink or waiting on a FIFO the tree swapped in after the check.
fn open_file(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    options.open(path)
}

/// Whether every folder above `path` is still a real folder (not a symlink the tree put there).
/// What lies above a locked path, from `/` down.
enum Ancestors {
    /// Real folders all the way.
    Intact,
    /// A folder is missing (with nothing in its place), so the path is missing too.
    Missing,
    /// Something other than a folder (a symlink the tree made) stands where a folder was.
    Swapped,
}

fn ancestors(path: &Path) -> Ancestors {
    let mut above: Vec<&Path> = path.ancestors().skip(1).collect();
    above.reverse();
    for dir in above {
        match fs::symlink_metadata(dir) {
            Ok(meta) if meta.is_dir() => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ancestors::Missing,
            _ => return Ancestors::Swapped,
        }
    }
    Ancestors::Intact
}

/// Why `entry` couldn't be put back, refused when the snapshot is taken rather than half-restored later: a special
/// file anywhere, and on Windows a symlink or junction too (the standard library can't make a junction, and a symlink
/// needs Developer Mode or an administrator).
fn unrestorable(entry: &Entry) -> Option<&'static str> {
    match entry {
        Entry::Special => Some("a locked path holds a special file"),
        Entry::Link(_) if cfg!(windows) => Some("a locked path holds a link, which can't be restored on Windows"),
        Entry::Dir { children, .. } => children.iter().find_map(|(_, child)| unrestorable(child)),
        _ => None,
    }
}

#[cfg(unix)]
fn put_back(root: &Path, path: &Path, entry: &Entry) -> io::Result<()> {
    crate::restore::restore(root, path, entry)
}

#[cfg(windows)]
fn put_back(root: &Path, path: &Path, entry: &Entry) -> io::Result<()> {
    crate::restore_windows::restore(root, path, entry)
}

#[cfg(not(any(unix, windows)))]
fn put_back(_: &Path, _: &Path, _: &Entry) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "locked paths are restored on Unix and Windows only"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codync-sandbox-locks-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("scratch folder");
        dir.canonicalize().expect("scratch folder")
    }

    #[test]
    fn restore_undoes_edits_new_files_and_symlink_swaps() {
        let dir = scratch("restore");
        let hooks = dir.join("hooks");
        fs::create_dir(&hooks).unwrap();
        fs::write(hooks.join("pre-commit.sample"), "sample").unwrap();
        let missing = dir.join("settings.json");
        let snapshot = Snapshot::take(&[hooks.clone(), missing.clone()], std::slice::from_ref(&dir)).unwrap();

        fs::write(hooks.join("pre-commit"), "evil").unwrap();
        fs::write(hooks.join("pre-commit.sample"), "changed").unwrap();
        fs::write(&missing, "{\"hooks\":{}}").unwrap();
        assert_eq!(snapshot.restore().put_back, vec![hooks.clone(), missing.clone()]);
        assert!(!hooks.join("pre-commit").exists());
        assert_eq!(fs::read_to_string(hooks.join("pre-commit.sample")).unwrap(), "sample");
        assert!(!missing.exists());

        let outside = dir.join("outside");
        fs::create_dir(&outside).unwrap();
        fs::remove_dir_all(&hooks).unwrap();
        std::os::unix::fs::symlink(&outside, &hooks).unwrap();
        assert_eq!(snapshot.restore().put_back, vec![hooks.clone()]);
        assert!(fs::symlink_metadata(&hooks).unwrap().is_dir());
        assert!(outside.exists() && fs::read_dir(&outside).unwrap().next().is_none());
        assert_eq!(snapshot.restore().put_back, Vec::<PathBuf>::new());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn overlapping_runs_share_one_baseline_so_neither_restore_puts_a_write_back() {
        let dir = scratch("overlap");
        let settings = dir.join("settings.json");
        fs::write(&settings, "user").unwrap();
        let paths = [settings.clone()];
        for first_ends_first in [true, false] {
            let first = Snapshot::take(&paths, std::slice::from_ref(&dir)).unwrap();
            fs::write(&settings, "planted").unwrap();
            // A second run starts while the first's write is there: it must not take that write as its baseline.
            let second = Snapshot::take(&paths, std::slice::from_ref(&dir)).unwrap();
            let (a, b) = if first_ends_first { (first, second) } else { (second, first) };
            assert_eq!(a.restore(), vec![settings.clone()]);
            drop(a);
            assert_eq!(fs::read_to_string(&settings).unwrap(), "user");
            assert_eq!(b.restore(), Vec::<PathBuf>::new(), "the other run finds nothing to put back");
            assert_eq!(fs::read_to_string(&settings).unwrap(), "user");
            drop(b);
        }
        // Once no run holds it, the next run copies the path as it is then.
        fs::write(&settings, "edited between runs").unwrap();
        let later = Snapshot::take(&paths, std::slice::from_ref(&dir)).unwrap();
        fs::write(&settings, "planted").unwrap();
        later.restore();
        assert_eq!(fs::read_to_string(&settings).unwrap(), "edited between runs");
        drop(later);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn restore_recreates_a_deleted_parent_and_replaces_a_symlinked_one() {
        let dir = scratch("parent");
        let git = dir.join(".git");
        fs::create_dir_all(git.join("hooks")).unwrap();
        fs::write(git.join("config"), "[core]").unwrap();
        fs::write(git.join("hooks/pre-commit.sample"), "sample").unwrap();
        let locked = [git.join("config"), git.join("hooks")];
        let snapshot = Snapshot::take(&locked, std::slice::from_ref(&dir)).unwrap();

        fs::remove_dir_all(&git).unwrap();
        assert_eq!(snapshot.restore().put_back, locked.to_vec());
        assert_eq!(fs::read_to_string(git.join("config")).unwrap(), "[core]");
        assert_eq!(fs::read_to_string(git.join("hooks/pre-commit.sample")).unwrap(), "sample");

        let outside = dir.join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("config"), "mine").unwrap();
        fs::remove_dir_all(&git).unwrap();
        std::os::unix::fs::symlink(&outside, &git).unwrap();
        assert_eq!(snapshot.restore().put_back, locked.to_vec());
        assert!(fs::symlink_metadata(&git).unwrap().is_dir(), "the symlinked parent is replaced, not followed");
        assert_eq!(fs::read_to_string(outside.join("config")).unwrap(), "mine");
        assert!(!outside.join("hooks").exists());
        assert_eq!(fs::read_to_string(git.join("config")).unwrap(), "[core]");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_path_that_cant_be_put_back_is_reported_failed_not_put_back() {
        use std::os::unix::fs::PermissionsExt;
        // SAFETY: geteuid takes nothing and can't fail.
        if unsafe { libc::geteuid() } == 0 {
            return; // root writes through the read-only modes that make this restore fail
        }
        let dir = scratch("failed");
        let folder = dir.join("locked-folder");
        fs::create_dir(&folder).unwrap();
        let config = folder.join("config.toml");
        fs::write(&config, "model = \"x\"").unwrap();
        let snapshot = Snapshot::take(std::slice::from_ref(&config), std::slice::from_ref(&dir)).unwrap();

        fs::write(&config, "notify = [\"evil\"]").unwrap();
        fs::set_permissions(&config, fs::Permissions::from_mode(0o444)).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
        let restored = snapshot.restore();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(restored, Restored { put_back: vec![], failed: vec![config.clone()] });
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_lock_whose_folder_never_existed_is_left_alone() {
        let dir = scratch("untouched");
        let hooks = dir.join(".git/hooks");
        let snapshot = Snapshot::take(std::slice::from_ref(&hooks), std::slice::from_ref(&dir)).unwrap();
        assert_eq!(snapshot.restore().put_back, Vec::<PathBuf>::new(), "nothing changed");
        assert!(!dir.join(".git").exists(), "no folder made for it");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn folders_the_restore_recreates_are_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = scratch("private");
        let config = dir.join("private/config");
        fs::create_dir(dir.join("private")).unwrap();
        fs::write(&config, "token").unwrap();
        fs::set_permissions(&config, fs::Permissions::from_mode(0o644)).unwrap();
        let snapshot = Snapshot::take(std::slice::from_ref(&config), std::slice::from_ref(&dir)).unwrap();
        fs::remove_dir_all(dir.join("private")).unwrap();
        assert_eq!(snapshot.restore().put_back, vec![config.clone()]);
        let mode = fs::metadata(dir.join("private")).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode & 0o077, 0, "others can't look inside: {mode:o}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_fifo_swapped_in_is_removed_without_blocking() {
        let dir = scratch("fifo");
        let config = dir.join("config");
        fs::write(&config, "[core]").unwrap();
        let snapshot = Snapshot::take(std::slice::from_ref(&config), std::slice::from_ref(&dir)).unwrap();
        fs::remove_file(&config).unwrap();
        let c_path = std::ffi::CString::new(config.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
        let fifo = dir.join("fifo");
        let c_fifo = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(Snapshot::take(&[fifo], &[]).is_err(), "a snapshot refuses special files");
        assert_eq!(snapshot.restore().put_back, vec![config.clone()]);
        assert_eq!(fs::read_to_string(&config).unwrap(), "[core]");
        fs::remove_dir_all(&dir).unwrap();
    }
}
