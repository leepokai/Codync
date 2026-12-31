//! A git worktree for a thread, by its bot's worktree mode (`BotConfig::worktree_mode`, [`beside`]): one that starts
//! while another thread of its bot works in the same checkout, or every one, so they and the user don't write over
//! each other under `~/.codync/worktrees/<bot>`, on a new branch from the folder's HEAD. When its task
//! is over, and no side session of its thread answers there any more, a worktree with no changes and no commits of its
//! own goes, with its branch; anything else stays, and the task's report says where, until the user has merged its
//! commits (looked at again at each host start and in the hourly look at a box) or its folder is gone. One with another
//! worktree inside it stays as long as removing the folder would lose work of that one's ([`nested`]). Codync never
//! merges, rebases or resets, and forces nothing that held work (only a worktree it made a moment ago and can't use is
//! taken back): work on a branch is the user's to take.

use super::nested::{self, Held};
use super::tasks::{Status, Task};
use crate::hub::Hub;
use crate::prompt::NoteKind;
use crate::store::{BotConfig, WorktreeMode};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// How long one git command may take.
const LIMIT: Duration = Duration::from_mins(1);
/// Prefix for branches generated from the title.
const BRANCH_PREFIX: &str = "codync/";
const SLUG_MOST: usize = 40;

/// Where a task's new thread works.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub enum Place {
    /// The bot's folder.
    #[default]
    Folder,
    /// A git worktree of its own.
    Worktree,
    /// It was to have a worktree and git couldn't make one: the bot's folder after all.
    NoWorktree,
}

/// Where a task asks its new thread to work (`add_task` and `startThread`'s `place`); none: the bot's worktree mode
/// decides ([`wanted`]).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum PlaceChoice {
    /// In its folder, even beside another thread or in Always mode.
    Here,
    /// In a worktree of its own, even in Off mode, where its folder is in a git repository.
    Worktree,
}

/// What became of a worktree once its task was over.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub enum Left {
    /// Its thread still works in it, or a side session of that one, or work that follows will.
    #[default]
    InUse,
    /// Its task is over and it is being looked over (`settle_then`): work tried again waits until that says kept or
    /// removed; a message to the task's thread takes it back (`InUse`). A host that stopped meanwhile looks it over
    /// again when it starts (`recheck`).
    Settling,
    /// Looked over and on its way out: its folder may still be there for a moment, but nothing may start in it. A
    /// message to the task's thread moves that to the task's folder, work tried again waits, and a host that stopped
    /// meanwhile finishes it when it starts (`recheck`).
    Removing,
    /// It has changes, or commits of its own the user hasn't merged, or another worktree inside it holds it
    /// (`Worktree::held`): it stays, with its branch.
    Kept,
    /// It had no changes, and no commits the repository's own checkout doesn't have: it and its branch are gone.
    Removed,
    /// Its folder was gone when it was looked over: its thread (as the project's rules asked) or the user removed it.
    /// Its branch, if any, is the repository's.
    Gone,
}

impl Left {
    /// Whether there is a worktree left to go to.
    pub(super) fn there(self) -> bool {
        !matches!(self, Self::Removing | Self::Removed | Self::Gone)
    }
}

/// A task's worktree (`work[].worktree` carries `branch` and `path`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Worktree {
    pub branch: String,
    /// The worktree's top folder.
    pub path: String,
    /// Where its thread works: `path`, or the workspace's own place in the repository under it.
    pub cwd: String,
    /// The commit it started from.
    base: String,
    #[serde(default)]
    pub left: Left,
    /// Kept only for this worktree inside it. None: for its own changes or commits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    held: Option<Held>,
    /// The project folder it was made of, as the host gave it (what folder trust counts it as:
    /// `chat::work::worktree_project`). None: not known (one found on disk, or saved before it was kept).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

impl Worktree {
    /// The commit it started from.
    pub(super) fn base(&self) -> &str {
        &self.base
    }

    /// Whether a thread that works in `cwd` works in this one, and can't go on there: it went or is about to, or is no
    /// checkout any more ([`cut_short`]).
    pub(super) fn leaves(&self, cwd: &str) -> bool {
        self.cwd == cwd && (!self.left.there() || cut_short(Path::new(&self.path)))
    }

    /// `work[].worktree`, while there is one to go to.
    pub fn wire(&self) -> Option<serde_json::Value> {
        self.left.there().then(|| serde_json::json!({"branch": self.branch, "path": self.path}))
    }

    /// What its task's report says of it, for the bot to tell the user: a `<codync_note kind="worktree">`.
    pub fn line(&self) -> crate::prompt::Element {
        let Self { branch, path, .. } = self;
        let started = format!(
            "It worked in a git worktree of its own, away from the user's checkout: branch {branch}, in {path}, started \
             from the project's last commit (without the user's uncommitted changes)."
        );
        let unless_merged = "unless its report says it merged them as the project's own rules ask: tell the user the \
                             branch, and merge it when they ask.";
        let said = match (self.left, &self.held) {
            (Left::Removing | Left::Removed, _) => {
                "It worked in a git worktree of its own, which had no changes and no commits your \
                              folder doesn't have, and was removed with its branch."
                    .to_owned()
            }
            (Left::Gone, _) => format!(
                "It worked in a git worktree of its own on branch {branch}, whose folder is gone now: commits it made \
                 are still on that branch unless it was deleted, and its report says what, if anything, was merged."
            ),
            (Left::Kept | Left::Settling, Some(held)) => format!(
                "It worked in a git worktree of its own: branch {branch}, in {path}. It left no changes there itself, \
                 but the folder stays for another git worktree inside it: {held}. Codync removes the folder once all \
                 that is in it is committed on a branch and nobody works there: tell the user what is there, and \
                 commit it or throw it away only when they ask."
            ),
            (Left::Kept, None) => {
                format!("{started} Its changes are there, not in the project folder, {unless_merged}")
            }
            // Nobody knows yet whether it changed anything.
            (Left::InUse, _) | (Left::Settling, None) => {
                let now = if self.left == Left::InUse {
                    "Work still goes on there: what follows it, or an answer its thread gives."
                } else {
                    "Codync is looking over what was changed there."
                };
                format!(
                    "{started} {now} With no changes and no commits of its own the worktree goes, with its branch. Else \
                     its changes are there, not in the project folder, {unless_merged}"
                )
            }
        };
        // The branch and path hold the task's title: the sentence goes in as outside words.
        NoteKind::Worktree.element().data(&said)
    }

    /// What a thread that starts in it is told: a `<codync_note kind="worktree">`.
    pub fn brief(&self) -> String {
        NoteKind::Worktree
            .element()
            .data(&format!(
                "You work in a git worktree of your own, away from the user's checkout: {}, on branch {}, started \
                 from the project's last commit: the user's uncommitted changes aren't here. Commit what you want \
                 kept, but never the shared folders linked in from the main folder (like node_modules). By default \
                 don't merge, and leave this worktree and its branch in place (Codync removes them once their \
                 commits are merged), unless the project's own rules or the user say otherwise. Whatever they say, \
                 never merge in the main folder, move the branch it has checked out or change its branch: a step \
                 that needs that waits for the user, so report it as one that couldn't run. Your report tells where \
                 the work is and what, if anything, was merged.",
                self.cwd, self.branch
            ))
            .to_string()
    }
}

/// Where Codync keeps the worktrees it makes.
fn root() -> PathBuf {
    crate::service::data_dir().join("worktrees")
}

/// Whether `cwd` is in a worktree Codync made.
pub fn is_worktree(cwd: &str) -> bool {
    Path::new(cwd).starts_with(root())
}

/// The top folder of the checkout `cwd` is in (`git rev-parse --show-toplevel`: a repository's own, or one of its
/// worktrees), as far as its folders say: no git is run, so the dispatcher can ask under its lock.
pub fn top(cwd: &str) -> Option<&Path> {
    (!cwd.is_empty()).then(|| Path::new(cwd).ancestors().find(|dir| dir.join(".git").exists())).flatten()
}

/// Whether `cwd` is inside a git repository, as far as its folders say (no git is run).
pub fn in_repo(cwd: &str) -> bool {
    top(cwd).is_some()
}

/// Whether a thread that starts in `cwd` gets a worktree of its own under the bot's `mode`, `others` the checkouts
/// ([`top`]) the bot's other threads work in now: never outside a repository; side by side, only beside another
/// thread in the same checkout.
pub(super) fn beside(mode: WorktreeMode, cwd: &str, others: &[PathBuf]) -> bool {
    let Some(checkout) = top(cwd) else { return false };
    match mode {
        WorktreeMode::Off => false,
        WorktreeMode::SideBySide => others.iter().any(|other| other == checkout),
        WorktreeMode::Always => true,
    }
}

/// Whether a thread that starts in `cwd` gets a worktree of its own: as its task asks (`choice`), else as [`beside`]
/// says for the bot's `mode`. Never outside a repository: a task that asks for one there works in the folder.
pub(super) fn wanted(choice: Option<PlaceChoice>, mode: WorktreeMode, cwd: &str, others: &[PathBuf]) -> bool {
    match choice {
        Some(PlaceChoice::Here) => false,
        Some(PlaceChoice::Worktree) => {
            let repo = in_repo(cwd);
            if !repo {
                tracing::info!(cwd, "a task asked for a worktree outside a git repository: it works in the folder");
            }
            repo
        }
        None => beside(mode, cwd, others),
    }
}

/// A branch name's last part from a task's title: lowercase letters and digits, the rest dashes.
fn slug(title: &str) -> String {
    let mut slug = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.len() >= SLUG_MOST {
            break;
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() { "work".to_owned() } else { slug.to_owned() }
}

/// Validate both IDs before using them in any folder name.
fn folder(bot: &str, task: &str) -> Result<PathBuf> {
    for id in [bot, task] {
        uuid::Uuid::parse_str(id).context("not an id Codync issued")?;
    }
    Ok(root().join(bot).join(task))
}

/// A portable two-part branch, never a git option, path or Windows device.
pub(super) fn valid_name(name: &str) -> bool {
    name.len() <= 64 && portable(name)
}

fn portable(name: &str) -> bool {
    let Some((kind, topic)) = name.split_once('/') else { return false };
    [kind, topic].into_iter().all(|part| {
        !part.is_empty()
            && !part.starts_with('-')
            && !part.ends_with('-')
            && part.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            && !matches!(part, "con" | "prn" | "aux" | "nul")
            && !(part.len() == 4
                && (part.starts_with("com") || part.starts_with("lpt"))
                && part.as_bytes()[3].is_ascii_digit())
    })
}

fn named_folder(branch: &str, task: &str) -> String {
    format!("{}--{task}", branch.replace('/', "-"))
}

/// Whether `worktree` is one Codync made: under its own folder, with nothing in the path that leaves it, on a
/// branch of its own naming, its thread's folder inside it. What a box says is checked before git is pointed at it.
fn ours(worktree: &Worktree) -> bool {
    let plain = |rest: &Path| rest.components().all(|part| matches!(part, Component::Normal(_)));
    let path = Path::new(&worktree.path);
    let inside = path.strip_prefix(root()).is_ok_and(|rest| plain(rest) && rest.components().count() == 2);
    let branch = worktree.branch.strip_prefix(BRANCH_PREFIX);
    let named = branch.is_some_and(|name| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    });
    let proposed = path.file_name().and_then(|n| n.to_str()).is_some_and(|leaf| {
        let Some((_, task)) = leaf.rsplit_once("--") else { return false };
        portable(&worktree.branch)
            && uuid::Uuid::parse_str(task).is_ok()
            && leaf == named_folder(&worktree.branch, task)
    });
    let legacy = named && path.file_name().and_then(|n| n.to_str()).is_some_and(|n| uuid::Uuid::parse_str(n).is_ok());
    inside && (legacy || proposed) && Path::new(&worktree.cwd).strip_prefix(path).is_ok_and(plain)
}

