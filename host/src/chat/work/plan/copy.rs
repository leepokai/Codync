//! The copy a plan thread works on when its folder is in a temporary folder, which the OS sandbox leaves writable:
//! the sandbox hides the original and holds the copy read only, outside the temporary folders.
//!
//! A folder in a git repository (with a commit) gets a clone of its own (`--no-hardlinks`, no remote), checked out at a
//! commit of the files as they are now (`git stash create`: committed and uncommitted changes to tracked files;
//! untracked files are left out), made on a copy of the index so a git command running there doesn't stop it. Any other
//! folder is copied file by file, up to [`MOST_FILES`] and [`MOST_BYTES`]. Copies live outside Codync's data folder
//! (which a plan thread may not read), in the user's cache folder.

use anyhow::{Context as _, Result, bail, ensure};
use std::path::{Path, PathBuf};

/// The most files a folder outside git may hold to be copied.
const MOST_FILES: usize = 20_000;
/// The most bytes a folder outside git may hold to be copied.
const MOST_BYTES: u64 = 500 * 1024 * 1024;
/// Folders a copy outside git leaves out: what is rebuilt, not read.
const SKIPPED: [&str; 4] = ["node_modules", "target", ".build", "build"];

/// Where plan copies are: `CODYNC_PLAN_COPIES` (a test host's own folder), else the user's cache folder.
#[cfg(not(test))]
fn root() -> PathBuf {
    std::env::var_os("CODYNC_PLAN_COPIES")
        .map_or_else(|| dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("codync-plan-copies"), PathBuf::from)
}

/// Unit tests never write to the user's cache folder.
#[cfg(test)]
fn root() -> PathBuf {
    std::env::temp_dir().join(format!("codync-plan-copies-unit-{}", std::process::id()))
}

/// Whether `cwd` is in a plan copy.
pub fn is_copy(cwd: &str) -> bool {
    Path::new(cwd).starts_with(root())
}

/// Makes the copy of `folder` for plan task `task`, and answers the folder in it that stands for `folder`.
pub fn make(folder: &str, task: &str) -> Result<String> {
    ensure!(!task.is_empty() && !task.contains(['/', '\\', '.']), "a task id names a copy");
    let dest = root().join(task);
    if dest.exists() {
        remove(&dest.to_string_lossy());
    }
    std::fs::create_dir_all(root()).context("making the folder for plan copies")?;
    // A repository with no commit yet has nothing to check out: its files are copied.
    let checkout =
        super::super::worktree::top(folder).filter(|top| git(top, &["rev-parse", "--verify", "-q", "HEAD"]).is_ok());
    let made = match checkout {
        Some(top) => {
            git_copy(top, &dest).map(|()| dest.join(Path::new(folder).strip_prefix(top).unwrap_or(Path::new(""))))
        }
        None => plain_copy(Path::new(folder), &dest).map(|()| dest.clone()),
    };
    if made.is_err() {
        remove(&dest.to_string_lossy());
    }
    Ok(made?.to_string_lossy().into_owned())
}

/// A detached worktree of `top`'s checkout at a commit of its files as they are now, refused when its objects pass
/// [`MOST_BYTES`]: the clone copies them all.
fn git_copy(top: &Path, dest: &Path) -> Result<()> {
    let objects = object_bytes(&git(top, &["count-objects", "-v"])?);
    ensure!(
        objects <= MOST_BYTES,
        "this repository's history is {} MB, more than a plan's copy takes ({} MB): plan in a folder outside the temporary folders",
        objects / 1024 / 1024,
        MOST_BYTES / 1024 / 1024
    );
    let index = temporary_index()?;
    let state = stash_commit(top, &index);
    clean_temporary_index(&index);
    let state = state?;
    let rev = if state.is_empty() { git(top, &["rev-parse", "HEAD"])? } else { state };
    // A clone of its own (refs, stash, config, objects: no links into the user's, which the sandbox hides from the
    // agent and which it could change through a hard link) and with no remote: nothing the agent does to the copy's
    // repository reaches theirs.
    let dest_text = dest.to_string_lossy();
    git(top, &["clone", "--quiet", "--no-hardlinks", "--no-checkout", ".", &dest_text])?;
    git(dest, &["remote", "remove", "origin"])?;
    git(dest, &["checkout", "--quiet", "--detach", &rev])?;
    Ok(())
}

/// The bytes `git count-objects -v` (its `count_objects` output) counts, loose and packed.
fn object_bytes(count_objects: &str) -> u64 {
    count_objects
        .lines()
        .filter_map(|line| line.strip_prefix("size: ").or_else(|| line.strip_prefix("size-pack: ")))
        .filter_map(|kib| kib.trim().parse::<u64>().ok())
        .sum::<u64>()
        * 1024
}

