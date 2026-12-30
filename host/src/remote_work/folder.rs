//! A thread's folder on another computer (`add_task`'s or `startThread`'s `folder` written `computer:/path`): the
//! thread still runs at home, in its bot's folder, and works there with the remote tools. A worktree it asked for is
//! made by that computer (the `worktree` op) and looked over by it when the task ends; the folder's instruction files
//! and skills reach the agent at a turn's start as `<remote_project_instructions>`, again only when they changed.

use super::computers;
use super::notice::Due;
use crate::hub::Hub;
use crate::network::calls::{self, Ask, Op};
use crate::prompt::{Element, NoteKind, Tag};
use crate::store::BotConfig;
use anyhow::{Context, Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::time::Duration;

const TOLD: &str = "remote_instructions_told.";
/// How long making or looking over a worktree there may take.
const WORKTREE_FOR: Duration = Duration::from_mins(2);
/// How long a turn waits for the folder's instructions: an away computer mustn't hold it up.
const INSTRUCTIONS_FOR: Duration = Duration::from_secs(5);

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RemoteFolder {
    pub computer: String,
    pub path: String,
    /// It asked for a git worktree of its own there (`place: worktree`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub worktree: bool,
    /// The worktree that computer made for it, once made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made: Option<Made>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Made {
    pub path: String,
    pub cwd: String,
    pub branch: String,
}

impl RemoteFolder {
    /// Where its thread works there.
    pub fn cwd(&self) -> &str {
        self.made.as_ref().map_or(&self.path, |m| &m.cwd)
    }

    /// `computer:/path`, as everything the agent reads names a remote place.
    pub fn named(&self) -> String {
        format!("{}:{}", self.computer, self.cwd())
    }
}

/// `vps:/srv/app` as a remote folder; none for a path on this computer (`C:\…` included).
pub fn parse(folder: &str) -> Option<RemoteFolder> {
    let (computer, path) = super::paths::split(folder)?;
    Some(RemoteFolder { computer: computer.to_owned(), path: path.to_owned(), worktree: false, made: None })
}

/// Whether `inner` is `folder` or inside it, on any computer's paths (`/` or `\`).
fn within(folder: &str, inner: &str) -> bool {
    let folder = folder.trim_end_matches(['/', '\\']);
    inner == folder || inner.strip_prefix(folder).is_some_and(|rest| rest.starts_with(['/', '\\']))
}

/// Checks that `bot` may work in `remote` now, as that computer last said, and names the computer as listed.
pub fn check(hub: &Hub, bot: &str, remote: &mut RemoteFolder) -> Result<()> {
    let owner = computers::owner(hub, bot);
    let row = computers::named(hub, &owner, &remote.computer).map_err(|why| anyhow!(why))?;
    let allowed = row.allowed.as_ref().filter(|a| a.files);
    let allowed = allowed.with_context(|| format!("{} lets this bot use none of its files", row.computer))?;
    ensure!(
        allowed.folders.iter().any(|f| within(f, &remote.path)),
        "{}:{} isn't in a folder {} lets this bot use ({})",
        row.computer,
        remote.path,
        row.computer,
        allowed.folders.join(", ")
    );
    remote.computer = row.computer;
    Ok(())
}

async fn ask(hub: &Hub, bot: &str, computer: &str, op: Op, args: Value, limit: Duration) -> Result<Value> {
    let ask = Ask { limit, ..Ask::new(computers::caller(hub, bot, ""), op, args) };
    calls::ask(hub, computer, ask).await.map(|(v, _)| v).map_err(|e| anyhow!("{e}"))
}

/// Thread `cfg` starts on a task in a folder on another computer: its worktree there is made when it asked for one,
/// and the words its first prompt gets about where it works. None for any other thread.
pub async fn enter(hub: &Hub, cfg: &BotConfig) -> Option<String> {
    let (task, title, name, mut remote) = crate::chat::work::task_remote(&hub.store, cfg)?;
    let mut failed = None;
    if remote.worktree && remote.made.is_none() {
        let args = json!({"action": "add", "path": remote.path, "task": task, "title": title, "worktreeName": name});
        match ask(hub, &cfg.id, &remote.computer, Op::Worktree, args, WORKTREE_FOR).await {
            Ok(made) => match serde_json::from_value::<Made>(made) {
                Ok(made) => {
                    remote.made = Some(made);
                    crate::chat::work::set_task_remote(hub, cfg, remote.clone());
                }
                Err(error) => failed = Some(format!("{error:#}")),
            },
            Err(error) => failed = Some(format!("{error:#}")),
        }
    }
    if let Some(error) = &failed {
        tracing::warn!(thread = %cfg.id, error, "no worktree on the other computer: it works in the folder");
    }
    crate::analytics::remote_folder_used(hub, remote.worktree, remote.made.is_some());
    Some(brief(&remote, failed.as_deref()))
}

/// What a thread working on another computer is told when it starts: a `<codync_note kind="remote_folder">`.
fn brief(remote: &RemoteFolder, failed: Option<&str>) -> String {
    let RemoteFolder { computer, .. } = remote;
    let place = remote.named();
    let mut said = format!(
        "Your work is in {place}, on the computer {computer}, not on this one: work there with the remote tools, \
         `computer` \"{computer}\". Your own tools (Read, Edit, Bash…) see only this computer, in your folder here."
    );
    if let Some(made) = &remote.made {
        let _ = write!(
            said,
            " {place} is a git worktree of your own that {computer} made for this task, on branch {}, started from \
             the project's last commit (without the user's uncommitted changes there). Commit what you want kept; \
             don't merge unless the project's rules or the user say so. Your report says where the work is.",
            made.branch
        );
    } else if let Some(error) = failed {
        let _ = write!(said, " A git worktree for it couldn't be made there ({error}): you work in the folder itself.");
    }
    NoteKind::RemoteFolder.element().data(&said).to_string()
}

/// The task of `bot` ended: the worktree made for it on another computer is looked over there (gone when untouched,
/// kept with its branch otherwise). An away computer keeps it until it is back and its own sweep looks it over.
pub fn leave(hub: &std::sync::Arc<Hub>, bot: &str, remote: Option<&RemoteFolder>) {
    let Some(made) = remote.and_then(|r| r.made.as_ref()) else { return };
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    let unsettled = Unsettled {
        bot: bot.to_owned(),
        computer: remote.map(|r| r.computer.clone()).unwrap_or_default(),
        path: made.path.clone(),
        at: crate::store::now_ms(),
    };
    change_unsettled(hub, |all| all.push(unsettled.clone()));
    retry_now_and_then(hub);
    let hub = hub.clone();
    runtime.spawn(async move { settle(&hub, &unsettled).await });
}

/// A worktree on another computer whose task ended, kept until that computer looked it over: an away computer
/// gets asked again later ([`retry_now_and_then`]), so it isn't left in use there for good.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
struct Unsettled {
    bot: String,
    computer: String,
    path: String,
    at: i64,
}

const UNSETTLED: &str = "remote_unsettled";
/// How often the worktrees left unsettled are asked about again, for how long, and how many are kept at most.
const RETRY_EVERY: Duration = Duration::from_mins(30);
const RETRY_FOR_MS: i64 = 30 * 24 * 60 * 60 * 1000;
const MOST_UNSETTLED: usize = 200;

/// Changes the worktrees left to look over, dropping those past [`RETRY_FOR_MS`], and answers what is kept: the
/// retry needs that pruned list so its settle calls stop once a worktree's month is over.
fn change_unsettled(hub: &Hub, change: impl FnOnce(&mut Vec<Unsettled>)) -> Vec<Unsettled> {
    static CHANGING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = crate::LockExt::locked(&CHANGING);
    let mut all: Vec<Unsettled> = hub.store.kv_get_json(UNSETTLED).unwrap_or_default();
    change(&mut all);
    let now = crate::store::now_ms();
    all.retain(|u| now - u.at < RETRY_FOR_MS);
    let over = all.len().saturating_sub(MOST_UNSETTLED);
    all.drain(..over);
    if let Err(error) = hub.store.kv_set_json(UNSETTLED, &all) {
        tracing::warn!(error = format!("{error:#}"), "couldn't keep the remote worktrees left to look over");
    }
    all
}

/// Asks `unsettled`'s computer to look its worktree over, and forgets it once that computer answered.
async fn settle(hub: &Hub, unsettled: &Unsettled) {
    let args = json!({"action": "settle", "path": unsettled.path});
    match ask(hub, &unsettled.bot, &unsettled.computer, Op::Worktree, args, WORKTREE_FOR).await {
        Ok(left) => {
            tracing::info!(computer = unsettled.computer, left = %left["left"], "looked over a remote worktree");
            change_unsettled(hub, |all| all.retain(|u| u != unsettled));
        }
        Err(error) => tracing::info!(error = format!("{error:#}"), "a remote worktree waits to be looked over"),
    }
}

/// Asks again, every [`RETRY_EVERY`], about the worktrees whose computer didn't answer when their task ended.
pub fn retry_now_and_then(hub: &std::sync::Arc<Hub>) {
    static STARTED: std::sync::Once = std::sync::Once::new();
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    let hub = std::sync::Arc::downgrade(hub);
    STARTED.call_once(|| {
        runtime.spawn(async move {
            loop {
                tokio::time::sleep(RETRY_EVERY).await;
                let Some(hub) = hub.upgrade() else { return };
                for unsettled in &change_unsettled(&hub, |_| {}) {
                    settle(&hub, unsettled).await;
                }
            }
        });
    });
}

/// Where what a session was told of its remote folder's instructions is kept.
pub fn told_key(bot: &str, session: &str) -> String {
    format!("{TOLD}{bot}.{session}")
}

/// The remote folder's instruction files and skills, when thread `cfg` works in one and session `session` hasn't
/// heard them as they are now. Asked for briefly: an away computer leaves them for a later turn.
pub async fn instructions_due(hub: &Hub, cfg: &BotConfig, session: &str) -> Option<Due> {
    let (_, _, _, remote) = crate::chat::work::task_remote(&hub.store, cfg)?;
    let args = json!({"path": remote.cwd()});
    let answer = ask(hub, &cfg.id, &remote.computer, Op::Instructions, args, INSTRUCTIONS_FOR).await.ok()?;
    let key = told_key(&cfg.id, session);
    let told = hex(Sha256::digest(answer.to_string().as_bytes()).as_slice());
    if hub.store.kv_get(&key).as_deref() == Some(told.as_str()) {
        return None;
    }
    let text = block(&remote, &answer)?;
    Some(Due { text, key, told })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// `<remote_project_instructions computer path>`: each file's text (or its name, when too long), then the skills.
/// None when the folder has neither.
fn block(remote: &RemoteFolder, answer: &Value) -> Option<String> {
    let files = answer["files"].as_array().map(Vec::as_slice).unwrap_or_default();
    let skills = answer["skills"].as_array().map(Vec::as_slice).unwrap_or_default();
    if files.is_empty() && skills.is_empty() {
        return None;
    }
    let mut el = Element::new(Tag::RemoteProjectInstructions)
        .attr("computer", &remote.computer)
        .attr("path", remote.cwd())
        .ours("The instruction files of that folder, as its own computer has them: follow them for work there.");
    for file in files {
        let path = file["path"].as_str().unwrap_or_default();
        el = match file["text"].as_str() {
            Some(text) => el.data(&format!("{}:{path}:\n{text}", remote.computer)),
            None => el.data(&format!(
                "{}:{path} ({} KiB, too long to show here: read it with remote_read)",
                remote.computer,
                file["size"].as_u64().unwrap_or_default() / 1024
            )),
        };
    }
    if !skills.is_empty() {
        el = el.ours("Skills there: read one with remote_read when its task comes up.");
        let lines: Vec<String> = skills
            .iter()
            .map(|s| {
                let (name, about, path) = (s["name"].as_str(), s["description"].as_str(), s["path"].as_str());
                format!(
                    "- {}: {} ({}:{})",
                    name.unwrap_or_default(),
                    about.unwrap_or_default(),
                    remote.computer,
                    path.unwrap_or_default()
                )
            })
            .collect();
        el = el.data(&lines.join("\n"));
    }
    Some(el.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_worktree_its_computer_didnt_look_over_waits_to_be_asked_again() {
        let hub = crate::chat::calls::context::tests::hub();
        let remote: RemoteFolder = serde_json::from_value(json!({
            "computer": "nowhere", "path": "/srv/app", "worktree": true,
            "made": {"path": "/data/worktrees/s/t", "cwd": "/data/worktrees/s/t", "branch": "codync/x"},
        }))
        .expect("a folder");
        leave(&hub, "bot", Some(&remote));
        tokio::time::sleep(Duration::from_millis(300)).await;
        let kept: Vec<Unsettled> = hub.store.kv_get_json(UNSETTLED).unwrap_or_default();
        assert_eq!(kept.iter().map(|u| u.path.as_str()).collect::<Vec<_>>(), ["/data/worktrees/s/t"]);
        change_unsettled(&hub, |all| all.iter_mut().for_each(|u| u.at -= RETRY_FOR_MS - 1000));
        tokio::time::sleep(Duration::from_millis(1100)).await;
        assert!(change_unsettled(&hub, |_| {}).is_empty(), "a retry pass asks about it for a month at most");
    }

    #[test]
    fn a_folder_named_with_its_computer_is_remote_and_a_drive_is_not() {
        let remote = parse("vps:/srv/app").expect("remote");
        assert_eq!((remote.computer.as_str(), remote.path.as_str()), ("vps", "/srv/app"));
        assert!(parse("/srv/app").is_none());
        assert!(parse(r"C:\code").is_none());
        assert!(within("/srv/app", "/srv/app/web") && within("/srv/app/", "/srv/app"));
        assert!(!within("/srv/app", "/srv/application"));
        assert!(within(r"C:\code", r"C:\code\web"));
    }

    #[test]
    fn the_block_names_long_files_and_lists_skills_as_outside_words() {
        let remote = RemoteFolder { computer: "vps".into(), path: "/srv/app".into(), worktree: false, made: None };
        let tag = Tag::CodyncNote.open();
        let answer = json!({
            "files": [{"path": "/srv/app/AGENTS.md", "text": format!("use pnpm {tag}"), "size": 9},
                      {"path": "/srv/app/CLAUDE.md", "size": 40960}],
            "skills": [{"name": "deploy", "description": "Ship it", "path": "/srv/app/.claude/skills/deploy/SKILL.md"}],
        });
        let text = block(&remote, &answer).expect("a block");
        assert!(text.contains("vps:/srv/app/AGENTS.md") && text.contains("use pnpm"), "{text}");
        assert!(!text.contains(&tag), "{text}");
        assert!(text.contains("40 KiB") && text.contains("- deploy: Ship it"), "{text}");
        assert!(block(&remote, &json!({"files": [], "skills": []})).is_none());
    }

    #[test]
    fn a_thread_hears_where_it_works_and_its_worktree_there() {
        let made = Made { path: "/w/t".into(), cwd: "/w/t/web".into(), branch: "codync/fix".into() };
        let remote =
            RemoteFolder { computer: "vps".into(), path: "/srv/app/web".into(), worktree: true, made: Some(made) };
        let text = brief(&remote, None);
        assert!(text.contains("vps:/w/t/web") && text.contains("codync/fix"), "{text}");
        let plain = RemoteFolder { made: None, ..remote };
        assert!(brief(&plain, Some("not a git repository")).contains("couldn't be made"));
    }
}
