//! Versions of a bot's own folder (`workspace`): Codync keeps it a git repository of its own and commits it before
//! and after each turn that works there, when something changed, so what a turn did can be seen or undone (the bot
//! does that with git when the user asks). Only the bot's own folder, and only a repository Codync made there: a
//! project folder's history is the user's, and so is a repository the bot or the user made in its folder before.
//! Without git the folder works as before, with no versions.

use crate::LockExt as _;
use crate::agent::workspace;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::prompt::Tag;
use crate::store::BotConfig;
use anyhow::{Result, anyhow};
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tokio::task::JoinHandle;

/// A new or changed file bigger than this stays out of the versions (a download, a video): each one would hold it.
const BIGGEST: u64 = 50 * 1024 * 1024;
/// How long a turn waits for the version before it, before it starts anyway.
const BEFORE_WAIT: Duration = Duration::from_secs(10);
/// The versions are Codync's, whatever the user set for git: none of their names, signing, hooks or fsmonitor.
const AS_CODYNC: [&str; 12] = [
    "-c",
    "user.name=Codync",
    "-c",
    "user.email=noreply@codync.dev",
    "-c",
    "commit.gpgsign=false",
    "-c",
    "core.hooksPath=.git/no-hooks",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "init.defaultBranch=main",
];
/// What a new repository leaves out: folders tools fill again by themselves (packages, caches, build output).
const IGNORED: &str = "# Codync keeps versions of this folder. What is listed here stays out of them.\n\
.DS_Store\nThumbs.db\nnode_modules/\n.venv/\nvenv/\n__pycache__/\n.cache/\ntarget/\ndist/\nbuild/\n.next/\n\
.gradle/\n.turbo/\n";
/// What Codync leaves in a repository it made, in `.git`: it saves versions in no other.
const MARK: &str = "codync-versions";
/// The files sent to the bot (`chat::uploads`): Codync removes some of them on purpose, which a version would keep.
const UPLOADS: &str = ":(exclude,literal)uploads";
/// Git is at work in the folder (the bot runs it, or stopped halfway through a merge): no version this time.
const BUSY: [&str; 5] = ["index.lock", "MERGE_HEAD", "CHERRY_PICK_HEAD", "rebase-merge", "rebase-apply"];

/// The step a save failed at (`own_folder_save_failed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Init,
    /// Git was at work there ([`BUSY`]).
    Busy,
    Look,
    Add,
    /// Saved, but without some files git couldn't read (a name Windows reserves, such as `nul`; a file locked or
    /// not readable): they stay out until they can be read.
    Unreadable,
    Commit,
}

impl Stage {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Init => "init",
            Self::Busy => "busy",
            Self::Look => "look",
            Self::Add => "add",
            Self::Unreadable => "unreadable",
            Self::Commit => "commit",
        }
    }
}

/// The versions one bot or thread saves in its bot's own folder, in the order it asks for them: what a turn did is
/// never saved under the next turn's name.
#[derive(Default)]
pub struct Saves {
    /// The folder the running turn works in, and the name of its version.
    turn: Option<(PathBuf, String)>,
    /// The last save asked for, while it may still run: the next one waits for it.
    last: Option<JoinHandle<()>>,
}

impl Saves {
    /// `cfg`'s own folder gets versions: made a repository when it has none yet (a new bot, one from before
    /// versions, git installed since), and the bot shown again as one.
    pub fn ready(&mut self, hub: &Arc<Hub>, cfg: &BotConfig) {
        if !workspace::is_managed(cfg) {
            return;
        }
        let dir = workspace::path(&cfg.id);
        if dir.join(".git").exists() {
            return;
        }
        let (hub, id) = (hub.clone(), cfg.id.clone());
        self.then(async move {
            // Asked again (a settings change) before an earlier ask made it: that one did.
            if dir.join(".git").exists() {
                return;
            }
            if save(&hub, &dir, "Codync keeps versions of this folder").await == Outcome::First {
                hub.emit_bot(&id);
            }
        });
    }

