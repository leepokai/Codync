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
    /// Held while Claude Code may read them; closed before the folder goes, as Windows keeps a folder with an open file.
    lock: Option<File>,
}

impl Files {
    /// Writes `files` in a new folder under `root`, and the arguments that name them.
    pub fn write(root: &Path, files: &[FileArg]) -> Result<(Self, Vec<String>)> {
        sweep(root);
        let dir = root.join(uuid::Uuid::new_v4().simple().to_string());
        create_private_dir(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let mut made = Self { dir, lock: None };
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
        let lock = dir.join(LOCK);
        let removed = if !lock.exists() {
            // It died before it wrote anything.
            std::fs::remove_dir(&dir)
        } else if OpenOptions::new().write(true).open(&lock).is_ok_and(|lock| lock.try_lock().is_ok()) {
            std::fs::remove_dir_all(&dir)
        } else {
            continue;
        };
        if let Err(error) = removed {
            tracing::debug!(target: "agent", error = format!("{error:#}"), "couldn't remove launch files left behind");
        }
    }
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
        let (mut crashed, _) = Files::write(&root, &[prompt("left")]).unwrap();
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
        let (mut crashed, _) = Files::write(&own, &[prompt("left")]).unwrap();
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
}
