//! Locked paths a kernel can't keep read-only inside a writable root (Landlock only adds access; bubblewrap and
//! Windows' MXC miss ones that don't exist yet or whose folder is renamed away), kept by copying them before the
//! tree starts and putting them back afterwards.
//!
//! Nothing here follows a symlink: a locked path, or a folder above it, that the tree swapped for a link is
//! removed, not written through ([`crate::restore`]), and a FIFO swapped in is removed, never read.

use std::collections::HashMap;
use std::collections::hash_map::Entry as MapEntry;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

/// The most a snapshot holds; a bigger locked tree makes [`crate::wrap`] fail rather than go unguarded.
const MAX_BYTES: u64 = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 4000;

#[derive(Debug, PartialEq, Eq)]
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

static BASELINES: LazyLock<Mutex<HashMap<PathBuf, SharedBaseline>>> = LazyLock::new(Mutex::default);

/// The shared contents and copy cost. Each allocation identifies a separate generation of this path's baseline.
#[derive(Debug)]
struct Baseline {
    entry: Entry,
    bytes: u64,
    entries: usize,
}

struct SharedBaseline {
    saved: Arc<Baseline>,
    active: usize,
    retries: Vec<Arc<Entry>>,
}

impl SharedBaseline {
    fn reusable(&self, path: &Path) -> bool {
        self.active > 0
            || observe(path, &mut Budget::default())
                .is_some_and(|now| self.retries.iter().any(|expected| **expected == now))
    }
}

/// Shared launch contents of locked paths, or guarded retry paths from a failed restore.
#[derive(Debug, Default)]
pub struct Snapshot {
    paths: Vec<LockedPath>,
}

#[derive(Debug)]
struct LockedPath {
    root: PathBuf,
    path: PathBuf,
    saved: Arc<Baseline>,
    holder: Holder,
}

#[derive(Debug)]
enum Holder {
    Active,
    Retry(Arc<Entry>),
}

impl LockedPath {
    fn current<'a>(&self, baselines: &'a mut HashMap<PathBuf, SharedBaseline>) -> Option<&'a mut SharedBaseline> {
        baselines.get_mut(&self.path).filter(|shared| Arc::ptr_eq(&shared.saved, &self.saved))
    }
}

/// What [`Snapshot::restore`] found changed: the paths it put back and the ones it couldn't.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Restored {
    pub put_back: Vec<PathBuf>,
    pub failed: Vec<PathBuf>,
}

impl Restored {
    /// No files were restored and no restore attempts failed.
    pub fn is_empty(&self) -> bool {
        self.put_back.is_empty() && self.failed.is_empty()
    }
}

#[derive(Default)]
struct Budget {
    bytes: u64,
    entries: usize,
}

impl Budget {
    /// Counts a reused baseline as if it had been copied again.
    fn charge(&mut self, path: &Path, baseline: &Baseline) -> Result<(), crate::Error> {
        self.bytes += baseline.bytes;
        self.entries += baseline.entries;
        if self.bytes > MAX_BYTES || self.entries > MAX_ENTRIES {
            return Err(crate::Error::LockedTooLarge(path.to_path_buf()));
        }
        Ok(())
    }
}

fn launch_baseline(
    path: &Path,
    shared: Option<&SharedBaseline>,
    budget: &mut Budget,
) -> Result<Arc<Baseline>, crate::Error> {
    if let Some(shared) = shared.filter(|shared| shared.reusable(path)) {
        budget.charge(path, &shared.saved)?;
        return Ok(Arc::clone(&shared.saved));
    }
    let (bytes, entries) = (budget.bytes, budget.entries);
    let entry = copy(path, budget)?;
    Ok(Arc::new(Baseline { entry, bytes: budget.bytes - bytes, entries: budget.entries - entries }))
}

impl Snapshot {
    /// Shares baselines with active runs, or with retries whose guard still matches; otherwise copies the path afresh.
    /// Each is restored within the deepest of `writable` holding it, else within its own folder.
    pub fn take(paths: &[PathBuf], writable: &[PathBuf]) -> Result<Self, crate::Error> {
        let mut budget = Budget::default();
        let mut baselines = BASELINES.lock().unwrap_or_else(PoisonError::into_inner);
        // A failed launch must not invalidate a retry for any path it already looked at.
        let mut held = HashMap::<_, (Arc<Baseline>, usize)>::new();
        let paths = paths
            .iter()
            .map(|path| {
                let (saved, active) = match held.entry(path) {
                    MapEntry::Occupied(entry) => {
                        budget.charge(path, &entry.get().0)?;
                        entry.into_mut()
                    }
                    MapEntry::Vacant(entry) => {
                        entry.insert((launch_baseline(path, baselines.get(path), &mut budget)?, 0))
                    }
                };
                *active += 1;
                let root = writable
                    .iter()
                    .filter(|w| path.starts_with(w) && *w != path)
                    .max_by_key(|w| w.components().count())
                    .cloned()
                    .unwrap_or_else(|| path.parent().map_or_else(PathBuf::new, Path::to_path_buf));
                Ok(LockedPath { root, path: path.clone(), saved: Arc::clone(saved), holder: Holder::Active })
            })
            .collect::<Result<Vec<_>, crate::Error>>()?;
        for (path, (saved, active)) in held {
            match baselines.entry(path.clone()) {
                MapEntry::Occupied(mut entry) if Arc::ptr_eq(&entry.get().saved, &saved) => {
                    entry.get_mut().active += active;
                }
                entry => {
                    entry.insert_entry(SharedBaseline { saved, active, retries: Vec::new() });
                }
            }
        }
        Ok(Self { paths })
    }