/// A commit of `top`'s tracked files as they are now (empty when nothing changed), made on a copy of its index kept at
/// `index` and thrown away with it: `git stash create` writes the index, so on theirs it fails while any other git
/// command holds `index.lock` (a bot's folder being saved after a turn).
pub fn stash_commit(top: &Path, index: &Path) -> Result<String> {
    let theirs = top.join(git(top, &["rev-parse", "--git-path", "index"])?);
    let state = copy_index(&theirs, index).and_then(|()| {
        // A stash commit needs a name, which a computer without git set up lacks: nothing keeps it.
        let mut stash = crate::git::blocking_command(top);
        stash.env("GIT_INDEX_FILE", index);
        stash.args(["-c", "user.name=Codync", "-c", "user.email=codync@localhost", "stash", "create"]);
        output(stash)
    });
    // Every caller hands its copy over: thrown away here, on success and on failure alike, lock included. Not
    // found: no index was copied, and git wrote none.
    remove_index_copy(index);
    state
}

/// Throws the copy of an index at `index` and its lock away. The lock is `.lock` appended to the index's name (the
/// overlap check's `codync-overlap.index.lock`), not its extension replaced.
fn remove_index_copy(index: &Path) {
    let mut lock = index.as_os_str().to_owned();
    lock.push(".lock");
    for copy in [index.to_path_buf(), PathBuf::from(lock)] {
        if let Err(error) = std::fs::remove_file(&copy)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(error = format!("{error:#}"), "couldn't remove the copy of a git index");
        }
    }
}

/// Copies the git index `theirs` to `index`. A repository without one (a clone with nothing checked out) gets none:
/// git then reads `index` as the empty index it would read theirs as.
fn copy_index(theirs: &Path, index: &Path) -> Result<()> {
    // The copy keeps the index's time: git reads a file again only when it is not older than its index.
    let written = match std::fs::metadata(theirs).and_then(|m| m.modified()) {
        Ok(written) => written,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error).context("reading the git index"),
    };
    std::fs::copy(theirs, index).context("copying the git index")?;
    let copy = std::fs::File::options().write(true).open(index).context("opening the copy of the git index")?;
    copy.set_modified(written).context("dating the copy of the git index")
}

/// Where a copied index sits: alone in a folder only its owner can read. Nothing is made at the path:
/// [`copy_index`] copies their index there, and a repository without one leaves it missing, which git reads as
/// the empty index their own would be.
fn temporary_index() -> Result<PathBuf> {
    let folder = std::env::temp_dir().join(format!("codync-plan-index-{}", uuid::Uuid::new_v4().simple()));
    #[cfg(unix)]
    let folder_builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700);
        builder
    };
    #[cfg(not(unix))]
    let folder_builder = std::fs::DirBuilder::new();
    folder_builder.create(&folder).context("making the temporary index folder")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(error) = std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)) {
            let _ = std::fs::remove_dir_all(&folder);
            return Err(error).context("protecting the temporary index folder");
        }
    }
    Ok(folder.join("index"))
}

/// Throws the folder a temporary index sat in away; the index and its lock are [`stash_commit`]'s to throw away.
fn clean_temporary_index(index: &Path) {
    if let Some(folder) = index.parent()
        && let Err(error) = std::fs::remove_dir_all(folder)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(error = format!("{error:#}"), "couldn't remove the folder of a copied git index");
    }
}

/// Runs git in `dir`; its trimmed output.
fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let mut command = crate::git::blocking_command(dir);
    command.args(args);
    output(command)
}