    /// Before a turn of `cfg` asked `text`: when it works in its bot's own folder, saves that as it is, so the turn's
    /// changes are a version of their own. Waits a while for that; a save that takes longer goes on by itself
    /// (stopping git halfway would leave its lock behind).
    /// The version the folder is at once saved (its commit), which a rewind to this turn brings back (`restore`); none
    /// when the turn works elsewhere, the folder keeps no versions, or the save failed or took too long (the folder's
    /// last version would be older than it is, and a rewind to it would undo work done since).
    pub async fn before(&mut self, hub: &Arc<Hub>, cfg: &BotConfig, text: &str) -> Option<String> {
        self.turn = workspace::own_folder(cfg).map(|dir| (dir, title(text)));
        let (dir, title) = self.turn.clone()?;
        let hub = hub.clone();
        let saved = dir.clone();
        let (outcome, told) = tokio::sync::oneshot::channel();
        let saving = self.then(async move {
            // Unheard only once `before` stopped waiting.
            let _ = outcome.send(save(&hub, &saved, &format!("Before: {title}")).await);
        });
        if tokio::time::timeout(BEFORE_WAIT, saving).await.is_err() {
            return None;
        }
        // Done: a finished task is never awaited again.
        self.last = None;
        if told.await.ok()? == Outcome::Failed {
            return None;
        }
        current(&dir).await
    }

    /// After the turn: saves what it did.
    pub fn after(&mut self, hub: &Arc<Hub>) {
        let Some((dir, title)) = self.turn.take() else { return };
        let hub = hub.clone();
        self.then(async move {
            save(&hub, &dir, &title).await;
        });
    }

    /// Runs `next` once the last save asked for has ended.
    fn then(&mut self, next: impl Future<Output = ()> + Send + 'static) -> &mut JoinHandle<()> {
        let last = self.last.take();
        self.last.insert(tokio::spawn(async move {
            if let Some(last) = last {
                let _ = last.await;
            }
            next.await;
        }))
    }
}

/// Where the version a turn started from is kept, by the id of the user's message that started it (`before`).
/// Deleted with the bot.
pub fn at_key(bot: &str, entry: &str) -> String {
    format!("version.{bot}.{entry}")
}

/// The commit `dir` is at, when it is a repository Codync keeps versions in and has one.
async fn current(dir: &Path) -> Option<String> {
    if !kept(dir) {
        return None;
    }
    let head = git(dir, &["rev-parse", "-q", "--verify", "HEAD"]).await.ok()?;
    Some(head.trim().to_owned()).filter(|h| !h.is_empty())
}

/// A rewind of the folder (`agent::bot::rewind`): saves it as it is now (so the rewind can be undone with git), then
/// brings it back to version `to` (files added since go, changed ones come back; what versions leave out stays as
/// it is), and saves that as a version named after where it went.
pub async fn restore(dir: &Path, to: &str, title_of: &str) -> Result<()> {
    anyhow::ensure!(kept(dir), "the folder keeps no versions");
    let lock = lock(dir);
    let _one = lock.lock().await;
    let name = title(title_of);
    commit(dir, &format!("Before rewind: {name}")).await.map_err(|(_, e)| e)?;
    git(dir, &["restore", "--source", to, "--staged", "--worktree", "--", ".", UPLOADS]).await?;
    commit(dir, &format!("Rewound to: {name}")).await.map_err(|(_, e)| e)?;
    Ok(())
}

/// A version's name from what its turn was asked: the first line of its words, past Codync's tags around them and
/// the notes before them (the message it replies to, a picked skill, its files), kept short.
fn title(text: &str) -> String {
    const MOST: usize = 72;
    const PASSED_OVER: [Tag; 3] = [Tag::ReplyingTo, Tag::CodyncNote, Tag::Attachments];
    let mut skipping = None;
    let mut words = text.lines().map(str::trim).filter(|line| {
        let tag = Tag::of_line(line);
        if let Some(open) = skipping {
            skipping = (tag != Some((open, true))).then_some(open);
            return false;
        }
        match tag {
            Some((tag, false)) if PASSED_OVER.contains(&tag) && !line.ends_with(&format!("</{}>", tag.name())) => {
                skipping = Some(tag);
                false
            }
            Some(_) => false,
            None => !line.is_empty(),
        }
    });
    let first = words.next();
    let any = || text.lines().map(str::trim).find(|l| !l.is_empty() && Tag::of_line(l).is_none());
    let line = first.or_else(any).unwrap_or("A turn");
    let mut title: String = line.chars().take(MOST).collect();
    if line.chars().nth(MOST).is_some() {
        title.push('…');
    }
    title
}

