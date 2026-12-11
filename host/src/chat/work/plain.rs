//! Threads without a bot ([threads without a bot](../../../../docs/features/work.md#threads-without-a-bot)): the
//! user runs an agent on its own, with the folder, approvals and model they choose. Their tasks wait in one box of
//! the computer's, a hidden bot that is never a bot to the user (`BotConfig::plain`), so they are steered, stopped
//! and listed as any thread is. What the box's threads run on is each one's `Setup`.

use super::tasks::{Setup, Task};
use crate::LockExt;
use crate::hub::Hub;
use crate::store::{MAX_THREADS, Store};
use anyhow::{Context, Result};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// What an app from before this box shows where it lists hidden bots.
const NAME: &str = "Agents";

/// Where the folders of threads without a bot are kept.
fn folders() -> PathBuf {
    crate::service::data_dir().join("threads")
}

/// The folder of its own a thread without a bot works in when the user picks none, for its task `task`: made as the
/// task is added, versioned as a bot's own folder is (`agent::versions`), never given a worktree
/// (`workspace::own_folder`), and removed with its task: when the user drops it, or `threadKeepDays` deletes it with
/// its transcript (`archive::prune`).
pub(super) fn own_folder(task: &str) -> Result<PathBuf> {
    // Only ids the host issued become folder names.
    uuid::Uuid::parse_str(task).context("not an id Codync issued")?;
    Ok(folders().join(task))
}

/// Whether `folder` is the own folder of a thread without a bot.
pub fn is_own_folder(folder: &str) -> bool {
    Path::new(folder).parent() == Some(folders().as_path())
}

/// `tasks` leave the box for good: the own folders of the threads without a bot among them go, with what is in them.
pub(super) fn forget_folders(tasks: &[Task]) {
    let mine = |task: &Task| own_folder(&task.id).ok().filter(|dir| task.setup.cwd.as_deref() == dir.to_str());
    let dirs: Vec<PathBuf> = tasks.iter().filter_map(mine).collect();
    if dirs.is_empty() {
        return;
    }
    let remove = move || {
        for dir in dirs.iter().filter(|dir| dir.exists()) {
            if let Err(error) = std::fs::remove_dir_all(dir) {
                tracing::warn!(dir = %dir.display(), error = format!("{error:#}"), "couldn't remove a thread's own folder");
            }
        }
    };
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) => drop(runtime.spawn_blocking(remove)),
        Err(_) => remove(),
    }
}

/// The box's id, if the computer has one.
fn find(store: &Store) -> Result<Option<String>> {
    Ok(store.bots()?.into_iter().find(|b| !b.deleted && b.config.plain).map(|b| b.config.id))
}

/// The computer's box for threads without a bot, made the first time one starts: hidden, in the user's home
/// folder, with no connectors, skills, shared memory or alerts of its own, and as many threads at once as a bot
/// may have. The harness's own memory stays the agent's.
pub async fn owner(hub: &Arc<Hub>) -> Result<String> {
    if let Some(id) = find(&hub.store)? {
        return Ok(id);
    }
    let home = dirs::home_dir().context("no home folder")?.to_string_lossy().into_owned();
    let defaults = json!({"name": NAME, "connectors": [], "skills": [], "cwd": home});
    let mut cfg = crate::agent::new_bot::with_defaults(hub, defaults).await?;
    cfg.plain = true;
    cfg.hidden = true;
    cfg.notify = Some(false);
    cfg.offered_to_network = false;
    cfg.reachable_by_assistants = false;
    cfg.self_fallbacks = false;
    cfg.shared_memory = Some(false);
    cfg.harness_memory = true;
    cfg.max_threads = Some(MAX_THREADS);
    let hub = hub.clone();
    tokio::task::spawn_blocking(move || {
        // Two threads started at once make one box.
        static MAKING: Mutex<()> = Mutex::new(());
        let _g = MAKING.locked();
        if let Some(id) = find(&hub.store)? {
            return Ok(id);
        }
        let made = hub.create_bot(cfg)?;
        made["id"].as_str().map(str::to_owned).context("the box has no id")
    })
    .await?
}

/// Where what the last thread without a bot started on is kept: its agent, login, model and approvals.
const LAST: &str = "plain.lastThread";

/// What of `setup` the next thread without a bot starts on: its agent, login, model and approvals (its folder is
/// its own).
fn kept(setup: &Setup) -> Setup {
    Setup {
        backend: setup.backend.clone(),
        login_profile: setup.login_profile.clone(),
        model: setup.model.clone(),
        approval: setup.approval.clone(),
        ..Setup::default()
    }
}

/// Forgets the kept setup when it names `canonical` (its agent was uninstalled): the next thread without a
/// bot starts on the app's default then, not on an agent that is no longer here.
pub(crate) fn forget_last(store: &Store, canonical: &str) {
    let kept = kept_last(store).and_then(|setup| setup.backend);
    if kept.is_some_and(|backend| codync_agent::backends::agent_id(&backend) == canonical)
        && let Err(error) = store.kv_delete(LAST)
    {
        tracing::warn!(error = format!("{error:#}"), "couldn't forget the last thread without a bot's agent");
    }
}