    /// Puts back changed locked paths that satisfy any retry guard; reports successes and failures.
    pub fn restore(&self) -> Restored {
        self.restore_inner(None)
    }

    /// Also keeps failed paths for retry, guarded by their state immediately after the failure.
    #[must_use]
    pub fn restore_with_retry(&self) -> (Restored, Self) {
        let mut retry = Self::default();
        let restored = self.restore_inner(Some(&mut retry));
        (restored, retry)
    }

    fn restore_inner(&self, mut retry: Option<&mut Self>) -> Restored {
        let mut changed = Restored::default();
        let mut retry_budget = Budget::default();
        for locked in &self.paths {
            let LockedPath { root, path, saved, holder } = locked;
            let result = {
                // A launch must not replace a retry's generation between checking its guard and restoring it.
                let mut baselines = BASELINES.lock().unwrap_or_else(PoisonError::into_inner);
                let Some(shared) = locked.current(&mut baselines) else { continue };
                let now = observe(path, &mut Budget::default());
                if now.as_ref() == Some(&saved.entry)
                    || matches!(holder, Holder::Retry(expected) if now.as_ref() != Some(expected.as_ref()))
                {
                    continue;
                }
                let result = put_back(root, path, &saved.entry);
                if result.is_err()
                    && let Some(retry) = &mut retry
                    && let Some(expected) = observe(path, &mut retry_budget)
                    && unrestorable(&expected).is_none()
                {
                    let expected = Arc::new(expected);
                    shared.retries.push(Arc::clone(&expected));
                    retry.paths.push(LockedPath {
                        root: root.clone(),
                        path: path.clone(),
                        saved: Arc::clone(saved),
                        holder: Holder::Retry(expected),
                    });
                }
                result
            };
            match result {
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
        self.paths.is_empty()
    }
}

fn observe(path: &Path, budget: &mut Budget) -> Option<Entry> {
    match ancestors(path) {
        Ancestors::Intact => read(path, budget).ok(),
        Ancestors::Missing => Some(Entry::Missing),
        Ancestors::Swapped => None,
    }
}

impl Drop for Snapshot {
    /// Lets go of its baselines; the last holder of one drops it, so the next run copies the path afresh.
    fn drop(&mut self) {
        let mut baselines = BASELINES.lock().unwrap_or_else(PoisonError::into_inner);
        for locked in &self.paths {
            if let Some(shared) = locked.current(&mut baselines) {
                match &locked.holder {
                    Holder::Active => shared.active -= 1,
                    Holder::Retry(guard) => shared.retries.retain(|expected| !Arc::ptr_eq(guard, expected)),
                }
                if shared.active == 0 && shared.retries.is_empty() {
                    baselines.remove(&locked.path);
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

        fs::write(&config, "model = \"y\"").unwrap();
        fs::set_permissions(&config, fs::Permissions::from_mode(0o444)).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
        let (restored, retry) = snapshot.restore_with_retry();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
        let (unreadable, unverifiable) = snapshot.restore_with_retry();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(restored, Restored { put_back: vec![], failed: vec![config.clone()] });
        assert_eq!(unreadable, restored);
        assert_eq!(unverifiable.restore(), Restored::default());
        assert!(!retry.is_empty(), "the readable file qualified for a retry");

        drop(snapshot);
        let overlapping = Snapshot::take(std::slice::from_ref(&config), std::slice::from_ref(&dir)).unwrap();
        fs::set_permissions(&config, fs::Permissions::from_mode(0o644)).unwrap();
        fs::write(&config, "model = \"z\"").unwrap();
        assert_eq!(retry.restore(), Restored::default());
        assert_eq!(fs::read_to_string(&config).unwrap(), "model = \"z\"");
        drop(retry);

        assert_eq!(overlapping.restore().put_back, vec![config.clone()]);
        assert_eq!(fs::read_to_string(&config).unwrap(), "model = \"x\"");
        drop(overlapping);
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
