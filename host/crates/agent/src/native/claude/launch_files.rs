//! The files one Claude Code reads its long texts from (its prompt, settings and MCP servers), instead of taking them
//! as arguments: Windows refuses an argument with a line break to npm's `claude.cmd` and any command line past 32,767
//! characters (8,191 through `cmd`), and every process on the computer can read another's arguments.
//!
//! Each start gets a folder of its own, readable by this user only, removed once its Claude Code ended. The adapter
//! holds a lock in it while it runs, so what one that crashed left is told apart and removed by [`sweep`].

use crate::LockExt;
use anyhow::{Context, Result, anyhow};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// Where the folders go when the app names a place of its own (its sandbox hides the data folder from the agent and
/// opens this one).
pub const DIR_ENV: &str = "CODYNC_LAUNCH_DIR";

const LOCK: &str = "lock";

/// A folder this young may belong to a start that hasn't locked it yet.
const SETTLING: Duration = Duration::from_mins(1);

/// An agent's own folder this long empty isn't a running one's.
const UNUSED: Duration = Duration::from_hours(24);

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
    /// Held while Claude Code may read them; closed before the folder goes, as Windows keeps a folder with an open file.
    lock: Mutex<Option<File>>,
}

impl Files {
    /// Writes `files` in a new folder under `root`, and the arguments that name them.
    pub fn write(root: &Path, files: &[FileArg]) -> Result<(Self, Vec<String>)> {
        sweep(root);
        let dir = root.join(uuid::Uuid::new_v4().simple().to_string());
        create_private_dir(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let made = Self { dir, lock: Mutex::new(None) };
        let lock = create_private(&made.dir.join(LOCK))?;
        lock.try_lock().context("locking Claude Code's files")?;
        *made.lock.locked() = Some(lock);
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
        drop(self.lock.locked().take());
        if let Err(error) = std::fs::remove_dir_all(&self.dir) {
            // `sweep` tries again.
            tracing::debug!(target: "agent", %error, "couldn't remove Claude Code's launch files");
        }
    }
}

/// Removes from `root` what starts left whose adapter is gone without removing it (it crashed or was killed), and goes
/// through the folders the app gave its sandboxed agents ([`DIR_ENV`]), which go once empty for a day.
pub fn sweep(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for dir in entries.flatten().map(|entry| entry.path()) {
        let Some(age) = age(&dir).filter(|age| *age > SETTLING) else { continue };
        let lock = dir.join(LOCK);
        if !lock.exists() {
            sweep(&dir);
            if age > UNUSED {
                // Fails while something is in it, which then stays.
                let _ = std::fs::remove_dir(&dir);
            }
        } else if OpenOptions::new().write(true).open(&lock).is_ok_and(|lock| lock.try_lock().is_ok())
            && let Err(error) = std::fs::remove_dir_all(&dir)
        {
            tracing::debug!(target: "agent", %error, "couldn't remove launch files left behind");
        }
    }
}

/// How long ago something in the folder `dir` was made or removed; none for anything but a folder.
fn age(dir: &Path) -> Option<Duration> {
    let meta = std::fs::symlink_metadata(dir).ok().filter(std::fs::Metadata::is_dir)?;
    meta.modified().ok()?.elapsed().ok()
}

/// `dir` and what is missing above it, for this user only (on Windows the user's own folders already are).
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(dir)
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
        let (files, args) = Files::write(&root, &[prompt(text)]).unwrap();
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
        let (running, args) = Files::write(&root, &[prompt("in use")]).unwrap();
        aged(&running.dir, SETTLING * 2);
        let (crashed, _) = Files::write(&root, &[prompt("left")]).unwrap();
        // A process that dies lets go of its lock and removes nothing.
        drop(crashed.lock.locked().take());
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
    fn a_sweep_goes_through_a_sandboxed_agents_folder_and_removes_it_once_unused() {
        let root = root();
        let own = root.join("bot");
        let (running, args) = Files::write(&own, &[prompt("in use")]).unwrap();
        aged(&own, UNUSED * 2);
        sweep(&root);
        assert_eq!(std::fs::read_to_string(&args[1]).unwrap(), "in use");
        drop(running);
        sweep(&root);
        assert!(own.exists(), "its agent may start another session");
        aged(&own, UNUSED * 2);
        sweep(&root);
        assert!(!own.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