/// Whether `worktree` is still there to work in (one being looked over too: `dispatch` holds work back until that
/// is done), and a checkout ([`cut_short`]).
pub fn usable(worktree: &Worktree) -> bool {
    let there = worktree.left.there() && ours(worktree) && Path::new(&worktree.cwd).is_dir();
    there && !cut_short(Path::new(&worktree.path))
}

/// Whether the worktree folder `dir` lost its `.git` and is still there: what a removal cut short left, kept for a
/// worktree inside it. It is no checkout, so nothing starts or goes on in it.
fn cut_short(dir: &Path) -> bool {
    dir.is_dir() && !dir.join(".git").exists()
}

/// Whether `worktree`, held for the work that follows its task, was removed meanwhile (by its thread, as the
/// project's rules asked, or by the user): it is marked gone then. Only its root counts: one whose working subfolder
/// went still holds its changes, and is handed on.
pub(super) fn gone_meanwhile(worktree: &mut Worktree) -> bool {
    let gone = worktree.left == Left::InUse && ours(worktree) && !Path::new(&worktree.path).exists();
    if gone {
        worktree.left = Left::Gone;
    }
    gone
}

/// The worktree of the task a joining one follows in its thread (`from`): handed on while it is in use there, none
/// when there is none or it is gone ([`gone_meanwhile`]), and the task goes on in its folder.
pub(super) fn hand_on(from: &mut Option<Worktree>) -> Option<Worktree> {
    let worktree = from.as_mut().filter(|w| w.left == Left::InUse)?;
    if gone_meanwhile(worktree) {
        return None;
    }
    from.take()
}

/// A workflow can restart between Git creating its checkout and the host recording it.
/// Reclaim only a registered checkout of this project, under the exact run and step.
pub(crate) async fn for_step(workspace: &str, run: &str, step: &str) -> Result<Worktree> {
    let dir = folder(run, step)?;
    let title = format!("workflow-{step}");
    if !dir.try_exists()? {
        return create(workspace, run, step, &title, None).await;
    }
    let project = Path::new(workspace);
    let root = root().canonicalize()?;
    let real = dir.canonicalize()?;
    ensure!(real == root.join(run).join(step), "unexpected workflow checkout location");
    let listed = crate::git::run(project, &["worktree", "list", "--porcelain", "-z"], LIMIT).await?;
    let branch = listed
        .split("\0\0")
        .find_map(|record| {
            let mut fields = record.split('\0');
            let path = Path::new(fields.next()?.strip_prefix("worktree ")?);
            if path.canonicalize().ok()? != real {
                return None;
            }
            fields.find_map(|field| field.strip_prefix("branch refs/heads/"))
        })
        .context("workflow checkout not registered in this project")?;
    let expected = format!("{BRANCH_PREFIX}{}", slug(&title));
    ensure!(branch == expected || (2..=20).any(|n| branch == format!("{expected}-{n}")), "unexpected workflow branch");
    ensure!(dir.join(".git").symlink_metadata()?.is_file(), "invalid workflow checkout");
    let common = crate::git::rev_parse_path(project, &["--git-common-dir"], LIMIT).await?;
    let actual = crate::git::rev_parse_path(&dir, &["--git-common-dir"], LIMIT).await?;
    ensure!(common.canonicalize()? == actual.canonicalize()?, "workflow repository changed");
    let within = crate::git::run(project, &["rev-parse", "--show-prefix"], LIMIT).await?;
    let cwd = dir.join(within.trim_end_matches('/'));
    ensure!(cwd.canonicalize()?.starts_with(real), "workflow folder leaves checkout");
    // The original base is unknown. Only a merged tip may be removed at settlement.
    let tree = Worktree {
        branch: branch.to_owned(),
        path: dir.to_string_lossy().into_owned(),
        cwd: cwd.to_string_lossy().into_owned(),
        base: String::new(),
        left: Left::InUse,
        held: None,
        source: Some(workspace.into()),
    };
    ensure!(usable(&tree), "workflow checkout unavailable");
    Ok(tree)
}

/// Makes a worktree of the repository `workspace` is in, for `task` of `bot`, from the workspace's HEAD.
pub async fn create(workspace: &str, bot: &str, task: &str, title: &str, suggestion: Option<&str>) -> Result<Worktree> {
    let workspace = Path::new(workspace);
    let base = crate::git::run(workspace, &["rev-parse", "--verify", "HEAD"], LIMIT).await?;
    // The workspace's own place in the repository (`apps/web/`), empty at its top.
    let within = crate::git::run(workspace, &["rev-parse", "--show-prefix"], LIMIT).await?;
    let dir = folder(bot, task)?;
    ensure!(!dir.exists(), "a worktree is already at {}", dir.display());
    let parent = dir.parent().context("a worktree's folder is inside Codync's")?.to_owned();
    tokio::fs::create_dir_all(&parent).await.context("creating the worktrees folder")?;
    let mut suggestion = suggestion.filter(|s| valid_name(s));
    let automatic = format!("{BRANCH_PREFIX}{}", slug(title));
    let mut number = 1;
    let (branch, dir, path) = loop {
        let stem = suggestion.unwrap_or(&automatic);
        let branch = if number == 1 { stem.to_owned() } else { format!("{stem}-{number}") };
        let candidate = if suggestion.is_some() { parent.join(named_folder(&branch, task)) } else { dir.clone() };
        let path = candidate.to_string_lossy().into_owned();
        // Let Git claim the branch atomically. Never discard the winner of a concurrent add.
        tokio::fs::create_dir(&candidate).await.context("reserving the worktree folder")?;
        match crate::git::run(workspace, &["worktree", "add", "-b", &branch, &path, &base], LIMIT).await {
            Ok(_) => break (branch, candidate, path),
            Err(error) => {
                if candidate.join(".git").try_exists()? {
                    if crate::git::run(&candidate, &["symbolic-ref", "--short", "HEAD"], LIMIT).await.as_deref().ok()
                        == Some(branch.as_str())
                    {
                        discard(workspace, &candidate, &branch).await;
                    }
                    return Err(error);
                }
                if candidate.try_exists()? {
                    tokio::fs::remove_dir(&candidate).await.context("releasing the empty reservation")?;
                }
                let taken = ["show-ref", "--verify", "--quiet", &format!("refs/heads/{branch}")];
                if number >= 20 || crate::git::run(workspace, &taken, LIMIT).await.is_err() {
                    // A branch named "fix" also blocks "fix/login-2". Keep isolation by
                    // trying the title after a rejected proposal or an exhausted namespace.
                    if suggestion.take().is_some() {
                        number = 1;
                        continue;
                    }
                    return Err(error);
                }
                number += 1;
            }
        }
    };
    let made = async {
        let cwd = dir.join(within.trim_end_matches('/'));
        // A folder git doesn't track (ignored, or never added) isn't in the checkout: the thread would work at the
        // repository's top, without the bot's files.
        ensure!(cwd.is_dir(), "the bot's folder isn't in the repository's checkout");
        let cwd = cwd.to_string_lossy().into_owned();
        let source = Some(workspace.to_string_lossy().into_owned());
        let (branch, path) = (branch.clone(), path.clone());
        let made = Worktree { branch, path, cwd, base, left: Left::InUse, held: None, source };
        ensure!(ours(&made), "the worktree isn't where Codync keeps them");
        Ok(made)
    }
    .await;
    if made.is_err() {
        discard(workspace, &dir, &branch).await;
    }
    made
}

/// Takes back the worktree `create` made at `dir` a moment ago and can't use (git checked it out and still failed,
/// as with a hook that fails, or it lacks the bot's folder), with its `branch`: nothing has worked there. Without
/// a folder git made nothing here, and `branch` may be one that was already there: it stays.
async fn discard(workspace: &Path, dir: &Path, branch: &str) {
    if !dir.exists() {
        return;
    }
    let path = dir.to_string_lossy();
    for args in [&["worktree", "remove", "--force", &path][..], &["branch", "-D", branch]] {
        if let Err(error) = crate::git::run(workspace, args, LIMIT).await {
            tracing::warn!(path = %path, error = format!("{error:#}"), "couldn't take back an unusable worktree");
        }
    }
}

/// `worktree`'s task is over: a worktree with no changes goes, with its branch, when it has no commits of its own or
/// they are merged into the repository's own checkout, and no worktree inside it holds it ([`nested`]); anything else
/// stays. One Codync didn't make, or can't read, is never touched. One that should go and can't, or that another inside
/// it holds, is counted ([`stays`]), again at each later look while it stays (the hourly sweep, host start).
pub async fn settle(hub: Option<&Hub>, worktree: &Worktree) -> Left {
    settle_with(hub, worktree, || true).await
}

/// [`settle`], asking `claim_remove` once nothing in it has to stay: returning `false` leaves the worktree intact as
/// [`Left::InUse`] (a task reopened while its worktree was being looked over, or its thread asked something). From
/// `true` on nobody starts there any more, and it is looked over once more before its folder is touched.
async fn settle_with(hub: Option<&Hub>, worktree: &Worktree, claim_remove: impl FnOnce() -> bool) -> Left {
    look_over(hub, worktree, claim_remove).await.0
}

/// [`settle_with`], and the worktree inside it that holds it, when one does.
async fn look_over(
    hub: Option<&Hub>,
    worktree: &Worktree,
    claim_remove: impl FnOnce() -> bool,
) -> (Left, Option<Held>) {
    match remove_if_done(hub, worktree, claim_remove).await {
        Ok(left) => (left, None),
        Err(error) => (Left::Kept, stays(hub, &worktree.path, &error)),
    }
}

/// Says why the worktree at `path` stays, and counts one that should have gone and couldn't (`worktree_remove_failed`)
/// or that another inside it holds (`worktree_held_by_nested`), each with its reason. Which one holds it.
fn stays(hub: Option<&Hub>, path: &str, error: &anyhow::Error) -> Option<Held> {
    use crate::analytics::{Event, capture};
    use serde_json::json;
    tracing::warn!(path, error = format!("{error:#}"), "left a thread's worktree as it is");
    let held = error.downcast_ref::<Held>().cloned();
    let failed = error.downcast_ref::<NotRemoved>().map(|failed| (Event::WorktreeRemoveFailed, json!(failed.reason())));
    let counted = held.as_ref().map(|held| (Event::WorktreeHeldByNested, json!(held.why))).or(failed);
    if let Some((hub, (event, reason))) = hub.zip(counted) {
        capture(hub, event, serde_json::Map::from_iter([("reason".to_owned(), reason)]));
    }
    held
}

