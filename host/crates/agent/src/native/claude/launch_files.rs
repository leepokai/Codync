//! The files one Claude Code reads its long texts from (its prompt, settings and MCP servers), instead of taking them
//! as arguments: Windows refuses an argument with a line break to npm's `claude.cmd` and any command line past 32,767
//! characters (8,191 through `cmd`).
//!
//! Each start gets a folder of its own, readable by this user only, removed once its Claude Code ended. The adapter
//! holds a lock in it while it runs, so what one that crashed left is told apart and removed by [`sweep`].

use anyhow::{Context, Result, anyhow};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Where the folders go when the app names a place of its own (its sandbox hides the data folder from the agent and
/// opens this one).
pub const DIR_ENV: &str = "CODYNC_LAUNCH_DIR";

const LOCK: &str = "lock";

/// A folder this young may belong to a start that hasn't locked it yet.
const SETTLING: Duration = Duration::from_mins(1);

/// A text Claude Code reads from a file: the flag that takes the file, the file's name, what is in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileArg {
    pub flag: &'static str,
    pub name: &'static str,
    pub text: String,
}

/// In the app's data folder, where the folders go otherwise.
pub fn root(data_dir: &Path) -> PathBuf {
    data_dir.join("launch")
}

/// The folder this adapter's starts get theirs in.
pub(super) fn dir() -> PathBuf {
    std::env::var_os(DIR_ENV).map_or_else(|| root(&crate::setup::get().data_dir), PathBuf::from)
}

/// One start's files, removed when dropped.
#[derive(Debug)]
pub struct Files {
    dir: PathBuf,
    /// Held while Claude Code may read them.
    lock: Option<File>,
}

impl Files {
    /// Writes `files` in a new folder under `root` for a start of `session`, and the arguments that name them.
    pub fn write(root: &Path, session: &str, files: &[FileArg]) -> Result<(Self, Vec<String>)> {
        sweep(root);
        let mut made = Self { dir: new_folder(root, session)?, lock: None };
        let lock = create_private(&made.dir.join(LOCK))?;
        lock.try_lock().context("locking Claude Code's files")?;
        made.lock = Some(lock);
        let mut args = Vec::with_capacity(files.len() * 2);
        for file in files {
            let path = made.dir.join(file.name);
            create_private(&path)?.write_all(file.text.as_bytes()).with_context(|| format!("writing {}", file.name))?;
            let path = path.into_os_string().into_string().map_err(|_| anyhow!("the data folder's name isn't text"))?;
            args.extend([file.flag.to_owned(), path]);
        }
        Ok((made, args))
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        // Windows keeps a folder with an open file. Elsewhere the lock goes last, so the session's next start can't have
        // made its folder of the same name before this one is gone.
        #[cfg(windows)]
        drop(self.lock.take());
        if let Err(error) = std::fs::remove_dir_all(&self.dir) {
            // `sweep` tries again.
            tracing::debug!(target: "agent", error = format!("{error:#}"), "couldn't remove Claude Code's launch files");
        }
    }
}

/// [`sweep`] of `root` and of the folders in it that the app gave its sandboxed agents ([`DIR_ENV`]), which stay: they
/// go with their bot.
pub fn sweep_all(root: &Path) {
    sweep(root);
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for dir in entries.flatten().map(|entry| entry.path()) {
        if !is_start(&dir) && age(&dir).is_some() {
            sweep(&dir);
        }
    }
}

/// Removes from `root` the folders of starts whose adapter is gone without removing them (it crashed or was killed), and
/// touches nothing else there.
fn sweep(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for dir in entries.flatten().map(|entry| entry.path()) {
        if !is_start(&dir) || age(&dir).is_none_or(|age| age <= SETTLING) {
            continue;
        }
        let removed = if std::fs::symlink_metadata(dir.join(LOCK)).is_err() {
            // It died before it wrote anything.
            std::fs::remove_dir(&dir)
        } else {
            let Some(lock) = left_behind(&dir) else { continue };
            #[cfg(windows)]
            drop(lock);
            #[cfg(not(windows))]
            let _held = lock;
            std::fs::remove_dir_all(&dir)
        };
        if let Err(error) = removed {
            tracing::debug!(target: "agent", error = format!("{error:#}"), "couldn't remove launch files left behind");
        }
    }
}

