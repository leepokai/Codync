//! Filling a new worktree before its thread starts ([filling a new worktree](../../../../docs/features/work.md#filling-a-new-worktree)):
//! a worktree is a clean checkout, without the main checkout's ignored files. The files `.worktreeinclude` lists at
//! the repository's top are copied in, and the project's shared folders (`BotConfig::shared_folders`) linked, so the
//! first turn finds its `.env` and `node_modules`. Each link is listed in the repository's `info/exclude`, so git never
//! shows it and a thread can't commit it (merged, a link to the main checkout's own folder would replace it), and is
//! taken out before an untouched worktree goes ([`unlink`]). The user's uncommitted changes never are copied: the
//! worktree starts from the last commit, and the thread is told so (`Worktree::brief`). A file or folder that can't be copied or
//! linked is logged and counted (`worktree_fill_failed`), never fatal.

use super::worktree::{Worktree, top};
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::hub::projects::shared_folder_name;
use crate::sandbox::real;
use cap_fs_ext::{DirExt as _, FollowSymlinks, OpenOptionsFollowExt as _, OpenOptionsSyncExt as _};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use serde::Serialize;
use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// The list of ignored files to copy, at the top of the main checkout.
const INCLUDE: &str = ".worktreeinclude";
/// How long one git look at a path may take.
const LIMIT: Duration = Duration::from_secs(30);

/// Where the repository's `info/exclude` is, from any of its checkouts `dir` (worktrees share it).
pub(super) async fn exclude_file(dir: &Path) -> anyhow::Result<PathBuf> {
    crate::git::rev_parse_path(dir, &["--git-path", "info/exclude"], LIMIT).await
}

/// Where filling a worktree failed (`worktree_fill_failed`'s `stage`).
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum Stage {
    /// Copying a file `.worktreeinclude` lists.
    Include,
    /// Linking a shared folder.
    Link,
}

/// Fills `worktree`, just made from the repository `folder` is in, for a thread of `bot`'s.
pub(super) async fn fill(hub: &Arc<Hub>, bot: &str, folder: &str, worktree: &Worktree) {
    let Some(main) = top(folder).map(Path::to_path_buf) else { return };
    let shared = hub.store.bot(bot).ok().flatten().map(|row| row.config.shared_folders).unwrap_or_default();
    let copies = included(&main).await;
    // No link where git can't be told to pass over it.
    let (links, exclude) = match exclude_file(&main).await {
        Ok(exclude) => (shared_in(&main, &shared), exclude),
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "no info/exclude: shared folders aren't linked");
            (Vec::new(), PathBuf::new())
        }
    };
    let new = PathBuf::from(&worktree.path);
    let failed = tokio::task::spawn_blocking(move || place(&main, &new, &copies, &links, &exclude)).await;
    let failed = failed.unwrap_or_else(|error| vec![(Stage::Include, std::io::Error::other(error))]);
    for (stage, error) in failed {
        tracing::warn!(worktree = worktree.path, ?stage, error = format!("{error:#}"), "couldn't fill a new worktree");
        let properties = serde_json::json!({"stage": stage});
        analytics::capture(hub, Event::WorktreeFillFailed, properties.as_object().cloned().unwrap_or_default());
    }
}

/// What `.worktreeinclude` at the top of `main` lists that is there and ignored (git's `check-ignore` passes over
/// tracked paths too): one path a line, `#` for a comment. A path that is absolute, leaves the repository, is missing,
/// tracked or not ignored is passed over.
pub(super) async fn included(main: &Path) -> Vec<PathBuf> {
    let Ok(list) = tokio::fs::read_to_string(main.join(INCLUDE)).await else { return Vec::new() };
    let mut copies = Vec::new();
    for line in list.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let Some(path) = shared_folder_name(line) else {
            tracing::info!(line, "a .worktreeinclude path outside the repository: passed over");
            continue;
        };
        let ignored = tokio::fs::symlink_metadata(main.join(&path)).await.is_ok()
            && crate::git::run(main, &["check-ignore", "-q", "--", &path], LIMIT).await.is_ok();
        if ignored {
            copies.push(PathBuf::from(path));
        } else {
            tracing::info!(line, "a .worktreeinclude path that is missing, tracked or not ignored: passed over");
        }
    }
    copies
}