/// A worktree [`remove_if_done`] found done with that wasn't removed: the step that failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum NotRemoved {
    /// `git worktree lock` holds it.
    Locked,
    /// The shared folders Codync linked in couldn't be taken out.
    Unlink,
    /// It couldn't be moved to the trash.
    Move,
    /// `git worktree prune` failed.
    Git,
}

impl NotRemoved {
    /// `worktree_remove_failed`'s `reason`.
    fn reason(self) -> &'static str {
        match self {
            Self::Locked => "locked",
            Self::Unlink => "unlink",
            Self::Move => "move",
            Self::Git => "git",
        }
    }
}

impl std::fmt::Display for NotRemoved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "couldn't remove a worktree its task is done with ({})", self.reason())
    }
}

async fn remove_if_done(hub: Option<&Hub>, worktree: &Worktree, claim_remove: impl FnOnce() -> bool) -> Result<Left> {
    ensure!(ours(worktree), "not a worktree Codync made");
    let dir = Path::new(&worktree.path);
    // Removed by its thread or the user: nothing is left here to keep. Git prunes its record of it by itself.
    match tokio::fs::metadata(dir).await {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Left::Gone),
        Err(e) => return Err(e).context("can't tell whether its folder is there"),
        Ok(meta) => ensure!(meta.is_dir(), "it isn't a folder"),
    }
    if tokio::fs::symlink_metadata(dir.join(".git")).await.is_err() {
        if !claim_remove() {
            return Ok(Left::InUse);
        }
        finish_cut_short(hub, dir).await?;
        return Ok(Left::Removed);
    }
    if done_with(dir, worktree).await?.is_none() {
        return Ok(Left::Kept);
    }
    if !claim_remove() {
        return Ok(Left::InUse);
    }
    // A side session may have come and gone since that look: what it left stays.
    let Some(repo) = done_with(dir, worktree).await? else { return Ok(Left::Kept) };
    super::leftovers::stop(hub, dir, super::leftovers::When::Removal).await;
    remove(dir, &repo, worktree).await?;
    Ok(Left::Removed)
}

/// The repository (its common git dir) to remove `worktree`, in `dir`, from, when nothing in it has to stay.
async fn done_with(dir: &Path, worktree: &Worktree) -> Result<Option<PathBuf>> {
    let git = |args: &'static [&'static str]| crate::git::run(dir, args, LIMIT);
    // Untracked files count whatever the user's `status.showUntrackedFiles` says, which git's own check on
    // removal follows: this one is what keeps a thread's new files. The shared folders Codync linked in git passes over.
    let status = git(&["status", "--porcelain", "--untracked-files=all"]).await?;
    let on = git(&["rev-parse", "--abbrev-ref", "HEAD"]).await?;
    // On another branch: it did something there.
    if !status.is_empty() || on != worktree.branch {
        return Ok(None);
    }
    let tip = git(&["rev-parse", "HEAD"]).await?;
    // From the repository itself: a worktree can't remove the folder it is run in.
    let repo = crate::git::rev_parse_path(dir, &["--git-common-dir"], LIMIT).await?;
    // Commits of its own stay until the repository's own checkout has them (the user merged them).
    if tip != worktree.base
        && crate::git::run(&repo, &["merge-base", "--is-ancestor", &tip, "HEAD"], LIMIT).await.is_err()
    {
        return Ok(None);
    }
    let admin = crate::git::rev_parse_path(dir, &["--git-dir"], LIMIT).await?;
    ensure!(!tokio::fs::try_exists(admin.join("locked")).await.unwrap_or(false), NotRemoved::Locked);
    nested::check(dir, Some(&repo)).await?;
    Ok(Some(repo))
}

/// When `dir`'s `.git` file went (what a removal that stopped halfway left: git deletes the folder entry by entry), it
/// is no checkout any more and its commits are on its branch: what runs there stops and it goes, unless a worktree
/// inside it holds it. Whether it went.
async fn finish_cut_short(hub: Option<&Hub>, dir: &Path) -> Result<bool> {
    if tokio::fs::symlink_metadata(dir.join(".git")).await.is_ok() {
        return Ok(false);
    }
    nested::check(dir, None).await?;
    super::leftovers::stop(hub, dir, super::leftovers::When::Removal).await;
    trash(dir).await.context(NotRemoved::Move)?;
    Ok(true)
}

/// Removes `worktree`, in `dir`, from the repository `repo` (its common git dir), with its branch when it is merged.
/// The folder is moved out of the way at once ([`trash`]) and deleted in the background, however long that takes: a
/// worktree holds hundreds of thousands of build files, and a removal cut short left half of one behind.
async fn remove(dir: &Path, repo: &Path, worktree: &Worktree) -> Result<()> {
    super::fill::unlink(dir, repo.parent().unwrap_or(repo)).await.context(NotRemoved::Unlink)?;
    trash(dir).await.context(NotRemoved::Move)?;
    // Git's record of a folder that is gone.
    crate::git::run(repo, &["worktree", "prune"], LIMIT).await.context(NotRemoved::Git)?;
    // Not forced: a branch that isn't merged stays.
    if let Err(error) = crate::git::run(repo, &["branch", "-d", &worktree.branch], LIMIT).await {
        tracing::info!(branch = worktree.branch, error = format!("{error:#}"), "left a thread's empty branch");
    }
    Ok(())
}

/// Where a worktree waits to be deleted: beside Codync's worktrees (the same volume, so moving one there is a rename),
/// not among them.
fn trash_root() -> PathBuf {
    crate::service::data_dir().join("worktrees-trash")
}

/// Moves `dir` into [`trash_root`] and deletes it there in the background. What a host that stopped meanwhile left
/// there, the next start deletes ([`tidy`]).
async fn trash(dir: &Path) -> Result<()> {
    let root = trash_root();
    tokio::fs::create_dir_all(&root).await.context("making the trash folder")?;
    let to = root.join(uuid::Uuid::new_v4().to_string());
    tokio::fs::rename(dir, &to).await.with_context(|| format!("moving {} to the trash", dir.display()))?;
    empty(to);
    Ok(())
}

/// Deletes `folder` in the background, with no time limit.
fn empty(folder: PathBuf) {
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    runtime.spawn_blocking(move || {
        if let Err(error) = std::fs::remove_dir_all(&folder) {
            tracing::warn!(path = %folder.display(), error = format!("{error:#}"), "couldn't delete a removed worktree");
        }
    });
}

/// The worktree of task `id` of `tasks`, when the task is over and no work waits to follow it there: taken to be
/// looked over ([`settle_then`]), once. It reads as settling until that says what became of it.
pub(super) fn claim(tasks: &mut [Task], id: &str) -> Option<Worktree> {
    take(tasks, id, |left| left == Left::InUse)
}

/// At host start: the worktrees the last process kept (the user may have merged one since), or didn't finish
/// looking over, each with its task, taken to be looked over again as [`claim`] takes one.
pub(super) fn recheck(tasks: &mut [Task]) -> Vec<(String, Worktree)> {
    retake(tasks, |left| matches!(left, Left::Kept | Left::Settling | Left::Removing))
}

/// In the hourly look at a box (`sweep`): the worktrees kept, taken to be looked over again (one being looked over
/// now is that look's).
pub(super) fn kept(tasks: &mut [Task]) -> Vec<(String, Worktree)> {
    retake(tasks, |left| left == Left::Kept)
}

/// Whether `tasks` keep a worktree the user may still merge, or one still in use.
pub(super) fn any_kept(tasks: &[Task]) -> bool {
    tasks.iter().any(|i| i.worktree.as_ref().is_some_and(|w| matches!(w.left, Left::Kept | Left::InUse)))
}

fn retake(tasks: &mut [Task], again: impl Fn(Left) -> bool + Copy) -> Vec<(String, Worktree)> {
    let ids: Vec<String> =
        tasks.iter().filter(|i| i.worktree.as_ref().is_some_and(|w| again(w.left))).map(|i| i.id.clone()).collect();
    ids.into_iter().filter_map(|id| take(tasks, &id, again).map(|worktree| (id, worktree))).collect()
}

fn take(tasks: &mut [Task], id: &str, from: impl Fn(Left) -> bool) -> Option<Worktree> {
    let followed = tasks.iter().any(|i| i.status == Status::Waiting && i.after.as_deref() == Some(id));
    let task = tasks.iter_mut().find(|i| i.id == id && i.status.ended() && !followed)?;
    let worktree = task.worktree.as_mut().filter(|w| from(w.left))?;
    worktree.left = Left::Settling;
    Some(worktree.clone())
}

/// At host start, once every box was picked up: what the last process left in the trash is deleted, and the worktrees
/// no task knows any more (it was over long ago, or its bot is gone) go when their commits are merged.
pub(super) fn tidy(hub: &Arc<Hub>) {
    // Unit tests share one data folder: a hub starting in one would take another test's worktrees.
    if cfg!(test) {
        return;
    }
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    let hub = hub.clone();
    runtime.spawn(async move {
        empty_trash(&trash_root()).await;
        let mut removed = 0;
        let Ok(mut bots) = tokio::fs::read_dir(root()).await else { return };
        while let Ok(Some(bot)) = bots.next_entry().await {
            let name = bot.file_name().to_string_lossy().into_owned();
            let mut known = known(&super::tasks::load(&hub.store, &name));
            // Another computer's threads work in the ones made for them here (`remote_work::worktrees`).
            known.extend(crate::remote_work::worktrees::tasks_in(&hub, &name));
            // A step owns its checkout even during the gap before its path is saved.
            match crate::workflows::isolation::active_steps(&hub.store, &name) {
                Ok(steps) => known.extend(steps),
                Err(error) => {
                    tracing::warn!(error = format!("{error:#}"), "could not check workflow worktrees");
                    continue;
                }
            }
            removed += tidy_orphans(&hub, &bot.path(), &known).await;
        }
        if removed > 0 {
            let properties = serde_json::json!({"removed": removed}).as_object().cloned().unwrap_or_default();
            crate::analytics::capture(&hub, crate::analytics::Event::WorktreesTidied, properties);
        }
    });
}

/// Deletes in the background what a host that stopped left in the trash folder `root`.
async fn empty_trash(root: &Path) {
    let Ok(mut left) = tokio::fs::read_dir(root).await else { return };
    while let Ok(Some(entry)) = left.next_entry().await {
        empty(entry.path());
    }
}

/// The worktree folders `tasks` still use: each task's own, and the one it works in, named after the task it went
/// on from, which may be gone since.
fn known(tasks: &[Task]) -> HashSet<String> {
    let used = tasks.iter().filter_map(|i| i.worktree.as_ref()).filter_map(|w| Path::new(&w.path).file_name());
    tasks.iter().map(|i| i.id.clone()).chain(used.map(|name| name.to_string_lossy().into_owned())).collect()
}

