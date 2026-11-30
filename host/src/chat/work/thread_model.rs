//! The user switches what a thread of theirs runs on (`setThreadModel`), as they switch a bot's in its chat: the model
//! and its settings, and the agent and login with them. The task's setup takes it, so a thread still waiting starts on
//! it, and a thread already there is reconfigured, which starts its agent again on it (after a turn that runs). The
//! conversation goes on: another login of the same agent reopens the session it was in where its logins share their
//! sessions, anything else starts a new session that hears a recap of the thread so far (`agent::bot`'s handoff),
//! kept across a host restart. Only that thread changes: its bot's setup stays as it is. A thread on a fallback agent
//! keeps that step's model, and its row names no model to switch until it is back on its own. An agent that isn't
//! installed or a login known to be signed out is refused, and nothing changes.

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

/// What a switch changed, for analytics.
#[derive(Clone, Copy, Default, Debug)]
pub struct Switched {
    /// It runs on another agent now.
    pub agent: bool,
    /// It runs on another login now: another agent, or another login profile of the same one.
    pub login: bool,
}

/// Puts `bot`'s task `id` on `model`, and on `agent` when given; its thread, if it has one, runs on it from now on.
pub fn set_model(hub: &Hub, bot: &str, id: &str, model: Model, agent: Option<Agent>) -> Result<Switched> {
    // Read once, before the box's lock: whether the agent is installed and its logins signed in.
    let agents = if agent.is_some() { codync_agent::backends::list() } else { Vec::new() };
    set_on(hub, bot, id, model, agent, &agents)
}

/// [`set_model`] with the computer's `agents` (`backends::list`).
fn set_on(hub: &Hub, bot: &str, id: &str, model: Model, agent: Option<Agent>, agents: &[Value]) -> Result<Switched> {
    model.check()?;
    let owner = hub.store.bot(bot)?.filter(|row| !row.deleted).map(|row| row.config);
    let Some(owner) = owner else { anyhow::bail!("unknown bot") };
    let applied = Setup {
        login_profile: agent.as_ref().map(|a| a.login_profile.clone().unwrap_or_default()),
        backend: agent.map(|a| a.backend),
        model: Some(model),
        ..Setup::default()
    };
    // A thread that ended a while ago comes back into the box first, as a message to it does.
    archive::bring_back(hub, bot, id)?;
    // Under the box's lock, which a thread starts under from its row as saved then (`dispatch::begin`): the switch
    // reaches either that row or the actor it started.
    let switched = tasks::change(hub, bot, |tasks| {
        let task = tasks::find(tasks, id)?;
        writable(task)?;
        let mut setup = task.setup.clone();
        if applied.backend.is_some() {
            setup.backend.clone_from(&applied.backend);
            setup.login_profile.clone_from(&applied.login_profile);
        }
        setup.model.clone_from(&applied.model);
        let switched = if let Some(thread) = task.thread.as_deref() {
            switch(hub, &owner, thread, &applied, agents, task)?
        } else {
            // As it will start (`dispatch`): in Advisor mode on the threads' agent.
            let threads = crate::agent::fallback::threads(&owner);
            let (was, run) = (task.setup.over(&threads), setup.over(&threads));
            check(hub, &was, &run, agents)?
        };
        task.setup = setup;
        Ok(switched)
    })?;
    hub.emit_bot(bot);
    Ok(switched)
}

