//! The user switches what a thread of theirs runs on (`setThreadModel`), as they switch a bot's in its chat: the model
//! and its settings, and the agent and login with them. What they pick heads the thread's chain, with its bot's chain
//! behind it (`fallback::chain`): a pick that hits a limit falls back along the bot's chain and comes back to the pick
//! once it recovers. The task's setup keeps it (across a host restart too), so a thread still waiting starts on it, and
//! a thread already there is reconfigured, which starts its agent again on it (after a turn that runs). A thread on a
//! fallback takes the pick too: a model alone is a pick of the login it runs on. A pick of a login that rests ends the
//! rest, as Switch back does: the user asked for it. **Follow the bot** (`follow`) drops the pick, so the bot's own agent
//! heads the chain again. The conversation goes on: another login of the same agent reopens the session it was in where
//! its logins share their sessions, anything else starts a new session that hears a recap of the thread so far
//! (`agent::bot`'s handoff). Only that thread changes: its bot's setup stays as it is. An agent that isn't installed or a
//! login known to be signed out is refused, and nothing changes.

use super::archive;
use super::tasks::{self, Model, Setup, Task};
use super::thread::{Refused, writable};
use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::agent::fallback::login;
use crate::hub::Hub;
use crate::store::BotConfig;
use anyhow::Result;
use serde_json::Value;

/// An agent and the login it runs on (none: its default one), as the user picks them.
pub struct Agent {
    pub backend: String,
    pub login_profile: Option<String>,
}

/// What the user picks for a thread.
pub enum Pick {
    /// A model, on `Agent` when given (none: the login the thread runs on now).
    Model(Model, Option<Agent>),
    /// Follow the bot: its own agent, login and model head the thread's chain again.
    Follow,
}

/// What a switch changed, for analytics.
#[derive(Clone, Copy, Default, Debug)]
pub struct Switched {
    /// It runs on another agent now.
    pub agent: bool,
    /// It runs on another login now: another agent, or another login profile of the same one.
    pub login: bool,
    /// What the switch did to a fallback its thread was on.
    pub on_fallback: OnFallback,
}

/// What a switch did to the fallback its thread was on (`onFallback` in analytics).
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum OnFallback {
    /// It wasn't on one.
    #[default]
    No,
    /// It picked a model of the fallback's login, which heads its chain now.
    StepModel,
    /// It picked another agent or login, or followed the bot, and the thread moves to it.
    Left,
}

impl OnFallback {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::No => "no",
            Self::StepModel => "stepModel",
            Self::Left => "left",
        }
    }
}

/// Puts `bot`'s task `id` on `pick`; its thread, if it has one, runs on it from now on.
pub fn set_model(hub: &Hub, bot: &str, id: &str, pick: &Pick) -> Result<Switched> {
    // Read once, before the box's lock: whether the agent is installed and its logins signed in (a model alone stays
    // on the login the thread runs on).
    let agents = if matches!(pick, Pick::Model(_, None)) { Vec::new() } else { codync_agent::backends::list() };
    set_on(hub, bot, id, pick, &agents)
}

/// [`set_model`] with the computer's `agents` (`backends::list`).
fn set_on(hub: &Hub, bot: &str, id: &str, pick: &Pick, agents: &[Value]) -> Result<Switched> {
    if let Pick::Model(model, _) = pick {
        model.check()?;
    }
    let owner = hub.store.bot(bot)?.filter(|row| !row.deleted).map(|row| row.config);
    let Some(owner) = owner else { anyhow::bail!("unknown bot") };
    // As its threads start (`dispatch`): in Advisor mode on the threads' agent and chain.
    let chain = crate::agent::fallback::threads(&owner);
    // A thread that ended a while ago comes back into the box first, as a message to it does.
    archive::bring_back(hub, bot, id)?;
    // Under the box's lock, which a thread starts under from its row as saved then (`dispatch::begin`): the switch
    // reaches either that row or the actor it started.
    let switched = tasks::change(hub, bot, |tasks| {
        let task = tasks::find(tasks, id)?;
        writable(task)?;
        let thread = task.thread.as_deref().and_then(|t| hub.store.bot(t).ok().flatten()).filter(|row| !row.deleted);
        // What it runs on now: on a fallback, that step.
        let running = thread.as_ref().map(|row| running(hub, &row.config));
        let setup = picked(&task.setup, pick, running.as_ref());
        let switched = if let Some(row) = thread {
            switch(hub, &owner, &chain, row, &setup, agents, task)?
        } else {
            check(hub, &task.setup.over(&chain), &setup.over(&chain), agents)?
        };
        task.setup = setup;
        Ok(switched)
    })?;
    hub.emit_bot(bot);
    Ok(switched)
}

