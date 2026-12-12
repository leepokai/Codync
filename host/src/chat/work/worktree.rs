//! A git worktree for a thread, by its bot's worktree mode (`BotConfig::worktree_mode`, [`beside`]): one that starts
//! while another thread of its bot works in the same checkout, or every one, so they and the user don't write over
//! each other: `~/.codync/worktrees/<bot>/<task>`, on a branch `codync/<title>` from the folder's HEAD. When its task
//! is over, a worktree with no changes and no commits of its own goes, with its branch; anything else stays, and the
//! task's report says where, until the user has merged its commits (looked at again at each host start and in the
//! hourly look at a box) or its folder is gone. Codync never merges, rebases or resets, and forces nothing that held
//! work (only a worktree it made a moment ago and can't use is taken back): work on a branch is the user's to take.

use super::tasks::{Status, Task};
use crate::LockExt;
use crate::hub::Hub;
use crate::prompt::NoteKind;
use crate::store::{BotConfig, WorktreeMode, now_ms};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// How long one git command may take.
const LIMIT: Duration = Duration::from_mins(1);
/// Every branch Codync makes starts with this, and it deletes no other.
const BRANCH_PREFIX: &str = "codync/";
const SLUG_MOST: usize = 40;
/// A kept worktree's cargo build output stays this long after its task ends: same-day follow-ups still build warm,
/// while a branch kept for review stops holding tens of GB of reproducible artifacts.
const BUILD_OUTPUT_KEEP_MS: i64 = 24 * 60 * 60 * 1000;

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
    /// Its thread still works in it, or work that follows will.
    #[default]
    InUse,
    /// Its task is over and it is being looked over (`settle_then`): work tried again waits until that says kept or
    /// removed; a message to the task's thread takes it back (`InUse`). A host that stopped meanwhile looks it over
    /// again when it starts (`recheck`).
    Settling,
    /// It has changes, or commits of its own the user hasn't merged: it stays, with its branch.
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
        !matches!(self, Self::Removed | Self::Gone)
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
}

impl Worktree {
    /// The commit it started from.
    pub(super) fn base(&self) -> &str {
        &self.base
    }

    /// `work[].worktree`, while there is one to go to.
    pub fn wire(&self) -> Option<serde_json::Value> {
        self.left.there().then(|| serde_json::json!({"branch": self.branch, "path": self.path}))
    }