/// The worktrees in a bot's folder of them, `dir`, whose task isn't one of `known`: each goes when its commits are
/// merged, as [`settle`] says, and one that is no checkout any more (its `.git` went) goes at once. How many went.
async fn tidy_orphans(hub: &Arc<Hub>, dir: &Path, known: &HashSet<String>) -> usize {
    let mut removed = 0;
    let Ok(mut tasks) = tokio::fs::read_dir(dir).await else { return 0 };
    while let Ok(Some(task)) = tasks.next_entry().await {
        let leaf = task.file_name();
        let leaf = leaf.to_string_lossy();
        if known.contains(leaf.as_ref()) || leaf.rsplit_once("--").is_some_and(|(_, id)| known.contains(id)) {
            continue;
        }
        let dir = task.path();
        match finish_cut_short(Some(hub), &dir).await {
            Ok(true) => {
                removed += 1;
                continue;
            }
            Ok(false) => {}
            Err(error) => {
                stays(Some(hub), &dir.to_string_lossy(), &error);
                continue;
            }
        }
        let Ok(branch) = crate::git::run(&dir, &["symbolic-ref", "--short", "HEAD"], LIMIT).await else { continue };
        let path = dir.to_string_lossy().into_owned();
        // No base known: only its merged commits let it go.
        let (cwd, base) = (path.clone(), String::new());
        let orphan = Worktree { branch, cwd, path, base, left: Left::Kept, held: None, source: None };
        let gone = settle(Some(hub), &orphan).await == Left::Removed;
        if gone {
            end_servers_in(hub, &orphan);
        }
        removed += usize::from(gone);
    }
    removed
}

/// A worktree that went takes the dev servers that ran in it along, the host's and what its thread left running
/// ([`super::leftovers`]): nothing keeps running out of a deleted folder.
pub(super) fn end_servers_in(hub: &Arc<Hub>, worktree: &Worktree) {
    let ended = hub.dev_servers.forget_folder(hub, Path::new(&worktree.path));
    if ended > 0 {
        tracing::info!(path = worktree.path, ended, "stopped the dev servers of a worktree that went");
    }
    end_leftovers(hub, worktree, super::leftovers::When::Removal);
}

/// Stops in the background what `worktree`'s thread left running there ([`super::leftovers`]).
fn end_leftovers(hub: &Arc<Hub>, worktree: &Worktree, when: super::leftovers::When) {
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    let (hub, dir) = (hub.clone(), PathBuf::from(&worktree.path));
    runtime.spawn(async move { super::leftovers::stop(Some(&hub), &dir, when).await });
}

/// The worktrees of `tasks` that are over and that nothing works in any more (`busy`: a thread's turn still runs, or a
/// side session of its), each with its task: what a stopped task, one whose follower never came, or one that ended
/// while its thread still answered, left behind.
pub(super) fn over(tasks: &mut [Task], busy: impl Fn(&str) -> bool) -> Vec<(String, Worktree)> {
    let idle = |task: &Task| {
        let thread = task.thread.as_deref();
        !thread.is_some_and(|thread| super::tasks::of_thread(tasks, thread).is_some() || busy(thread))
    };
    let ids: Vec<String> = tasks
        .iter()
        .filter(|i| i.status.ended() && i.worktree.as_ref().is_some_and(|w| w.left == Left::InUse) && idle(i))
        .map(|i| i.id.clone())
        .collect();
    ids.into_iter().filter_map(|id| claim(tasks, &id).map(|worktree| (id, worktree))).collect()
}

/// Takes the worktree of `bot`'s task `task`, found done with, to be removed. Under the box's lock, before its folder
/// is touched: a task reopened before this has it back (`InUse`), so it stays, and one reopened after sees `Removing`
/// and works in its folder. A side session of its thread that is at work by now has it back too, until it is done and
/// the worktree is looked over again ([`over`]); one whose turn starts after this works in the task's folder
/// (`super::leaves_worktree`).
fn claim_removal(hub: &Hub, bot: &str, task: &str) -> bool {
    let claimed = super::tasks::change(hub, bot, |tasks| {
        let Some(task) = tasks.iter_mut().find(|i| i.id == task) else { return Ok(false) };
        let used = task.thread.as_deref().is_some_and(|thread| super::dispatch::sides_work(hub, thread, None));
        let settling = task.worktree.as_mut().filter(|w| w.left == Left::Settling);
        let Some(worktree) = settling else { return Ok(false) };
        // What held it by the look before is gone.
        (worktree.left, worktree.held) = (if used { Left::InUse } else { Left::Removing }, None);
        Ok(!used)
    });
    claimed.unwrap_or_else(|error| {
        tracing::warn!(task, error = format!("{error:#}"), "couldn't claim a worktree to remove: it stays");
        false
    })
}

/// Looks over the claimed `worktree` of `bot`'s task `task` (it goes when untouched) and notes what became of it,
/// then does `then`: what had to wait for where the work is. When the task just ended (`stop`:
/// `Some(When::TaskEnd)`) and its worktree stays, what its thread left running there stops ([`super::leftovers`]);
/// a later look (`None`) leaves it running. Without a runtime (a unit test) it stays as it is.
pub(super) fn settle_then(
    hub: &Arc<Hub>,
    bot: &str,
    task: &str,
    worktree: Worktree,
    stop: Option<super::leftovers::When>,
    then: impl FnOnce(&Arc<Hub>) + Send + 'static,
) {
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return then(hub) };
    let (hub, bot, task) = (hub.clone(), bot.to_owned(), task.to_owned());
    runtime.spawn(async move {
        // As the host starts, a side session whose agent ran on is at work once its actor has taken that over.
        hub.adoptions.sides_settled().await;
        // A host that stops here looks it over again when it starts (`recheck`).
        let (left, held) = look_over(Some(&hub), &worktree, || claim_removal(&hub, &bot, &task)).await;
        if left == Left::InUse {
            return then(&hub);
        }
        if !left.there() {
            end_servers_in(&hub, &worktree);
        } else if let Some(when) = stop {
            end_leftovers(&hub, &worktree, when);
        }
        let noted = super::tasks::change(&hub, &bot, |tasks| {
            let Some(task) = tasks.iter_mut().find(|i| i.id == task) else { return Ok(()) };
            // Reopened meanwhile, it works in its folder: a removal that failed is tried again at the next host start.
            let elsewhere = left.there() && matches!(task.status, Status::Working | Status::NeedsYou);
            let looked_over = |w: &&mut Worktree| matches!(w.left, Left::Settling | Left::Removing);
            if let Some(w) = task.worktree.as_mut().filter(looked_over).filter(|_| !elsewhere) {
                (w.left, w.held) = (left, held);
            }
            Ok(())
        });
        if let Err(error) = noted {
            tracing::warn!(task, error = format!("{error:#}"), "couldn't note what became of a worktree");
        }
        then(&hub);
    });
}

/// `tasks` leave their box (dropped, or their bot deleted): a worktree one still had goes if nothing was done in it,
/// and the dev servers that ran there with it (`hub`; none for a deleted bot, whose servers went with it).
pub(super) fn leave(hub: Option<&Arc<Hub>>, tasks: &[Task]) {
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    for worktree in tasks.iter().filter_map(|i| i.worktree.clone()).filter(|w| w.left == Left::InUse) {
        let hub = hub.cloned();
        runtime.spawn(async move {
            if !settle(hub.as_deref(), &worktree).await.there()
                && let Some(hub) = hub
            {
                end_servers_in(&hub, &worktree);
            }
        });
    }
}