/// The shared folders of `shared`'s projects in the repository at `main`, relative to its top.
pub(super) fn shared_in(main: &Path, shared: &BTreeMap<String, Vec<String>>) -> Vec<PathBuf> {
    let in_repo = shared.iter().filter(|(project, _)| top(project) == Some(main));
    in_repo
        .filter_map(|(project, names)| Some((Path::new(project).strip_prefix(main).ok()?, names)))
        .flat_map(|(within, names)| names.iter().filter_map(|name| Some(within.join(shared_folder_name(name)?))))
        .collect()
}

/// Copies `copies` and links `links` (paths relative to the checkouts' tops) from the main checkout `main` into the
/// worktree `new`, where nothing is there yet, each link listed in the repository's `exclude` file. What failed, each
/// with why.
pub(super) fn place(
    main: &Path,
    new: &Path,
    copies: &[PathBuf],
    links: &[PathBuf],
    exclude: &Path,
) -> Vec<(Stage, std::io::Error)> {
    let mut failed = Vec::new();
    // Already there (a tracked folder of the same name): it stays as the commit has it.
    let open = |path: &&PathBuf| new.join(path).symlink_metadata().is_err();
    let links: Vec<_> = links.iter().filter(open).filter(|path| main.join(path).is_dir()).collect();
    // Listed before they are made: a link git would show could be committed.
    let links = match excluded(exclude, &links) {
        Ok(()) => links,
        Err(error) => {
            failed.push((Stage::Link, error));
            Vec::new()
        }
    };
    let copies = copies.iter().filter(open).map(|path| (Stage::Include, path));
    for (stage, path) in copies.chain(links.into_iter().map(|path| (Stage::Link, path))) {
        if let Err(error) = fill_in(main, new, path, stage) {
            failed.push((stage, error));
        }
    }
    failed
}

/// Lists `links` in the repository's `exclude` file as paths from the checkout's top (`/node_modules`: no trailing
/// slash, which a link wouldn't match), those it doesn't list yet.
fn excluded(exclude: &Path, links: &[&PathBuf]) -> std::io::Result<()> {
    let listed = std::fs::read_to_string(exclude).unwrap_or_default();
    let missing: String = links
        .iter()
        .map(|link| format!("/{}", link.iter().map(|part| part.to_string_lossy()).collect::<Vec<_>>().join("/")))
        .filter(|line| !listed.lines().any(|l| l == line))
        .map(|line| line + "\n")
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let git = exclude.ancestors().nth(2).ok_or(std::io::ErrorKind::InvalidInput)?;
    let mut options = OpenOptions::new();
    options.create(true).append(true).follow(FollowSymlinks::No);
    let mut file = folder_in(git, Path::new("info"), true)?.open_with("exclude", &options)?;
    let newline = if listed.is_empty() || listed.ends_with('\n') { "" } else { "\n" };
    file.write_all(format!("{newline}{missing}").as_bytes())
}

/// Takes the shared folders [`place`] linked out of worktree `dir` of the repository whose main checkout is `main`
/// before it goes (what they point to is the main checkout's and stays): each path the repository's `info/exclude`
/// lists that is a link to the same path in `main`, as [`place`] makes them.
pub(super) async fn unlink(dir: &Path, main: &Path) -> anyhow::Result<()> {
    let exclude = exclude_file(dir).await?;
    let listed = tokio::fs::read_to_string(exclude).await.unwrap_or_default();
    for name in listed.lines().filter_map(|line| line.strip_prefix('/')) {
        let path = dir.join(name);
        // Compared as real paths: the project's folder may have been named through a link (`/var`, `/private/var`).
        let ours = match tokio::fs::read_link(&path).await {
            Ok(to) if to.is_absolute() => {
                let to = tokio::fs::canonicalize(to).await.ok();
                to.is_some() && to == tokio::fs::canonicalize(main.join(name)).await.ok()
            }
            _ => false,
        };
        if ours {
            let (dir, link) = (dir.to_path_buf(), PathBuf::from(name));
            tokio::task::spawn_blocking(move || remove_link(&dir, &link)).await??;
        }
    }
    Ok(())
}

/// Removes the link `path` of the worktree `dir`, never what it points to.
fn remove_link(dir: &Path, path: &Path) -> std::io::Result<()> {
    let (above, name) = split(path)?;
    let folder = folder_in(dir, above, false)?;
    // A link to a folder is a file on Unix, a folder on Windows.
    folder.remove_file(name).or_else(|_| folder.remove_dir(name))
}