/// Thread `thread` as it runs now: the fallback step it is on, else its own agent.
fn running(hub: &Hub, thread: &BotConfig) -> BotConfig {
    crate::agent::fallback::effective(thread, crate::agent::bot::kept_step(&hub.store, thread))
}

/// `setup` with `pick`: a model with its agent and login (none named: the login of `running`, what the thread runs on
/// now, else the setup's own), or none of them to follow the bot.
fn picked(setup: &Setup, pick: &Pick, running: Option<&BotConfig>) -> Setup {
    let mut setup = setup.clone();
    match pick {
        Pick::Follow => setup.unpin(),
        Pick::Model(model, agent) => {
            let on = match (agent, running) {
                (Some(agent), _) => Some((agent.backend.clone(), agent.login_profile.clone())),
                (None, Some(run)) => Some((run.backend.clone(), run.login_profile.clone())),
                (None, None) => None,
            };
            if let Some((backend, profile)) = on {
                setup.backend = Some(backend);
                setup.login_profile = Some(profile.unwrap_or_default());
            }
            setup.model = Some(model.clone());
        }
    }
    setup
}

/// Puts thread `row` of `task` (of bot `owner`, whose threads' chain is `chain`) on `setup`, and its actor while it
/// runs: the thread moves to its new head now when idle, else on its next turn, and the head's rest ends.
fn switch(
    hub: &Hub,
    owner: &BotConfig,
    chain: &BotConfig,
    row: crate::store::BotRow,
    setup: &Setup,
    agents: &[Value],
    task: &Task,
) -> Result<Switched> {
    let (from, cfg, step, switched) = {
        // Saved and sent under one lock, as `fallbacks_changed` does, so a later change reaches the thread after this
        // one.
        let _g = hub.emit_lock.locked();
        let step = crate::agent::bot::kept_step(&hub.store, &row.config);
        let from = crate::agent::fallback::effective(&row.config, step);
        let mut cfg = head(&row.config, setup, chain);
        // A thread that ended may have lost the worktree it worked in: it goes back to its task's folder, as a message
        // to it does (`thread::back_to_folder`).
        if !std::path::Path::new(&cfg.cwd).is_dir() {
            cfg.cwd = task.folder(owner);
        }
        let mut switched = check(hub, &from, &cfg, agents)?;
        if step > 0 {
            switched.on_fallback = if switched.login { OnFallback::Left } else { OnFallback::StepModel };
        }
        hub.store.save_bot(&cfg)?;
        if hub.has_actor(&cfg.id) {
            hub.send_cmd(&cfg.id, Cmd::Reconfigure(Box::new(cfg.clone())))?;
            // The user picked it: its rest is over, and the thread goes to it now when idle (`switch_back`).
            if step > 0 || resting(hub, &cfg) {
                hub.send_cmd(&cfg.id, Cmd::SwitchBack)?;
            }
            return Ok(switched);
        }
        (from, cfg, step, switched)
    };
    // No actor runs it (under the box's lock, which a thread starts under): it starts again on its head, and the
    // handoff is owed here, its line written outside the emit lock, which writing an entry takes.
    crate::agent::fallback::end_rest(hub, &login(&cfg, 0));
    if step > 0 {
        crate::agent::bot::leave_fallback(hub, &cfg)?;
    }
    if switched.login {
        crate::agent::bot::owe_switch(hub, &from, &cfg, row.session_id)?;
    }
    Ok(switched)
}