/// Thread `cfg` starts on its task: the worktree it works in, when it gets one (made now, or the one the task has
/// from before). None: it works in the bot's folder; so it does when git fails.
pub async fn enter(hub: &Arc<Hub>, cfg: &BotConfig) -> Option<Worktree> {
    let bot = cfg.thread_of.as_deref()?;
    let task = super::task_of(&hub.store, cfg).filter(|i| i.place == Place::Worktree && !i.began)?;
    let worktree = match task.worktree.filter(usable) {
        Some(worktree) => worktree,
        None => match create(&cfg.cwd, bot, &task.id, &task.title, task.setup.worktree_name.as_deref()).await {
            Ok(worktree) => {
                super::fill::fill(hub, bot, &cfg.cwd, &worktree).await;
                worktree
            }
            Err(error) => {
                tracing::warn!(thread = %cfg.id, error = format!("{error:#}"), "no worktree: it works in the bot's folder");
                super::update(hub, cfg, "its missing worktree", |task| task.place = Place::NoWorktree);
                return None;
            }
        },
    };
    let worktree = Worktree { left: Left::InUse, ..worktree };
    super::update(hub, cfg, "its worktree", |task| task.worktree = Some(worktree.clone()));
    Some(worktree)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_by_side_counts_threads_in_the_same_checkout_only() {
        use WorktreeMode::{Always, Off, SideBySide};
        let base = std::env::temp_dir().join(format!("codync-checkouts-{}", uuid::Uuid::new_v4()));
        let (a, b, plain) = (base.join("a"), base.join("b"), base.join("plain"));
        for repo in [&a, &b] {
            std::fs::create_dir_all(repo.join(".git")).expect("a repository");
        }
        std::fs::create_dir_all(a.join("web")).expect("a folder");
        std::fs::create_dir_all(&plain).expect("a folder");
        let path = |p: &Path| p.to_string_lossy().into_owned();
        let web = path(&a.join("web"));
        assert_eq!(top(&web), Some(a.as_path()), "a subfolder's checkout is its repository's");

        assert!(beside(SideBySide, &web, std::slice::from_ref(&a)), "another thread in the same repository");
        assert!(!beside(SideBySide, &web, std::slice::from_ref(&b)), "one in another repository doesn't count");
        assert!(!beside(SideBySide, &web, &[]), "the first thread works in the folder");
        assert!(beside(Always, &web, &[]), "always: the first one too");
        assert!(!beside(Off, &web, std::slice::from_ref(&a)));
        assert!(!beside(Always, &path(&plain), &[]), "never outside a repository");
        // A task that names its place: the mode is only the default.
        assert!(wanted(Some(PlaceChoice::Worktree), Off, &web, &[]), "a worktree even in Off mode");
        assert!(!wanted(Some(PlaceChoice::Here), Always, &web, &[]), "its folder even in Always mode");
        assert!(!wanted(Some(PlaceChoice::Worktree), Always, &path(&plain), &[]), "outside a repository: the folder");
        assert!(wanted(None, SideBySide, &web, std::slice::from_ref(&a)));
        std::fs::remove_dir_all(base).ok();
    }

    const BOT: &str = "5f0c7a52-0000-4000-8000-0000000000b1";

    /// A repository with one commit and a `web/` folder, or none where git isn't installed.
    async fn repo() -> Option<PathBuf> {
        crate::git::program().await?;
        let dir = std::env::temp_dir().join(format!("codync-worktree-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("web")).expect("a folder");
        std::fs::write(dir.join("web/index.html"), "<p>hi</p>").expect("a file");
        let dir = dir.canonicalize().expect("its real path");
        for args in [
            &["init", "-q"][..],
            &["add", "."],
            &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "first"],
        ] {
            crate::git::run(&dir, args, LIMIT).await.expect("git");
        }
        Some(dir)
    }

    fn task() -> String {
        uuid::Uuid::new_v4().to_string()
    }

    /// A worktree of `BOT`'s as its box keeps it, in a folder of its own that isn't there.
    fn recorded(left: Left) -> Worktree {
        let path = folder(BOT, &task()).expect("a folder");
        let kept = serde_json::json!({"branch": "codync/fix", "path": path, "cwd": path, "base": "abc", "left": left});
        serde_json::from_value(kept).expect("a worktree")
    }

    async fn branches(repo: &Path) -> String {
        crate::git::run(repo, &["branch", "--list", "codync/*", "--format=%(refname:short)"], LIMIT)
            .await
            .expect("branches")
    }

    #[tokio::test]
    async fn a_workflow_reclaims_its_own_checkout_after_an_interrupted_save() {
        let Some(project) = repo().await else { return };
        let other = repo().await.expect("second project");
        let web = project.join("web").to_string_lossy().into_owned();
        let (run, step) = (task(), task());
        let made = for_step(&web, &run, &step).await.expect("checkout");
        assert!(for_step(&other.to_string_lossy(), &run, &step).await.is_err());
        let resumed = for_step(&web, &run, &step).await.expect("recovered");
        assert_eq!(resumed.cwd, made.cwd);
        assert_eq!(resumed.branch, made.branch);
        assert_eq!(settle(None, &resumed).await, Left::Removed);
        std::fs::remove_dir_all(project).expect("remove fixture");
        std::fs::remove_dir_all(other).expect("remove other fixture");
    }

    #[test]
    fn a_worktree_kept_or_being_looked_over_is_looked_over_again_after_a_restart() {
        let worktree = serde_json::json!({"branch": "codync/t", "path": "/w", "cwd": "/w", "base": "abc"});
        let task = serde_json::json!({"id": "i1", "title": "t", "brief": "x", "status": "failed", "order": 1,
            "createdAt": 0, "worktree": worktree});
        let mut tasks: Vec<Task> = serde_json::from_value(serde_json::json!([task])).expect("tasks");
        let left = |tasks: &[Task]| tasks[0].worktree.as_ref().map(|w| w.left);
        assert_eq!(claim(&mut tasks, "i1").map(|w| w.left), Some(Left::Settling));
        assert!(claim(&mut tasks, "i1").is_none(), "once");
        assert_eq!(recheck(&mut tasks).len(), 1, "a look the last process didn't finish");
        for (then, again) in
            [(Left::Kept, 1), (Left::Removing, 1), (Left::Removed, 0), (Left::Gone, 0), (Left::InUse, 0)]
        {
            tasks[0].worktree.as_mut().expect("a worktree").left = then;
            assert_eq!(recheck(&mut tasks).len(), again, "{then:?}");
        }
        assert_eq!(left(&tasks), Some(Left::InUse), "one in use is left as it is");

        // The hourly look takes a kept one again, and leaves one being looked over to that look.
        for (then, again) in
            [(Left::Settling, 0), (Left::Removing, 0), (Left::Kept, 1), (Left::Removed, 0), (Left::Gone, 0)]
        {
            tasks[0].worktree.as_mut().expect("a worktree").left = then;
            assert_eq!((any_kept(&tasks), kept(&mut tasks).len()), (then == Left::Kept, again), "{then:?}");
        }
    }

    #[test]
    fn a_worktree_a_task_went_on_in_is_known_after_the_first_task_is_gone() {
        let worktree = serde_json::json!({"branch": "codync/t", "path": "/w/bot/i1", "cwd": "/w/bot/i1", "base": ""});
        let task = serde_json::json!({"id": "i2", "title": "t", "brief": "x", "status": "working", "order": 2,
            "createdAt": 0, "worktree": worktree});
        let tasks: Vec<Task> = serde_json::from_value(serde_json::json!([task])).expect("tasks");
        assert_eq!(known(&tasks), HashSet::from(["i1".to_owned(), "i2".to_owned()]));
    }

    #[test]
    fn a_branch_is_named_from_the_title() {
        assert_eq!(slug("Fix the Login redirect!"), "fix-the-login-redirect");
        assert_eq!(slug("  ../../etc  "), "etc");
        assert_eq!(slug("修正登入"), "work");
        assert!(slug(&"long word ".repeat(20)).len() <= SLUG_MOST);
    }

    #[test]
    fn a_thread_merges_only_where_asked_and_its_report_says_what_was_merged() {
        let worktree = recorded(Left::Kept);
        let brief = worktree.brief();
        assert!(brief.contains("By default don't merge, and leave this worktree and its branch in place"), "{brief}");
        assert!(brief.contains("unless the project's own rules or the user say otherwise"), "{brief}");
        assert!(brief.contains("never merge in the main folder, move the branch it has checked out"), "{brief}");
        assert!(brief.contains("report it as one that couldn't run"), "{brief}");
        let kept = worktree.line().to_string();
        assert!(kept.contains("unless its report says it merged them") && !kept.contains("nothing was merged"));
        assert!(worktree.wire().is_some());
        let gone = Worktree { left: Left::Gone, ..worktree };
        assert!(gone.line().to_string().contains("whose folder is gone now: commits it made are still on that branch"));
        assert!(gone.wire().is_none() && !usable(&gone), "nothing is left to go to");
    }

    #[test]
    fn work_that_follows_goes_on_in_a_worktree_only_while_it_is_there() {
        let in_use = recorded(Left::InUse);
        let dir = PathBuf::from(&in_use.path);
        // Its thread removed it: the work that follows goes on in the folder, and its report says it is gone.
        let mut held = Some(in_use.clone());
        assert!(hand_on(&mut held).is_none());
        assert_eq!(held.as_ref().map(|w| w.left), Some(Left::Gone));
        assert!(!gone_meanwhile(held.as_mut().expect("kept")), "once");
        let mut kept = Some(Worktree { left: Left::Kept, ..in_use.clone() });
        assert!(hand_on(&mut kept).is_none() && kept.is_some_and(|w| w.left == Left::Kept), "only one in use");
        std::fs::create_dir_all(&dir).expect("its folder");
        let mut there = Some(in_use.clone());
        assert_eq!(hand_on(&mut there).map(|w| w.left), Some(Left::InUse));
        assert!(there.is_none(), "handed on");
        // Only its working subfolder went: its root and changes are there, so it is handed on.
        let sub = dir.join("web").to_string_lossy().into_owned();
        let mut moved = Some(Worktree { cwd: sub, ..in_use });
        assert_eq!(hand_on(&mut moved).map(|w| w.left), Some(Left::InUse));
        std::fs::remove_dir_all(&dir).expect("cleaned up");
    }

    #[tokio::test]
    async fn a_worktree_its_thread_removed_is_gone_not_kept() {
        let Some(repo) = repo().await else { return };
        let web = repo.join("web").to_string_lossy().into_owned();
        let made = create(&web, BOT, &task(), "Merged and removed", None).await.expect("a worktree");
        crate::git::run(&repo, &["worktree", "remove", &made.path], LIMIT).await.expect("removed by its thread");
        assert_eq!(settle(None, &made).await, Left::Gone);
        let _ = std::fs::remove_dir_all(repo);
    }

    #[test]
    fn only_a_worktree_codync_made_is_ever_touched() {
        let made = recorded(Left::InUse);
        assert!(ours(&made));
        let elsewhere = Worktree { path: "/tmp/repo".into(), cwd: "/tmp/repo".into(), ..made.clone() };
        assert!(!ours(&elsewhere), "outside Codync's folder");
        let climbs = format!("{}/../../..", made.path);
        assert!(!ours(&Worktree { cwd: climbs.clone(), path: climbs, ..made.clone() }), "a path that leaves it");
        assert!(!ours(&Worktree { branch: "main".into(), ..made.clone() }), "a branch that isn't Codync's");
        assert!(!ours(&Worktree { branch: "codync/../main".into(), ..made.clone() }));
        assert!(!ours(&Worktree { cwd: "/nowhere".into(), ..made.clone() }), "a folder to work in outside it");
        let leaves = format!("{}/../../../elsewhere", made.path);
        assert!(!ours(&Worktree { cwd: leaves, ..made }), "a folder to work in that climbs out of it");
        assert!(folder("../x", BOT).is_err(), "only ids become folder names");
    }

    #[test]
    fn names_are_portable_and_cannot_escape_the_worktrees_folder() {
        for invalid in [
            "",
            "main",
            "-x/y",
            "fix/../a",
            "a/b/c",
            "fix/con",
            "aux/x",
            "a/lpt1",
            "a/b.lock",
            "a/b@{x",
            "feat/登入",
            "a/--",
            "fix/a\\b",
        ] {
            assert!(!valid_name(invalid), "{invalid}");
        }
        assert!(!valid_name(&format!("a/{}", "x".repeat(63))));
        assert!(valid_name("feat/browser-manager"));
    }

    #[tokio::test]
    async fn an_existing_namespace_branch_keeps_the_task_isolated_under_an_automatic_name() {
        let Some(repo) = repo().await else { return };
        crate::git::run(&repo, &["branch", "fix"], LIMIT).await.expect("existing branch");
        let id = task();
        let made = create(&repo.to_string_lossy(), &task(), &id, "Login", Some("fix/login")).await.expect("isolated");
        assert_eq!(made.branch, "codync/login");
        assert!(Path::new(&made.path).ends_with(id));
        assert_eq!(settle(None, &made).await, Left::Removed);
        crate::git::run(&repo, &["show-ref", "--verify", "refs/heads/fix"], LIMIT).await.expect("still there");
        std::fs::remove_dir_all(repo).ok();
    }

    #[tokio::test]
    async fn concurrent_proposals_keep_separate_checkouts_and_followers_keep_the_original() {
        let Some(repo) = repo().await else { return };
        let web = repo.join("web").to_string_lossy().into_owned();
        let (bot, a, b) = (task(), task(), task());
        let make = |id| create(&web, &bot, id, "登入", Some("fix/login"));
        let (first, second) = tokio::join!(make(&a), make(&b));
        let (first, second) = (first.expect("first"), second.expect("second"));
        assert_eq!(
            HashSet::from([first.branch.as_str(), second.branch.as_str()]),
            HashSet::from(["fix/login", "fix/login-2"])
        );
        assert!(Path::new(&first.path).ends_with(named_folder(&first.branch, &a)));
        assert!(!ours(&Worktree { branch: second.branch.clone(), ..first.clone() }));
        let mut saved = serde_json::from_value(serde_json::to_value(&first).unwrap()).unwrap();
        let inherited = hand_on(&mut saved).expect("inherited after restart");
        assert!(usable(&inherited));
        assert_eq!(settle(None, &second).await, Left::Removed);
        assert!(usable(&inherited));
        assert_eq!(settle(None, &inherited).await, Left::Removed);
        let fallback = create(&web, &bot, &task(), "登入", Some("../bad")).await.expect("automatic");
        assert_eq!(fallback.branch, "codync/work");
        assert_eq!(settle(None, &fallback).await, Left::Removed);
        std::fs::remove_dir_all(repo).ok();
    }

    #[tokio::test]
    async fn an_untouched_worktree_goes_with_its_branch_and_one_with_work_stays() {
        let Some(repo) = repo().await else { return };
        let web = repo.join("web").to_string_lossy().into_owned();

        // From a folder inside the repository: the thread works in the same place of its worktree.
        let clean = create(&web, BOT, &task(), "Fix login", None).await.expect("a worktree");
        assert_eq!(clean.branch, "codync/fix-login");
        assert_eq!(Path::new(&clean.cwd), Path::new(&clean.path).join("web"));
        assert!(Path::new(&clean.cwd).join("index.html").exists());
        // The same title again takes another branch.
        let dirty = create(&web, BOT, &task(), "Fix login", None).await.expect("a second");
        assert_eq!(dirty.branch, "codync/fix-login-2");
        let committed = create(&web, BOT, &task(), "Docs", None).await.expect("a third");

        std::fs::write(Path::new(&dirty.cwd).join("new.txt"), "x").expect("a file");
        std::fs::write(Path::new(&committed.cwd).join("index.html"), "<p>new</p>").expect("a file");
        let commit = ["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-am", "second"];
        crate::git::run(Path::new(&committed.path), &commit, LIMIT).await.expect("a commit");
        // A repository that hides untracked files from `git status` still keeps a thread's new file.
        crate::git::run(&repo, &["config", "status.showUntrackedFiles", "no"], LIMIT).await.expect("a setting");

        assert_eq!(settle(None, &clean).await, Left::Removed);
        assert!(!Path::new(&clean.path).exists());
        assert_eq!(settle(None, &dirty).await, Left::Kept, "an uncommitted file");
        assert_eq!(settle(None, &committed).await, Left::Kept, "a commit of its own");
        assert!(Path::new(&dirty.cwd).join("new.txt").exists() && Path::new(&committed.path).exists());
        assert_eq!(branches(&repo).await, "codync/docs\ncodync/fix-login-2", "the untouched one's branch went too");
        assert!(usable(&dirty) && !usable(&Worktree { left: Left::Removed, ..clean.clone() }));
        assert!(usable(&Worktree { left: Left::Settling, ..dirty.clone() }), "a reopened task takes it back");

        // A record that points elsewhere is left alone, whatever is there.
        let foreign = Worktree { path: web.clone(), cwd: web.clone(), ..clean };
        assert_eq!(settle(None, &foreign).await, Left::Kept);
        assert!(Path::new(&web).exists());

        // Once the user merged its commits, a kept one goes, as one no task knows any more (no base) does.
        let orphan = Worktree { base: String::new(), left: Left::Kept, ..committed.clone() };
        assert_eq!(settle(None, &orphan).await, Left::Kept, "not merged yet");
        crate::git::run(&repo, &["merge", "-q", "--ff-only", &committed.branch], LIMIT).await.expect("merged");
        assert_eq!(settle(None, &orphan).await, Left::Removed);
        assert_eq!(branches(&repo).await, "codync/fix-login-2", "with its branch");

        let _ = std::fs::remove_dir_all(&dirty.path);
        let _ = std::fs::remove_dir_all(repo);
    }

    #[tokio::test]
    async fn a_removal_that_stopped_halfway_is_finished() {
        let Some(repo) = repo().await else { return };
        let web = repo.join("web").to_string_lossy().into_owned();
        // Its `.git` file went: no checkout is left, only files. A program its thread left running there stops with it.
        let bare = create(&web, BOT, &task(), "Bare", None).await.expect("a worktree");
        std::fs::remove_file(Path::new(&bare.path).join(".git")).expect("deleted");
        #[cfg(unix)]
        let mut left = std::process::Command::new("sleep").arg("60").current_dir(&bare.cwd).spawn().expect("a program");
        assert_eq!(settle(None, &bare).await, Left::Removed);
        assert!(!Path::new(&bare.path).exists());
        #[cfg(unix)]
        assert!(left.try_wait().expect("its state").is_some(), "stopped before its folder went");
        // Tracked files deleted and nothing else is a task's work (`rm`), never taken for a removal cut short: it stays.
        let deleted = create(&web, BOT, &task(), "Deleted", None).await.expect("a worktree");
        std::fs::remove_file(Path::new(&deleted.cwd).join("index.html")).expect("deleted");
        assert_eq!(settle(None, &deleted).await, Left::Kept);
        // A deletion beside a change is work: it stays.
        let work = create(&web, BOT, &task(), "Work", None).await.expect("a worktree");
        std::fs::remove_file(Path::new(&work.cwd).join("index.html")).expect("deleted");
        std::fs::write(Path::new(&work.cwd).join("new.txt"), "x").expect("a file");
        assert_eq!(settle(None, &work).await, Left::Kept);
        // A deletion staged (`git rm`) is work too: no removal stages one.
        let staged = create(&web, BOT, &task(), "Staged", None).await.expect("a worktree");
        crate::git::run(Path::new(&staged.path), &["rm", "-q", "web/index.html"], LIMIT).await.expect("git rm");
        assert_eq!(settle(None, &staged).await, Left::Kept);
        assert_eq!(
            branches(&repo).await,
            "codync/bare\ncodync/deleted\ncodync/staged\ncodync/work",
            "the kept ones' branches stay"
        );
        let _ = std::fs::remove_dir_all(&deleted.path);
        let _ = std::fs::remove_dir_all(&work.path);
        let _ = std::fs::remove_dir_all(&staged.path);
        let _ = std::fs::remove_dir_all(repo);
    }

    /// A thread's worktree with another one inside it, `.claude/worktrees/inner` on branch `inner`, where projects and
    /// Claude Code put theirs: ignored, so the outer one's status shows nothing of it.
    async fn with_one_inside(repo: &Path, bot: &str, title: &str) -> (Worktree, PathBuf) {
        std::fs::write(repo.join(".git/info/exclude"), ".claude/worktrees/\n").expect("ignored");
        let outer = create(&repo.to_string_lossy(), bot, &task(), title, None).await.expect("a worktree");
        let inner = Path::new(&outer.path).join(".claude/worktrees/inner");
        let add = ["worktree", "add", "-q", "-b", "inner", ".claude/worktrees/inner"];
        crate::git::run(Path::new(&outer.path), &add, LIMIT).await.expect("one inside it");
        (outer, inner)
    }

    const COMMIT_ALL: [&str; 8] = ["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-am", "inner"];

    #[tokio::test]
    async fn a_worktree_stays_while_one_inside_it_has_work_that_is_not_committed_and_goes_once_it_is() {
        let Some(repo) = repo().await else { return };
        let (outer, inner) = with_one_inside(&repo, BOT, "Holds a change").await;
        std::fs::write(inner.join("web/index.html"), "<p>new</p>").expect("a change");
        assert_eq!(settle(None, &outer).await, Left::Kept, "a changed file inside");
        assert_eq!(std::fs::read_to_string(inner.join("web/index.html")).expect("still there"), "<p>new</p>");

        // Saved on its branch, which the repository keeps: the next look takes both folders.
        crate::git::run(&inner, &COMMIT_ALL, LIMIT).await.expect("a commit");
        std::fs::write(inner.join("new_test.rs"), "x").expect("a new file");
        assert_eq!(settle(None, &outer).await, Left::Kept, "a file git doesn't track yet");
        crate::git::run(&inner, &["add", "."], LIMIT).await.expect("staged");
        assert_eq!(settle(None, &outer).await, Left::Kept, "a staged file");
        crate::git::run(&inner, &COMMIT_ALL, LIMIT).await.expect("a commit");
        assert_eq!(settle(None, &outer).await, Left::Removed, "nothing would be lost any more");
        assert!(!Path::new(&outer.path).exists());
        let kept = crate::git::run(&repo, &["show", "inner:new_test.rs"], LIMIT).await;
        assert_eq!(kept.expect("its branch keeps its commits"), "x");
        let _ = std::fs::remove_dir_all(repo);
    }

    #[tokio::test]
    async fn an_untouched_worktree_goes_with_a_clean_one_inside_it() {
        let Some(repo) = repo().await else { return };
        let (outer, _) = with_one_inside(&repo, BOT, "Clean inside").await;
        // One of the same repository elsewhere, with changes: not this folder's.
        let beside = create(&repo.to_string_lossy(), BOT, &task(), "Beside", None).await.expect("a worktree");
        std::fs::write(Path::new(&beside.path).join("new.txt"), "x").expect("a file");
        assert_eq!(settle(None, &outer).await, Left::Removed);
        assert!(!Path::new(&outer.path).exists() && Path::new(&beside.path).exists());
        let listed = crate::git::run(&repo, &["worktree", "list", "--porcelain"], LIMIT).await.expect("the list");
        assert!(!listed.contains(".claude/worktrees/inner"), "git's record of the one inside went too: {listed}");
        let _ = std::fs::remove_dir_all(&beside.path);
        let _ = std::fs::remove_dir_all(repo);
    }

    #[tokio::test]
    async fn a_worktree_stays_while_one_inside_it_has_commits_on_no_branch() {
        let Some(repo) = repo().await else { return };
        let (outer, inner) = with_one_inside(&repo, BOT, "Detached inside").await;
        crate::git::run(&inner, &["checkout", "-q", "--detach"], LIMIT).await.expect("detached");
        std::fs::write(inner.join("web/index.html"), "<p>new</p>").expect("a change");
        crate::git::run(&inner, &COMMIT_ALL, LIMIT).await.expect("a commit on no branch");
        assert_eq!(settle(None, &outer).await, Left::Kept);
        assert!(inner.exists());
        crate::git::run(&inner, &["branch", "saved"], LIMIT).await.expect("a branch");
        assert_eq!(settle(None, &outer).await, Left::Removed, "a branch holds them now");
        let _ = std::fs::remove_dir_all(repo);
    }

    #[tokio::test]
    async fn a_worktree_stays_while_one_inside_it_cannot_be_read_or_is_locked() {
        let Some(repo) = repo().await else { return };
        let (outer, inner) = with_one_inside(&repo, BOT, "Unread inside").await;
        let link = std::fs::read_to_string(inner.join(".git")).expect("its .git file");
        std::fs::write(inner.join(".git"), "gitdir: /nowhere").expect("broken");
        assert_eq!(settle(None, &outer).await, Left::Kept, "git can't say what is in it");
        assert!(inner.join("web/index.html").exists());
        std::fs::write(inner.join(".git"), link).expect("mended");

        // `git worktree lock`: what Claude Code does with one an agent of its own works in.
        let path = inner.to_string_lossy().into_owned();
        crate::git::run(&repo, &["worktree", "lock", &path], LIMIT).await.expect("locked");
        assert_eq!(settle(None, &outer).await, Left::Kept, "locked");
        assert!(inner.exists());
        crate::git::run(&repo, &["worktree", "unlock", &path], LIMIT).await.expect("unlocked");
        assert_eq!(settle(None, &outer).await, Left::Removed);
        let _ = std::fs::remove_dir_all(repo);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_worktree_stays_while_an_agent_works_in_one_inside_it() {
        use std::os::unix::process::CommandExt as _;
        let Some(repo) = repo().await else { return };
        let (outer, inner) = with_one_inside(&repo, BOT, "Agent inside").await;
        let start = |name: &str| {
            std::process::Command::new("sleep").arg0(name).arg("60").current_dir(&inner).spawn().expect("a program")
        };
        let mut agent = start("claude");
        assert_eq!(settle(None, &outer).await, Left::Kept);
        assert!(inner.exists() && agent.try_wait().expect("its state").is_none(), "neither is touched");
        agent.kill().and_then(|()| agent.wait()).expect("the agent ended");
        // Any other program left running there stops with the folder, as one in the outer worktree does.
        let mut server = start("server");
        assert_eq!(settle(None, &outer).await, Left::Removed);
        assert!(!inner.exists() && server.try_wait().expect("its state").is_some());
        let _ = std::fs::remove_dir_all(repo);
    }

    #[tokio::test]
    async fn what_a_removal_cut_short_left_stays_while_a_worktree_inside_it_has_work() {
        let Some(repo) = repo().await else { return };
        // A bot of its own: the other tests' worktrees are in other folders.
        let bot = task();
        let (outer, inner) = with_one_inside(&repo, &bot, "Cut short").await;
        std::fs::write(inner.join("new_test.rs"), "x").expect("a new file");
        std::fs::remove_file(Path::new(&outer.path).join(".git")).expect("no checkout any more");
        assert_eq!(settle(None, &outer).await, Left::Kept);
        assert!(!usable(&outer), "nothing starts in it: it is no checkout");
        let hub = crate::chat::calls::context::tests::hub();
        let tidy = async || tidy_orphans(&hub, &root().join(&bot), &HashSet::new()).await;
        assert_eq!(tidy().await, 0, "at host start neither");
        assert!(inner.join("new_test.rs").exists());
        std::fs::remove_file(inner.join("new_test.rs")).expect("not wanted");
        assert_eq!(tidy().await, 1, "nothing would be lost any more");
        assert!(!Path::new(&outer.path).exists());
        let _ = std::fs::remove_dir_all(root().join(&bot));
        let _ = std::fs::remove_dir_all(repo);
    }

    /// The folder is there, and kept for good reason, but its thread would work outside any checkout, in a folder that
    /// goes once the worktree inside it is saved.
    #[tokio::test]
    async fn a_thread_written_to_works_in_its_tasks_folder_once_its_worktree_is_no_checkout_any_more() {
        let Some(repo) = repo().await else { return };
        let mut done = finished(&repo).await;
        let (outer, before) = (PathBuf::from(&done.claimed.path), done.thread.clone());
        let add = ["worktree", "add", "-q", "-b", "inner", ".claude/worktrees/inner"];
        crate::git::run(&outer, &add, LIMIT).await.expect("one inside it");
        let unsaved = outer.join(".claude/worktrees/inner/new_test.rs");
        std::fs::write(&unsaved, "x").expect("a new file");
        std::fs::remove_file(outer.join(".git")).expect("no checkout any more");
        let left = settle(None, &done.claimed).await;
        assert_eq!(left, Left::Kept, "the one inside holds it");
        super::super::tasks::change(&done.hub, &done.owner.id, |all| {
            all[0].worktree.as_mut().expect("its worktree").left = left;
            Ok(())
        })
        .expect("noted");

        done.reopen();
        assert_eq!(done.thread.cwd, done.owner.cwd, "it works in its task's folder");
        assert!(super::super::leaves_worktree(&done.hub, &before), "an actor from before moves too");
        assert!(unsaved.exists(), "what is inside stays");
        let _ = std::fs::remove_dir_all(outer);
        let _ = std::fs::remove_dir_all(repo);
    }

    #[tokio::test]
    async fn an_untouched_worktree_git_wont_remove_stays_and_is_counted_apart() {
        let Some(repo) = repo().await else { return };
        let made = create(&repo.to_string_lossy(), BOT, &task(), "Locked", None).await.expect("a worktree");
        crate::git::run(&repo, &["worktree", "lock", &made.path], LIMIT).await.expect("locked");
        let error = remove_if_done(None, &made, || true).await.expect_err("git refuses a locked worktree");
        assert_eq!(error.downcast_ref::<NotRemoved>(), Some(&NotRemoved::Locked), "worktree_remove_failed: {error:#}");
        assert_eq!(settle(None, &made).await, Left::Kept);
        let foreign = Worktree { path: repo.to_string_lossy().into_owned(), ..made.clone() };
        let error = remove_if_done(None, &foreign, || true).await.expect_err("not Codync's");
        assert!(error.downcast_ref::<NotRemoved>().is_none(), "one it never meant to remove isn't counted");

        crate::git::run(&repo, &["worktree", "remove", "--force", "--force", &made.path], LIMIT).await.expect("gone");
        let _ = std::fs::remove_dir_all(repo);
    }

    #[tokio::test]
    async fn at_host_start_a_worktree_no_task_knows_goes_only_once_merged() {
        let Some(repo) = repo().await else { return };
        let web = repo.join("web").to_string_lossy().into_owned();
        // A bot of its own: the other tests' worktrees are in other folders.
        let (bot, known) = (task(), task());
        // Untouched, so it would go too if it weren't a task's.
        let working = create(&web, &bot, &known, "Working", None).await.expect("a worktree");
        let commit = ["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-am", "work"];
        let mut orphans = Vec::new();
        for title in ["Merged", "Not merged"] {
            let orphan = create(&web, &bot, &task(), title, None).await.expect("a worktree");
            std::fs::write(Path::new(&orphan.cwd).join("index.html"), title).expect("a change");
            crate::git::run(Path::new(&orphan.path), &commit, LIMIT).await.expect("a commit");
            orphans.push(orphan);
        }
        crate::git::run(&repo, &["merge", "-q", "--ff-only", &orphans[0].branch], LIMIT).await.expect("merged");
        // What a removal cut short left: no `.git` any more, so it goes whatever its commits.
        let cut = create(&web, &bot, &task(), "Cut short", None).await.expect("a worktree");
        std::fs::remove_file(Path::new(&cut.path).join(".git")).expect("deleted");

        let hub = crate::chat::calls::context::tests::hub();
        let servers = &hub.dev_servers;
        for (id, worktree) in [("merged", &orphans[0]), ("kept", &orphans[1])] {
            servers.add_stopped(&hub.store, id, &worktree.cwd);
        }
        assert_eq!(tidy_orphans(&hub, &root().join(&bot), &HashSet::from([known])).await, 2);
        let there = |w: &Worktree| Path::new(&w.path).exists();
        assert!(!there(&orphans[0]) && there(&orphans[1]) && there(&working) && !there(&cut));
        assert!(!servers.knows(&hub.store, "merged") && servers.knows(&hub.store, "kept"), "its dev servers with it");
        // The cut short one's branch keeps its commits.
        assert_eq!(branches(&repo).await, "codync/cut-short\ncodync/not-merged\ncodync/working");

        let _ = std::fs::remove_dir_all(root().join(&bot));
        let _ = std::fs::remove_dir_all(repo);
    }

    #[tokio::test]
    async fn a_folder_git_does_not_track_gets_no_worktree_and_leaves_none_behind() {
        let Some(repo) = repo().await else { return };
        std::fs::create_dir_all(repo.join("notes")).expect("a folder");
        let notes = repo.join("notes").to_string_lossy().into_owned();
        let id = task();
        assert!(create(&notes, BOT, &id, "Notes", None).await.is_err());
        assert!(!folder(BOT, &id).expect("a folder").exists(), "the checkout it made is taken back");
        assert_eq!(branches(&repo).await, "", "and so is its branch");
        let _ = std::fs::remove_dir_all(repo);
    }

    /// Both checkouts are what a commit and the thread's bot made them, so neither is read or written through a link.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_new_worktree_gets_a_link_as_a_link_and_nothing_lands_outside_it() {
        use crate::chat::work::fill;
        use std::os::unix::fs::symlink;
        let Some(repo) = repo().await else { return };
        let outside = std::env::temp_dir().join(format!("codync-outside-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&outside).expect("a folder");
        std::fs::write(outside.join("shared.env"), "KEY=1").expect("a file");
        std::fs::write(repo.join(".gitignore"), ".env\nsecret/*\nout/*\n").expect("a file");
        // Committed as a link out of the repository, a folder in the main checkout since.
        symlink(&outside, repo.join("out")).expect("linked");
        let commit = ["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "ignores"];
        for args in [&["add", "."][..], &commit] {
            crate::git::run(&repo, args, LIMIT).await.expect("git");
        }
        std::fs::remove_file(repo.join("out")).expect("unlinked");
        for dir in ["out", "secret"] {
            std::fs::create_dir_all(repo.join(dir)).expect("a folder");
            std::fs::write(repo.join(dir).join("key"), "k").expect("a file");
        }
        symlink(outside.join("shared.env"), repo.join(".env")).expect("linked");
        symlink("key", repo.join("secret/same")).expect("linked");
        symlink(&outside, repo.join("secret/far")).expect("linked");

        let made = create(&repo.to_string_lossy(), BOT, &task(), "Fill", None).await.expect("a worktree");
        let new = Path::new(&made.path);
        // A folder on the way that became a link since `included` looked.
        symlink(&outside, repo.join("away")).expect("linked");
        let copies = [".env", "secret", "out/key", "away/shared.env"].map(PathBuf::from);
        let failed = fill::place(&repo, new, &copies, &[], &repo.join(".git/info/exclude"));
        assert_eq!(failed.len(), 2, "only what would leave either checkout: {failed:?}");
        assert!(!outside.join("key").exists() && !new.join("away/shared.env").exists());
        let link = |path: &str| std::fs::read_link(new.join(path)).expect("still a link");
        assert_eq!(link(".env"), outside.join("shared.env"));
        assert_eq!(std::fs::read_to_string(new.join(".env")).expect("through the link"), "KEY=1");
        assert_eq!(link("secret/same"), PathBuf::from("key"), "one within what is copied stays in the copy");
        assert_eq!(link("secret/far"), outside);
        assert_eq!(std::fs::read_to_string(new.join("secret/key")).expect("copied"), "k");
        let _ = (std::fs::remove_dir_all(repo), std::fs::remove_dir_all(outside));
    }

    #[tokio::test]
    async fn a_new_worktree_gets_the_ignored_files_listed_and_links_to_shared_folders_and_still_goes_untouched() {
        use crate::chat::work::fill;
        let Some(repo) = repo().await else { return };
        let write = |path: &str, text: &str| {
            let path = repo.join(path);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
            std::fs::write(path, text).expect("a file");
        };
        write(".gitignore", ".env\nsecret/\nnode_modules/\n");
        let list = ".env\n# a comment\nsecret\nmissing.txt\nweb/index.html\nnotes.txt\n../escape\n/etc/hosts\n";
        write(".worktreeinclude", list);
        let commit = ["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "ignores"];
        for args in [&["add", "."][..], &commit] {
            crate::git::run(&repo, args, LIMIT).await.expect("git");
        }
        write(".env", "KEY=1");
        write("secret/key", "k");
        write("notes.txt", "not ignored");
        write("node_modules/pkg/index.js", "module.exports = 1");

        let copies = fill::included(&repo).await;
        assert_eq!(copies, [PathBuf::from(".env"), PathBuf::from("secret")], "only what is there and ignored");
        let project = repo.to_string_lossy().into_owned();
        let shared = std::collections::BTreeMap::from([(project.clone(), vec!["node_modules".to_owned()])]);
        let mut links = fill::shared_in(&repo, &shared);
        assert_eq!(links, [PathBuf::from("node_modules")]);
        // A link on Windows needs Developer Mode, which a test machine may lack.
        if cfg!(windows) {
            links.clear();
        }
        let made = create(&project, BOT, &task(), "Fill", None).await.expect("a worktree");
        let new = Path::new(&made.path);
        let exclude = fill::exclude_file(new).await.expect("its exclude file");
        // One file, whichever checkout asks: git names it relative in the main one, absolute in a worktree.
        // Compared resolved: Windows temp folders have a short and a long spelling.
        let resolved = |path: &Path| std::fs::canonicalize(path).expect("an existing file");
        assert_eq!(resolved(&exclude), resolved(&repo.join(".git/info/exclude")));
        assert_eq!(resolved(&fill::exclude_file(&repo).await.expect("the main checkout's")), resolved(&exclude));
        assert!(fill::place(&repo, new, &copies, &links, &exclude).is_empty());
        assert_eq!(std::fs::read_to_string(new.join(".env")).expect("copied"), "KEY=1");
        assert!(new.join("secret/key").exists() && !new.join("notes.txt").exists());
        let linked = new.join("node_modules");
        if cfg!(unix) {
            assert!(linked.symlink_metadata().expect("a link").file_type().is_symlink());
            assert!(linked.join("pkg/index.js").exists(), "the main checkout's, through the link");
        }
        // `node_modules/` matches no link: git still passes over it, so a thread can't commit it.
        let status = crate::git::run(new, &["status", "--porcelain", "--untracked-files=all"], LIMIT).await;
        assert_eq!(status.expect("a status"), "");

        // Nothing done in it: it goes, with its link, and the main checkout keeps its folder.
        assert_eq!(settle(None, &made).await, Left::Removed);
        assert!(!new.exists() && repo.join("node_modules/pkg/index.js").exists());
        let _ = std::fs::remove_dir_all(repo);
    }

    #[tokio::test]
    async fn a_folder_outside_a_repository_gets_no_worktree() {
        if crate::git::program().await.is_none() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("codync-plain-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let plain = dir.to_string_lossy().into_owned();
        assert!(!in_repo(&plain));
        assert!(create(&plain, BOT, &task(), "x", None).await.is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A finished task whose untouched worktree is being looked over: its bot, and its thread's row.
    struct Finished {
        hub: Arc<Hub>,
        owner: BotConfig,
        thread: BotConfig,
        task: String,
        claimed: Worktree,
    }

    async fn finished(repo: &Path) -> Finished {
        use crate::chat::calls::context::tests::{bot, hub};
        let web = repo.join("web").to_string_lossy().into_owned();
        let (bot_id, task_id) = (task(), task());
        let made = create(&web, &bot_id, &task_id, "Settling", None).await.expect("a worktree");
        let hub = hub();
        let owner = bot(&bot_id, "Mika", &web);
        let thread = BotConfig { thread_of: Some(bot_id.clone()), ..bot("thread-1", "Mika", &made.cwd) };
        hub.store.save_bot(&owner).expect("owner saved");
        hub.store.save_bot(&thread).expect("thread saved");
        let done: Task = serde_json::from_value(serde_json::json!({
            "id": task_id, "title": "Settling", "brief": "x", "status": "done", "order": 1,
            "createdAt": 0, "endedAt": 10, "result": "All green.", "thread": "thread-1", "worktree": made,
        }))
        .expect("a task");
        let claimed = super::super::tasks::change(&hub, &bot_id, |all| {
            *all = vec![done];
            Ok(claim(all, &task_id).expect("claimed"))
        })
        .expect("saved");
        assert_eq!(claimed.left, Left::Settling);
        Finished { hub, owner, thread, task: task_id, claimed }
    }

    impl Finished {
        /// A message to its thread reopens the task (`thread::send`).
        fn reopen(&mut self) {
            super::super::tasks::change(&self.hub, &self.owner.id, |all| {
                super::super::thread::reopen(&self.hub, &self.owner, &mut all[0], &mut self.thread)
            })
            .expect("reopened");
        }

        fn left(&self) -> Option<Left> {
            super::super::tasks::load(&self.hub.store, &self.owner.id)[0].worktree.as_ref().map(|w| w.left)
        }

        /// A side session of its thread, in its conversation with its bot. Its actor runs, and does nothing by itself.
        fn side(&self) -> BotConfig {
            use crate::chat::team::conversation::{Side, between};
            // Nothing takes up what is put on a page.
            self.hub.rounds.hold();
            let talk = between(&self.hub, &self.thread, Side::Bot(&self.owner)).expect("their conversation");
            let id = crate::chat::group::chats::id(&talk.id, &self.thread.id);
            self.hub.list_ended_actor(&id);
            BotConfig { id, ..self.thread.clone() }
        }

        /// A turn of `side` runs from now on.
        fn works(&self, side: &BotConfig) {
            use crate::hub::BotStatus;
            self.hub.set_runtime(&side.id, |rt| (rt.status, rt.started_at) = (BotStatus::Working, Some(20)));
        }

        /// The look at the claimed worktree, to its end.
        async fn looked_over(&self) {
            let (done_tx, done_rx) = tokio::sync::oneshot::channel();
            settle_then(&self.hub, &self.owner.id, &self.task, self.claimed.clone(), None, move |_| {
                let _ = done_tx.send(());
            });
            done_rx.await.expect("settle_then finished");
        }
    }

    /// Reopening a finished task while its untouched worktree is being looked over (`Settling`) must not let the
    /// background `settle_then` delete that folder out from under the reopened thread.
    #[tokio::test]
    async fn a_reopened_task_keeps_its_settling_worktree_from_being_removed() {
        let Some(repo) = repo().await else { return };
        let mut done = finished(&repo).await;
        done.reopen();
        assert_eq!(done.thread.cwd, done.claimed.cwd, "reopen kept the worktree");

        // Now `settle_then`, which already claimed the worktree before reopen, finishes looking it over.
        done.looked_over().await;

        assert!(Path::new(&done.thread.cwd).is_dir(), "deleted out from under it: {}", done.thread.cwd);
        assert_eq!(done.left(), Some(Left::InUse));
        let _ = crate::git::run(&repo, &["worktree", "remove", "--force", &done.claimed.path], LIMIT).await;
        let _ = std::fs::remove_dir_all(&done.claimed.path);
        let _ = std::fs::remove_dir_all(repo);
    }

    /// Its thread's work is over, and a side session still answers in the worktree, which nothing was changed in: that
    /// stays until the side session is done, however often it is looked over meanwhile, and goes then.
    #[tokio::test]
    async fn a_worktree_stays_while_a_side_session_of_its_thread_answers_there() {
        use super::super::{Outcome, dispatch, finished as turn_over};
        let Some(repo) = repo().await else { return };
        let done = finished(&repo).await;
        let (hub, bot, path) = (&done.hub, &done.owner.id, Path::new(&done.claimed.path));
        let side = done.side();
        done.works(&side);

        done.looked_over().await;
        assert_eq!((done.left(), path.is_dir()), (Some(Left::InUse), true));
        dispatch(hub, bot);
        assert_eq!(done.left(), Some(Left::InUse), "nor does the dispatcher's next pass take it");

        hub.mark_turn_ended(&side.id);
        assert!(!turn_over(hub, &side, Outcome::Done(Some("All green.".into()))));
        let gone = async {
            while done.left() != Some(Left::Removed) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(LIMIT, gone).await.expect("it is looked over once the answer is given");
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(repo);
    }

    /// The look finds nothing in the worktree, and a side session comes, writes a file and is done before the folder is
    /// removed.
    #[tokio::test]
    async fn what_a_side_session_wrote_while_its_worktree_was_looked_over_stays() {
        let Some(repo) = repo().await else { return };
        let done = finished(&repo).await;
        let notes = Path::new(&done.claimed.cwd).join("notes.txt");
        let left = settle_with(None, &done.claimed, || {
            std::fs::write(&notes, "x").expect("a file");
            claim_removal(&done.hub, &done.owner.id, &done.task)
        })
        .await;
        assert_eq!((left, notes.exists()), (Left::Kept, true));
        let _ = crate::git::run(&repo, &["worktree", "remove", "--force", &done.claimed.path], LIMIT).await;
        let _ = std::fs::remove_dir_all(repo);
    }

    /// The host starts while a side session's agent, which ran on through the restart, still works in the worktree, and
    /// that session's actor has yet to take the agent over: nothing says so far that somebody works there.
    #[tokio::test]
    async fn a_worktree_is_looked_over_once_the_agents_that_ran_on_there_are_taken_over() {
        let Some(repo) = repo().await else { return };
        let done = finished(&repo).await;
        let (hub, side) = (&done.hub, done.side());
        hub.adoptions.leave_side(&side.id);
        let look = done.looked_over();
        tokio::pin!(look);
        let waits = async {
            while !hub.adoptions.sides_awaited() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        tokio::select! {
            () = &mut look => panic!("it was looked over before: {:?}", done.left()),
            () = waits => {}
        }
        done.works(&side);
        hub.adoptions.side_settled(&side.id);
        look.await;
        assert_eq!((done.left(), Path::new(&done.claimed.path).is_dir()), (Some(Left::InUse), true));
        let _ = crate::git::run(&repo, &["worktree", "remove", "--force", &done.claimed.path], LIMIT).await;
        let _ = std::fs::remove_dir_all(repo);
    }

    /// Reopened once its worktree is claimed for removal, with the folder still on disk: its thread must not start
    /// there, since the folder goes a moment later.
    #[tokio::test]
    async fn a_task_reopened_while_its_worktree_is_being_removed_works_in_its_folder() {
        let Some(repo) = repo().await else { return };
        let mut done = finished(&repo).await;
        let (hub, bot, task) = (done.hub.clone(), done.owner.id.clone(), done.task.clone());
        let (claimed, before) = (done.claimed.clone(), done.thread.clone());
        let removed = settle_with(None, &claimed, || {
            assert!(claim_removal(&hub, &bot, &task), "nothing took it back");
            assert!(Path::new(&claimed.cwd).is_dir(), "its folder is still there");
            // Tried again instead, it would wait: its old folder is in the way of a new worktree.
            let again = Task { status: Status::Waiting, ..super::super::tasks::load(&hub.store, &bot).remove(0) };
            assert!(super::super::dispatch::held(&hub, &again), "work tried again waits for the removal");
            done.reopen();
            true
        })
        .await;
        assert_eq!(removed, Left::Removed);
        assert!(!Path::new(&claimed.path).exists());
        assert_eq!(done.thread.cwd, done.owner.cwd, "it works in its task's folder");
        let row = hub.store.bot("thread-1").expect("read").expect("its row").config;
        assert_eq!(row.cwd, done.owner.cwd, "saved, so its actor and a restart go there too");
        // An actor still running from before moves too, whether or not the folder went yet.
        assert!(super::super::leaves_worktree(&hub, &before));
        assert!(!super::super::leaves_worktree(&hub, &done.thread));
        let _ = std::fs::remove_dir_all(repo);
    }
}