/// Runs the git `command`; its trimmed output.
fn output(mut command: std::process::Command) -> Result<String> {
    let out = command.output().context("running git")?;
    if !out.status.success() {
        let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy()).collect();
        bail!("git {} failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Copies `from` to `to`, refused past [`MOST_FILES`] or [`MOST_BYTES`]. Links aren't followed.
fn plain_copy(from: &Path, to: &Path) -> Result<()> {
    let (mut files, mut bytes) = (0usize, 0u64);
    let mut stack = vec![(from.to_path_buf(), to.to_path_buf())];
    while let Some((src, dst)) = stack.pop() {
        std::fs::create_dir_all(&dst).with_context(|| format!("making {}", dst.display()))?;
        for entry in std::fs::read_dir(&src).with_context(|| format!("reading {}", src.display()))? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let target = dst.join(entry.file_name());
            if kind.is_dir() {
                if !SKIPPED.iter().any(|s| entry.file_name() == *s) {
                    stack.push((entry.path(), target));
                }
            } else if kind.is_file() {
                files += 1;
                bytes += entry.metadata()?.len();
                ensure!(
                    files <= MOST_FILES && bytes <= MOST_BYTES,
                    "the folder is too big to copy for a plan thread (over {MOST_FILES} files or {} MB)",
                    MOST_BYTES / 1024 / 1024
                );
                std::fs::copy(entry.path(), &target).with_context(|| format!("copying {}", entry.path().display()))?;
            }
        }
    }
    Ok(())
}

/// Throws the copy at or under `cwd` away. Nothing outside the copies' folder is ever removed.
pub fn remove(cwd: &str) {
    let root = root();
    let Some(copy) = Path::new(cwd).strip_prefix(&root).ok().and_then(|rel| rel.components().next()) else { return };
    let copy = root.join(copy);
    // Not found: a copy that failed before it made anything.
    if let Err(error) = std::fs::remove_dir_all(&copy)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(copy = %copy.display(), error = format!("{error:#}"), "couldn't remove a plan copy");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_outside_git_is_copied_and_thrown_away() {
        let src = tempfile_dir("src");
        std::fs::write(src.join("a.txt"), "hi").expect("written");
        std::fs::create_dir_all(src.join("node_modules")).expect("made");
        std::fs::write(src.join("node_modules/x"), "skip").expect("written");
        let task = format!("t{}", uuid::Uuid::new_v4().simple());
        let copy = make(&src.to_string_lossy(), &task).expect("copied");
        assert!(is_copy(&copy));
        assert_eq!(std::fs::read_to_string(Path::new(&copy).join("a.txt")).expect("read"), "hi");
        assert!(!Path::new(&copy).join("node_modules").exists(), "rebuilt folders are left out");
        std::fs::write(Path::new(&copy).join("a.txt"), "changed").expect("written");
        assert_eq!(std::fs::read_to_string(src.join("a.txt")).expect("read"), "hi", "the user's folder never changes");
        remove(&copy);
        assert!(!Path::new(&copy).exists());
        remove(&src.to_string_lossy());
        assert!(src.exists(), "nothing outside the copies is removed");
        let _ = std::fs::remove_dir_all(src);
    }

    #[test]
    fn a_repositorys_objects_are_counted_loose_and_packed() {
        let out = "count: 3\nsize: 12\nin-pack: 40\npacks: 1\nsize-pack: 100\nprune-packable: 0\nsize-garbage: 7";
        assert_eq!(object_bytes(out), 112 * 1024);
        assert_eq!(object_bytes(""), 0);
    }

    #[test]
    fn a_folder_in_git_is_a_worktree_with_its_uncommitted_changes() {
        if !crate::git::installed() {
            return;
        }
        let repo = tempfile_dir("repo");
        let run = |args: &[&str]| git(&repo, args).expect("git");
        run(&["init", "-q"]);
        run(&["-c", "user.email=a@b", "-c", "user.name=a", "commit", "-q", "--allow-empty", "-m", "init"]);
        std::fs::write(repo.join("f.txt"), "one").expect("written");
        run(&["add", "f.txt"]);
        run(&["-c", "user.email=a@b", "-c", "user.name=a", "commit", "-q", "-m", "f"]);
        std::fs::write(repo.join("f.txt"), "two").expect("written");
        // Another git command at work on the repository holds its index.
        std::fs::write(repo.join(".git/index.lock"), "").expect("locked");
        let task = format!("t{}", uuid::Uuid::new_v4().simple());
        let copy = make(&repo.to_string_lossy(), &task).expect("copied");
        assert_eq!(std::fs::read_to_string(Path::new(&copy).join("f.txt")).expect("read"), "two");
        std::fs::remove_file(repo.join(".git/index.lock")).expect("their lock is left alone");
        // The copy's repository is its own: what the agent does to it never reaches the user's.
        let in_copy = |args: &[&str]| git(Path::new(&copy), args);
        assert_eq!(in_copy(&["remote"]).expect("git"), "", "no remote to push to");
        in_copy(&["branch", "made-in-copy"]).expect("git");
        assert!(!run(&["branch", "--list"]).contains("made-in-copy"));
        assert!(!run(&["worktree", "list"]).contains(&task), "no worktree of the user's repository");
        // Its objects are its own: the sandbox hides the user's folder, and git in the copy still reads its history.
        assert!(!Path::new(&copy).join(".git/objects/info/alternates").exists(), "no link to the user's objects");
        assert!(in_copy(&["log", "--oneline"]).expect("git log").contains('f'));
        remove(&copy);
        assert!(!Path::new(&copy).exists());
        let _ = std::fs::remove_dir_all(repo);
    }

    #[test]
    fn a_repository_without_an_index_is_still_copied() {
        if !crate::git::installed() {
            return;
        }
        let repo = tempfile_dir("no-index");
        let run = |args: &[&str]| git(&repo, args).expect("git");
        run(&["init", "-q"]);
        std::fs::write(repo.join("f.txt"), "one").expect("written");
        run(&["add", "f.txt"]);
        run(&["-c", "user.email=a@b", "-c", "user.name=a", "commit", "-q", "-m", "f"]);
        std::fs::write(repo.join("f.txt"), "two").expect("written");
        // A clone with nothing checked out, or an index removed to have git rebuild it.
        std::fs::remove_file(repo.join(".git/index")).expect("removed");
        let task = format!("t{}", uuid::Uuid::new_v4().simple());
        let copy = make(&repo.to_string_lossy(), &task).expect("copied");
        assert_eq!(std::fs::read_to_string(Path::new(&copy).join("f.txt")).expect("read"), "two");
        assert!(!root().join(format!("{task}.index")).exists(), "the index made for it is thrown away");
        assert!(!repo.join(".git/index").exists(), "their repository gets no index from it");
        remove(&copy);
        let _ = std::fs::remove_dir_all(repo);
    }

    #[cfg(unix)]
    #[test]
    fn the_temporary_index_copy_sits_in_an_owner_only_folder() {
        use std::os::unix::fs::PermissionsExt;

        let index = temporary_index().expect("temporary index");
        let folder = index.parent().expect("temporary index folder").to_path_buf();
        assert!(!index.exists(), "no file is made before an index is copied to it");
        assert_eq!(std::fs::metadata(&folder).expect("folder metadata").permissions().mode() & 0o777, 0o700);
        clean_temporary_index(&index);
        assert!(!folder.exists());
    }

    #[test]
    fn stash_commit_throws_its_index_copy_and_lock_away() {
        if !crate::git::installed() {
            return;
        }
        let repo = tempfile_dir("stash-index-copy");
        let run = |args: &[&str]| git(&repo, args).expect("git");
        run(&["init", "-q"]);
        std::fs::write(repo.join("f.txt"), "one").expect("written");
        run(&["add", "f.txt"]);
        run(&["-c", "user.email=a@b", "-c", "user.name=a", "commit", "-q", "-m", "f"]);
        std::fs::write(repo.join("f.txt"), "two").expect("written");
        let their_index = std::fs::read(repo.join(".git/index")).expect("their index");
        // The overlap check's own index, beside theirs in the git folder: no temporary folder to clean for it.
        let index = repo.join(".git/codync-overlap.index");
        let rev = stash_commit(&repo, &index).expect("stashed");
        assert!(!rev.is_empty(), "the uncommitted change is in the stash commit");
        assert!(!index.exists(), "the copied index is thrown away by stash_commit itself");
        assert!(!repo.join(".git/codync-overlap.index.lock").exists(), "its lock is thrown away with it");
        assert_eq!(std::fs::read(repo.join(".git/index")).expect("their index"), their_index, "theirs is untouched");
        let _ = std::fs::remove_dir_all(repo);
    }

    #[test]
    fn an_index_copy_and_its_lock_are_removed_by_suffix() {
        let folder = tempfile_dir("index-copy-lock");
        let index = folder.join("codync-overlap.index");
        let lock = folder.join("codync-overlap.index.lock");
        let extension_only = folder.join("codync-overlap.lock");
        std::fs::write(&index, "copy").expect("written");
        std::fs::write(&lock, "").expect("written");
        std::fs::write(&extension_only, "").expect("written");
        remove_index_copy(&index);
        assert!(!index.exists());
        assert!(!lock.exists(), "the lock is the index's name with .lock appended, its extension kept");
        assert!(extension_only.exists(), "replacing the extension would remove this instead");
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn a_folder_in_git_without_an_index_is_copied() {
        if !crate::git::installed() {
            return;
        }
        let repo = tempfile_dir("missing-index");
        let run = |args: &[&str]| git(&repo, args).expect("git");
        run(&["init", "-q"]);
        std::fs::write(repo.join("f.txt"), "one").expect("written");
        run(&["add", "f.txt"]);
        run(&["-c", "user.email=a@b", "-c", "user.name=a", "commit", "-q", "-m", "f"]);
        std::fs::write(repo.join("f.txt"), "two").expect("written");
        std::fs::remove_file(repo.join(".git/index")).expect("index removed");
        let task = format!("t{}", uuid::Uuid::new_v4().simple());
        let copy = make(&repo.to_string_lossy(), &task).expect("copied without an index");
        assert_eq!(std::fs::read_to_string(Path::new(&copy).join("f.txt")).expect("read"), "two");
        assert!(!repo.join(".git/index").exists());
        remove(&copy);
        let _ = std::fs::remove_dir_all(repo);
    }

    fn tempfile_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codync-plan-test-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).expect("made");
        dir
    }
}
