use super::*;
use crate::chat::calls::context::tests::{bot, hub};
use crate::store::{BotConfig, Fallback};
use serde_json::{Value, json};

fn put_task(hub: &Hub, task: &Value) {
    let task = serde_json::from_value(task.clone()).expect("a task");
    tasks::change(hub, "b1", |tasks| {
        tasks.push(task);
        Ok(())
    })
    .expect("saved");
}

/// A folder that exists on every OS (`updateBot` validates the bot's workspace folder).
fn folder() -> String {
    std::env::temp_dir().to_string_lossy().into_owned()
}

fn thread(hub: &Hub) -> BotConfig {
    hub.store.bot("thread-1").expect("read").expect("there").config
}

fn owner(hub: &Hub) -> BotConfig {
    hub.store.bot("b1").expect("read").expect("there").config
}

fn mode(mode: &str) -> Options {
    Options { mode: Some(mode.into()), ..Options::default() }
}

/// Bot b1 (in `default` mode) with thread-1, which worked on task i1 and works on i2.
fn setup() -> Arc<Hub> {
    let hub = hub();
    let owner = BotConfig { mode: Some("default".into()), ..bot("b1", "Mika", &folder()) };
    hub.store.save_bot(&owner).expect("saved");
    let thread =
        BotConfig { thread_of: Some("b1".into()), mode: Some("default".into()), ..bot("thread-1", "Mika", &folder()) };
    hub.store.save_bot(&thread).expect("saved");
    put_task(
        &hub,
        &json!({"id": "i1", "title": "Fix login", "brief": "x", "status": "done", "order": 1, "createdAt": 0,
        "endedAt": 1, "thread": "thread-1", "source": {"kind": "user"}}),
    );
    put_task(
        &hub,
        &json!({"id": "i2", "title": "Go on", "brief": "x", "status": "working", "order": 2, "createdAt": 2,
        "thread": "thread-1", "source": {"kind": "user"}}),
    );
    hub
}

#[tokio::test]
async fn without_thread_settings_a_change_is_the_threads_own_works_at_once_and_the_chat_stays() {
    let hub = setup();
    let mut actor = hub.attach_bot_for_test("thread-1");
    let before = owner(&hub).compaction;

    let applied = set_options(
        &hub,
        "b1",
        "i2",
        &Options { fast_mode: Some(true), compaction: Some(Threshold::Early), ..mode("bypassPermissions") },
    )
    .expect("set");

    assert_eq!(applied, Applied::Thread);
    let saved = thread(&hub);
    assert_eq!(
        (saved.mode.as_deref(), saved.fast_mode, saved.compaction),
        (Some("bypassPermissions"), true, Threshold::Early)
    );
    let Ok(Cmd::Reconfigure(cfg)) = actor.try_recv() else { panic!("the running thread is reconfigured") };
    assert_eq!(cfg.mode.as_deref(), Some("bypassPermissions"));
    let bot = owner(&hub);
    assert_eq!(
        (bot.mode.as_deref(), bot.fast_mode, bot.compaction),
        (Some("default"), false, before),
        "the chat stays"
    );
    let rows = tasks::wire(&hub, &bot);
    assert_eq!(rows[0]["permissions"], json!({"mode": "bypassPermissions", "own": true}));
    assert_eq!((rows[0]["fastMode"].clone(), rows[0]["compaction"].clone()), (json!(true), json!("early")));
    // Every task of the thread keeps it, so a change of the bot's passes it by.
    let changed = BotConfig { mode: Some("plan".into()), compaction: Threshold::NearLimit, ..bot.clone() };
    hub.store.save_bot(&changed).expect("saved");
    crate::chat::work::bot_changed(&hub, &changed);
    assert_eq!((thread(&hub).mode.as_deref(), thread(&hub).compaction), (Some("bypassPermissions"), Threshold::Early));

    set_options(&hub, "b1", "i1", &Options { follow: true, ..Options::default() }).expect("follows");
    let saved = thread(&hub);
    assert_eq!(
        (saved.mode.as_deref(), saved.fast_mode, saved.compaction),
        (Some("plan"), false, Threshold::NearLimit),
        "its bot's again"
    );
    assert!(tasks::wire(&hub, &changed)[0]["permissions"].get("own").is_none());
}

#[tokio::test]
async fn with_thread_settings_a_change_is_the_threads_and_reaches_every_thread_but_the_chat() {
    let hub = setup();
    let on = BotConfig {
        thread_agent: Some(Fallback { backend: "claude".into(), model: Some("sonnet".into()), ..Fallback::default() }),
        ..owner(&hub)
    };
    hub.store.save_bot(&on).expect("saved");
    // It kept a mode of its own: a change there follows Thread settings from now on.
    set_options(&hub, "b1", "i2", &Options { follow: true, ..Options::default() }).expect("follows");
    tasks::change(&hub, "b1", |tasks| {
        tasks[1].setup.approval = Some(tasks::Approval { mode: Some("plan".into()) });
        Ok(())
    })
    .expect("saved");

    let before = owner(&hub).compaction;
    let applied =
        set_options(&hub, "b1", "i2", &Options { compaction: Some(Threshold::NearLimit), ..mode("acceptEdits") })
            .expect("set");

    assert_eq!(applied, Applied::ThreadSettings);
    let bot = owner(&hub);
    assert_eq!((bot.thread_mode.as_deref(), bot.thread_compaction), (Some("acceptEdits"), Some(Threshold::NearLimit)));
    assert_eq!((bot.mode.as_deref(), bot.compaction), (Some("default"), before), "the chat stays");
    assert_eq!((thread(&hub).mode.as_deref(), thread(&hub).compaction), (Some("acceptEdits"), Threshold::NearLimit));
    assert!(tasks::wire(&hub, &bot)[0]["permissions"].get("own").is_none(), "it follows Thread settings");
    // Thread settings off: the threads' own go with them, and the threads are the chat's again.
    hub.update_bot(&json!({"id": "b1", "threadAgent": null})).expect("off");
    let bot = owner(&hub);
    assert_eq!((bot.thread_mode, bot.thread_compaction), (None, None));
    assert_eq!(thread(&hub).mode.as_deref(), Some("default"));
}