/// Thread `thread` headed by `setup`'s pick (or, with none, by its bot's own agent, login and model from `chain`),
/// with `chain` behind it.
fn head(thread: &BotConfig, setup: &Setup, chain: &BotConfig) -> BotConfig {
    let mut cfg = if setup.pinned() {
        // Over the thread's own setup, so another agent's mode and Fast mode settle as it starts there.
        let base = BotConfig { fallbacks: Vec::new(), ..thread.clone() };
        let picked = Setup {
            backend: setup.backend.clone(),
            login_profile: setup.login_profile.clone(),
            model: setup.model.clone(),
            ..Setup::default()
        };
        picked.over(&base)
    } else {
        BotConfig {
            backend: chain.backend.clone(),
            command: chain.command.clone(),
            login_profile: chain.login_profile.clone(),
            model: chain.model.clone(),
            model_options: chain.model_options.clone(),
            fast_mode: chain.fast_mode,
            ..thread.clone()
        }
    };
    crate::agent::fallback::chain::follow(&mut cfg, chain);
    cfg
}

/// Whether the login heading `cfg`'s chain rests now.
fn resting(hub: &Hub, cfg: &BotConfig) -> bool {
    crate::agent::fallback::rest::get(&hub.store, &login(cfg, 0), crate::store::now_ms()).is_some()
}

/// Switch back for `bot`'s task `id`: its thread goes back to the agent heading its chain, whose rest ends, now when
/// idle (else on its next turn); one no actor runs starts there next time.
pub fn switch_back(hub: &Hub, bot: &str, id: &str) -> Result<()> {
    let Some(thread) = tasks::thread_of_task(&hub.store, bot, id) else { anyhow::bail!("this task has no thread") };
    if hub.has_actor(&thread) {
        return hub.send_cmd(&thread, Cmd::SwitchBack);
    }
    let Some(row) = hub.store.bot(&thread)?.filter(|row| !row.deleted) else { return Ok(()) };
    crate::agent::fallback::end_rest(hub, &login(&row.config, 0));
    let step = crate::agent::bot::kept_step(&hub.store, &row.config);
    if step == 0 {
        return Ok(());
    }
    let from = crate::agent::fallback::effective(&row.config, step);
    crate::agent::bot::leave_fallback(hub, &row.config)?;
    crate::agent::bot::owe_switch(hub, &from, &row.config, row.session_id)?;
    crate::analytics::agent_returned(hub, &row.config.backend, crate::analytics::Returned::Manual);
    hub.emit_bot(bot);
    Ok(())
}

/// Whether a thread moving from `was` to `run` may: its login profile is its agent's, and on another login, the agent
/// is installed and that login isn't known to be signed out. What changes.
fn check(hub: &Hub, was: &BotConfig, run: &BotConfig, agents: &[Value]) -> Result<Switched> {
    let switched = Switched {
        agent: run.backend != was.backend,
        login: login::of(run) != login::of(was),
        on_fallback: OnFallback::No,
    };
    if switched.login {
        let profile = crate::agent::login_profiles::of_bot(&hub.store, &run.backend, run);
        anyhow::ensure!(run.login_profile.as_deref() == profile, "unknown login profile");
        crate::hub::validate(run)?;
        ready(hub, run, agents)?;
    }
    Ok(switched)
}

/// Whether `run` can start here now: its login profile is its agent's, the agent is installed and the login isn't
/// known to be signed out.
pub(super) fn runs_here(hub: &Hub, run: &BotConfig, agents: &[Value]) -> bool {
    crate::agent::login_profiles::of_bot(&hub.store, &run.backend, run) == run.login_profile.as_deref()
        && ready(hub, run, agents).is_ok()
}