/// The folder `path` is in and its name there.
fn split(path: &Path) -> std::io::Result<(&Path, &Path)> {
    let name = path.file_name().ok_or(std::io::ErrorKind::InvalidInput)?;
    Ok((path.parent().unwrap_or(Path::new("")), Path::new(name)))
}

/// Puts `path` of the main checkout `main` at the same place in the worktree `new`. Both are what a commit and the
/// thread's bot made them, so each folder on the way is held open, never reached through a link: nothing is read or
/// written outside the two, also when one is swapped for a link meanwhile.
fn fill_in(main: &Path, new: &Path, path: &Path, stage: Stage) -> std::io::Result<()> {
    let (above, name) = split(path)?;
    let to = folder_in(new, above, true)?;
    match stage {
        Stage::Link => link(&main.join(path), true, &to, name, &new.join(path)),
        Stage::Include => {
            let home = dirs::home_dir().unwrap_or_default();
            let private = crate::sandbox::private_paths(&home).iter().map(|p| real(p)).collect();
            let top = real(main).join(path);
            Copying { private, top: &top }.copy(&folder_in(main, above, false)?, &top, &to, name, &new.join(path))
        }
    }
}

/// The folder `path` in `root`, none of it a link; `make`: made where it is missing.
fn folder_in(root: &Path, path: &Path, make: bool) -> std::io::Result<Dir> {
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

/// Copying one path `.worktreeinclude` lists, `top` in the main checkout.
struct Copying<'a> {
    /// The user's credentials (`sandbox::private_paths`), left out of a checkout that holds them (a home in git).
    private: Vec<PathBuf>,
    top: &'a Path,
}

impl Copying<'_> {
    /// Copies the file or folder `from` (its name in the open folder `dir`) to `name` in the open folder `to`, at
    /// `at`. A link is made again ([`leads_to`]), never followed. Anything else (a socket, a pipe) is passed over.
    fn copy(&self, dir: &Dir, from: &Path, to: &Dir, name: &Path, at: &Path) -> std::io::Result<()> {
        if self.private.iter().any(|p| from.starts_with(p)) {
            return Err(std::io::Error::other("the user's credentials aren't copied"));
        }
        let kind = dir.symlink_metadata(name)?.file_type();
        if kind.is_symlink() {
            let target = leads_to(self.top, from, dir.read_link_contents(name)?);
            return link(&target, from.is_dir(), to, name, at);
        }
        if kind.is_file() {
            return copy_file(dir, to, name);
        }
        if !kind.is_dir() {
            return Ok(());
        }
        let dir = dir.open_dir_nofollow(name)?;
        to.create_dir(name)?;
        let to = to.open_dir_nofollow(name)?;
        for entry in dir.entries()? {
            let name = entry?.file_name();
            self.copy(&dir, &from.join(&name), &to, Path::new(&name), &at.join(&name))?;
        }
        Ok(())
    }
}

/// Copies the plain file `name` of `dir` to `to`, with its permissions; at no cost in space where the file system
/// can share it (macOS).
fn copy_file(dir: &Dir, to: &Dir, name: &Path) -> std::io::Result<()> {
    let mut read = OpenOptions::new();
    read.read(true).follow(FollowSymlinks::No).nonblock(true);
    let from = dir.open_with(name, &read)?;
    let meta = from.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::other("it changed while it was copied"));
    }
    // `NOFOLLOW`: without it, a link at `name` that leads nowhere yet is written through.
    #[cfg(target_os = "macos")]
    if rustix::fs::fclonefileat(&from, to, name, rustix::fs::CloneFlags::NOFOLLOW).is_ok() {
        return Ok(());
    }
    let made = to.open_with(name, OpenOptions::new().write(true).create_new(true))?;
    made.set_permissions(meta.permissions())?;
    std::io::copy(&mut from.into_std(), &mut made.into_std()).map(drop)
}

/// Where the copy of link `from`, which leads to `target`, leads: as it is when it stays within `top`, which is copied
/// too, else to the same place by its full path.
fn leads_to(top: &Path, from: &Path, target: PathBuf) -> PathBuf {
    let full = from.parent().unwrap_or(from).join(&target);
    let within = from != top && target.is_relative() && real(&full).starts_with(real(top));
    if within { target } else { full }
}