#[test]
fn a_waiting_task_keeps_it_for_its_thread_and_read_only_work_refuses() {
    let hub = setup();
    put_task(
        &hub,
        &json!({"id": "w", "title": "Later", "brief": "x", "status": "waiting", "order": 3, "createdAt": 3,
        "source": {"kind": "user"}}),
    );
    set_options(&hub, "b1", "w", &mode("plan")).expect("set before it starts");
    let saved = tasks::load(&hub.store, "b1");
    let w = saved.iter().find(|t| t.id == "w").expect("there");
    assert_eq!(w.setup.approval, Some(tasks::Approval { mode: Some("plan".into()) }));
    assert_eq!(thread(&hub).mode.as_deref(), Some("default"), "another thread stays");

    put_task(
        &hub,
        &json!({"id": "r", "title": "Nightly", "brief": "x", "status": "waiting", "order": 4, "createdAt": 4,
        "source": {"kind": "routine", "id": "x", "run": "y"}}),
    );
    assert!(set_options(&hub, "b1", "r", &mode("plan")).is_err(), "a routine's run");
    assert!(set_options(&hub, "b1", "i2", &mode("")).is_err(), "no mode named");
}

#[tokio::test]
async fn a_refused_change_leaves_thread_settings_as_they_were() {
    let hub = setup();
    let on = BotConfig {
        thread_agent: Some(Fallback { backend: "claude".into(), model: Some("sonnet".into()), ..Fallback::default() }),
        ..owner(&hub)
    };
    hub.store.save_bot(&on).expect("saved");

    assert!(set_options(&hub, "b1", "gone", &mode("bypassPermissions")).is_err(), "no such task");

    assert_eq!(owner(&hub).thread_mode, None, "nothing was saved for the bot's threads");
}

#[tokio::test]
async fn with_thread_settings_fast_mode_picked_in_a_thread_on_another_agent_is_that_threads_own() {
    let hub = setup();
    let on = BotConfig {
        thread_agent: Some(Fallback { backend: "claude".into(), model: Some("sonnet".into()), ..Fallback::default() }),
        ..owner(&hub)
    };
    hub.store.save_bot(&on).expect("saved");
    // The user put the thread on an agent the threads' chain lacks: it is the thread's own.
    hub.store.save_bot(&BotConfig { backend: "codex".into(), ..thread(&hub) }).expect("saved");
    tasks::change(&hub, "b1", |tasks| {
        tasks[1].setup.backend = Some("codex".into());
        Ok(())
    })
    .expect("saved");

    set_options(&hub, "b1", "i2", &Options { fast_mode: Some(true), ..Options::default() }).expect("set");

    assert!(thread(&hub).fast_mode, "the thread the user turned it on in asks for it");
    assert_eq!(owner(&hub).thread_fast_mode, None, "the threads on the threads' agent stay");
}

#[tokio::test]
async fn with_thread_settings_fast_mode_picked_in_a_thread_fallen_back_to_another_agent_is_that_threads_own() {
    let hub = setup();
    let on = BotConfig {
        thread_agent: Some(Fallback { backend: "claude".into(), model: Some("sonnet".into()), ..Fallback::default() }),
        ..owner(&hub)
    };
    hub.store.save_bot(&on).expect("saved");
    // Headed by the threads' agent, it answers on a fallback on another one.
    let fallen = BotConfig {
        backend: "claude".into(),
        fallbacks: vec![Fallback { backend: "codex".into(), ..Fallback::default() }],
        ..thread(&hub)
    };
    hub.store.save_bot(&fallen).expect("saved");
    hub.store.kv_set("fallback.on.thread-1", &crate::agent::fallback::key(&fallen, 1)).expect("saved");

    set_options(&hub, "b1", "i2", &Options { fast_mode: Some(true), ..Options::default() }).expect("set");

    assert_eq!(owner(&hub).thread_fast_mode, None, "the threads on the threads' agent stay");
    assert!(thread(&hub).fast_mode, "the thread the user turned it on in asks for it");
}

#[test]
fn an_archived_task_brought_back_keeps_what_the_thread_keeps_now() {
    let hub = setup();
    set_options(&hub, "b1", "i2", &mode("bypassPermissions")).expect("its own");
    // i1 leaves the box with the thread's own mode; the user then gives the thread its bot's again.
    tasks::change(&hub, "b1", |tasks| {
        let old: Vec<Task> = tasks.iter().filter(|t| t.id == "i1").cloned().collect();
        tasks.retain(|t| t.id != "i1");
        archive::put(&hub, "b1", &old, tasks)
    })
    .expect("archived");
    set_options(&hub, "b1", "i2", &Options { follow: true, ..Options::default() }).expect("follows");

    archive::bring_back(&hub, "b1", "i1").expect("back");

    let saved = tasks::load(&hub.store, "b1");
    assert_eq!(tasks::own_of(&saved, "thread-1"), tasks::Own::default(), "what the user cleared stays cleared");
    assert_eq!(thread(&hub).mode.as_deref(), Some("default"));
}