/// Whether `dir` is a repository Codync made to keep its versions.
pub fn kept(dir: &Path) -> bool {
    dir.join(".git").join(MARK).exists()
}

/// One save at a time in a folder (a bot's turns and its threads' share it), and none waits for another folder's.
fn lock(dir: &Path) -> Arc<tokio::sync::Mutex<()>> {
    static FOLDERS: LazyLock<Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>> = LazyLock::new(Mutex::default);
    FOLDERS.locked().entry(dir.to_owned()).or_default().clone()
}

/// Saves `dir` as it is now, as a version named `message`, making it a repository first when it has none. It
/// never holds a turn up with an error: what goes wrong is logged and counted.
async fn save(hub: &Arc<Hub>, dir: &Path, message: &str) -> Outcome {
    if crate::git::program().await.is_none() {
        return Outcome::Failed;
    }
    let lock = lock(dir);
    let _one = lock.lock().await;
    let (outcome, failed) = match commit(dir, message).await {
        Ok(Saved { first: true, unreadable }) => (Outcome::First, unreadable.map(|e| (Stage::Unreadable, e))),
        Ok(Saved { first: false, unreadable }) => (Outcome::Later, unreadable.map(|e| (Stage::Unreadable, e))),
        Err(failed) => (Outcome::Failed, Some(failed)),
    };
    if let Some((stage, error)) = failed {
        let error = format!("{error:#}");
        tracing::warn!(dir = %dir.display(), stage = stage.as_str(), error, "couldn't save a version of a bot's folder");
        let properties = json!({"stage": stage.as_str(), "reason": reason(&error)});
        analytics::capture(hub, Event::OwnFolderSaveFailed, properties.as_object().cloned().unwrap_or_default());
    }
    if outcome == Outcome::First {
        analytics::capture(hub, Event::OwnFolderVersioned, serde_json::Map::new());
    }
    outcome
}

/// How a [`save`] went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /// It saved the folder's first version.
    First,
    /// The folder is saved: a later version, or nothing changed since the last.
    Later,
    /// It couldn't save the folder (no git, git busy there, a step failed).
    Failed,
}

/// What a save did.
#[derive(Debug)]
struct Saved {
    /// It saved the repository's first version.
    first: bool,
    /// Why some files stayed out of the version ([`Stage::Unreadable`]).
    unreadable: Option<anyhow::Error>,
}

/// Why git failed, in words of Codync's own (git's message names files, which stay on the computer).
fn reason(error: &str) -> &'static str {
    let error = error.to_lowercase();
    if error.contains("permission denied") || error.contains("insufficient permission") {
        "permission"
    } else if error.contains("filename too long") || error.contains("name too long") {
        "long_path"
    } else if error.contains("short read") || error.contains("invalid argument") || error.contains("invalid path") {
        "unreadable_name"
    } else if error.contains("being used by another process") || error.contains("resource busy") {
        "locked"
    } else if error.contains("does not have a commit checked out") || error.contains("embedded git repository") {
        "nested_repository"
    } else {
        "other"
    }
}

