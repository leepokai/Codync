//! Git worktrees this computer made for another computer's threads (the `worktree` op): made from a granted folder
//! with the same code as a local thread's (`chat::work::worktree`), under Codync's worktrees folder, and looked over
//! the same way when the thread ends (gone when untouched, kept with its branch otherwise). Each is remembered with
//! the bot it was made for, whose grant covers it while it still covers the folder it was made from.

use super::grants::Grant;
use super::jobs::Owner;
use crate::LockExt;
use crate::chat::work::{self, Worktree};
use crate::hub::Hub;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Mutex;

const KV: &str = "remote_worktrees";
/// Worktrees kept for one bot at once.
const MAX_PER_BOT: usize = 50;

static CHANGING: Mutex<()> = Mutex::new(());

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct Made {
    computer_id: String,
    bot: String,
    /// The id its worktrees' folder is named by here (`worktrees/<space>/<task>`).
    space: String,
    worktree: Worktree,
}

impl Made {
    fn is_of(&self, owner: &Owner) -> bool {
        self.computer_id == owner.computer_id && self.bot == owner.bot
    }

    /// Its folder is still here (Codync's sweep removes a kept one once its commits are merged).
    fn is_here(&self) -> bool {
        Path::new(&self.worktree.path).is_dir()
    }
}

fn all(hub: &Hub) -> Vec<Made> {
    hub.store.kv_get_json(KV).unwrap_or_default()
}

fn save(hub: &Hub, made: &[Made]) -> Result<()> {
    hub.store.kv_set_json(KV, &made)
}

/// The worktrees made for `owner` from a folder `grant` still holds: its grant covers them too, each as far as the
/// broadest granted folder holding its source reaches in the repository (a grant of `/repo/web` covers
/// `<worktree>/web`, not the whole checkout; with `/repo` granted too, the whole of it).
pub fn covered(hub: &Hub, owner: &Owner, grant: &Grant) -> Vec<String> {
    all(hub)
        .into_iter()
        .filter(|m| m.is_of(owner) && m.is_here())
        .filter_map(|m| {
            let source = m.worktree.source.as_deref()?;
            reach(&m.worktree, source, broadest(&grant.folders, source)?)
        })
        .collect()
}

/// The broadest of `folders` that holds `source` (granted `/repo/web` and `/repo`, the whole repository counts).
fn broadest<'a>(folders: &'a [String], source: &str) -> Option<&'a str> {
    folders
        .iter()
        .filter(|f| Path::new(source).starts_with(f))
        .min_by_key(|f| Path::new(f).components().count())
        .map(String::as_str)
}

/// The part of `worktree` (made of `source`) that granted `folder` stands for: the whole of it when the folder holds
/// the repository's top, else the same place under its top.
fn reach(worktree: &Worktree, source: &str, folder: &str) -> Option<String> {
    let path = Path::new(&worktree.path);
    let below = Path::new(&worktree.cwd).strip_prefix(path).ok()?;
    let top = Path::new(source).ancestors().nth(below.components().count())?;
    match Path::new(folder).strip_prefix(top) {
        Ok(inner) if !inner.as_os_str().is_empty() => Some(path.join(inner).to_string_lossy().into_owned()),
        _ => Some(worktree.path.clone()),
    }
}