    /// What its task's report says of it, for the bot to tell the user: a `<codync_note kind="worktree">`.
    pub fn line(&self) -> crate::prompt::Element {
        let Self { branch, path, .. } = self;
        let said = match self.left {
            Left::Removed => "It worked in a git worktree of its own, which had no changes and no commits your \
                              folder doesn't have, and was removed with its branch."
                .to_owned(),
            Left::Gone => format!(
                "It worked in a git worktree of its own on branch {branch}, whose folder is gone now: commits it made \
                 are still on that branch unless it was deleted, and its report says what, if anything, was merged."
            ),
            Left::Kept | Left::Settling => format!(
                "It worked in a git worktree of its own, away from the user's checkout: branch {branch}, in {path}, \
                 started from the project's last commit (without the user's uncommitted changes). Its changes are \
                 there, not in the project folder, unless its report says it merged them as the project's own rules \
                 ask: tell the user the branch, and merge it when they ask."
            ),
            Left::InUse => format!(
                "It worked in a git worktree of its own: branch {branch}, in {path}, started from the project's last \
                 commit (without the user's uncommitted changes). The work that follows it goes on there."
            ),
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

/// Only ids the host issued become folder names.
fn folder(bot: &str, task: &str) -> Result<PathBuf> {
    for id in [bot, task] {
        uuid::Uuid::parse_str(id).context("not an id Codync issued")?;
    }
    Ok(root().join(bot).join(task))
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
    inside && named && Path::new(&worktree.cwd).strip_prefix(path).is_ok_and(plain)
}

/// The worktrees whose cargo build output is being emptied in this host process. The set is in memory because it
/// only has to exclude work that starts while that cleanup runs: a host restart ends the cleanup too, and the next
/// one scans again.
fn cargo_cleanups() -> &'static Mutex<HashSet<PathBuf>> {
    static CLEANUPS: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    CLEANUPS.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Whether `path` is in a worktree whose cargo build output is being emptied right now.
pub(crate) fn cargo_cleanup_in(path: &str) -> bool {
    let path = Path::new(path);
    cargo_cleanups().locked().iter().any(|root| path.starts_with(root))
}

/// Holds a worktree's cargo cleanup until the scan and moves are over, however they end.
struct CargoCleanup(PathBuf);

impl Drop for CargoCleanup {
    fn drop(&mut self) {
        cargo_cleanups().locked().remove(&self.0);
    }
}

/// A test holds a worktree's cleanup marker without running the cleanup.
#[cfg(test)]
pub(crate) fn begin_cargo_cleanup_for_test(dir: &Path) -> Option<impl Drop> {
    begin_cargo_cleanup(dir)
}

/// Takes `dir` for cargo cleanup, unless another cleanup of it already runs.
fn begin_cargo_cleanup(dir: &Path) -> Option<CargoCleanup> {
    // The guard must end before the cleanup marker is returned: chaining this keeps the mutex locked into the caller.
    let taken = { cargo_cleanups().locked().insert(dir.to_owned()) };
    taken.then_some(CargoCleanup(dir.to_owned()))
}

/// Whether `worktree` is still there to work in (one being looked over too: `dispatch` holds work back until that
/// is done). Cargo cleanup doesn't make it unusable: using it again stops the cleanup before the next target moves.
pub fn usable(worktree: &Worktree) -> bool {
    worktree.left.there() && ours(worktree) && Path::new(&worktree.cwd).is_dir()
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

/// Makes a worktree of the repository `workspace` is in, for `task` of `bot`, from the workspace's HEAD.
pub async fn create(workspace: &str, bot: &str, task: &str, title: &str) -> Result<Worktree> {
    let workspace = Path::new(workspace);
    let base = crate::git::run(workspace, &["rev-parse", "--verify", "HEAD"], LIMIT).await?;
    // The workspace's own place in the repository (`apps/web/`), empty at its top.
    let within = crate::git::run(workspace, &["rev-parse", "--show-prefix"], LIMIT).await?;
    let dir = folder(bot, task)?;
    ensure!(!dir.exists(), "a worktree is already at {}", dir.display());
    let parent = dir.parent().context("a worktree's folder is inside Codync's")?.to_owned();
    tokio::fs::create_dir_all(&parent).await.context("creating the worktrees folder")?;
    let name = slug(title);
    let mut branch = format!("{BRANCH_PREFIX}{name}");
    for n in 2..=20 {
        let taken = ["show-ref", "--verify", "--quiet", &format!("refs/heads/{branch}")];
        if crate::git::run(workspace, &taken, LIMIT).await.is_err() {
            break;
        }
        branch = format!("{BRANCH_PREFIX}{name}-{n}");
    }
    let path = dir.to_string_lossy().into_owned();
    let made = async {
        crate::git::run(workspace, &["worktree", "add", "-b", &branch, &path, &base], LIMIT).await?;
        let cwd = dir.join(within.trim_end_matches('/'));
        // A folder git doesn't track (ignored, or never added) isn't in the checkout: the thread would work at the
        // repository's top, without the bot's files.
        ensure!(cwd.is_dir(), "the bot's folder isn't in the repository's checkout");
        let cwd = cwd.to_string_lossy().into_owned();
        let made = Worktree { branch: branch.clone(), path: path.clone(), cwd, base, left: Left::InUse };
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
/// they are merged into the repository's own checkout; anything else stays. One Codync didn't make, or can't read, is
/// never touched. One that should go and can't is counted (`hub`, `worktree_remove_failed` with its reason), again at
/// each later look while it stays (the hourly sweep, host start).
pub async fn settle(hub: Option<&Hub>, worktree: &Worktree) -> Left {
    match remove_if_done(hub, worktree).await {
        Ok(left) => left,
        Err(error) => {
            tracing::warn!(path = worktree.path, error = format!("{error:#}"), "left a thread's worktree as it is");
            if let Some((hub, failed)) = hub.zip(error.downcast_ref::<NotRemoved>()) {
                let properties =
                    serde_json::json!({"reason": failed.reason()}).as_object().cloned().unwrap_or_default();
                crate::analytics::capture(hub, crate::analytics::Event::WorktreeRemoveFailed, properties);
            }
            Left::Kept
        }
    }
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

async fn remove_if_done(hub: Option<&Hub>, worktree: &Worktree) -> Result<Left> {
    ensure!(ours(worktree), "not a worktree Codync made");
    let dir = Path::new(&worktree.path);
    // Removed by its thread or the user: nothing is left here to keep. Git prunes its record of it by itself.
    match tokio::fs::metadata(dir).await {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Left::Gone),
        Err(e) => return Err(e).context("can't tell whether its folder is there"),
        Ok(meta) => ensure!(meta.is_dir(), "it isn't a folder"),
    }
    if finish_cut_short(hub, dir).await? {
        return Ok(Left::Removed);
    }
    let git = |args: &'static [&'static str]| crate::git::run(dir, args, LIMIT);
    // Untracked files count whatever the user's `status.showUntrackedFiles` says, which git's own check on
    // removal follows: this one is what keeps a thread's new files. The shared folders Codync linked in git passes over.
    let status = git(&["status", "--porcelain", "--untracked-files=all"]).await?;
    let on = git(&["rev-parse", "--abbrev-ref", "HEAD"]).await?;
    // On another branch: it did something there.
    if !status.is_empty() || on != worktree.branch {
        return Ok(Left::Kept);
    }
    let tip = git(&["rev-parse", "HEAD"]).await?;
    // From the repository itself: a worktree can't remove the folder it is run in.
    let repo = crate::git::rev_parse_path(dir, &["--git-common-dir"], LIMIT).await?;
    // Commits of its own stay until the repository's own checkout has them (the user merged them).
    if tip != worktree.base
        && crate::git::run(&repo, &["merge-base", "--is-ancestor", &tip, "HEAD"], LIMIT).await.is_err()
    {
        return Ok(Left::Kept);
    }
    let admin = crate::git::rev_parse_path(dir, &["--git-dir"], LIMIT).await?;
    ensure!(!tokio::fs::try_exists(admin.join("locked")).await.unwrap_or(false), NotRemoved::Locked);
    super::leftovers::stop(hub, dir, super::leftovers::When::Removal).await;
    remove(dir, &repo, worktree).await?;
    Ok(Left::Removed)
}

/// When `dir`'s `.git` file went (what a removal that stopped halfway left: git deletes the folder entry by entry), it
/// is no checkout any more and its commits are on its branch: what runs there stops and it goes. Whether it went.
async fn finish_cut_short(hub: Option<&Hub>, dir: &Path) -> Result<bool> {
    if tokio::fs::symlink_metadata(dir.join(".git")).await.is_ok() {
        return Ok(false);
    }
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
    retake(tasks, |left| matches!(left, Left::Kept | Left::Settling))
}

/// In the hourly look at a box (`sweep`): the worktrees kept, taken to be looked over again (one being looked over
/// now is that look's).
pub(super) fn kept(tasks: &mut [Task]) -> Vec<(String, Worktree)> {
    retake(tasks, |left| left == Left::Kept)
}

/// Whether `tasks` keep a worktree the user may still merge.
pub(super) fn any_kept(tasks: &[Task]) -> bool {
    tasks.iter().any(|i| i.worktree.as_ref().is_some_and(|w| w.left == Left::Kept))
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
            let tasks = super::tasks::load(&hub.store, &name);
            removed += tidy_orphans(&hub, &name, &bot.path(), &known(&tasks)).await;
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
async fn tidy_orphans(hub: &Arc<Hub>, bot: &str, dir: &Path, known: &HashSet<String>) -> usize {
    let mut removed = 0;
    let Ok(mut tasks) = tokio::fs::read_dir(dir).await else { return 0 };
    while let Ok(Some(task)) = tasks.next_entry().await {
        let task_id = task.file_name().to_string_lossy().into_owned();
        if known.contains(&*task_id) {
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
                tracing::warn!(path = %dir.display(), error = format!("{error:#}"), "couldn't remove what a cut short removal left");
                continue;
            }
        }
        let Ok(branch) = crate::git::run(&dir, &["symbolic-ref", "--short", "HEAD"], LIMIT).await else { continue };
        let path = dir.to_string_lossy().into_owned();
        // No base known: only its merged commits let it go.
        let orphan = Worktree { branch, cwd: path.clone(), path, base: String::new(), left: Left::Kept };
        let left = settle(Some(hub), &orphan).await;
        if left == Left::Removed {
            end_servers_in(hub, &orphan);
        } else if left == Left::Kept {
            // A recalled task can pick this worktree up again, so each move checks that it is still unclaimed.
            empty_cargo_targets(hub, &orphan, CleanupSafety::orphan(bot, &task_id)).await;
        }
        removed += usize::from(left == Left::Removed);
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

/// The worktrees of `tasks` that are over and that nothing works in any more (`busy`: a thread's turn still runs),
/// each with its task: what a stopped task, or one whose follower never came, left behind.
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

/// What a cargo cleanup must still be safe against when a target moves.
#[derive(Clone)]
enum CleanupSafety {
    /// An ended task whose settling worktree is still in its bot's box.
    Ended { bot: String, task: String },
    /// A worktree no in-box task knows, which an archived task can still be recalled into.
    Orphan { bot: String, task: String },
}

impl CleanupSafety {
    fn ended(bot: &str, task: &str) -> Self {
        Self::Ended { bot: bot.to_owned(), task: task.to_owned() }
    }

    fn orphan(bot: &str, task: &str) -> Self {
        Self::Orphan { bot: bot.to_owned(), task: task.to_owned() }
    }
}

/// Whether `bot`'s `task` is still an ended, unfollowed task whose settling worktree has kept its build output long
/// enough. Missing or uncertain task data keeps the output: deleting a cache must never guess.
fn build_output_still_safe_locked(hub: &Hub, bot: &str, task: &str) -> bool {
    let tasks = super::tasks::load(&hub.store, bot);
    let followed = tasks.iter().any(|i| i.status == Status::Waiting && i.after.as_deref() == Some(task));
    let Some(item) = tasks.iter().find(|i| i.id == task) else { return false };
    item.status.ended()
        && !followed
        && item.ended_at.is_some_and(|at| now_ms() - at >= BUILD_OUTPUT_KEEP_MS)
        && item.worktree.as_ref().is_some_and(|w| w.left == Left::Settling)
}

/// Whether no task in `bot`'s box has come back to `dir` (or as its own `task`) since the orphan scan.
fn orphan_output_still_safe_locked(hub: &Hub, bot: &str, task: &str, dir: &Path) -> bool {
    let Some(name) = dir.file_name() else { return false };
    !super::tasks::load(&hub.store, bot).iter().any(|item| {
        item.id == task
            || item.worktree.as_ref().and_then(|worktree| Path::new(&worktree.path).file_name()) == Some(name)
    })
}

fn cleanup_still_safe_locked(hub: &Hub, check: &CleanupSafety, dir: &Path) -> bool {
    match check {
        CleanupSafety::Ended { bot, task } => build_output_still_safe_locked(hub, bot, task),
        CleanupSafety::Orphan { bot, task } => orphan_output_still_safe_locked(hub, bot, task, dir),
    }
}

/// [`cleanup_still_safe_locked`] under the work box's lock, so a reopen or recall is ordered before or after it.
fn cleanup_still_safe(hub: &Hub, check: &CleanupSafety, dir: &Path) -> bool {
    let _boxes = hub.work.boxes.locked();
    cleanup_still_safe_locked(hub, check, dir)
}

enum TargetMove {
    Moved(PathBuf),
    Unsafe,
    Failed(std::io::Error),
}

/// The last safety check and the target's rename are one synchronous critical section: the work box lock orders a
/// reopen or recall, and the dev-server lock orders a server start, so neither can be using the folder while it moves.
fn move_target(hub: &Hub, dir: &Path, target: &Path, check: &CleanupSafety) -> TargetMove {
    let destination = trash_root().join(uuid::Uuid::new_v4().to_string());
    if let Err(error) = std::fs::create_dir_all(trash_root()) {
        return TargetMove::Failed(error);
    }
    let _boxes = hub.work.boxes.locked();
    if !cleanup_still_safe_locked(hub, check, dir) {
        return TargetMove::Unsafe;
    }
    match hub.dev_servers.if_none_active_in(dir, || std::fs::rename(target, &destination)) {
        Ok(Some(())) => TargetMove::Moved(destination),
        Ok(None) => TargetMove::Unsafe,
        Err(error) => TargetMove::Failed(error),
    }
}

/// Moves the cargo target folders of `worktree` to the trash, where they are deleted in the background. Only folders
/// git ignores count: a `target` directory someone tracks or leaves unignored is content, never a cache to empty.
async fn empty_cargo_targets(hub: &Arc<Hub>, worktree: &Worktree, check: CleanupSafety) {
    let dir = PathBuf::from(&worktree.path);
    let Some(_cleanup) = begin_cargo_cleanup(&dir) else { return };
    if !cleanup_still_safe(hub, &check, &dir) {
        return;
    }
    if hub.dev_servers.runs_in(&dir) {
        return;
    }
    let root = dir.clone();
    let scan = match tokio::task::spawn_blocking(move || super::cargo_targets::find(&root)).await {
        Ok(scan) => scan,
        Err(error) => {
            tracing::warn!(
                path = worktree.path,
                error = format!("{error:#}"),
                "couldn't look for a worktree's cargo targets"
            );
            return;
        }
    };
    for error in &scan.errors {
        tracing::warn!(
            path = %error.path.display(),
            step = error.step,
            error = format!("{}", error.error),
            "couldn't scan part of a worktree for cargo targets"
        );
    }
    let scan_errors = scan.errors.len();
    let (mut moved, mut failed) = (0, 0);
    for target in scan.targets {
        let relative = target
            .strip_prefix(&dir)
            .map(|path| path.components().map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
            .unwrap_or_default();
        if relative.is_empty() || crate::git::run(&dir, &["check-ignore", "-q", "--", &relative], LIMIT).await.is_err()
        {
            continue;
        }
        let check = check.clone();
        let outcome = {
            let (hub, dir, moving) = (Arc::clone(hub), dir.clone(), target.clone());
            match tokio::task::spawn_blocking(move || move_target(&hub, &dir, &moving, &check)).await {
                Ok(outcome) => outcome,
                Err(error) => {
                    failed += 1;
                    tracing::warn!(path = %target.display(), error = format!("{error:#}"), "couldn't empty a worktree's cargo target");
                    continue;
                }
            }
        };
        match outcome {
            TargetMove::Moved(destination) => {
                moved += 1;
                empty(destination);
            }
            TargetMove::Unsafe => break,
            TargetMove::Failed(error) => {
                failed += 1;
                tracing::warn!(path = %target.display(), error = format!("{error:#}"), "couldn't empty a worktree's cargo target");
            }
        }
    }
    if moved > 0 || failed > 0 || scan_errors > 0 {
        let properties = serde_json::json!({"count": moved, "failed": failed, "scanErrors": scan_errors})
            .as_object()
            .cloned()
            .unwrap_or_default();
        crate::analytics::capture(hub, crate::analytics::Event::WorktreeBuildOutputEmptied, properties);
    }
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
        // A host that stops here looks it over again when it starts (`recheck`).
        let left = settle(Some(&hub), &worktree).await;
        if left.there() {
            if let Some(when) = stop {
                end_leftovers(&hub, &worktree, when);
            } else if left == Left::Kept {
                empty_cargo_targets(&hub, &worktree, CleanupSafety::ended(&bot, &task)).await;
            }
        } else {
            end_servers_in(&hub, &worktree);
        }
        let noted = super::tasks::change(&hub, &bot, |tasks| {
            let task = tasks.iter_mut().find(|i| i.id == task);
            if let Some(w) = task.and_then(|i| i.worktree.as_mut()).filter(|w| w.left == Left::Settling) {
                w.left = left;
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
        None => match create(&cfg.cwd, bot, &task.id, &task.title).await {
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

    async fn branches(repo: &Path) -> String {
        crate::git::run(repo, &["branch", "--list", "codync/*", "--format=%(refname:short)"], LIMIT)
            .await
            .expect("branches")
    }

    #[test]
    fn cargo_cleanup_marks_its_worktree_only_while_it_runs() {
        let dir = folder(BOT, &task()).expect("a folder");
        std::fs::create_dir_all(&dir).expect("its folder");
        let nested = dir.join("host").to_string_lossy().into_owned();
        assert!(!cargo_cleanup_in(&nested));
        let cleanup = begin_cargo_cleanup(&dir).expect("no cleanup yet");
        assert!(cargo_cleanup_in(&nested), "a server start in it fails fast while it runs");
        assert!(begin_cargo_cleanup(&dir).is_none(), "one cleanup at a time");
        drop(cleanup);
        assert!(!cargo_cleanup_in(&nested));
        std::fs::remove_dir_all(&dir).expect("cleaned up");
    }

    #[test]
    fn cargo_cleanup_only_runs_for_an_ended_unfollowed_settling_worktree() {
        let hub = crate::chat::calls::context::tests::hub();
        let dir = folder(BOT, &task()).expect("a folder");
        std::fs::create_dir_all(&dir).expect("its folder");
        let path = dir.to_string_lossy().into_owned();
        let worktree =
            |left| serde_json::json!({"branch": "codync/t", "path": path, "cwd": path, "base": "abc", "left": left});
        let item = |status, worktree| {
            serde_json::json!({"id": "i1", "title": "t", "brief": "x", "status": status, "order": 1,
                "createdAt": 0, "endedAt": now_ms() - BUILD_OUTPUT_KEEP_MS, "worktree": worktree})
        };
        let save = |tasks: serde_json::Value| {
            super::super::tasks::change(&hub, BOT, |saved| {
                *saved = serde_json::from_value(tasks.clone()).expect("tasks");
                Ok(())
            })
            .expect("saved");
        };
        save(serde_json::json!([item("done", worktree("settling"))]));
        assert!(cleanup_still_safe(&hub, &CleanupSafety::ended(BOT, "i1"), &dir));
        for (tasks, why) in [
            (serde_json::json!([item("working", worktree("settling"))]), "back at work"),
            (serde_json::json!([item("done", worktree("inUse"))]), "handed on"),
            (serde_json::json!([item("done", worktree("kept"))]), "already settled"),
            (
                serde_json::json!([item("done", worktree("settling")),
                    {"id": "i2", "title": "next", "brief": "x", "status": "waiting", "order": 2,
                     "createdAt": 0, "after": "i1"}]),
                "a follow-up waits on it",
            ),
        ] {
            save(tasks);
            assert!(!cleanup_still_safe(&hub, &CleanupSafety::ended(BOT, "i1"), &dir), "{why}");
        }
        assert!(
            !cleanup_still_safe(&hub, &CleanupSafety::ended(BOT, "missing"), &dir),
            "missing data keeps the output"
        );
        std::fs::remove_dir_all(&dir).expect("cleaned up");
    }

    #[test]
    fn a_target_move_rechecks_work_and_dev_servers_in_its_critical_section() {
        let hub = crate::chat::calls::context::tests::hub();
        let dir = folder(BOT, &task()).expect("a folder");
        let target = dir.join("host/target");
        std::fs::create_dir_all(&target).expect("a target");
        let path = dir.to_string_lossy().into_owned();

        // An active dev server in the worktree is seen under its own lock: the target stays where it is.
        hub.dev_servers.add_active(&hub.store, "server1", &path);
        assert!(matches!(move_target(&hub, &dir, &target, &CleanupSafety::orphan(BOT, "missing")), TargetMove::Unsafe));
        assert!(target.exists(), "a server start and the move can't overlap");
        hub.dev_servers.forget_bot(&hub.store, "b");

        // A task reopened before the critical section is working under the box's lock: its output stays too.
        let worktree =
            serde_json::json!({"branch": "codync/t", "path": path, "cwd": path, "base": "abc", "left": "settling"});
        let item = |status| {
            serde_json::json!({"id": "i1", "title": "t", "brief": "x", "status": status, "order": 1,
                "createdAt": 0, "endedAt": now_ms() - BUILD_OUTPUT_KEEP_MS, "worktree": worktree})
        };
        let save = |status| {
            super::super::tasks::change(&hub, BOT, |saved| {
                *saved = serde_json::from_value(serde_json::json!([item(status)])).expect("tasks");
                Ok(())
            })
            .expect("saved");
        };
        save("working");
        let task_data = CleanupSafety::ended(BOT, "i1");
        assert!(matches!(move_target(&hub, &dir, &target, &task_data), TargetMove::Unsafe));
        assert!(target.exists(), "a reopen and the move can't overlap");

        // Once it is ended and unfollowed again, the same critical section moves the cache atomically.
        save("done");
        let TargetMove::Moved(destination) = move_target(&hub, &dir, &target, &task_data) else {
            panic!("safe to move")
        };
        assert!(!target.exists());
        std::fs::remove_dir_all(destination).expect("cleaned up");
        std::fs::remove_dir_all(&dir).expect("cleaned up");
    }

    #[test]
    fn an_orphan_target_move_rechecks_a_returned_task_in_its_critical_section() {
        let hub = crate::chat::calls::context::tests::hub();
        let dir = folder(BOT, &task()).expect("a folder");
        let target = dir.join("host/target");
        std::fs::create_dir_all(&target).expect("a target");
        let path = dir.to_string_lossy().into_owned();
        let check = CleanupSafety::orphan(BOT, "i1");

        // Nothing in the box knows the orphan: its cache can move.
        let TargetMove::Moved(destination) = move_target(&hub, &dir, &target, &check) else {
            panic!("unclaimed orphan")
        };
        std::fs::remove_dir_all(destination).expect("cleaned up");
        std::fs::create_dir_all(&target).expect("another target");

        // A task that comes back under the box lock and uses this worktree blocks the next move.
        let worktree =
            serde_json::json!({"branch": "codync/t", "path": path, "cwd": path, "base": "abc", "left": "inUse"});
        super::super::tasks::change(&hub, BOT, |saved| {
            *saved = serde_json::from_value(serde_json::json!([
                {"id": "i2", "title": "next", "brief": "x", "status": "working", "order": 1,
                 "createdAt": 0, "worktree": worktree}
            ]))
            .expect("tasks");
            Ok(())
        })
        .expect("saved");
        assert!(matches!(move_target(&hub, &dir, &target, &check), TargetMove::Unsafe));
        assert!(target.exists(), "a recall and the move can't overlap");
        std::fs::remove_dir_all(&dir).expect("cleaned up");
    }

    #[tokio::test]
    async fn a_dev_server_start_during_cleanup_fails_fast() {
        let hub = crate::chat::calls::context::tests::hub();
        let dir = folder(BOT, &task()).expect("a folder");
        std::fs::create_dir_all(&dir).expect("its folder");
        let path = dir.to_string_lossy().into_owned();
        hub.dev_servers.add_stopped(&hub.store, "server1", &path);
        let cleanup = begin_cargo_cleanup(&dir).expect("no cleanup yet");
        let error = crate::dev_servers::launch(&hub, "server1").await.expect_err("cleanup holds the start");
        assert!(format!("{error:#}").contains("try again shortly"), "{error:#}");
        drop(cleanup);
        std::fs::remove_dir_all(&dir).expect("cleaned up");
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
        for (then, again) in [(Left::Kept, 1), (Left::Removed, 0), (Left::Gone, 0), (Left::InUse, 0)] {
            tasks[0].worktree.as_mut().expect("a worktree").left = then;
            assert_eq!(recheck(&mut tasks).len(), again, "{then:?}");
        }
        assert_eq!(left(&tasks), Some(Left::InUse), "one in use is left as it is");

        // The hourly look takes a kept one again, and leaves one being looked over to that look.
        for (then, again) in [(Left::Settling, 0), (Left::Kept, 1), (Left::Removed, 0), (Left::Gone, 0)] {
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
        let path = folder(BOT, &task()).expect("a folder").to_string_lossy().into_owned();
        let worktree =
            Worktree { branch: "codync/fix".into(), cwd: path.clone(), path, base: "abc".into(), left: Left::Kept };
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
        let dir = folder(BOT, &task()).expect("a folder");
        let path = dir.to_string_lossy().into_owned();
        let in_use =
            Worktree { branch: "codync/fix".into(), cwd: path.clone(), path, base: "abc".into(), left: Left::InUse };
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
        let made = create(&web, BOT, &task(), "Merged and removed").await.expect("a worktree");
        crate::git::run(&repo, &["worktree", "remove", &made.path], LIMIT).await.expect("removed by its thread");
        assert_eq!(settle(None, &made).await, Left::Gone);
        let _ = std::fs::remove_dir_all(repo);
    }

    #[test]
    fn only_a_worktree_codync_made_is_ever_touched() {
        let dir = folder(BOT, &task()).expect("a folder");
        let path = dir.to_string_lossy().into_owned();
        let made =
            Worktree { branch: "codync/fix".into(), cwd: path.clone(), path, base: "abc".into(), left: Left::InUse };
        assert!(ours(&made));
        let elsewhere = Worktree { path: "/tmp/repo".into(), cwd: "/tmp/repo".into(), ..made.clone() };
        assert!(!ours(&elsewhere), "outside Codync's folder");
        let climbs = format!("{}/../../..", made.path);
        assert!(!ours(&Worktree { cwd: climbs.clone(), path: climbs, ..made.clone() }), "a path that leaves it");
        assert!(!ours(&Worktree { branch: "main".into(), ..made.clone() }), "a branch that isn't Codync's");
        assert!(!ours(&Worktree { branch: "codync/../main".into(), ..made.clone() }));
        assert!(!ours(&Worktree { cwd: "/tmp".into(), ..made.clone() }), "a folder to work in outside it");
        let leaves = format!("{}/../../../elsewhere", made.path);
        assert!(!ours(&Worktree { cwd: leaves, ..made }), "a folder to work in that climbs out of it");
        assert!(folder("../x", BOT).is_err(), "only ids become folder names");
    }

    #[tokio::test]
    async fn an_untouched_worktree_goes_with_its_branch_and_one_with_work_stays() {
        let Some(repo) = repo().await else { return };
        let web = repo.join("web").to_string_lossy().into_owned();

        // From a folder inside the repository: the thread works in the same place of its worktree.
        let clean = create(&web, BOT, &task(), "Fix login").await.expect("a worktree");
        assert_eq!(clean.branch, "codync/fix-login");
        assert_eq!(Path::new(&clean.cwd), Path::new(&clean.path).join("web"));
        assert!(Path::new(&clean.cwd).join("index.html").exists());
        // The same title again takes another branch.
        let dirty = create(&web, BOT, &task(), "Fix login").await.expect("a second");
        assert_eq!(dirty.branch, "codync/fix-login-2");
        let committed = create(&web, BOT, &task(), "Docs").await.expect("a third");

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
        let bare = create(&web, BOT, &task(), "Bare").await.expect("a worktree");
        std::fs::remove_file(Path::new(&bare.path).join(".git")).expect("deleted");
        #[cfg(unix)]
        let mut left = std::process::Command::new("sleep").arg("60").current_dir(&bare.cwd).spawn().expect("a program");
        assert_eq!(settle(None, &bare).await, Left::Removed);
        assert!(!Path::new(&bare.path).exists());
        #[cfg(unix)]
        assert!(left.try_wait().expect("its state").is_some(), "stopped before its folder went");
        // Tracked files deleted and nothing else is a task's work (`rm`), never taken for a removal cut short: it stays.
        let deleted = create(&web, BOT, &task(), "Deleted").await.expect("a worktree");
        std::fs::remove_file(Path::new(&deleted.cwd).join("index.html")).expect("deleted");
        assert_eq!(settle(None, &deleted).await, Left::Kept);
        // A deletion beside a change is work: it stays.
        let work = create(&web, BOT, &task(), "Work").await.expect("a worktree");
        std::fs::remove_file(Path::new(&work.cwd).join("index.html")).expect("deleted");
        std::fs::write(Path::new(&work.cwd).join("new.txt"), "x").expect("a file");
        assert_eq!(settle(None, &work).await, Left::Kept);
        // A deletion staged (`git rm`) is work too: no removal stages one.
        let staged = create(&web, BOT, &task(), "Staged").await.expect("a worktree");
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

    #[tokio::test]
    async fn an_untouched_worktree_git_wont_remove_stays_and_is_counted_apart() {
        let Some(repo) = repo().await else { return };
        let made = create(&repo.to_string_lossy(), BOT, &task(), "Locked").await.expect("a worktree");
        crate::git::run(&repo, &["worktree", "lock", &made.path], LIMIT).await.expect("locked");
        let error = remove_if_done(None, &made).await.expect_err("git refuses a locked worktree");
        assert_eq!(error.downcast_ref::<NotRemoved>(), Some(&NotRemoved::Locked), "worktree_remove_failed: {error:#}");
        assert_eq!(settle(None, &made).await, Left::Kept);
        let foreign = Worktree { path: repo.to_string_lossy().into_owned(), ..made.clone() };
        let error = remove_if_done(None, &foreign).await.expect_err("not Codync's");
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
        let working = create(&web, &bot, &known, "Working").await.expect("a worktree");
        let commit = ["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-am", "work"];
        let mut orphans = Vec::new();
        for title in ["Merged", "Not merged"] {
            let orphan = create(&web, &bot, &task(), title).await.expect("a worktree");
            std::fs::write(Path::new(&orphan.cwd).join("index.html"), title).expect("a change");
            crate::git::run(Path::new(&orphan.path), &commit, LIMIT).await.expect("a commit");
            orphans.push(orphan);
        }
        crate::git::run(&repo, &["merge", "-q", "--ff-only", &orphans[0].branch], LIMIT).await.expect("merged");
        // What a removal cut short left: no `.git` any more, so it goes whatever its commits.
        let cut = create(&web, &bot, &task(), "Cut short").await.expect("a worktree");
        std::fs::remove_file(Path::new(&cut.path).join(".git")).expect("deleted");

        let hub = crate::chat::calls::context::tests::hub();
        let servers = &hub.dev_servers;
        for (id, worktree) in [("merged", &orphans[0]), ("kept", &orphans[1])] {
            servers.add_stopped(&hub.store, id, &worktree.cwd);
        }
        assert_eq!(tidy_orphans(&hub, &bot, &root().join(&bot), &HashSet::from([known])).await, 2);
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
        assert!(create(&notes, BOT, &id, "Notes").await.is_err());
        assert!(!folder(BOT, &id).expect("a folder").exists(), "the checkout it made is taken back");
        assert_eq!(branches(&repo).await, "", "and so is its branch");
        let _ = std::fs::remove_dir_all(repo);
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
        let made = create(&project, BOT, &task(), "Fill").await.expect("a worktree");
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
    async fn a_kept_worktrees_ignored_cargo_target_goes_after_a_day() {
        use crate::chat::work::tasks;

        let Some(repo) = repo().await else { return };
        std::fs::write(repo.join(".gitignore"), "target/\n!/manual/target/\n").expect("gitignore");
        crate::git::run(&repo, &["add", ".gitignore"], LIMIT).await.expect("stage");
        crate::git::run(
            &repo,
            &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "ignore builds"],
            LIMIT,
        )
        .await
        .expect("commit");
        let web = repo.join("web").to_string_lossy().into_owned();
        let id = task();
        let made = create(&web, BOT, &id, "Keep builds").await.expect("a worktree");
        let root = Path::new(&made.path);
        std::fs::create_dir_all(root.join("host")).expect("host");
        std::fs::write(root.join("host/Cargo.toml"), "[package]\nname = \"x\"\n").expect("manifest");
        std::fs::create_dir_all(root.join("manual")).expect("manual");
        std::fs::write(root.join("manual/Cargo.toml"), "[package]\nname = \"manual\"\n").expect("manual manifest");
        std::fs::write(root.join("web/index.html"), "<p>work</p>").expect("a change");
        crate::git::run(root, &["add", "."], LIMIT).await.expect("stage work");
        crate::git::run(root, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "work"], LIMIT)
            .await
            .expect("commit work");
        let target = root.join("host/target");
        let unignored = root.join("manual/target");
        for dir in [&target, &unignored] {
            std::fs::create_dir_all(dir.join("debug")).expect("target");
            std::fs::write(dir.join("debug/build.o"), "object").expect("build output");
        }

        let hub = crate::chat::calls::context::tests::hub();
        let mut stored = made.clone();
        stored.left = Left::Settling;
        let ended = now_ms() - BUILD_OUTPUT_KEEP_MS - 1000;
        let task_json = serde_json::json!({"id": id, "title": "Keep builds", "brief": "x", "status": "done",
            "order": 1, "createdAt": 0, "endedAt": ended, "worktree": stored});
        hub.store
            .kv_set(&format!("{}{BOT}", tasks::PREFIX), &serde_json::json!([task_json]).to_string())
            .expect("task");
        let (done, wait) = tokio::sync::oneshot::channel();
        settle_then(&hub, BOT, &id, made.clone(), None, move |_| {
            let _ = done.send(());
        });
        tokio::time::timeout(Duration::from_secs(10), wait).await.expect("settling finished").expect("callback");

        assert!(!target.exists(), "the ignored cargo target went to the trash");
        assert!(unignored.exists(), "a target git does not ignore is content and stays");
        assert!(
            root.join("host/Cargo.toml").exists() && root.join("web/index.html").exists(),
            "the source checkout stays"
        );
        let tasks = tasks::load(&hub.store, BOT);
        assert_eq!(tasks[0].worktree.as_ref().map(|w| w.left), Some(Left::Kept));
        std::fs::remove_dir_all(&made.path).expect("worktree cleaned up");
        std::fs::remove_dir_all(repo).expect("repository cleaned up");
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
        assert!(create(&plain, BOT, &task(), "x").await.is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