/// Commits `dir` as it is now, making it a repository first when it has none; one Codync didn't make is left as it
/// is. A file git can't read stays out, so one such file never stops every version after it.
async fn commit(dir: &Path, message: &str) -> Result<Saved, (Stage, anyhow::Error)> {
    if !dir.join(".git").exists() {
        // Its own repository, even inside another (a home folder kept in git): `add` stays in this one.
        git(dir, &["init", "-q"]).await.map_err(|e| (Stage::Init, e))?;
        let mark = "Codync made this repository to keep versions of the folder.\n";
        tokio::fs::write(dir.join(".git").join(MARK), mark).await.map_err(|e| (Stage::Init, e.into()))?;
        let ignore = dir.join(".gitignore");
        if !ignore.exists() {
            tokio::fs::write(&ignore, IGNORED).await.map_err(|e| (Stage::Init, e.into()))?;
        }
    } else if !kept(dir) {
        return Ok(Saved { first: false, unreadable: None });
    } else if let Some(busy) = BUSY.iter().find(|name| dir.join(".git").join(name).exists()) {
        return Err((Stage::Busy, anyhow!("git is at work there ({busy})")));
    }
    let too_big = too_big(dir).await.map_err(|e| (Stage::Look, e))?;
    // What stays out stays out even when the bot staged it itself; what else it staged (a `git rm --cached`) is kept.
    let unstaged: Vec<String> = too_big.iter().map(|name| format!(":(literal){name}")).collect();
    let mut reset = vec!["reset", "-q", "--", ":(literal)uploads"];
    reset.extend(unstaged.iter().map(String::as_str));
    git(dir, &reset).await.map_err(|e| (Stage::Add, e))?;
    let left_out: Vec<String> = too_big.iter().map(|name| format!(":(exclude,literal){name}")).collect();
    let mut add = vec!["add", "-A", "--ignore-errors", "--", ".", UPLOADS];
    add.extend(left_out.iter().map(String::as_str));
    // With --ignore-errors, git stages every file it can read before it reports the ones it couldn't.
    let unreadable = git(dir, &add).await.err();
    let staged = git(dir, &["diff", "--cached", "--name-only"]).await.map_err(|e| (Stage::Add, e))?;
    if staged.is_empty() {
        // Nothing saved: a file git couldn't read was all there was, or git couldn't write at all.
        return match unreadable {
            Some(e) => Err((Stage::Add, e)),
            None => Ok(Saved { first: false, unreadable: None }),
        };
    }
    // No version yet (a new repository, or one whose first save failed): this one is its first.
    let first = git(dir, &["rev-parse", "-q", "--verify", "HEAD"]).await.is_err();
    git(dir, &["commit", "-q", "--no-verify", "-m", message]).await.map_err(|e| (Stage::Commit, e))?;
    Ok(Saved { first, unreadable })
}

/// `git <args>` in `dir`, as Codync, to its end: a stopped `add` or `commit` would leave its lock behind, and no
/// version would be saved there again. Its output untrimmed: a `-z` list's names may start with a space.
async fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let all: Vec<&str> = AS_CODYNC.iter().chain(args).copied().collect();
    crate::git::run_to_end(dir, &all).await
}