/// The task ids of the worktrees made here for other computers' threads still working in them, by the folder they
/// are in: Codync's own sweep of worktrees no local task knows leaves them alone (a kept one it looks over as its own).
pub fn tasks_in(hub: &Hub, space: &str) -> Vec<String> {
    all(hub)
        .into_iter()
        .filter(|m| m.space == space && m.worktree.left == work::Left::InUse)
        .filter_map(|m| Path::new(&m.worktree.path).file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect()
}

/// `worktree {action: "add", path, task, title}`: a worktree of the repository `path` (inside the grant) is in, for
/// the caller's thread `task`. `{action: "settle", path}`: its thread ended; it goes when untouched.
pub async fn op(hub: &Hub, owner: &Owner, inside: Option<String>, args: &Value) -> Result<Value> {
    match args["action"].as_str() {
        Some("add") => add(hub, owner, &inside.context("`path` is required")?, args).await,
        Some("settle") => settle(hub, owner, args["path"].as_str().context("`path` is required")?).await,
        _ => anyhow::bail!("`action` is add or settle"),
    }
}

async fn add(hub: &Hub, owner: &Owner, folder: &str, args: &Value) -> Result<Value> {
    let task = args["task"].as_str().context("`task` is required")?;
    uuid::Uuid::parse_str(task).context("`task` is the thread's task id")?;
    let title = args["title"].as_str().unwrap_or("work");
    let space = {
        let made = all(hub);
        anyhow::ensure!(
            made.iter().filter(|m| m.is_of(owner) && m.is_here()).count() < MAX_PER_BOT,
            "{MAX_PER_BOT} worktrees made for this bot are still here: let their threads end first"
        );
        made.iter().find(|m| m.is_of(owner)).map_or_else(|| uuid::Uuid::new_v4().to_string(), |m| m.space.clone())
    };
    let worktree = work::create_worktree(folder, &space, task, title, args["worktreeName"].as_str()).await?;
    {
        let _one = CHANGING.locked();
        let mut made = all(hub);
        // Those whose folders the sweep removed are forgotten, so they never count against the limit.
        made.retain(Made::is_here);
        made.push(Made {
            computer_id: owner.computer_id.clone(),
            bot: owner.bot.clone(),
            space,
            worktree: worktree.clone(),
        });
        save(hub, &made)?;
    }
    Ok(json!({"path": worktree.path, "cwd": worktree.cwd, "branch": worktree.branch}))
}

async fn settle(hub: &Hub, owner: &Owner, path: &str) -> Result<Value> {
    let found = all(hub).into_iter().find(|m| m.is_of(owner) && m.worktree.path == path);
    // Already looked over (a retry whose first answer was lost): nothing is left of it here.
    let Some(made) = found else { return Ok(json!({"left": work::Left::Gone})) };
    let left = work::settle_worktree(Some(hub), &made.worktree).await;
    let _one = CHANGING.locked();
    let mut made = all(hub);
    // A kept one stays covered by the grant, for the bot to go on with, until the sweep finds its commits merged.
    made.retain(|m| !(m.is_of(owner) && m.worktree.path == path) || left == work::Left::Kept);
    for m in made.iter_mut().filter(|m| m.is_of(owner) && m.worktree.path == path) {
        m.worktree.left = left;
    }
    save(hub, &made)?;
    Ok(json!({"left": left}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn looking_over_a_worktree_already_gone_answers_gone() {
        let hub = crate::chat::calls::context::tests::hub();
        let owner = Owner { computer_id: uuid::Uuid::new_v4().to_string(), bot: "lead".into() };
        let answer = op(&hub, &owner, None, &json!({"action": "settle", "path": "/nowhere"})).await.expect("answered");
        assert_eq!(answer["left"], json!(work::Left::Gone), "a retry after a lost answer finds nothing to do");
    }

    #[test]
    fn the_broadest_granted_folder_holding_the_source_decides() {
        let folders = ["/repo/web".to_owned(), "/repo".to_owned(), "/other".to_owned()];
        assert_eq!(broadest(&folders, "/repo/web"), Some("/repo"), "listed narrow first, the whole repo still wins");
        assert_eq!(broadest(&folders[..1], "/repo/web"), Some("/repo/web"));
        assert_eq!(broadest(&folders, "/elsewhere"), None);
    }

    #[test]
    fn a_worktree_of_a_granted_subfolder_is_covered_only_there() {
        let made = |cwd: &str| -> Worktree {
            serde_json::from_value(json!({"branch": "b", "path": "/data/worktrees/s/t", "cwd": cwd, "base": "0"}))
                .expect("a worktree")
        };
        let sub = made("/data/worktrees/s/t/web");
        let web = Path::new("/data/worktrees/s/t").join("web").to_string_lossy().into_owned();
        assert_eq!(reach(&sub, "/repo/web", "/repo/web"), Some(web));
        assert_eq!(reach(&sub, "/repo/web", "/repo").as_deref(), Some("/data/worktrees/s/t"), "the whole repo granted");
        assert_eq!(reach(&sub, "/repo/web", "/").as_deref(), Some("/data/worktrees/s/t"));
        let top = made("/data/worktrees/s/t");
        assert_eq!(reach(&top, "/repo", "/repo").as_deref(), Some("/data/worktrees/s/t"));
    }
    use std::time::Duration;

    #[tokio::test]
    async fn a_worktree_made_for_another_computer_is_covered_by_its_grant_and_goes_untouched() {
        if crate::git::program().await.is_none() {
            return;
        }
        let hub = crate::chat::calls::context::tests::hub();
        let repo = std::env::temp_dir().join(format!("codync-remote-wt-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&repo).expect("made");
        std::fs::write(repo.join("index.html"), "hi").expect("written");
        let repo = dunce::canonicalize(&repo).expect("real");
        let limit = Duration::from_secs(30);
        for args in
            [&["init", "-q"][..], &["add", "."], &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "1"]]
        {
            crate::git::run(&repo, args, limit).await.expect("git");
        }
        let folder = repo.to_string_lossy().into_owned();
        let owner = Owner { computer_id: uuid::Uuid::new_v4().to_string(), bot: "lead".into() };
        let grant = Grant { files: true, folders: vec![folder.clone()], ..Grant::default() };
        let task = uuid::Uuid::new_v4().to_string();
        let args = json!({"action": "add", "task": task, "title": "Fix login", "worktreeName": "fix/login"});
        let made = op(&hub, &owner, Some(folder.clone()), &args).await.expect("made");
        assert_eq!(made["branch"], "fix/login");
        let path = made["path"].as_str().expect("a path").to_owned();
        assert_eq!(covered(&hub, &owner, &grant), std::slice::from_ref(&path));
        let saved = Grant {
            network: "n".into(),
            computer_id: owner.computer_id.clone(),
            computer: "laptop".into(),
            bot: owner.bot.clone(),
            shell: true,
            ..grant.clone()
        };
        super::super::grants::set(&hub, saved).expect("granted");
        let theirs = super::super::grant_of(&hub, &owner).expect("a grant");
        let fence = super::super::files::Fence::new(&theirs);
        let file = Path::new(&path).join("notes.md").to_string_lossy().into_owned();
        super::super::files::write(&fence, &json!({"path": file, "content": "hi"})).expect("written in its worktree");
        let read = super::super::files::read(&fence, &json!({"path": file})).expect("read in its worktree");
        assert!(read.result.to_string().contains("hi"), "{}", read.result);
        if cfg!(unix) {
            let args = json!({"command": "cat notes.md", "cwd": path});
            let call = uuid::Uuid::new_v4().to_string();
            let ran = super::super::jobs::bash(&theirs, owner.clone(), &call, &args, std::future::pending());
            let Ok(super::super::jobs::Ran::Answered(state)) = ran.await else { panic!("the command ran") };
            assert_eq!(state["exitCode"], 0, "{state}");
            assert!(state["output"].as_str().is_some_and(|o| o.contains("hi")), "{state}");
        }
        let elsewhere = crate::service::data_dir().join("token").to_string_lossy().into_owned();
        assert!(
            super::super::files::read(&fence, &json!({"path": elsewhere})).is_err(),
            "the rest of the data folder stays private"
        );
        std::fs::remove_file(format!("{path}/notes.md")).expect("removed");
        let other = Owner { bot: "helper".into(), ..owner.clone() };
        assert_eq!(covered(&hub, &other, &grant), Vec::<String>::new(), "another bot's grant doesn't cover it");
        assert_eq!(
            covered(&hub, &owner, &Grant::default()),
            Vec::<String>::new(),
            "nor once its folder left the grant"
        );
        let mut stale = all(&hub);
        let gone = stale[0].clone();
        stale.extend((0..MAX_PER_BOT).map(|n| {
            let mut m = gone.clone();
            m.worktree.path = format!("{}-swept-{n}", gone.worktree.path);
            m
        }));
        save(&hub, &stale).expect("saved");
        let second = json!({"action": "add", "task": uuid::Uuid::new_v4().to_string(), "title": "Next"});
        let next = op(&hub, &owner, Some(folder), &second).await.expect("swept ones don't count against the limit");
        assert_eq!(all(&hub).len(), 2, "and are forgotten");
        let next = next["path"].as_str().expect("a path").to_owned();
        op(&hub, &owner, None, &json!({"action": "settle", "path": next})).await.expect("settled");
        let settled = op(&hub, &owner, None, &json!({"action": "settle", "path": path})).await.expect("settled");
        assert_eq!(settled["left"], "removed");
        assert_eq!(covered(&hub, &owner, &grant), Vec::<String>::new());
        std::fs::remove_dir_all(repo).ok();
    }
}