/// Puts the thread bot `thread` of `task` (of bot `owner`) on `applied`, and its actor while it runs. Refused while the
/// thread is on a fallback: that step's agent keeps its own model.
fn switch(
    hub: &Hub,
    owner: &BotConfig,
    thread: &str,
    applied: &Setup,
    agents: &[Value],
    task: &Task,
) -> Result<Switched> {
    let (row, cfg, switched) = {
        // Saved and sent under one lock, as `fallbacks_changed` does, so a later change reaches the thread after this
        // one.
        let _g = hub.emit_lock.locked();
        let Some(row) = hub.store.bot(thread)?.filter(|row| !row.deleted) else { return Ok(Switched::default()) };
        if tasks::runs(&hub.store, &row.config).model.is_none() {
            let why = format!("\"{}\" runs on a fallback agent now, which keeps its own model", task.title);
            return Err(Refused::error("on_fallback", why));
        }
        let mut cfg = applied.over(&row.config);
        // A thread that ended may have lost the worktree it worked in: it goes back to its task's folder, as a message
        // to it does (`thread::back_to_folder`).
        if !std::path::Path::new(&cfg.cwd).is_dir() {
            cfg.cwd = task.folder(owner);
        }
        let switched = check(hub, &row.config, &cfg, agents)?;
        hub.store.save_bot(&cfg)?;
        if hub.has_actor(&cfg.id) {
            let id = cfg.id.clone();
            hub.send_cmd(&id, Cmd::Reconfigure { base: Box::new(cfg) })?;
            return Ok(switched);
        }
        (row, cfg, switched)
    };
    // No actor runs it (under the box's lock, which a thread starts under): the handoff is owed here, its line written
    // outside the emit lock, which writing an entry takes.
    if switched.login {
        crate::agent::bot::owe_switch(hub, &row.config, &cfg, row.session_id)?;
    }
    Ok(switched)
}

