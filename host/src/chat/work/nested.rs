//! Other git worktrees inside a thread's own. A project's rules, and Claude Code, put theirs in `.claude/worktrees`,
//! which projects ignore: the outer one's status says nothing of them, and removing its folder takes them along. So the
//! folder stays while one of them holds work saved nowhere else or is in use, and when that can't be told. Every later
//! look at a kept worktree asks again. Commits on a branch don't hold it: the branch is the repository's.

use super::leftovers;
use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long one git command may take.
const LIMIT: Duration = Duration::from_mins(1);

/// Why a worktree inside another keeps that one's folder.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) enum Why {
    /// It has changes that aren't committed, new files among them.
    Changes,
    /// Its HEAD is on no branch and has commits no branch, remote branch or tag has.
    Commits,
    /// `git worktree lock` holds it: Claude Code locks those it works in, and frees a lock its process left behind.
    Locked,
    /// An agent works in it.
    Agent,
    /// What is in it, or who works there, couldn't be told.
    Unread,
}

impl Why {
    /// `worktree_held_by_nested`'s `reason`.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Changes => "changes",
            Self::Commits => "commits",
            Self::Locked => "locked",
            Self::Agent => "agent",
            Self::Unread => "unread",
        }
    }
}

/// The worktree inside another, at `path`, that keeps that one's folder.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub(super) struct Held {
    path: String,
    pub why: Why,
}

impl Held {
    fn at(path: &Path, why: Why) -> Self {
        Self { path: path.to_string_lossy().into_owned(), why }
    }
}

impl std::fmt::Display for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let path = &self.path;
        match self.why {
            Why::Changes => write!(f, "{path} has changes that aren't committed"),
            Why::Commits => write!(f, "{path} has commits that are on no branch"),
            Why::Locked => write!(f, "{path} is locked (git worktree lock)"),
            Why::Agent => write!(f, "an agent works in {path}"),
            Why::Unread => write!(f, "what is in {path} couldn't be read"),
        }
    }
}

impl std::error::Error for Held {}

/// Fails with the [`Held`] that keeps `dir` when a worktree inside it does. `repo`: the common git dir of the
/// repository `dir` is a worktree of; none for what is no checkout any more, where whatever is on disk counts.
pub(super) async fn check(dir: &Path, repo: Option<&Path>) -> Result<()> {
    let (folder, common) = (dir.to_path_buf(), repo.map(Path::to_path_buf));
    let find = move || common.map_or_else(|| on_disk(&folder), |common| registered(&common, &folder));
    let found = tokio::task::spawn_blocking(find).await.map_err(io::Error::other).flatten();
    let inside = found.context(Held::at(dir, Why::Unread))?;
    for checkout in &inside {
        if let Some(why) = lost_with(checkout).await.context(Held::at(checkout, Why::Unread))? {
            return Err(Held::at(checkout, why).into());
        }
    }
    match leftovers::agents_folder(&inside).await.context(Held::at(dir, Why::Unread))? {
        Some(checkout) => Err(Held::at(checkout, Why::Agent).into()),
        None => Ok(()),
    }
}

/// What the worktree `dir` holds that would go with its folder. None: all of it is in its repository.
async fn lost_with(dir: &Path) -> Result<Option<Why>> {
    let record = crate::git::rev_parse_path(dir, &["--git-dir"], LIMIT).await?;
    if tokio::fs::try_exists(record.join("locked")).await? {
        return Ok(Some(Why::Locked));
    }
    let git = |args: &'static [&'static str]| crate::git::run(dir, args, LIMIT);
    if !git(&["status", "--porcelain", "--untracked-files=all"]).await?.is_empty() {
        return Ok(Some(Why::Changes));
    }
    let alone = git(&["rev-list", "--max-count=1", "HEAD", "--not", "--branches", "--remotes", "--tags"]).await?;
    Ok((!alone.is_empty()).then_some(Why::Commits))
}

/// The worktrees of the repository `common` (its common git dir) inside `dir`. From git's own records: Git before 2.36
/// has no `git worktree list -z`, and without it a name can't be told from the next line.
fn registered(common: &Path, dir: &Path) -> io::Result<Vec<PathBuf>> {
    let real = dunce::canonicalize(dir)?;
    let mut inside = Vec::new();
    for record in std::fs::read_dir(common.join("worktrees"))? {
        let record = record?.path();
        // The path of the worktree's `.git` file, from the record itself with `worktree.useRelativePaths`. A record
        // without one is what git prunes.
        let Some(link) = there(std::fs::read(record.join("gitdir")))? else { continue };
        let link = record.join(String::from_utf8_lossy(&link).trim_end());
        match there(dunce::canonicalize(&link)) {
            Ok(Some(link)) => {
                let checkout = link.parent().filter(|checkout| *checkout != real && checkout.starts_with(&real));
                inside.extend(checkout.map(Path::to_path_buf));
            }
            Err(error) if link.starts_with(dir) || link.starts_with(&real) => return Err(error),
            // It went, or its own `.git` did: no checkout is left there. Or it is elsewhere and can't be looked at (on a
            // volume that isn't there): none of this folder's.
            Ok(None) | Err(_) => {}
        }
    }
    Ok(inside)
}

/// The worktrees in the folders of `dir`, whichever repository they are of: a `.git` file that names its record there.
fn on_disk(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut inside = Vec::new();
    for entry in ignore::WalkBuilder::new(dunce::canonicalize(dir)?).standard_filters(false).build() {
        let entry = entry.map_err(io::Error::other)?;
        if entry.file_name() != ".git" || !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let link = String::from_utf8_lossy(&std::fs::read(entry.path())?).into_owned();
        // A submodule's names `…/modules/<name>` instead: a part of the checkout that is gone.
        let of = link.strip_prefix("gitdir:").and_then(|record| Path::new(record.trim()).parent());
        if of.is_some_and(|of| of.ends_with("worktrees")) {
            inside.extend(entry.path().parent().map(Path::to_path_buf));
        }
    }
    Ok(inside)
}

/// What `read` gave, or none where nothing is there.
fn there<T>(read: io::Result<T>) -> io::Result<Option<T>> {
    use io::ErrorKind::{NotADirectory, NotFound};
    match read {
        Ok(found) => Ok(Some(found)),
        Err(error) if matches!(error.kind(), NotFound | NotADirectory) => Ok(None),
        Err(error) => Err(error),
    }
}