/// The last thread without a bot's setup as kept, if any.
fn kept_last(store: &Store) -> Option<Setup> {
    store.kv_get(LAST).and_then(|last| serde_json::from_str(&last).ok())
}

/// Whether a thread without a bot starts on `setup` as the last one did, for analytics (`work_added`'s `lastChoice`).
pub(super) fn is_last(store: &Store, setup: &Setup) -> bool {
    kept_last(store).is_some_and(|last| last == kept(setup))
}

/// The user started a thread without a bot on `setup`: the next one starts on what of it is [`kept`] ([`last`]).
pub(super) fn remember(store: &Store, setup: &Setup) {
    let saved =
        serde_json::to_string(&kept(setup)).map_err(anyhow::Error::from).and_then(|last| store.kv_set(LAST, &last));
    if let Err(error) = saved {
        tracing::warn!(error = format!("{error:#}"), "couldn't keep what a thread without a bot started on");
    }
}

/// What the last thread without a bot started on, for the next one to start on; none when there was none, or its
/// agent isn't installed, is turned off for new picks, or its login is signed out or gone now (the app's own
/// default then).
pub fn last(hub: &Hub) -> Result<Option<Setup>> {
    last_on(hub, &codync_agent::backends::list())
}

/// [`last`] with the computer's `agents` (`backends::list`).
fn last_on(hub: &Hub, agents: &[serde_json::Value]) -> Result<Option<Setup>> {
    let Some(last) = kept_last(&hub.store) else { return Ok(None) };
    if last.backend.as_deref().is_some_and(|backend| {
        crate::agent::agents::disabled_set(&hub.store).contains(codync_agent::backends::agent_id(backend))
    }) {
        return Ok(None);
    }
    let Some(owner) = find(&hub.store)?.map(|id| hub.store.bot(&id)).transpose()?.flatten() else { return Ok(None) };
    Ok(super::thread_model::runs_here(hub, &last.over(&owner.config), agents).then_some(last))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::BotConfig;

    #[test]
    fn a_thread_without_a_bot_starts_on_what_the_last_one_did_while_it_can_run() {
        let hub = crate::chat::calls::context::tests::hub();
        let agents = |claude: bool| serde_json::json!([{"id": "claude", "available": claude, "signedIn": true}]);
        let agents = |claude| agents(claude).as_array().cloned().expect("a list");
        assert!(last_on(&hub, &agents(true)).expect("read").is_none(), "nothing started yet");
        let plain = BotConfig { plain: true, ..crate::chat::calls::context::tests::bot("box", "Agents", "/tmp") };
        hub.store.save_bot(&plain).expect("saved");
        let model =
            super::super::tasks::Model { id: Some("sonnet".into()), options: std::collections::BTreeMap::new() };
        let started = Setup {
            backend: Some("claude".into()),
            login_profile: Some(String::new()),
            model: Some(model),
            cwd: Some("/tmp/somewhere".into()),
            ..Setup::default()
        };
        remember(&hub.store, &started);
        assert!(is_last(&hub.store, &Setup { cwd: Some("/elsewhere".into()), ..started.clone() }), "its folder aside");
        let last = last_on(&hub, &agents(true)).expect("read").expect("remembered");
        assert_eq!(last, Setup { cwd: None, ..started }, "all but its folder");
        assert!(last_on(&hub, &agents(false)).expect("read").is_none(), "its agent went: the app's default");
        let signed_out = serde_json::json!([{"id": "claude", "available": true, "signedIn": false}]);
        let signed_out = signed_out.as_array().cloned().expect("a list");
        assert!(last_on(&hub, &signed_out).expect("read").is_none(), "its login signed out: the app's default");
        remember(&hub.store, &Setup { login_profile: Some("gone".into()), ..last });
        assert!(last_on(&hub, &agents(true)).expect("read").is_none(), "its login went: the app's default");
    }

    #[test]
    fn a_thread_without_a_bot_works_in_its_own_folder_which_never_gets_a_worktree() {
        let task = uuid::Uuid::new_v4().to_string();
        let own = own_folder(&task).expect("a folder").to_string_lossy().into_owned();
        assert!(is_own_folder(&own) && !is_own_folder(&format!("{own}/sub")) && !is_own_folder("/tmp"));
        assert!(own_folder("../x").is_err(), "only ids become folder names");
        let thread = BotConfig {
            plain: true,
            thread_of: Some("box".into()),
            ..crate::chat::calls::context::tests::bot("thread-1", "Agents", &own)
        };
        assert_eq!(crate::agent::workspace::own_folder(&thread), Some(PathBuf::from(&own)), "versioned, no worktree");
        let picked = BotConfig { cwd: "/tmp".into(), ..thread.clone() };
        assert!(crate::agent::workspace::own_folder(&picked).is_none(), "a folder the user picked is theirs");
        let bots = BotConfig { plain: false, ..thread };
        assert!(crate::agent::workspace::own_folder(&bots).is_none(), "only a thread without a bot");
    }
}