/// Links `name` in the open folder `folder` (`_at` is its path) to `to`, a folder or not (`_to_folder`).
#[cfg(unix)]
fn link(to: &Path, _to_folder: bool, folder: &Dir, name: &Path, _at: &Path) -> std::io::Result<()> {
    folder.symlink_contents(to, name)
}

/// Links `at` to `to`. A link to a folder is a kind of its own here: the caller says so (`to_folder`), since a relative
/// `to` starts at the link, not at the host's working folder. Needs Developer Mode or the right to make links; without
/// it, a failure counted like any other.
#[cfg(windows)]
fn link(to: &Path, to_folder: bool, _folder: &Dir, _name: &Path, at: &Path) -> std::io::Result<()> {
    if to_folder { std::os::windows::fs::symlink_dir(to, at) } else { std::os::windows::fs::symlink_file(to, at) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relative_link_to_a_folder_opens_as_a_folder_in_the_new_worktree() {
        #[cfg(unix)]
        use std::os::unix::fs::symlink as symlink_dir;
        #[cfg(windows)]
        use std::os::windows::fs::symlink_dir;
        let base = std::env::temp_dir().join(format!("codync-fill-{}", uuid::Uuid::new_v4()));
        let [main, new] = ["main", "new"].map(|name| base.join(name));
        std::fs::create_dir_all(main.join("editor/themes")).expect("a folder");
        std::fs::create_dir_all(&new).expect("a folder");
        std::fs::write(main.join("editor/themes/dark"), "d").expect("a file");
        match symlink_dir("themes", main.join("editor/current")) {
            Ok(()) => {}
            // Windows without Developer Mode or the right to make links (ERROR_PRIVILEGE_NOT_HELD).
            Err(error) if cfg!(windows) && error.raw_os_error() == Some(1314) => {
                let _ = std::fs::remove_dir_all(base);
                return;
            }
            Err(error) => panic!("linked: {error}"),
        }

        let failed = place(&main, &new, &[PathBuf::from("editor")], &[], &main.join("info/exclude"));
        assert!(failed.is_empty(), "{failed:?}");
        let current = new.join("editor/current");
        assert_eq!(std::fs::read_link(&current).expect("still a link"), PathBuf::from("themes"));
        assert_eq!(std::fs::read_dir(&current).expect("opens as a folder").count(), 1);
        assert_eq!(std::fs::read_to_string(current.join("dark")).expect("through the link"), "d");
        let _ = std::fs::remove_dir_all(base);
    }

    #[cfg(unix)]
    #[test]
    fn what_became_a_link_after_it_was_looked_at_is_not_followed() {
        use std::os::unix::fs::symlink;
        let base = std::env::temp_dir().join(format!("codync-fill-{}", uuid::Uuid::new_v4()));
        let [main, new, outside] = ["main", "new", "outside"].map(|name| base.join(name));
        for dir in [&main, &new, &outside] {
            std::fs::create_dir_all(dir).expect("a folder");
        }
        std::fs::write(outside.join("key"), "k").expect("a file");
        std::fs::write(main.join("plain"), "p").expect("a file");
        symlink(outside.join("key"), main.join("file")).expect("linked");
        for root in [&main, &new] {
            symlink(&outside, root.join("folder")).expect("linked");
        }
        symlink(outside.join("made"), new.join("plain")).expect("linked");
        let open = |root: &Path| folder_in(root, Path::new(""), false).expect("a folder");

        assert!(copy_file(&open(&main), &open(&new), Path::new("file")).is_err(), "read through a link");
        assert!(copy_file(&open(&main), &open(&new), Path::new("plain")).is_err(), "written through a link");
        for root in [&main, &new] {
            assert!(folder_in(root, Path::new("folder"), true).is_err(), "a link on the way");
        }
        assert!(new.join("file").symlink_metadata().is_err());

        // The repository's own list of what git passes over.
        std::fs::create_dir_all(main.join("info")).expect("a folder");
        symlink(outside.join("listed"), main.join("info/exclude")).expect("linked");
        assert!(excluded(&main.join("info/exclude"), &[&PathBuf::from("node_modules")]).is_err());
        assert_eq!(std::fs::read_dir(&outside).expect("a folder").count(), 1, "nothing new outside");
        let _ = std::fs::remove_dir_all(base);
    }
}