/// The lock of the start whose folder `dir` is, taken, when that start is gone.
fn left_behind(dir: &Path) -> Option<File> {
    let path = dir.join(LOCK);
    // A sandboxed agent can write in its folder: only a plain file is a start's lock, and opening a pipe would wait.
    std::fs::symlink_metadata(&path).ok().filter(std::fs::Metadata::is_file)?;
    let mut options = OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let lock = options.open(&path).ok()?;
    lock.try_lock().ok()?;
    // The session's next start may have taken the folder's place since it was opened.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let (held, there) = (lock.metadata().ok()?, std::fs::symlink_metadata(&path).ok()?);
        if (held.dev(), held.ino()) != (there.dev(), there.ino()) {
            return None;
        }
    }
    Some(lock)
}

/// A new folder in `root` for a start of `session`: the same one each time where it is free. Claude Code can tell the
/// model where its settings are (its own sandbox protects them), and another path would cost the session its cached
/// prefix. Windows has no such sandbox, and there each start's is new.
fn new_folder(root: &Path, session: &str) -> Result<PathBuf> {
    create_private_dir(root, true).with_context(|| format!("creating {}", root.display()))?;
    #[cfg(unix)]
    if let Ok(session) = uuid::Uuid::parse_str(session) {
        let dir = root.join(session.simple().to_string());
        if let Some(_held) = left_behind(&dir) {
            // One that stays makes the folder below fail, and this start takes another.
            let _ = std::fs::remove_dir_all(&dir);
        }
        if create_private_dir(&dir, false).is_ok() {
            return Ok(dir);
        }
    }
    #[cfg(not(unix))]
    let _ = session;
    let dir = root.join(uuid::Uuid::new_v4().simple().to_string());
    create_private_dir(&dir, false).with_context(|| format!("creating {}", dir.display()))?;
    Ok(dir)
}

/// Whether `dir` has the name [`Files::write`] gives a start's folder. A bot's id has dashes.
fn is_start(dir: &Path) -> bool {
    dir.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.len() == 32 && name.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// How long ago something in the folder `dir` was made or removed; none for anything but a folder.
fn age(dir: &Path) -> Option<Duration> {
    let meta = std::fs::symlink_metadata(dir).ok().filter(std::fs::Metadata::is_dir)?;
    meta.modified().ok()?.elapsed().ok()
}

/// `dir` for this user only (on Windows the user's own folders already are). `parents`: with what is missing above it,
/// and one that is there is fine.
fn create_private_dir(dir: &Path, parents: bool) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(parents).create(dir)
}