/// The new and changed files of `dir` bigger than [`BIGGEST`], as git names them, the ones the bot staged included.
async fn too_big(dir: &Path) -> Result<Vec<String>> {
    let changed = git(dir, &["ls-files", "-z", "--others", "--modified", "--exclude-standard"]).await?;
    let staged = git(dir, &["diff", "--cached", "--name-only", "-z", "--diff-filter=AM"]).await?;
    let dir = dir.to_owned();
    let big = tokio::task::spawn_blocking(move || {
        changed
            .split('\0')
            .chain(staged.split('\0'))
            .filter(|name| std::fs::metadata(dir.join(name)).is_ok_and(|m| m.is_file() && m.len() > BIGGEST))
            .map(str::to_owned)
            .collect()
    });
    Ok(big.await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompt::Element;

    /// A folder of its own for one test, or none where git isn't installed.
    async fn folder() -> Option<PathBuf> {
        crate::git::program().await?;
        let dir = std::env::temp_dir().join(format!("codync-versions-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("uploads")).expect("a folder");
        Some(dir)
    }

    async fn log(dir: &Path) -> Vec<String> {
        let out = git(dir, &["log", "--format=%s %an"]).await.expect("a log");
        out.lines().map(str::to_owned).collect()
    }

    async fn files(dir: &Path) -> Vec<String> {
        git(dir, &["ls-files"]).await.expect("its files").lines().map(str::to_owned).collect()
    }

    #[tokio::test]
    async fn a_folder_becomes_a_repository_and_each_change_a_version() {
        let Some(dir) = folder().await else { return };
        std::fs::write(dir.join("notes.md"), "one").expect("a file");
        std::fs::write(dir.join("uploads/photo.png"), "sent").expect("an upload");
        assert!(commit(&dir, "First").await.expect("saved").first);
        assert!(kept(&dir) && dir.join(".gitignore").exists(), "marked, and leaves out what tools fill again");
        assert!(!commit(&dir, "Nothing new").await.expect("nothing to save").first);
        std::fs::write(dir.join("notes.md"), "two").expect("a change");
        commit(&dir, "Second").await.expect("saved");
        assert_eq!(log(&dir).await, ["Second Codync", "First Codync"], "no version when nothing changed");
        assert_eq!(files(&dir).await, [".gitignore", "notes.md"], "no upload");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_file_too_big_stays_out() {
        let Some(dir) = folder().await else { return };
        let big = std::fs::File::create(dir.join("video [1].mp4")).expect("a file");
        big.set_len(BIGGEST + 1).expect("a big one");
        std::fs::write(dir.join("notes.md"), "kept").expect("a file");
        commit(&dir, "First").await.expect("made");
        assert_eq!(files(&dir).await, [".gitignore", "notes.md"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn what_the_bot_staged_itself_stays_out_too() {
        let Some(dir) = folder().await else { return };
        commit(&dir, "First").await.expect("made");
        std::fs::write(dir.join("uploads/photo.png"), "sent").expect("an upload");
        let big = std::fs::File::create(dir.join(" video.mp4")).expect("a file");
        big.set_len(BIGGEST + 1).expect("a big one");
        std::fs::write(dir.join("notes.md"), "kept").expect("a file");
        git(&dir, &["add", "-A", "--", ".", "uploads"]).await.expect("the bot's own add");
        commit(&dir, "Second").await.expect("saved");
        assert_eq!(files(&dir).await, [".gitignore", "notes.md"], "no upload, no big file with a leading space");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_file_the_bot_stopped_tracking_stays_untracked() {
        let Some(dir) = folder().await else { return };
        std::fs::write(dir.join("secret.env"), "key").expect("a file");
        commit(&dir, "First").await.expect("made");
        std::fs::write(dir.join(".gitignore"), "secret.env\n").expect("ignored now");
        git(&dir, &["rm", "-q", "--cached", "secret.env"]).await.expect("the bot's own rm");
        commit(&dir, "Second").await.expect("saved");
        assert_eq!(files(&dir).await, [".gitignore"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn no_version_while_git_is_at_work_there() {
        let Some(dir) = folder().await else { return };
        commit(&dir, "First").await.expect("made");
        std::fs::write(dir.join(".git/index.lock"), "").expect("a lock");
        std::fs::write(dir.join("notes.md"), "new").expect("a change");
        assert_eq!(commit(&dir, "Second").await.err().map(|(stage, _)| stage), Some(Stage::Busy));
        assert_eq!(log(&dir).await, ["First Codync"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_save_that_fails_says_so() {
        let Some(dir) = folder().await else { return };
        let hub = crate::chat::calls::context::tests::hub();
        assert_eq!(save(&hub, &dir, "First").await, Outcome::First);
        std::fs::write(dir.join(".git/index.lock"), "").expect("a lock");
        std::fs::write(dir.join("notes.md"), "new").expect("a change");
        assert_eq!(save(&hub, &dir, "Second").await, Outcome::Failed);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_turn_has_a_version_only_when_its_before_save_made_it() {
        if crate::git::program().await.is_none() {
            return;
        }
        let hub = crate::chat::calls::context::tests::hub();
        let id = uuid::Uuid::new_v4().to_string();
        let dir = workspace::path(&id);
        std::fs::create_dir_all(&dir).expect("the bot's own folder");
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": id, "name": "Versions", "backend": "claude", "cwd": dir.to_str().expect("a UTF-8 path"),
        }))
        .expect("a valid bot");
        let mut saves = Saves::default();
        let first = saves.before(&hub, &cfg, "Start").await;
        assert_eq!(first, current(&dir).await, "the first version");
        assert!(first.is_some());
        saves.after(&hub);
        assert_eq!(saves.before(&hub, &cfg, "Nothing changed").await, first, "already saved");
        saves.after(&hub);

        std::fs::write(dir.join(".git/index.lock"), "").expect("a lock");
        std::fs::write(dir.join("notes.md"), "new").expect("a change");
        assert_eq!(saves.before(&hub, &cfg, "Busy").await, None, "no version older than the folder");
        std::fs::remove_file(dir.join(".git/index.lock")).expect("the lock gone");
        saves.after(&hub);
        saves.last.take().expect("the turn's save").await.expect("it ran");
        assert_eq!(log(&dir).await.first().map(String::as_str), Some("Busy Codync"), "the turn's work is saved");
        let _ = std::fs::remove_dir_all(workspace::path(&id).parent().expect("the bot's folder"));
    }

    #[tokio::test]
    async fn a_repository_codync_did_not_make_is_left_alone() {
        let Some(dir) = folder().await else { return };
        git(&dir, &["init", "-q"]).await.expect("the bot's own repository");
        std::fs::write(dir.join("notes.md"), "new").expect("a change");
        assert!(!commit(&dir, "Before: a turn").await.expect("left alone").first);
        assert!(!kept(&dir) && git(&dir, &["log"]).await.is_err(), "nothing committed on the user's branch");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_file_git_cannot_read_stays_out_and_the_rest_is_saved() {
        use std::os::unix::fs::PermissionsExt as _;
        let Some(dir) = folder().await else { return };
        let locked = dir.join("locked.txt");
        std::fs::write(&locked, "unreadable").expect("a file");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).expect("unreadable");
        if std::fs::read(&locked).is_ok() {
            // Root reads it anyway.
            let _ = std::fs::remove_dir_all(dir);
            return;
        }
        std::fs::write(dir.join("notes.md"), "kept").expect("a file");
        let saved = commit(&dir, "First").await.expect("saved without it");
        assert!(saved.first, "the first version, even with a file left out");
        assert_eq!(saved.unreadable.map(|e| reason(&format!("{e:#}"))), Some("permission"));
        assert_eq!(files(&dir).await, [".gitignore", "notes.md"]);
        std::fs::write(dir.join("notes.md"), "changed").expect("a change");
        assert!(commit(&dir, "Second").await.expect("saved again").unreadable.is_some());
        assert_eq!(log(&dir).await, ["Second Codync", "First Codync"], "one unreadable file stops no version");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o600)).expect("readable again");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_kept_repository_without_a_version_gets_its_first() {
        let Some(dir) = folder().await else { return };
        git(&dir, &["init", "-q"]).await.expect("a repository");
        std::fs::write(dir.join(".git").join(MARK), "").expect("Codync's mark, its first save failed");
        std::fs::write(dir.join("notes.md"), "one").expect("a file");
        assert!(commit(&dir, "First").await.expect("saved").first);
        std::fs::write(dir.join("notes.md"), "two").expect("a change");
        assert!(!commit(&dir, "Second").await.expect("saved").first);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_reason_is_a_category_never_git_s_words() {
        assert_eq!(reason("git add failed: error: open(\"a.txt\"): Permission denied"), "permission");
        assert_eq!(reason("error: short read while indexing nul"), "unreadable_name");
        assert_eq!(reason("error: unable to create file x: Filename too long"), "long_path");
        assert_eq!(reason("something new"), "other");
    }

    #[test]
    fn a_title_is_the_first_line_kept_short() {
        assert_eq!(title("\n  Fix the login page \nand more"), "Fix the login page");
        let reply = Element::new(Tag::ReplyingTo).data("This replies to your message:").data("Plan");
        let asked = Element::new(Tag::UserMessage).attr("id", "m1").child(&reply).data("Ship it\nnow").to_string();
        assert_eq!(title(&asked), "Ship it");
        let reported = Element::new(Tag::TaskReport).attr("task", "i1").data("Ada replied").to_string();
        assert_eq!(title(&reported), "Ada replied", "a tag's words");
        let note = crate::prompt::note(crate::prompt::NoteKind::EachTurn, "Go on.");
        assert_eq!(title(&note), "Go on.", "nothing but a note");
        assert_eq!(title(""), "A turn");
        assert_eq!(title(&"a".repeat(80)), format!("{}…", "a".repeat(72)));
    }
}