/// Refused unless `run`'s agent is installed and its login isn't known to be signed out (a check can be stale: only a
/// known "no" refuses). A custom command is the user's to run.
fn ready(hub: &Hub, run: &BotConfig, agents: &[Value]) -> Result<()> {
    if run.command.is_some() {
        return Ok(());
    }
    let name = crate::agent::fallback::name(&run.backend);
    let Some(agent) = agents.iter().find(|a| a["id"] == run.backend.as_str()).filter(|a| a["available"] == true) else {
        return Err(Refused::error("not_installed", format!("{name} isn't installed on this computer")));
    };
    let signed_out = match &run.login_profile {
        Some(id) => !crate::agent::login_profiles::find(&hub.store, id)?.account.signed_in,
        None => agent["signedIn"] == false,
    };
    if signed_out {
        let who = crate::agent::fallback::named(&hub.store, &run.backend, run.login_profile.as_deref());
        return Err(Refused::error("signed_out", format!("{who} is signed out: sign in to it first")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::store::BotConfig;
    use serde_json::{Value, json};
    use std::collections::BTreeMap;

    /// A folder that exists on every OS (switching a thread's login validates its workspace folder).
    fn folder() -> String {
        std::env::temp_dir().to_string_lossy().into_owned()
    }

    fn put(hub: &Hub, task: &Value) {
        let task = serde_json::from_value(task.clone()).expect("a task");
        tasks::change(hub, "b1", |tasks| {
            tasks.push(task);
            Ok(())
        })
        .expect("saved");
    }

    fn sonnet() -> Model {
        Model { id: Some("sonnet".into()), options: BTreeMap::from([("effort".into(), "high".into())]) }
    }

    #[test]
    fn a_threads_model_is_its_own_and_its_bots_stays() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", &folder())).expect("saved");
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", &folder()) };
        hub.store.save_bot(&thread).expect("saved");
        put(
            &hub,
            &json!({"id": "i1", "title": "Fix login", "brief": "x", "status": "working", "order": 1,
            "createdAt": 0, "thread": "thread-1", "source": {"kind": "user"}}),
        );
        put(
            &hub,
            &json!({"id": "i2", "title": "Later", "brief": "x", "status": "waiting", "order": 2, "createdAt": 0,
            "source": {"kind": "user"}}),
        );

        set_model(&hub, "b1", "i1", &Pick::Model(sonnet(), None)).expect("switched");
        set_model(&hub, "b1", "i2", &Pick::Model(sonnet(), None)).expect("switched before it started");

        let saved = hub.store.bot("thread-1").expect("read").expect("there").config;
        assert_eq!(
            (saved.model.as_deref(), saved.model_options.get("effort").map(String::as_str)),
            (Some("sonnet"), Some("high"))
        );
        assert_eq!(hub.store.bot("b1").expect("read").expect("there").config.model.as_deref(), Some("opus"));
        let rows = tasks::wire(&hub, &hub.store.bot("b1").expect("read").expect("there").config);
        let model = |at: usize| (rows[at]["model"]["id"].as_str(), rows[at]["model"]["options"]["effort"].as_str());
        assert_eq!(model(0), (Some("sonnet"), Some("high")), "its row shows the thread's model");
        assert_eq!(model(1), (Some("sonnet"), Some("high")), "a thread still waiting will start on it");
    }

    #[tokio::test]
    async fn a_running_thread_is_reconfigured_and_a_model_picked_on_a_fallback_heads_its_chain() {
        let hub = hub();
        let codex = crate::store::Fallback { backend: "codex".into(), ..Default::default() };
        hub.store
            .save_bot(&BotConfig { fallbacks: vec![codex.clone()], ..bot("b1", "Mika", &folder()) })
            .expect("saved");
        let thread =
            BotConfig { thread_of: Some("b1".into()), fallbacks: vec![codex], ..bot("thread-1", "Mika", &folder()) };
        hub.store.save_bot(&thread).expect("saved");
        put(
            &hub,
            &json!({"id": "i1", "title": "Fix login", "brief": "x", "status": "working", "order": 1,
            "createdAt": 0, "thread": "thread-1", "source": {"kind": "user"}}),
        );
        let mut actor = hub.attach_bot_for_test("thread-1");

        set_model(&hub, "b1", "i1", &Pick::Model(sonnet(), None)).expect("switched");
        let Ok(Cmd::Reconfigure(cfg)) = actor.try_recv() else { panic!("the running thread is reconfigured") };
        assert_eq!(
            (cfg.model.as_deref(), cfg.model_options.get("effort").map(String::as_str)),
            (Some("sonnet"), Some("high"))
        );
        assert_eq!(cfg.fallbacks.len(), 1, "its chain stays behind it");

        // On its Codex fallback, a model alone is a pick of Codex: Codex · o4 heads the thread's chain, Claude Code
        // behind it, and the thread moves there now (Switch back, which an idle thread takes at once).
        hub.store.kv_set("fallback.on.thread-1", &login(&thread, 1)).expect("saved");
        let o4 = Model { id: Some("o4".into()), options: BTreeMap::new() };
        let switched = set_model(&hub, "b1", "i1", &Pick::Model(o4.clone(), None)).expect("picked");
        assert_eq!((switched.on_fallback, switched.agent, switched.login), (OnFallback::StepModel, false, false));
        let Ok(Cmd::Reconfigure(cfg)) = actor.try_recv() else { panic!("the running thread is reconfigured") };
        assert_eq!((cfg.backend.as_str(), cfg.model.as_deref()), ("codex", Some("o4")));
        assert_eq!(
            (cfg.fallbacks[0].backend.as_str(), cfg.fallbacks[0].model.as_deref()),
            ("claude", Some("opus")),
            "the bot's own agent is behind the pick"
        );
        assert!(matches!(actor.try_recv(), Ok(Cmd::SwitchBack)));
        let task = tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == "i1").expect("there");
        assert_eq!((task.setup.backend.as_deref(), task.setup.model.as_ref()), (Some("codex"), Some(&o4)));
        assert!(task.setup.pinned());

        // Follow the bot: Claude Code heads the chain again, Codex behind it.
        let switched = set_model(&hub, "b1", "i1", &Pick::Follow).expect("followed");
        assert!(switched.agent && switched.login);
        let Ok(Cmd::Reconfigure(cfg)) = actor.try_recv() else { panic!("reconfigured") };
        assert_eq!(
            (cfg.backend.as_str(), cfg.model.as_deref(), cfg.fallbacks[0].backend.as_str()),
            ("claude", Some("opus"), "codex")
        );
        let task = tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == "i1").expect("there");
        assert!(!task.setup.pinned());
    }

    #[tokio::test]
    async fn a_thread_on_a_fallback_goes_back_to_another_login_picked() {
        let hub = box_with_a_thread();
        let mut cfg = thread(&hub).config;
        cfg.fallbacks = vec![crate::store::Fallback { backend: "codex".into(), ..Default::default() }];
        hub.store.save_bot(&cfg).expect("saved");
        // The login it goes back to was resting: picking it ends that, as Switch back does.
        let picked = login::key("claude", None, Some("p1"));
        let now = crate::store::now_ms();
        crate::agent::fallback::rest::record(
            &hub.store,
            &picked,
            crate::agent::fallback::Reason::UsageLimit,
            now,
            Some(now + 3_600_000),
        );
        hub.store.kv_set("fallback.on.thread-1", &login(&cfg, 1)).expect("saved");
        hub.store.set_session("thread-1", Some("codex-session")).expect("saved");
        let rows = || tasks::wire(&hub, &hub.store.bot("b1").expect("read").expect("there").config);
        assert_eq!((&rows()[0]["runsOn"], &rows()[0]["loginProfile"]), (&json!("codex"), &Value::Null));

        // No actor runs it: it starts again on the other Claude Code login, told what the fallback did.
        let switched = set_on(&hub, "b1", "i1", &Pick::Model(opus(), Some(on("claude", Some("p1")))), &agents())
            .expect("switched");
        assert!(switched.agent && switched.login, "from the fallback it ran on");
        assert_eq!(switched.on_fallback, OnFallback::Left);
        assert_eq!((&rows()[0]["runsOn"], &rows()[0]["loginProfile"]), (&json!("claude"), &json!("p1")));
        assert!(crate::agent::fallback::rest::get(&hub.store, &picked, now).is_none(), "its rest is over");
        assert!(hub.store.kv_get("fallback.on.thread-1").is_none(), "off the fallback");
        assert_eq!(owed(&hub)["from"], "codex");
        assert_eq!(thread(&hub).session_id, None, "Claude Code can't open Codex's session");

        // A running one is reconfigured and moves to the login picked, its rest over.
        hub.store.kv_set("fallback.on.thread-1", &login(&thread(&hub).config, 1)).expect("saved");
        let mut actor = hub.attach_bot_for_test("thread-1");
        let switched =
            set_on(&hub, "b1", "i1", &Pick::Model(opus(), Some(on("claude", None))), &agents()).expect("switched");
        // The login of the fallback it runs on (the bot's own, behind the pick): a pick of that step.
        assert_eq!(switched.on_fallback, OnFallback::StepModel);
        let Ok(Cmd::Reconfigure(cfg)) = actor.try_recv() else { panic!("reconfigured") };
        assert_eq!(cfg.login_profile, None);
        assert!(matches!(actor.try_recv(), Ok(Cmd::SwitchBack)), "it goes back to its own login");
    }

    #[test]
    fn a_pick_heads_the_thread_through_its_bots_changes() {
        let hub = box_with_a_thread();
        let codex = crate::store::Fallback { backend: "codex".into(), model: Some("gpt".into()), ..Default::default() };
        let mut owner = hub.store.bot("b1").expect("read").expect("there").config;
        owner.fallbacks = vec![codex.clone()];
        hub.store.save_bot(&owner).expect("saved");
        let agents = [json!({"id": "codex", "available": true, "signedIn": true})];
        let o4 = Model { id: Some("o4".into()), options: BTreeMap::from([("effort".into(), "low".into())]) };
        set_on(&hub, "b1", "i1", &Pick::Model(o4, Some(on("codex", None))), &agents).expect("picked");

        // The bot's settings change, and with them its threads' chain: the pick still heads it, the bot's chain behind.
        owner.computer = !owner.computer;
        owner.fallbacks.push(crate::store::Fallback { backend: "gemini".into(), ..Default::default() });
        hub.store.save_bot(&owner).expect("saved");
        crate::chat::work::bot_changed(&hub, &owner);
        let cfg = thread(&hub).config;
        assert_eq!((cfg.backend.as_str(), cfg.model.as_deref()), ("codex", Some("o4")));
        let behind: Vec<&str> = cfg.fallbacks.iter().map(|f| f.backend.as_str()).collect();
        assert_eq!(behind, ["claude", "gemini"]);
        assert_eq!(cfg.computer, owner.computer, "the rest follows the bot");
    }

    #[test]
    fn a_thread_on_a_fallback_names_the_login_it_runs_on() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", &folder())).expect("saved");
        let fallback = |profile: Option<&str>| crate::store::Fallback {
            backend: "claude".into(),
            login_profile: profile.map(str::to_owned),
            ..Default::default()
        };
        let thread = BotConfig {
            thread_of: Some("b1".into()),
            fallbacks: vec![fallback(None), fallback(Some("work"))],
            ..bot("thread-1", "Mika", &folder())
        };
        hub.store.save_bot(&thread).expect("saved");
        put(
            &hub,
            &json!({"id": "i1", "title": "Fix login", "brief": "x", "status": "working", "order": 1,
            "createdAt": 0, "thread": "thread-1", "source": {"kind": "user"}}),
        );
        let login_profile = |step: Option<usize>| {
            match step {
                Some(step) => hub.store.kv_set("fallback.on.thread-1", &login(&thread, step)).expect("saved"),
                None => hub.store.kv_delete("fallback.on.thread-1").expect("deleted"),
            }
            let rows = tasks::wire(&hub, &hub.store.bot("b1").expect("read").expect("there").config);
            rows[0]["loginProfile"].clone()
        };
        assert_eq!(login_profile(None), Value::Null, "its own agent's default login");
        assert_eq!(login_profile(Some(1)), Value::Null, "a fallback on the default login");
        assert_eq!(login_profile(Some(2)), json!("work"));
    }

    #[test]
    fn another_bots_request_and_an_unknown_task_keep_their_model() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", &folder())).expect("saved");
        put(
            &hub,
            &json!({"id": "r1", "title": "Asked", "brief": "x", "status": "waiting", "order": 1, "createdAt": 0,
            "source": {"kind": "request"}}),
        );
        assert!(
            set_model(&hub, "b1", "r1", &Pick::Model(sonnet(), None)).is_err(),
            "another bot's request is read only"
        );
        assert!(set_model(&hub, "b1", "nope", &Pick::Model(sonnet(), None)).is_err());
        let long = Model { id: Some("x".repeat(tasks::MAX_MODEL_TEXT + 1)), options: BTreeMap::new() };
        assert!(set_model(&hub, "b1", "r1", &Pick::Model(long, None)).is_err());
    }
    /// The computer's agents as `backends::list` names them: Claude Code signed in, Codex signed out, Gemini missing.
    fn agents() -> Vec<Value> {
        vec![
            json!({"id": "claude", "available": true, "signedIn": true}),
            json!({"id": "codex", "available": true, "signedIn": false}),
            json!({"id": "gemini", "available": false}),
        ]
    }

    fn on(backend: &str, login_profile: Option<&str>) -> Agent {
        Agent { backend: backend.into(), login_profile: login_profile.map(str::to_owned) }
    }

    fn opus() -> Model {
        Model { id: None, options: BTreeMap::new() }
    }

    /// Bot b1 with thread bot `thread-1` (on Claude Code, in session `s1`) working task i1, and task i2 waiting.
    fn box_with_a_thread() -> std::sync::Arc<Hub> {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", &folder())).expect("saved");
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", &folder()) };
        hub.store.save_bot(&thread).expect("saved");
        hub.store.set_session("thread-1", Some("s1")).expect("saved");
        put(
            &hub,
            &json!({"id": "i1", "title": "Fix login", "brief": "x", "status": "working", "order": 1,
            "createdAt": 0, "thread": "thread-1", "source": {"kind": "user"}}),
        );
        put(
            &hub,
            &json!({"id": "i2", "title": "Later", "brief": "x", "status": "waiting", "order": 2, "createdAt": 0,
            "source": {"kind": "user"}}),
        );
        crate::agent::login_profiles::tests::insert(&hub.store, &[("p1", "claude"), ("p2", "claude")]);
        crate::agent::login_profiles::note_signed_in(&hub.store, "p1", true);
        hub
    }

    fn thread(hub: &Hub) -> crate::store::BotRow {
        hub.store.bot("thread-1").expect("read").expect("there")
    }

    fn owed(hub: &Hub) -> Value {
        serde_json::from_str(&hub.store.kv_get("fallback.handoff.thread-1").expect("owed")).expect("a row")
    }

    #[test]
    fn a_thread_moved_to_another_agent_starts_a_new_session_told_the_thread_so_far() {
        let hub = box_with_a_thread();
        let codex = Agent { backend: "codex".into(), login_profile: None };
        let agents = [json!({"id": "codex", "available": true, "signedIn": true})];
        crate::chat::work::context_use::record(&hub, "thread-1", 176_000, 200_000);

        let switched = set_on(&hub, "b1", "i1", &Pick::Model(opus(), Some(codex)), &agents).expect("switched");
        assert!(switched.agent && switched.login);
        let row = thread(&hub);
        assert_eq!((row.config.backend.as_str(), row.session_id), ("codex", None), "Codex can't open Claude's session");
        assert_eq!(crate::chat::work::context_use::read(&hub.store, "thread-1"), None, "the new session starts empty");
        let owed = owed(&hub);
        assert_eq!((&owed["from"], &owed["session"], &owed["resume"]), (&json!("claude"), &json!("s1"), &json!(false)));
        let line = hub.store.entry(owed["line"].as_str().expect("a line")).expect("in the thread");
        assert_eq!(line.data["agentSwitch"]["state"], "pending");
        assert_eq!(line.data["text"], "Context handoff pending: Claude Code → Codex");
        let task = tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == "i1").expect("there");
        assert_eq!((task.setup.backend.as_deref(), task.setup.login_profile.as_deref()), (Some("codex"), Some("")));

        // A waiting thread starts on the agent picked.
        set_on(&hub, "b1", "i2", &Pick::Model(opus(), Some(on("codex", None))), &agents)
            .expect("switched before it started");
        let rows = tasks::wire(&hub, &hub.store.bot("b1").expect("read").expect("there").config);
        assert_eq!((&rows[1]["runsOn"], &rows[1]["agent"]), (&json!("codex"), &json!("codex")));
    }

    #[test]
    fn another_login_of_the_same_agent_reopens_the_session_it_was_in() {
        let hub = box_with_a_thread();
        crate::chat::work::context_use::record(&hub, "thread-1", 176_000, 200_000);
        set_on(&hub, "b1", "i1", &Pick::Model(opus(), Some(on("claude", Some("p1")))), &agents()).expect("switched");
        let row = thread(&hub);
        assert_eq!((row.config.login_profile.as_deref(), row.session_id.as_deref()), (Some("p1"), Some("s1")));
        assert_eq!(owed(&hub)["resume"], true, "the recap is only for when the session doesn't open");
        assert!(
            crate::chat::work::context_use::read(&hub.store, "thread-1").is_some(),
            "the same conversation goes on"
        );
        let rows = tasks::wire(&hub, &hub.store.bot("b1").expect("read").expect("there").config);
        assert_eq!(rows[0]["loginProfile"], "p1");
    }

    #[test]
    fn a_thread_whose_worktree_went_moves_back_to_its_folder_on_another_agent() {
        let hub = box_with_a_thread();
        let missing = std::env::temp_dir().join(format!("codync-no-such-worktree-{}", uuid::Uuid::new_v4()));
        let gone = BotConfig { cwd: missing.to_string_lossy().into_owned(), ..thread(&hub).config };
        hub.store.save_bot(&gone).expect("saved");
        let agents = [json!({"id": "codex", "available": true, "signedIn": true})];
        set_on(&hub, "b1", "i1", &Pick::Model(opus(), Some(on("codex", None))), &agents).expect("switched");
        let row = thread(&hub);
        assert_eq!((row.config.backend.as_str(), row.config.cwd.as_str()), ("codex", folder().as_str()));
    }

    #[tokio::test]
    async fn a_running_thread_restarts_on_the_agent_picked() {
        let hub = box_with_a_thread();
        let mut actor = hub.attach_bot_for_test("thread-1");
        let agents = [json!({"id": "codex", "available": true, "signedIn": true})];
        set_on(&hub, "b1", "i1", &Pick::Model(opus(), Some(on("codex", None))), &agents).expect("switched");
        let Ok(Cmd::Reconfigure(cfg)) = actor.try_recv() else { panic!("the running thread is reconfigured") };
        assert_eq!(cfg.backend, "codex");
        assert!(hub.store.kv_get("fallback.handoff.thread-1").is_none(), "its actor owes the recap");
    }

    #[test]
    fn an_agent_that_cant_run_the_thread_is_refused_and_nothing_changes() {
        let hub = box_with_a_thread();
        let refused = |agent| {
            let error = set_on(&hub, "b1", "i1", &Pick::Model(sonnet(), agent), &agents()).expect_err("refused");
            error.downcast_ref::<Refused>().map(|r| r.category)
        };
        assert_eq!(refused(Some(on("gemini", None))), Some("not_installed"));
        assert_eq!(refused(Some(on("codex", None))), Some("signed_out"));
        assert_eq!(refused(Some(on("claude", Some("p2")))), Some("signed_out"), "a login profile still signed out");
        let error = set_on(&hub, "b1", "i1", &Pick::Model(sonnet(), Some(on("codex", Some("p1")))), &agents())
            .expect_err("refused");
        assert!(error.to_string().contains("unknown login profile"), "{error}");
        let row = thread(&hub);
        assert_eq!((row.config.backend.as_str(), row.config.model.as_deref()), ("claude", Some("opus")));
        assert_eq!(row.session_id.as_deref(), Some("s1"));
        assert!(hub.store.kv_get("fallback.handoff.thread-1").is_none());
        let task = tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == "i1").expect("there");
        assert_eq!(task.setup, Setup::default());
    }
}