/// A new file only this user can read.
fn create_private(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path).with_context(|| format!("creating {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: &str = "0b1c2d3e-4f50-4617-8293-a4b5c6d7e8f9";

    fn root() -> PathBuf {
        std::env::temp_dir().join(format!("codync-launch-files-{}", uuid::Uuid::new_v4()))
    }

    fn prompt(text: &str) -> FileArg {
        FileArg { flag: "--append-system-prompt-file", name: "prompt.md", text: text.to_owned() }
    }

    /// Makes `dir` look last changed `ago`.
    fn aged(dir: &Path, ago: Duration) {
        let past = std::time::SystemTime::now() - ago;
        let mut options = OpenOptions::new();
        #[cfg(unix)]
        options.read(true);
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::custom_flags(options.write(true), 0x0200_0000);
        options.open(dir).unwrap().set_modified(past).unwrap();
    }

    #[test]
    fn a_text_is_in_a_file_of_its_own_until_the_start_is_over() {
        let root = root();
        let text = "two\nlines \"quoted\" 100%";
        let (files, args) = Files::write(&root, SESSION, &[prompt(text)]).unwrap();
        assert_eq!(args[0], "--append-system-prompt-file");
        let path = PathBuf::from(&args[1]);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!((mode(&path), mode(path.parent().unwrap())), (0o600, 0o700));
        }
        drop(files);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_sweep_removes_what_a_crash_left_and_keeps_what_is_in_use() {
        let root = root();
        let (running, args) = Files::write(&root, SESSION, &[prompt("in use")]).unwrap();
        aged(&running.dir, SETTLING * 2);
        let (mut crashed, _) = Files::write(&root, SESSION, &[prompt("left")]).unwrap();
        // A process that dies lets go of its lock and removes nothing.
        drop(crashed.lock.take());
        let left = crashed.dir.clone();
        std::mem::forget(crashed);
        sweep(&root);
        assert!(left.exists(), "one that may still be starting stays");
        aged(&left, SETTLING * 2);
        sweep(&root);
        assert!(!left.exists());
        assert_eq!(std::fs::read_to_string(&args[1]).unwrap(), "in use");
        drop(running);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_sweep_of_all_goes_through_a_sandboxed_agents_folder_and_keeps_it() {
        let root = root();
        let own = root.join("0b1c2d3e-bot");
        let (mut crashed, _) = Files::write(&own, SESSION, &[prompt("left")]).unwrap();
        drop(crashed.lock.take());
        let left = crashed.dir.clone();
        std::mem::forget(crashed);
        aged(&left, SETTLING * 2);
        aged(&own, SETTLING * 2);
        sweep(&root);
        assert!(left.exists(), "a start looks through its own root only");
        sweep_all(&root);
        assert!(!left.exists());
        assert!(own.exists(), "its agent may start another session");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_sweep_leaves_what_no_start_made() {
        let root = root();
        let theirs = root.join("project");
        std::fs::create_dir_all(theirs.join("empty")).unwrap();
        std::fs::write(theirs.join(LOCK), "").unwrap();
        aged(&theirs, SETTLING * 2);
        sweep_all(&root);
        assert!(theirs.join(LOCK).exists() && theirs.join("empty").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Where a session's settings are stays the same over its starts, so what Claude Code says of it does too.
    #[cfg(unix)]
    #[test]
    fn a_sessions_next_start_has_the_same_folder_unless_one_still_runs() {
        let root = root();
        let (first, _) = Files::write(&root, SESSION, &[prompt("first")]).unwrap();
        let place = first.dir.clone();
        let (beside, args) = Files::write(&root, SESSION, &[prompt("beside")]).unwrap();
        assert_ne!(beside.dir, place);
        assert_eq!(std::fs::read_to_string(&args[1]).unwrap(), "beside");
        drop(first);
        let (mut next, _) = Files::write(&root, SESSION, &[prompt("next")]).unwrap();
        assert_eq!(next.dir, place);
        // A crash's is taken over at once.
        drop(next.lock.take());
        std::mem::forget(next);
        let (after, args) = Files::write(&root, SESSION, &[prompt("after")]).unwrap();
        assert_eq!((&after.dir, std::fs::read_to_string(&args[1]).unwrap().as_str()), (&place, "after"));
        drop((beside, after));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A sandboxed agent can write in its folder: a pipe there would hold the next start, and the host's, for good.
    #[cfg(unix)]
    #[test]
    fn a_lock_that_is_no_file_holds_nothing_up() {
        use std::os::unix::ffi::OsStrExt;
        let root = root();
        let dir = root.join(uuid::Uuid::parse_str(SESSION).unwrap().simple().to_string());
        std::fs::create_dir_all(&dir).unwrap();
        let pipe = std::ffi::CString::new(dir.join(LOCK).as_os_str().as_bytes()).unwrap();
        // SAFETY: `pipe` is a NUL-terminated path that outlives the call.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        aged(&dir, SETTLING * 2);
        sweep_all(&root);
        let (files, args) = Files::write(&root, SESSION, &[prompt("text")]).unwrap();
        assert_eq!(std::fs::read_to_string(&args[1]).unwrap(), "text");
        drop(files);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