/// Whether a thread moving from `was` to `run` may: its login profile is its agent's, and on another login, the agent
/// is installed and that login isn't known to be signed out. What changes.
fn check(hub: &Hub, was: &BotConfig, run: &BotConfig, agents: &[Value]) -> Result<Switched> {
    let switched = Switched { agent: run.backend != was.backend, login: login::of(run) != login::of(was) };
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

        set_model(&hub, "b1", "i1", sonnet(), None).expect("switched");
        set_model(&hub, "b1", "i2", sonnet(), None).expect("switched before it started");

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
    async fn a_running_thread_is_reconfigured_and_one_on_a_fallback_keeps_its_model() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", &folder())).expect("saved");
        let thread = BotConfig {
            thread_of: Some("b1".into()),
            fallbacks: vec![crate::store::Fallback { backend: "codex".into(), ..Default::default() }],
            ..bot("thread-1", "Mika", &folder())
        };
        hub.store.save_bot(&thread).expect("saved");
        put(
            &hub,
            &json!({"id": "i1", "title": "Fix login", "brief": "x", "status": "working", "order": 1,
            "createdAt": 0, "thread": "thread-1", "source": {"kind": "user"}}),
        );
        let mut actor = hub.attach_bot_for_test("thread-1");

        set_model(&hub, "b1", "i1", sonnet(), None).expect("switched");
        let Ok(Cmd::Reconfigure { base: cfg }) = actor.try_recv() else { panic!("the running thread is reconfigured") };
        assert_eq!(
            (cfg.model.as_deref(), cfg.model_options.get("effort").map(String::as_str)),
            (Some("sonnet"), Some("high"))
        );

        hub.store.kv_set("fallback.on.thread-1", &login(&thread, 1)).expect("saved");
        let other = Model { id: Some("haiku".into()), options: BTreeMap::new() };
        let refused = set_model(&hub, "b1", "i1", other, None).expect_err("on a fallback");
        assert_eq!(refused.downcast_ref::<Refused>().map(|r| r.category), Some("on_fallback"));
        assert!(actor.try_recv().is_err(), "nothing sent");
        let task = tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == "i1").expect("there");
        assert_eq!(task.setup.model, Some(sonnet()), "its task keeps the model it had");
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
        let runs_on_login = |step: Option<usize>| {
            match step {
                Some(step) => hub.store.kv_set("fallback.on.thread-1", &login(&thread, step)).expect("saved"),
                None => hub.store.kv_delete("fallback.on.thread-1").expect("deleted"),
            }
            let rows = tasks::wire(&hub, &hub.store.bot("b1").expect("read").expect("there").config);
            rows[0]["runsOnLogin"].clone()
        };
        assert_eq!(runs_on_login(None), Value::Null, "its own agent's login is its loginProfile");
        assert_eq!(runs_on_login(Some(1)), Value::Null, "a fallback on the default login");
        assert_eq!(runs_on_login(Some(2)), json!("work"));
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
        assert!(set_model(&hub, "b1", "r1", sonnet(), None).is_err(), "another bot's request is read only");
        assert!(set_model(&hub, "b1", "nope", sonnet(), None).is_err());
        let long = Model { id: Some("x".repeat(tasks::MAX_MODEL_TEXT + 1)), options: BTreeMap::new() };
        assert!(set_model(&hub, "b1", "r1", long, None).is_err());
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

        let switched = set_on(&hub, "b1", "i1", opus(), Some(codex), &agents).expect("switched");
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
        set_on(&hub, "b1", "i2", opus(), Some(on("codex", None)), &agents).expect("switched before it started");
        let rows = tasks::wire(&hub, &hub.store.bot("b1").expect("read").expect("there").config);
        assert_eq!((&rows[1]["runsOn"], &rows[1]["agent"]), (&json!("codex"), &json!("codex")));
    }

    #[test]
    fn another_login_of_the_same_agent_reopens_the_session_it_was_in() {
        let hub = box_with_a_thread();
        crate::chat::work::context_use::record(&hub, "thread-1", 176_000, 200_000);
        set_on(&hub, "b1", "i1", opus(), Some(on("claude", Some("p1"))), &agents()).expect("switched");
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
        set_on(&hub, "b1", "i1", opus(), Some(on("codex", None)), &agents).expect("switched");
        let row = thread(&hub);
        assert_eq!((row.config.backend.as_str(), row.config.cwd.as_str()), ("codex", folder().as_str()));
    }

    #[tokio::test]
    async fn a_running_thread_restarts_on_the_agent_picked() {
        let hub = box_with_a_thread();
        let mut actor = hub.attach_bot_for_test("thread-1");
        let agents = [json!({"id": "codex", "available": true, "signedIn": true})];
        set_on(&hub, "b1", "i1", opus(), Some(on("codex", None)), &agents).expect("switched");
        let Ok(Cmd::Reconfigure { base: cfg }) = actor.try_recv() else { panic!("the running thread is reconfigured") };
        assert_eq!(cfg.backend, "codex");
        assert!(hub.store.kv_get("fallback.handoff.thread-1").is_none(), "its actor owes the recap");
    }

    #[test]
    fn an_agent_that_cant_run_the_thread_is_refused_and_nothing_changes() {
        let hub = box_with_a_thread();
        let refused = |agent| {
            let error = set_on(&hub, "b1", "i1", sonnet(), agent, &agents()).expect_err("refused");
            error.downcast_ref::<Refused>().map(|r| r.category)
        };
        assert_eq!(refused(Some(on("gemini", None))), Some("not_installed"));
        assert_eq!(refused(Some(on("codex", None))), Some("signed_out"));
        assert_eq!(refused(Some(on("claude", Some("p2")))), Some("signed_out"), "a login profile still signed out");
        let error = set_on(&hub, "b1", "i1", sonnet(), Some(on("codex", Some("p1"))), &agents()).expect_err("refused");
        assert!(error.to_string().contains("unknown login profile"), "{error}");
        let row = thread(&hub);
        assert_eq!((row.config.backend.as_str(), row.config.model.as_deref()), ("claude", Some("opus")));
        assert_eq!(row.session_id.as_deref(), Some("s1"));
        assert!(hub.store.kv_get("fallback.handoff.thread-1").is_none());
        let task = tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == "i1").expect("there");
        assert_eq!(task.setup, Setup::default());
    }
}
