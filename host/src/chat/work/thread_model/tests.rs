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
    hub.store.save_bot(&BotConfig { fallbacks: vec![codex.clone()], ..bot("b1", "Mika", &folder()) }).expect("saved");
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
    // This computer's agents as a fixture: CI runners don't have Claude Code.
    let switched = set_on(&hub, "b1", "i1", &Pick::Follow, &agents()).expect("followed").0;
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
    let now = now_ms();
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
    let switched =
        set_on(&hub, "b1", "i1", &Pick::Model(opus(), Some(on("claude", Some("p1")))), &agents()).expect("switched").0;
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
        set_on(&hub, "b1", "i1", &Pick::Model(opus(), Some(on("claude", None))), &agents()).expect("switched").0;
    // The login of the fallback it runs on (the bot's own, behind the pick): a pick of that step.
    assert_eq!(switched.on_fallback, OnFallback::StepModel);
    let Ok(Cmd::Reconfigure(cfg)) = actor.try_recv() else { panic!("reconfigured") };
    assert_eq!(cfg.login_profile, None);
    assert!(matches!(actor.try_recv(), Ok(Cmd::SwitchBack)), "it goes back to its own login");
}

/// One model can rest alone on its login (another bot hit its limit there): the user asked for it, so a pick ends that as
/// it ends a login's, and the thread runs on it, not on its fallback.
#[tokio::test]
async fn a_pick_of_a_resting_model_ends_its_rest() {
    use crate::agent::fallback::{Reason, rest};
    let hub = box_with_a_thread();
    let now = now_ms();
    let limit = || rest::record_model(&hub.store, "claude", "sonnet", Reason::UsageLimit, now, None).expect("it rests");
    let pick = || set_model(&hub, "b1", "i1", &Pick::Model(sonnet(), None)).expect("picked");

    limit();
    pick();
    assert_eq!(rest::model_resting(&hub.store, "claude", "sonnet", now), None, "no actor runs the thread");

    limit();
    let mut actor = hub.attach_bot_for_test("thread-1");
    pick();
    assert!(matches!(actor.try_recv(), Ok(Cmd::Reconfigure(_))));
    assert!(matches!(actor.try_recv(), Ok(Cmd::SwitchBack)), "its actor ends the rest and goes there");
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

/// The step of the bot's own agent behind thread-1's pick of Codex once `patch` changes the bot, as saved and as the
/// running thread is told; the pick stays as it is.
fn own_step_behind_a_pick_after(patch: &Value) -> crate::store::Fallback {
    let hub = box_with_a_thread();
    let agents = [json!({"id": "codex", "available": true, "signedIn": true})];
    let o4 = Model { id: Some("o4".into()), options: BTreeMap::from([("effort".into(), "low".into())]) };
    set_on(&hub, "b1", "i1", &Pick::Model(o4, Some(on("codex", None))), &agents).expect("picked");
    let _bot = hub.attach_bot_for_test("b1");
    let mut actor = hub.attach_bot_for_test("thread-1");
    hub.update_bot(patch).expect("saved");
    let mut cfg = thread(&hub).config;
    assert_eq!((cfg.backend.as_str(), cfg.model.as_deref()), ("codex", Some("o4")), "the pick stays");
    assert_eq!(cfg.model_options.get("effort").map(String::as_str), Some("low"), "with its options");
    let Ok(Cmd::Reconfigure(told)) = actor.try_recv() else { panic!("the running thread isn't told") };
    assert_eq!(told.fallbacks, cfg.fallbacks);
    assert_eq!(cfg.fallbacks.len(), 1);
    cfg.fallbacks.remove(0)
}

/// The bot's own agent is a step behind a thread's pick: a new login, model or command of it left the thread falling
/// back to the old one, as only a change of the fallbacks or the agent reached it.
#[tokio::test]
async fn a_threads_fallbacks_follow_the_bots_own_login() {
    let own = own_step_behind_a_pick_after(&json!({"id": "b1", "loginProfile": "p1"}));
    assert_eq!((own.backend.as_str(), own.login_profile.as_deref()), ("claude", Some("p1")));
}

#[tokio::test]
async fn a_threads_fallbacks_follow_the_bots_own_model() {
    let own = own_step_behind_a_pick_after(&json!({"id": "b1", "model": "sonnet"}));
    assert_eq!(own.model.as_deref(), Some("sonnet"));
}

#[tokio::test]
async fn a_threads_fallbacks_follow_the_bots_own_model_options() {
    let own = own_step_behind_a_pick_after(&json!({"id": "b1", "modelOptions": {"effort": "high"}}));
    assert_eq!(own.model_options.get("effort").map(String::as_str), Some("high"));
}

#[tokio::test]
async fn a_threads_fallbacks_follow_the_bots_own_command() {
    let own = own_step_behind_a_pick_after(&json!({"id": "b1", "command": "my-claude acp"}));
    assert_eq!(own.command.as_deref(), Some("my-claude acp"));
}

/// A thread with no pick keeps the login it runs on when its bot moves to another: the new one comes behind it.
#[tokio::test]
async fn a_thread_without_a_pick_falls_back_to_the_bots_new_login() {
    let hub = box_with_a_thread();
    let _bot = hub.attach_bot_for_test("b1");
    hub.update_bot(&json!({"id": "b1", "loginProfile": "p1"})).expect("saved");
    let cfg = thread(&hub).config;
    assert_eq!((cfg.backend.as_str(), cfg.login_profile.as_deref()), ("claude", None), "its own login stays");
    let behind: Vec<_> = cfg.fallbacks.iter().map(|f| (f.backend.as_str(), f.login_profile.as_deref())).collect();
    assert_eq!(behind, [("claude", Some("p1"))]);
}

#[test]
fn a_pick_of_an_agent_the_chain_runs_on_a_command_keeps_that_command() {
    let hub = box_with_a_thread();
    let step =
        crate::store::Fallback { backend: "codex".into(), command: Some("my-codex acp".into()), ..Default::default() };
    let mut owner = hub.store.bot("b1").expect("read").expect("there").config;
    owner.fallbacks = vec![step.clone()];
    hub.store.save_bot(&owner).expect("saved");
    crate::chat::work::bot_changed(&hub, &owner);
    // Codex isn't installed: it runs only on the step's command, which the pick keeps (no install check).
    let agents = [json!({"id": "codex", "available": false})];
    let o4 = Model { id: Some("o4".into()), options: BTreeMap::new() };
    set_on(&hub, "b1", "i1", &Pick::Model(o4, Some(on("codex", None))), &agents).expect("picked");
    let cfg = thread(&hub).config;
    assert_eq!((cfg.backend.as_str(), cfg.command.as_deref()), ("codex", Some("my-codex acp")));
    let behind: Vec<&str> = cfg.fallbacks.iter().map(|f| f.backend.as_str()).collect();
    assert_eq!(behind, ["claude"], "the step it heads leaves the chain behind it");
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
fn a_routines_run_takes_a_model_and_an_unknown_task_or_long_one_is_refused() {
    let hub = hub();
    hub.store.save_bot(&bot("b1", "Mika", &folder())).expect("saved");
    put(
        &hub,
        &json!({"id": "r1", "title": "Asked", "brief": "x", "status": "waiting", "order": 1, "createdAt": 0,
        "source": {"kind": "routine", "id": "r", "run": "u"}}),
    );
    set_model(&hub, "b1", "r1", &Pick::Model(sonnet(), None)).expect("a routine's run takes a model as any thread");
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
fn box_with_a_thread() -> Arc<Hub> {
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

    let switched = set_on(&hub, "b1", "i1", &Pick::Model(opus(), Some(codex)), &agents).expect("switched").0;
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
    assert!(crate::chat::work::context_use::read(&hub.store, "thread-1").is_some(), "the same conversation goes on");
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

#[test]
fn a_plan_threads_chain_built_again_keeps_out_agents_plan_mode_refuses() {
    let hub = box_with_a_thread();
    let mut planning = thread(&hub).config;
    planning.plan = true;
    hub.store.save_bot(&planning).expect("saved");
    let mut owner = hub.store.bot("b1").expect("read").expect("there").config;
    owner.fallbacks = vec![crate::store::Fallback { backend: "hermes".into(), ..Default::default() }];
    hub.store.save_bot(&owner).expect("saved");
    crate::chat::work::bot_changed(&hub, &owner);
    let behind: Vec<String> = thread(&hub).config.fallbacks.into_iter().map(|f| f.backend).collect();
    assert!(!behind.iter().any(|b| b == "hermes"), "the bot's chain reaches a plan thread held: {behind:?}");
}
