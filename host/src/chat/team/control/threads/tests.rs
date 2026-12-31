use super::super::clients::Inbox;
use super::*;
use crate::access::{Row, Sender};
use crate::chat::calls::context::tests::{bot, hub};
use crate::store::rounds::{Lead, Question, Via};
use crate::store::{EntryKind, Lane};
use codync_network::Access;

pub(in crate::chat::team::control) fn app(id: &str, level: Level, scopes: &[Scope]) -> Principal {
    let rows = vec![Row::new(format!("app:{id}"), "*", level)];
    Principal { scopes: scopes.to_vec(), ..Principal::new(id, &format!("App {id}"), Sender::App(id.into()), rows) }
}

/// A task of `bot`'s box that `thread` works on, started by `client` at `level` (none: the user started it).
pub(in crate::chat::team::control) fn put_task(
    hub: &Hub,
    bot: &str,
    id: &str,
    thread: &str,
    by: Option<(&str, Level)>,
    setup: Value,
) {
    let mut task = json!({"id": id, "title": id, "brief": "x", "status": "working", "order": 1, "createdAt": 1,
        "startedAt": 2, "thread": thread, "source": {"kind": "user"}});
    task["setup"] = setup;
    if let Some((client, level)) = by {
        task["startedBy"] = json!({"client": client, "label": format!("App {client}"), "level": level});
    }
    let key = format!("work.{bot}");
    let mut all: Vec<Value> = hub.store.kv_get(&key).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    all.push(task);
    hub.store.kv_set(&key, &json!(all).to_string()).unwrap();
    let mut t = bot_cfg(thread);
    t.thread_of = Some(bot.into());
    hub.store.save_bot(&t).unwrap();
}

pub(in crate::chat::team::control) fn bot_cfg(id: &str) -> BotConfig {
    bot(id, "Mika", "/nowhere")
}

/// `p` with a mailbox, where the answers to what it asks come.
fn with_inbox(p: Principal) -> Principal {
    Principal { inbox: Some(Inbox { asker: p.id.clone(), mailbox: format!("mail-{}", p.id) }), ..p }
}

/// `b1`'s box as it is saved.
fn boxed(hub: &Hub) -> Vec<Value> {
    serde_json::from_str(&hub.store.kv_get("work.b1").unwrap()).unwrap()
}

/// Task `id` of `b1`'s box as it is saved; null when it isn't there.
fn in_box(hub: &Hub, id: &str) -> Value {
    boxed(hub).into_iter().find(|t| t["id"] == id).unwrap_or_default()
}

/// Saves task `id` of `b1` with `more`.
fn save_with(hub: &Hub, id: &str, more: &Value) {
    let mut all = boxed(hub);
    let task = all.iter_mut().find(|t| t["id"] == id).unwrap();
    *task = with(task.take(), more.clone());
    hub.store.kv_set("work.b1", &json!(all).to_string()).unwrap();
}

/// Task `id` of `b1`, on `thread`, ended at `ended` and left the box for the archive, its thread parked.
fn put_in_archive(hub: &Hub, id: &str, thread: &str, ended: i64) {
    save_with(hub, id, &json!({"status": "done", "endedAt": ended}));
    let (old, left): (Vec<Value>, Vec<Value>) = boxed(hub).into_iter().partition(|t| t["id"] == id);
    hub.store.archive_tasks("b1", &[(id.into(), Some(thread.into()), ended, old[0].to_string())]).unwrap();
    hub.store.kv_set("work.b1", &json!(left).to_string()).unwrap();
    hub.store.park_thread(&hub.store.bot(thread).unwrap().unwrap().config).unwrap();
}

/// What `sent`, a `send_message`'s answer, asked: the question that waits for its thread's side session.
fn asked(hub: &Hub, sent: &Value) -> Question {
    let id = sent["requestId"].as_str().unwrap_or_else(|| panic!("nothing was asked: {sent}"));
    hub.store.question(id).unwrap().expect("a question on their page")
}

fn code(e: &anyhow::Error) -> Code {
    e.downcast_ref::<Refusal>().unwrap_or_else(|| panic!("not a refusal: {e:#}")).code
}

async fn refused(hub: &Arc<Hub>, p: &Principal, tool: &str, args: Value) -> Code {
    code(&call(hub, p, tool, &args).await.expect_err("refused"))
}

#[tokio::test]
async fn an_app_sees_its_own_threads_and_others_only_with_the_scope_never_a_plain_one() {
    let hub = hub();
    let closed = BotConfig { reachable_by_assistants: false, ..bot_cfg("b1") };
    hub.store.save_bot(&closed).unwrap();
    let mut plain = bot_cfg("box");
    plain.plain = true;
    plain.hidden = true;
    hub.store.save_bot(&plain).unwrap();
    put_task(&hub, "b1", "mine", "thread-1", Some(("a", Level::Ask)), json!({}));
    put_task(&hub, "b1", "users", "thread-2", None, json!({}));
    put_task(&hub, "box", "plain-mine", "thread-3", Some(("a", Level::Ask)), json!({"backend": "codex"}));
    put_task(&hub, "box", "plain-users", "thread-4", None, json!({"backend": "codex"}));
    let titles = |v: &Value| -> Vec<String> {
        let mut t: Vec<String> =
            v["threads"].as_array().unwrap().iter().map(|t| t["taskId"].as_str().unwrap().to_owned()).collect();
        t.sort();
        t
    };
    let a = app("a", Level::Ask, &[Scope::Threads]);
    assert_eq!(titles(&call(&hub, &a, "thread_list", &json!({})).await.unwrap()), ["mine", "plain-mine"]);
    let all = app("a", Level::Ask, &[Scope::Threads, Scope::AllThreads]);
    let seen = call(&hub, &all, "thread_list", &json!({})).await.unwrap();
    assert_eq!(titles(&seen), ["mine", "plain-mine", "users"], "never the user's threads without a bot");
    assert_eq!(seen["threads"][0]["startedBy"], "App a");
    let other = app("b", Level::Allow, &[Scope::Threads]);
    assert_eq!(titles(&call(&hub, &other, "thread_list", &json!({})).await.unwrap()), Vec::<String>::new());
    let read = json!({"botId": "box", "taskId": "plain-mine"});
    // Denied everywhere but Read on one bot: in, yet its threads without a bot stay out of reach.
    let rows = vec![Row::new("app:a", "b1", Level::Read), Row::new("app:a", "*", Level::Deny)];
    let denied = Principal::new("a", "App a", Sender::App("a".into()), rows);
    assert_eq!(titles(&call(&hub, &denied, "thread_list", &json!({})).await.unwrap()), ["mine"]);
    assert_eq!(refused(&hub, &denied, "thread_read", read.clone()).await, Code::NotFound);
    assert_eq!(refused(&hub, &other, "thread_read", read.clone()).await, Code::NotFound, "another app's");
    assert!(call(&hub, &a, "thread_read", &read).await.is_ok());
    // The cloud assistant reaches only the bots open to cloud assistants.
    let rows = vec![Row::new("cloud:*", "b1", Level::Deny), Row::new("cloud:*", "*", Level::Auto)];
    let mut cloud = Principal::new("cloud", "Cloud assistant", Sender::Cloud("c".into()), rows.clone());
    cloud.scopes.push(Scope::AllThreads);
    assert_eq!(titles(&call(&hub, &cloud, "thread_list", &json!({})).await.unwrap()), Vec::<String>::new());
    // Each connected cloud assistant has its own threads: another one never sees them.
    put_task(
        &hub,
        "box",
        "plain-gpt",
        "thread-5",
        Some((super::super::clients::cloud_with("chatgpt", rows.clone()).id.as_str(), Level::Auto)),
        json!({"backend": "codex"}),
    );
    let gpt = super::super::clients::cloud_with("chatgpt", rows.clone());
    assert_eq!(titles(&call(&hub, &gpt, "thread_list", &json!({})).await.unwrap()), ["plain-gpt"]);
    let claude = super::super::clients::cloud_with("claude", rows.clone());
    assert_eq!(titles(&call(&hub, &claude, "thread_list", &json!({})).await.unwrap()), Vec::<String>::new());
    let read = json!({"botId": "box", "taskId": "plain-gpt"});
    assert_eq!(refused(&hub, &claude, "thread_read", read).await, Code::NotFound);
    let long = "x".repeat(300);
    let alike = super::super::clients::cloud_with(&format!("{long}a"), rows.clone());
    assert_ne!(
        alike.id,
        super::super::clients::cloud_with(&format!("{long}b"), rows).id,
        "never cut to a shared prefix"
    );
    // A bot hidden since takes its threads along, even for an app that has their ids.
    hub.store.save_bot(&BotConfig { hidden: true, ..closed }).unwrap();
    assert_eq!(titles(&call(&hub, &a, "thread_list", &json!({})).await.unwrap()), ["plain-mine"]);
    assert_eq!(titles(&call(&hub, &a, "thread_list", &json!({"botId": "b1"})).await.unwrap()), Vec::<String>::new());
    let mine = json!({"botId": "b1", "taskId": "mine"});
    assert_eq!(refused(&hub, &a, "thread_read", mine.clone()).await, Code::NotFound);
    assert_eq!(refused(&hub, &a, "send_message", say("mine", &json!({}))).await, Code::NotFound);
}

#[tokio::test]
async fn an_apps_thread_runs_at_its_level_after_a_restart_too_and_says_who_started_it() {
    let hub = hub();
    hub.store.save_bot(&bot_cfg("b1")).unwrap();
    put_task(&hub, "b1", "ask", "thread-a", Some(("a", Level::Ask)), json!({}));
    put_task(&hub, "b1", "auto", "thread-b", Some(("a", Level::Auto)), json!({}));
    put_task(&hub, "b1", "full", "thread-c", Some(("a", Level::Allow)), json!({}));
    put_task(&hub, "b1", "users", "thread-d", None, json!({}));
    let access = |t: &str| work::access_of(&hub, &hub.store.bot(t).unwrap().unwrap().config);
    // Auto only where the OS sandbox holds the thread's agent, which the unit tests' host never runs: Ask here.
    assert_eq!(
        (access("thread-a"), access("thread-b"), access("thread-c"), access("thread-d")),
        (Access::Ask, Access::Ask, Access::Allow, Access::Allow)
    );
    let held = |t: &str| work::ceiling_of(&hub, &hub.store.bot(t).unwrap().unwrap().config).1;
    assert!(held("thread-b") && !held("thread-a") && !held("thread-c"), "only Auto is held, and said so");
    // Its user let apps' threads run outside the sandbox: each at the level it was given, still as an app's thread.
    let isolate =
        |on: bool| crate::sandbox::set(&hub, "b1", serde_json::from_value(json!({"isolateApps": on})).unwrap());
    isolate(false).unwrap();
    assert_eq!(
        (access("thread-a"), access("thread-b"), access("thread-c")),
        (Access::Ask, Access::Auto, Access::Allow)
    );
    assert!(!held("thread-b"));
    let runs = |t: &str| crate::sandbox::app_thread(&hub.store, &hub.store.bot(t).unwrap().unwrap().config);
    for thread in ["thread-a", "thread-b"] {
        let app = runs(thread).expect("an app's thread below Allow");
        assert_eq!((app.profile, app.own_servers), (crate::sandbox::Profile::Off, true), "{thread}");
    }
    assert!(runs("thread-c").is_none() && runs("thread-d").is_none(), "at Allow, and the user's own");
    isolate(true).unwrap();
    assert_eq!(access("thread-b"), Access::Ask, "on again: as before");
    let row = &work::wire(&hub, &bot_cfg("b1"))[0];
    assert_eq!(row["startedBy"]["label"], "App a");
    assert!(row.get("source").is_none(), "to an older app it is the user's thread");
    // Its turns are framed as the app's, and memory never takes them as the user's own words.
    let thread = hub.store.bot("thread-a").unwrap().unwrap().config;
    let by =
        StartedBy { client: "a".into(), label: "App a".into(), level: Level::Ask, from: "app:a".into(), limit: None };
    let mut data = json!({"text": "fix it"});
    by.mark(&mut data, "fix it");
    let e = hub.add_entry(&Lane::main("thread-a"), EntryKind::User, 1, &data).unwrap();
    let prompt = crate::chat::prompt::of_entry(&hub, &thread, &e);
    let app = external::element("App a").attr("id", &e.id).data("fix it");
    assert_eq!(prompt, app.to_string(), "the app's words, never the user's");
    assert!(prompt.contains("A message from App a, an outside app"), "{prompt}");
    assert_eq!(data["pasted"], json!(["fix it"]));
    // An app's `/command` is its words too: it never leads the prompt, where the agent would run it.
    let mut data = json!({"text": "/compact"});
    by.mark(&mut data, "/compact");
    let command = hub.add_entry(&Lane::main("thread-a"), EntryKind::User, 2, &data).unwrap();
    let prompt = crate::chat::prompt::of_entry(&hub, &thread, &command);
    assert_eq!(prompt, external::element("App a").attr("id", &command.id).data("/compact").to_string());
    let told = crate::chat::context::render(&hub.store, &thread);
    assert!(told.contains("started by App a") && told.contains("not the user's own words"), "{told}");
    // Ended, as it is a moment before a message that reopens it is saved working: still held to its level.
    let mut all: Vec<Value> = serde_json::from_str(&hub.store.kv_get("work.b1").unwrap()).unwrap();
    all[0]["status"] = json!("stopped");
    hub.store.kv_set("work.b1", &json!(all).to_string()).unwrap();
    assert_eq!(access("thread-a"), Access::Ask);
}

#[tokio::test]
async fn a_launch_never_asks_for_more_than_the_app_may() {
    let hub = hub();
    let home = std::env::temp_dir().join(format!("codync-mcp-home-{}", uuid::Uuid::new_v4()));
    let away = std::env::temp_dir().join(format!("codync-mcp-away-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&away).unwrap();
    hub.store.save_bot(&bot("b1", "Mika", home.to_str().unwrap())).unwrap();
    let all = [Scope::Threads];
    let read_only = app("r", Level::Read, &all);
    let launch = |more: Value| {
        let mut args = json!({"message": "Fix the build", "botId": "b1"});
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };
    assert_eq!(refused(&hub, &read_only, "thread_launch", launch(json!({}))).await, Code::CapabilityDenied);
    let auto = app("a", Level::Auto, &all);
    assert_eq!(
        refused(&hub, &auto, "thread_launch", launch(json!({"approval": "full"}))).await,
        Code::ModeEscalationDenied
    );
    let mode = launch(json!({"approval": "auto", "mode": "bypassPermissions"}));
    assert_eq!(refused(&hub, &auto, "thread_launch", mode).await, Code::ModeEscalationDenied);
    let options = launch(json!({"modelOptions": {"permissions": "none"}}));
    assert_eq!(refused(&hub, &auto, "thread_launch", options).await, Code::ModeEscalationDenied);
    // An app at Allow still acts under its own limit, and under a bot's own row.
    let full = app("f", Level::Allow, &all);
    let mut narrowed_on_bot = full.clone();
    narrowed_on_bot.rows.insert(0, Row::new("app:f", "b1", Level::Ask));
    assert_eq!(
        refused(&hub, &narrowed_on_bot, "thread_launch", launch(json!({"approval": "auto"}))).await,
        Code::ModeEscalationDenied
    );
    // Allow on one bot never lifts a thread without a bot above the rows naming any agent.
    let one_bot = Principal::new(
        "f",
        "App f",
        Sender::App("f".into()),
        vec![Row::new("app:f", "b1", Level::Allow), Row::new("app:f", "*", Level::Ask)],
    );
    let plain = json!({"message": "x", "agent": "codex", "approval": "allow"});
    assert_eq!(refused(&hub, &one_bot, "thread_launch", plain).await, Code::ModeEscalationDenied);
    let narrowed = launch(json!({"approval": "full", "accessLimit": "ask"}));
    assert_eq!(refused(&hub, &full, "thread_launch", narrowed).await, Code::ModeEscalationDenied);
    // Where it works and on what.
    let outside = launch(json!({"folder": away.to_string_lossy()}));
    assert_eq!(refused(&hub, &auto, "thread_launch", outside).await, Code::CapabilityDenied);
    // A bot's own workspace that Codync keeps in its data folder, as worker_capabilities lists it: that one only.
    let managed = crate::service::data_dir().join(format!("bots/{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&managed).unwrap();
    hub.store.save_bot(&bot("b3", "Kai", managed.to_str().unwrap())).unwrap();
    let real = std::fs::canonicalize(&managed).unwrap();
    let p = Principal { bots: Some(vec!["*".into()]), ..auto.clone() };
    assert_eq!(
        launch::folder(&hub, &p, hub.store.bot("b3").unwrap().map(|r| r.config).as_ref(), managed.to_str().unwrap())
            .unwrap(),
        real.to_string_lossy()
    );
    let data = crate::service::data_dir();
    assert!(
        launch::folder(&hub, &p, hub.store.bot("b3").unwrap().map(|r| r.config).as_ref(), data.to_str().unwrap())
            .is_err(),
        "never the rest of it"
    );
    let no_plain = Principal { plain_threads: false, ..auto.clone() };
    let plain = json!({"message": "x", "agent": "codex"});
    assert_eq!(refused(&hub, &no_plain, "thread_launch", plain).await, Code::CapabilityDenied);
    let elsewhere = Principal { bots: Some(vec!["b2".into()]), ..auto.clone() };
    assert_eq!(refused(&hub, &elsewhere, "thread_launch", launch(json!({}))).await, Code::NotFound);
    // At most so many of an app's threads at once.
    for n in 0..MAX_LIVE {
        put_task(&hub, "b1", &format!("live-{n}"), &format!("thread-{n}"), Some(("a", Level::Ask)), json!({}));
    }
    assert_eq!(refused(&hub, &auto, "thread_launch", launch(json!({}))).await, Code::RateLimited);
}

#[tokio::test]
async fn a_bots_own_row_holds_writes_to_its_threads_whatever_another_bot_allows() {
    let hub = hub();
    hub.store.save_bot(&bot_cfg("b1")).unwrap();
    put_task(&hub, "b1", "mine", "thread-m", Some(("f", Level::Auto)), json!({}));
    // Allow on another bot lets it in; b1's own row is Ask, below the thread's Auto.
    // `thread_update` delivers stamped at Ask (`min`), while `thread_pending(answer)` keeps `within`.
    let rows = vec![Row::new("app:f", "b1", Level::Ask), Row::new("app:f", "b9", Level::Allow)];
    let f = Principal { scopes: vec![Scope::Threads], ..Principal::new("f", "App f", Sender::App("f".into()), rows) };
    let send = words("mine", &json!({}));
    let sent = call(&hub, &f, "thread_update", &send).await.expect("delivered under min");
    let entry = hub.store.entry(sent["entryId"].as_str().expect("id")).expect("saved");
    assert_eq!(entry.data["level"], "ask");
    assert_eq!(entry.data["mcp"]["client"], "f");
    assert_eq!(entry.data["mcp"]["from"], "app:f");
    let answer = json!({"botId": "b1", "taskId": "mine", "action": "answer", "requestId": "x", "option": "A"});
    assert_eq!(refused(&hub, &f, "thread_pending", answer).await, Code::ModeEscalationDenied);
    // Read on b1 refuses `thread_update` even though b9 is Allow.
    let read_rows = vec![Row::new("app:f", "b1", Level::Read), Row::new("app:f", "b9", Level::Allow)];
    let f_read =
        Principal { scopes: vec![Scope::Threads], ..Principal::new("f", "App f", Sender::App("f".into()), read_rows) };
    assert_eq!(refused(&hub, &f_read, "thread_update", send).await, Code::CapabilityDenied);
}

#[tokio::test]
async fn an_app_acts_only_on_threads_within_its_level_and_only_asks_someone_elses() {
    let hub = hub();
    hub.store.save_bot(&bot_cfg("b1")).unwrap();
    let all = [Scope::Threads, Scope::AllThreads];
    // The user's own thread that approves by itself is Full to an app.
    put_task(&hub, "b1", "free", "thread-f", None, json!({"approval": {"mode": "bypassPermissions"}}));
    put_task(&hub, "b1", "mine", "thread-m", Some(("a", Level::Ask)), json!({}));
    let auto = app("a", Level::Auto, &all);
    let free = json!({"botId": "b1", "taskId": "free"});
    for tool in ["thread_steer", "thread_interrupt"] {
        let mut args = free.clone();
        args["how"] = "stop".into();
        assert_eq!(refused(&hub, &auto, tool, args).await, Code::ModeEscalationDenied, "{tool}");
    }
    // A thread someone else started is only asked: its work is never the app's to change.
    assert_eq!(refused(&hub, &auto, "thread_update", words("free", &json!({}))).await, Code::CapabilityDenied);
    // If its agent is known to have no careful mode, the message is refused before anything is written.
    let thread_f = hub.store.bot("thread-f").unwrap().unwrap().config;
    hub.ceilings.note_modes(&thread_f, None, true);
    let auto = Principal { inbox: Some(Inbox { asker: "a".into(), mailbox: "m".into() }), ..auto };
    let blocked = call(&hub, &auto, "send_message", &say("free", &json!({}))).await.expect_err("refused");
    assert!(code(&blocked) == Code::CapabilityDenied && blocked.to_string().contains("cant_hold"), "{blocked}");
    assert!(crate::chat::team::conversation::of(&hub.store, "thread-f").is_empty(), "no conversation is opened for it");
    hub.ceilings.forget("thread-f");
    assert!(call(&hub, &auto, "thread_read", &free).await.is_ok(), "reading is fine");
    // So is one with no approval of its own on a bot that approves by itself.
    let free_bot = BotConfig { mode: Some("bypassPermissions".into()), ..bot_cfg("b2") };
    hub.store.save_bot(&free_bot).unwrap();
    put_task(&hub, "b2", "inherits", "thread-i", None, json!({}));
    let inherits = json!({"botId": "b2", "taskId": "inherits", "how": "stop"});
    assert_eq!(refused(&hub, &auto, "thread_steer", inherits).await, Code::ModeEscalationDenied);
    // Only answering writes: any other action reads, and one it doesn't know is refused.
    let odd = json!({"botId": "b1", "taskId": "mine", "action": "Answer"});
    assert_eq!(refused(&hub, &auto, "thread_pending", odd).await, Code::InvalidRequest);
    let reader = app("r", Level::Read, &all);
    let answer = json!({"botId": "b1", "taskId": "mine", "action": "answer", "requestId": "x", "option": "A"});
    assert_eq!(refused(&hub, &reader, "thread_pending", answer).await, Code::CapabilityDenied);
    // An approval waits: the app sees it, can't answer it.
    let card = hub
        .add_entry(
            &Lane::main("b1"),
            EntryKind::Permission,
            1,
            &json!({"status": "pending", "title": "Run npm test", "thread": {"id": "thread-m"}}),
        )
        .unwrap();
    let mine = json!({"botId": "b1", "taskId": "mine"});
    let listed = call(&hub, &auto, "thread_pending", &mine).await.unwrap();
    assert_eq!(
        (&listed["pending"][0]["kind"], &listed["pending"][0]["summary"]),
        (&json!("permission"), &json!("Run npm test"))
    );
    let answer = json!({"botId": "b1", "taskId": "mine", "action": "answer", "requestId": card.id, "option": "allow"});
    assert_eq!(refused(&hub, &auto, "thread_pending", answer).await, Code::CapabilityDenied);
    let waited =
        call(&hub, &auto, "thread_wait", &json!({"botId": "b1", "taskId": "mine", "timeoutSecs": 0})).await.unwrap();
    assert_eq!(waited["needsYou"][0]["kind"], "permission");
    assert_eq!(waited["timedOut"], true);
}

/// An ended (`done`, at `ended`) or waiting task of `bot`'s, started by `client` (none: the user).
fn put_row(hub: &Hub, bot: &str, id: &str, client: Option<&str>, ended: Option<i64>) {
    let status = if ended.is_some() { "done" } else { "waiting" };
    let mut task = json!({"id": id, "title": id, "brief": "x", "status": status, "order": 1, "createdAt": 1,
        "startedAt": 1, "endedAt": ended, "source": {"kind": "user"}});
    if let Some(client) = client {
        task["startedBy"] = json!({"client": client, "label": format!("App {client}"), "level": "ask"});
    }
    let key = format!("work.{bot}");
    let mut all: Vec<Value> = hub.store.kv_get(&key).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    all.push(task);
    hub.store.kv_set(&key, &json!(all).to_string()).unwrap();
}

/// Every page of `thread_list` for `p` from the first, its task ids in order.
async fn every_page(hub: &Arc<Hub>, p: &Principal, args: Value) -> Vec<String> {
    let mut ids = Vec::new();
    let mut args = args;
    loop {
        let page = call(hub, p, "thread_list", &args).await.unwrap();
        ids.extend(page["threads"].as_array().unwrap().iter().map(|t| t["taskId"].as_str().unwrap().to_owned()));
        let Some(next) = page["next"].as_str() else { return ids };
        args["cursor"] = next.into();
    }
}

#[tokio::test]
async fn thread_list_pages_through_every_thread_the_app_sees_live_ones_first() {
    const DAY: i64 = 24 * 60 * 60 * 1000;
    let hub = hub();
    let now = crate::store::now_ms();
    for id in ["b1", "b2"] {
        hub.store.save_bot(&bot_cfg(id)).unwrap();
    }
    // b1: 20 of the app's threads ended within the day; b2: 3 of its threads that wait.
    for n in 0..20 {
        put_row(&hub, "b1", &format!("recent-{n}"), Some("a"), Some(now - 1000 - n));
    }
    for n in 0..3 {
        put_row(&hub, "b2", &format!("live-{n}"), Some("a"), None);
    }
    // Older than a day: 35 of the user's, then 5 of the app's behind them.
    for n in 0..35 {
        put_row(&hub, "b1", &format!("users-{n}"), None, Some(now - 2 * DAY - n));
    }
    for n in 0..5 {
        put_row(&hub, "b1", &format!("old-{n}"), Some("a"), Some(now - 3 * DAY - n));
    }
    let a = app("a", Level::Ask, &[Scope::Threads]);
    let first = call(&hub, &a, "thread_list", &json!({"limit": 20})).await.unwrap();
    let shown: Vec<&str> = first["threads"].as_array().unwrap().iter().map(|t| t["taskId"].as_str().unwrap()).collect();
    assert_eq!(shown.len(), 20);
    assert!(shown[..3].iter().all(|t| t.starts_with("live-")), "live ones first, never cut: {shown:?}");
    let ids = every_page(&hub, &a, json!({"limit": 20})).await;
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!((ids.len(), unique.len()), (28, 28), "each once, the user's never: {ids:?}");
    assert!(ids.iter().filter(|t| t.starts_with("old-")).count() == 5, "past the pages of the user's: {ids:?}");
    // One box, a page larger than the archive's, and a page of live ones only: still every one.
    assert_eq!(every_page(&hub, &a, json!({"limit": 50, "botId": "b1"})).await.len(), 25);
    // Another bot's thread that ended a little earlier than all of b1's recent ones: a box's short list of recent
    // ones never hides one of them behind the cursor.
    for n in 20..30 {
        put_row(&hub, "b1", &format!("recent-{n}"), Some("a"), Some(now - 1000 - n));
    }
    put_row(&hub, "b2", "b2-ended", Some("a"), Some(now - 5000));
    let ids = every_page(&hub, &a, json!({"limit": 20})).await;
    assert_eq!(ids.len(), 39, "{ids:?}");
    assert!((0..30).all(|n| ids.contains(&format!("recent-{n}"))) && ids.contains(&"b2-ended".to_owned()), "{ids:?}");
    let live_only = call(&hub, &a, "thread_list", &json!({"limit": 2})).await.unwrap();
    assert_eq!(live_only["threads"].as_array().unwrap().len(), 3);
    assert!(live_only["next"].is_string(), "it leads on to the ended ones");
}

#[tokio::test]
async fn an_app_never_ends_or_reruns_the_owners_work_nor_goes_past_its_live_threads() {
    let hub = hub();
    hub.store.save_bot(&bot_cfg("b1")).unwrap();
    let full = app("a", Level::Allow, &[Scope::Threads, Scope::AllThreads]);
    // A routine's run that stopped.
    let mut run = json!({"id": "run", "title": "run", "brief": "x", "status": "stopped", "order": 1, "createdAt": 1,
        "endedAt": 5, "source": {"kind": "routine", "id": "r", "run": "x"}});
    run["setup"] = json!({});
    hub.store.kv_set("work.b1", &json!([run]).to_string()).unwrap();
    for how in ["retry", "stop", "drop"] {
        let args = json!({"botId": "b1", "taskId": "run", "how": how});
        assert_eq!(refused(&hub, &full, "thread_steer", args).await, Code::CapabilityDenied, "{how}");
    }
    let now = json!({"botId": "b1", "taskId": "run", "how": "now"});
    assert_eq!(refused(&hub, &full, "thread_steer", now).await, Code::InvalidRequest, "no other work gives way");
    let interrupt = json!({"botId": "b1", "taskId": "run"});
    assert_eq!(refused(&hub, &full, "thread_interrupt", interrupt).await, Code::CapabilityDenied, "nor is stopped");
    // Its own thread that ended, while as many of its threads as it may have are going: neither a retry nor new
    // words start it again.
    put_task(&hub, "b1", "ended", "thread-e", Some(("a", Level::Ask)), json!({}));
    let mut all: Vec<Value> = serde_json::from_str(&hub.store.kv_get("work.b1").unwrap()).unwrap();
    let task = all.iter_mut().find(|t| t["id"] == "ended").unwrap();
    (task["status"], task["endedAt"]) = (json!("failed"), json!(5));
    hub.store.kv_set("work.b1", &json!(all).to_string()).unwrap();
    for n in 0..MAX_LIVE {
        put_task(&hub, "b1", &format!("live-{n}"), &format!("thread-{n}"), Some(("a", Level::Ask)), json!({}));
    }
    let retry = json!({"botId": "b1", "taskId": "ended", "how": "retry"});
    assert_eq!(refused(&hub, &full, "thread_steer", retry).await, Code::RateLimited);
    assert_eq!(refused(&hub, &full, "thread_update", words("ended", &json!({}))).await, Code::RateLimited);
    // A retry of words it gave already gives nothing, so the limit doesn't stop it: it gets that message back.
    let nonce = calls::request_key(&full, "thread_update", "k1");
    let first = hub
        .add_entry(&Lane::main("thread-e"), EntryKind::User, 1, &json!({"text": "again", "clientNonce": nonce}))
        .unwrap();
    let retry = words("ended", &json!({"clientRequestId": "k1"}));
    let replayed = call(&hub, &full, "thread_update", &retry).await.unwrap();
    assert_eq!((&replayed["entryId"], &replayed["replayed"]), (&json!(first.id), &json!(true)));
    // Past its seven days the same id is a new message, which a retry then gets back.
    hub.store.backdate_entry(&first.id, crate::store::now_ms() - 8 * super::super::clients::DAY_MS);
    let mut all: Vec<Value> = serde_json::from_str(&hub.store.kv_get("work.b1").unwrap()).unwrap();
    let task = all.iter_mut().find(|t| t["id"] == "ended").unwrap();
    (task["status"], task["endedAt"]) = (json!("working"), Value::Null);
    hub.store.kv_set("work.b1", &json!(all).to_string()).unwrap();
    let late = call(&hub, &full, "thread_update", &retry).await.unwrap();
    assert!(late["replayed"] == false && late["entryId"] != json!(first.id), "{late}");
    let again = call(&hub, &full, "thread_update", &retry).await.unwrap();
    assert_eq!((&again["entryId"], &again["replayed"]), (&late["entryId"], &json!(true)));
    // Tried again on a new thread since: a retry of that message still gets it back, never a second one.
    let mut all: Vec<Value> = serde_json::from_str(&hub.store.kv_get("work.b1").unwrap()).unwrap();
    all.iter_mut().find(|t| t["id"] == "ended").unwrap()["thread"] = json!("thread-n");
    hub.store.kv_set("work.b1", &json!(all).to_string()).unwrap();
    let mut fresh = bot_cfg("thread-n");
    fresh.thread_of = Some("b1".into());
    hub.store.save_bot(&fresh).unwrap();
    let moved = call(&hub, &full, "thread_update", &retry).await.unwrap();
    assert_eq!((&moved["entryId"], &moved["replayed"]), (&late["entryId"], &json!(true)));
}

#[tokio::test]
async fn a_refused_message_leaves_an_archived_thread_in_the_archive() {
    let hub = hub();
    hub.store.save_bot(&bot_cfg("b1")).unwrap();
    let full = app("a", Level::Allow, &[Scope::Threads]);
    // Its own thread that ended long ago, in the archive with its thread bot parked.
    put_task(&hub, "b1", "old", "thread-o", Some(("a", Level::Ask)), json!({}));
    put_in_archive(&hub, "old", "thread-o", 5);
    // As many of its threads as it may have are going: the message is refused.
    for n in 0..MAX_LIVE {
        put_task(&hub, "b1", &format!("live-{n}"), &format!("thread-{n}"), Some(("a", Level::Ask)), json!({}));
    }
    let update = words("old", &json!({}));
    assert_eq!(refused(&hub, &full, "thread_update", update).await, Code::RateLimited);
    assert!(hub.store.archived_task("b1", "old").unwrap().is_some(), "it stays in the archive");
    assert!(hub.store.parked_thread("thread-o").unwrap().is_some(), "its thread stays parked");
    assert!(in_box(&hub, "old").is_null(), "and never comes back to the box");
}

#[tokio::test]
async fn each_session_without_a_token_has_its_own_calls_a_minute() {
    let hub = hub();
    let session = |s: &str| Principal { session: Some(s.into()), ..app("local", Level::Read, &[Scope::Threads]) };
    let (s1, s2) = (session("s1"), session("s2"));
    for _ in 0..calls::CALLS_PER_MINUTE {
        call(&hub, &s1, "worker_capabilities", &json!({})).await.unwrap();
    }
    assert_eq!(refused(&hub, &s1, "worker_capabilities", json!({})).await, Code::RateLimited);
    assert!(call(&hub, &s2, "worker_capabilities", &json!({})).await.is_ok(), "another session's calls count apart");
}

#[tokio::test]
async fn thread_wait_sees_progress_on_any_entry_not_only_the_newest() {
    let hub = hub();
    hub.store.save_bot(&bot_cfg("b1")).unwrap();
    put_task(&hub, "b1", "mine", "thread-w", Some(("a", Level::Ask)), json!({}));
    let a = app("a", Level::Ask, &[Scope::Threads]);
    let lane = Lane::main("thread-w");
    let earlier = hub.add_entry(&lane, EntryKind::Tool, 1, &json!({"title": "npm test", "status": "running"})).unwrap();
    hub.add_entry(&lane, EntryKind::Tool, 1, &json!({"title": "cargo test", "status": "running"})).unwrap();
    let wait = json!({"botId": "b1", "taskId": "mine", "timeoutSecs": 0});
    let before = call(&hub, &a, "thread_wait", &wait).await.unwrap()["cursor"].clone();
    // The earlier of two tools running together moves on; the newest entry stays as it was.
    hub.edit_entry(&earlier.id, |e| {
        e.data["status"] = "done".into();
        Ok(true)
    })
    .unwrap();
    let after = call(&hub, &a, "thread_wait", &wait).await.unwrap()["cursor"].clone();
    assert_ne!(before, after, "the cursor changes with any entry");
    let since = json!({"botId": "b1", "taskId": "mine", "timeoutSecs": 0, "cursor": before});
    assert_eq!(call(&hub, &a, "thread_wait", &since).await.unwrap()["timedOut"], false, "it answers at once");
}

#[tokio::test]
async fn thread_read_steps_show_what_a_tool_returned_held_to_the_size_asked() {
    let hub = hub();
    hub.store.save_bot(&bot_cfg("b1")).unwrap();
    put_task(&hub, "b1", "mine", "thread-r", Some(("a", Level::Ask)), json!({}));
    let a = app("a", Level::Ask, &[Scope::Threads]);
    let failed = format!("error[E0425]: cannot find value `x`{}", " in this scope".repeat(40));
    let tool = json!({"title": "cargo build", "status": "failed", "output": failed});
    hub.add_entry(&Lane::main("thread-r"), EntryKind::Tool, 1, &tool).unwrap();
    let read = json!({"botId": "b1", "taskId": "mine", "view": "steps", "maxCharsPerItem": 100});
    let steps = call(&hub, &a, "thread_read", &read).await.unwrap();
    let step = &steps["steps"][0];
    assert_eq!((&step["text"], &step["status"]), (&json!("cargo build"), &json!("failed")), "{steps}");
    let output = step["output"].as_str().unwrap();
    assert!(output.starts_with("error[E0425]") && output.chars().count() <= 101, "{output}");
    // Its last reply, with a whole turn of steps after it, is still the summary's.
    let lane = Lane::main("thread-r");
    hub.add_entry(&lane, EntryKind::Agent, 1, &json!({"text": "Fixed the build.", "final": true})).unwrap();
    for n in 0..60 {
        hub.add_entry(&lane, EntryKind::Tool, 2, &json!({"title": format!("step {n}"), "status": "done"})).unwrap();
    }
    let summary = call(&hub, &a, "thread_read", &json!({"botId": "b1", "taskId": "mine"})).await.unwrap();
    assert_eq!(summary["lastReply"], "Fixed the build.", "{summary}");
}

/// `args` with `more`.
fn with(mut args: Value, more: Value) -> Value {
    let Value::Object(more) = more else { panic!("an object") };
    args.as_object_mut().unwrap().extend(more);
    args
}

/// A message to the thread of `task`, with `more` options.
fn say(task: &str, more: &Value) -> Value {
    with(json!({"to": format!("thread:{task}"), "text": "go on"}), more.clone())
}

/// New words for the work of `task`, a thread of `b1`, with `more` options.
fn words(task: &str, more: &Value) -> Value {
    with(json!({"botId": "b1", "taskId": task, "text": "go on"}), more.clone())
}

#[tokio::test]
async fn an_option_that_does_nothing_for_whom_it_is_to_is_refused_not_ignored() {
    let hub = hub();
    hub.store.save_bot(&bot_cfg("b1")).unwrap();
    put_task(&hub, "b1", "mine", "thread-m", Some(("a", Level::Ask)), json!({}));
    let a = app("a", Level::Ask, &[Scope::Threads]);
    for more in [
        json!({"replyTo": "x"}),
        json!({"now": true}),
        json!({"intent": "resume"}),
        json!({"mode": "steer"}),
        json!({"text": " "}),
        json!({"text": "x".repeat(MAX_MESSAGE + 1)}),
        json!({"clientRequestId": "k".repeat(201)}),
    ] {
        assert_eq!(refused(&hub, &a, "send_message", say("mine", &more)).await, Code::InvalidRequest, "{more}");
    }
    for more in [
        json!({"text": " "}),
        json!({"text": "x".repeat(MAX_MESSAGE + 1)}),
        json!({"title": "x".repeat(1000)}),
        json!({"clientRequestId": "k".repeat(201)}),
    ] {
        assert_eq!(refused(&hub, &a, "thread_update", words("mine", &more)).await, Code::InvalidRequest, "{more}");
    }
    assert!(hub.store.messages_after(&Lane::main("thread-m"), 0, 5).unwrap().is_empty(), "nothing went");
    let unseen = refused(&hub, &a, "send_message", say("theirs", &json!({}))).await;
    assert_eq!(unseen, Code::NotFound);
}

/// Its thread ended and the bot's next task (`add_task`'s `after`) works on in the same session: that work isn't the
/// app's to write into, stop or answer for, and once it ended too the app's own thread works again when asked to.
#[tokio::test]
async fn an_app_never_reaches_the_work_that_followed_its_own_in_the_same_session() {
    let hub = hub();
    hub.store.save_bot(&bot_cfg("b1")).unwrap();
    put_task(&hub, "b1", "mine", "thread-m", Some(("a", Level::Ask)), json!({}));
    put_task(&hub, "b1", "next", "thread-m", None, json!({}));
    let end = |id: &str| {
        let mut all: Vec<Value> = serde_json::from_str(&hub.store.kv_get("work.b1").unwrap()).unwrap();
        let task = all.iter_mut().find(|t| t["id"] == id).unwrap();
        (task["status"], task["endedAt"]) = (json!("done"), json!(5));
        hub.store.kv_set("work.b1", &json!(all).to_string()).unwrap();
    };
    end("mine");
    let mut session = hub.attach_bot_for_test("thread-m");
    let mut choice = crate::chat::decision::card(
        "Which?",
        &["A".into(), "B".into()],
        None,
        crate::chat::decision::Answers::OptionsOrOwnWords,
    );
    choice["thread"] = json!({"id": "thread-m"});
    let card = hub.add_entry(&Lane::main("b1"), EntryKind::Notice, 1, &choice).unwrap().id;
    let a = with_inbox(app("a", Level::Ask, &[Scope::Threads]));
    let (update, question) = (words("mine", &json!({})), say("mine", &json!({})));
    let named = json!({"botId": "b1", "taskId": "mine"});
    let answer = json!({"action": "answer", "requestId": card, "option": "A"});
    for (tool, args) in [
        ("send_message", question.clone()),
        ("thread_update", update.clone()),
        ("thread_interrupt", named.clone()),
        ("thread_pending", with(named, answer)),
    ] {
        let error = call(&hub, &a, tool, &args).await.expect_err("refused");
        assert_eq!(code(&error), Code::InvalidRequest, "{tool} {args}");
        assert!(error.to_string().contains("another task"), "{tool}: {error:#}");
    }
    assert!(session.try_recv().is_err(), "nothing reached that session");
    assert!(hub.store.messages_after(&Lane::main("thread-m"), 0, 5).unwrap().is_empty());
    assert!(hub.store.open_questions().unwrap().is_empty(), "nor was its side session asked");
    end("next");
    let sent = call(&hub, &a, "send_message", &question).await.unwrap();
    assert!(asked(&hub, &sent).waits(), "{sent}");
    let again = call(&hub, &a, "thread_update", &update).await.unwrap();
    assert_eq!(again["state"], "ended", "{again}");
}

/// Its thread ended, however it did, the user's own Stop included: what its app asks waits on their page for the
/// thread's side session. The work stays as it ended, and its own session neither starts for it nor hears of it.
#[tokio::test]
async fn an_app_asks_its_own_thread_after_it_ended_and_nothing_of_it_starts_again() {
    let hub = hub();
    // No side session runs, so what is asked stays as it was asked.
    hub.rounds.hold();
    hub.store.save_bot(&bot_cfg("b1")).unwrap();
    let a = with_inbox(app("a", Level::Ask, &[Scope::Threads]));
    let stands = |id: &str| {
        let task = in_box(&hub, id);
        ["status", "endedAt", "stoppedBy", "result", "thread"].map(|key| task[key].clone())
    };
    for (id, how) in [
        ("done", json!({"status": "done", "result": "Fixed it."})),
        ("failed", json!({"status": "failed"})),
        ("own-stop", json!({"status": "stopped", "stoppedBy": "app"})),
        ("users-stop", json!({"status": "stopped", "stoppedBy": "user"})),
    ] {
        let thread = format!("thread-{id}");
        put_task(&hub, "b1", id, &thread, Some(("a", Level::Ask)), json!({}));
        save_with(&hub, id, &with(how, json!({"endedAt": 5})));
        let ended = stands(id);
        let sent = call(&hub, &a, "send_message", &say(id, &json!({}))).await;
        let sent = sent.unwrap_or_else(|error| panic!("{id}: {error:#}"));
        assert_eq!(sent["status"], "queued", "{id}: {sent}");
        let question = asked(&hub, &sent);
        assert!(question.waits() && question.recipient == thread, "{id}: {question:?}");
        assert_eq!(question.via, Via::OwnThread, "{id}");
        assert_eq!(stands(id), ended, "{id}: its work stays as it ended");
        assert!(!hub.has_actor(&thread), "{id}: its own session isn't started for it");
        assert!(hub.store.messages_after(&Lane::main(&thread), 0, 5).unwrap().is_empty(), "{id}: nor hears of it");
        // The user's Stop is theirs to undo: the side session isn't told of a way around it.
        let Some(Lead::Words { prompt }) = &question.lead else { panic!("{id}: words made as it was asked") };
        assert_eq!(prompt.contains("thread_update"), id != "users-stop", "{id}: {prompt}");
        assert_eq!(prompt.contains("The user stopped"), id == "users-stop", "{id}: {prompt}");
        assert!(!prompt.contains("goes on with its task"), "{id}: {prompt}");
    }
}

/// A thread that ended over a week ago is in the archive: its app asks it all the same, and it stays done. Whoever is
/// refused leaves it there.
#[tokio::test]
async fn an_app_asks_its_own_thread_in_the_archive_too() {
    let hub = hub();
    hub.rounds.hold();
    hub.store.save_bot(&bot_cfg("b1")).unwrap();
    put_task(&hub, "b1", "old", "thread-o", Some(("a", Level::Ask)), json!({}));
    put_in_archive(&hub, "old", "thread-o", 5);
    let question = say("old", &json!({}));
    let all = [Scope::Threads, Scope::AllThreads];
    let reader = with_inbox(app("a", Level::Read, &all));
    assert_eq!(refused(&hub, &reader, "send_message", question.clone()).await, Code::CapabilityDenied);
    let other = with_inbox(app("b", Level::Allow, &all));
    assert_eq!(refused(&hub, &other, "send_message", question.clone()).await, Code::InvalidRequest);
    let archived = || {
        let parked = hub.store.parked_thread("thread-o").unwrap().is_some();
        (hub.store.archived_task("b1", "old").unwrap().is_some(), parked)
    };
    assert_eq!(archived(), (true, true), "a refused question leaves it there");
    let a = with_inbox(app("a", Level::Ask, &[Scope::Threads]));
    let sent = call(&hub, &a, "send_message", &question).await.unwrap_or_else(|error| panic!("{error:#}"));
    assert!(asked(&hub, &sent).waits(), "{sent}");
    let task = in_box(&hub, "old");
    assert_eq!((&task["status"], &task["endedAt"]), (&json!("done"), &json!(5)), "it stays as it ended");
    assert!(!hub.has_actor("thread-o"), "its own session isn't started for it");
}

/// An ended thread answers whoever started it and nobody else, held to what the user lets them do. Whoever is refused
/// leaves nothing behind.
#[tokio::test]
async fn an_ended_thread_answers_only_whoever_started_it() {
    let hub = hub();
    hub.rounds.hold();
    hub.store.save_bot(&bot_cfg("b1")).unwrap();
    for (id, by) in [("mine", Some(("a", Level::Ask))), ("users", None), ("sessions", Some(("local", Level::Ask)))] {
        put_task(&hub, "b1", id, &format!("thread-{id}"), by, json!({}));
        save_with(&hub, id, &json!({"status": "done", "endedAt": 5}));
    }
    let by = with(in_box(&hub, "sessions")["startedBy"].take(), json!({"from": "session:one"}));
    save_with(&hub, "sessions", &json!({"startedBy": by}));
    let (own, all) = ([Scope::Threads], [Scope::Threads, Scope::AllThreads]);
    let session =
        |s: &str| Principal::new("local", s, Sender::Session(s.into()), vec![Row::new("session:*", "*", Level::Auto)]);
    let any = json!({});
    for (who, p, args, why) in [
        ("another app", app("b", Level::Allow, &own), say("mine", &any), Code::NotFound),
        ("another app that sees them all", app("b", Level::Allow, &all), say("mine", &any), Code::InvalidRequest),
        ("the app, of the user's thread", app("a", Level::Allow, &all), say("users", &any), Code::InvalidRequest),
        ("another session", session("two"), say("sessions", &any), Code::InvalidRequest),
        ("the app, which may only read", app("a", Level::Read, &own), say("mine", &any), Code::CapabilityDenied),
        ("the app, denied", app("a", Level::Deny, &own), say("mine", &any), Code::CapabilityDenied),
        (
            "the app, which only reads by this call",
            app("a", Level::Allow, &own),
            say("mine", &json!({"accessLimit": "read"})),
            Code::CapabilityDenied,
        ),
    ] {
        let said = call(&hub, &with_inbox(p), "send_message", &args).await.expect_err(who);
        assert_eq!(code(&said), why, "{who}: {said:#}");
    }
    assert!(hub.store.open_questions().unwrap().is_empty(), "nobody was asked anything");
    for thread in ["thread-mine", "thread-users", "thread-sessions"] {
        assert!(crate::chat::team::conversation::of(&hub.store, thread).is_empty(), "{thread}: no page is opened");
    }
    let sent = call(&hub, &with_inbox(session("one")), "send_message", &say("sessions", &any)).await.unwrap();
    assert!(asked(&hub, &sent).waits(), "whoever started it: {sent}");
}

/// A thread that is gone says why it may be, in the words one the app may not see is refused with, which so tell it
/// nothing of that one.
#[tokio::test]
async fn a_thread_that_is_gone_says_why_and_one_it_may_not_see_says_the_same() {
    let hub = hub();
    hub.rounds.hold();
    hub.store.save_bot(&bot_cfg("b1")).unwrap();
    put_task(&hub, "b1", "theirs", "thread-t", Some(("b", Level::Ask)), json!({}));
    put_task(&hub, "b1", "mine", "thread-m", Some(("a", Level::Ask)), json!({}));
    save_with(&hub, "mine", &json!({"status": "done", "endedAt": 5}));
    let a = with_inbox(app("a", Level::Ask, &[Scope::Threads]));
    let said = async |id: &str| {
        let refusal = call(&hub, &a, "send_message", &say(id, &json!({}))).await.expect_err("refused");
        (code(&refusal), refusal.to_string())
    };
    let gone = said("gone").await;
    assert_eq!(gone, said("theirs").await, "it can't tell them apart");
    assert!(gone.0 == Code::NotFound && gone.1.contains("deleted") && gone.1.contains("30 days"), "{gone:?}");
    // The user keeps threads for good: none ever goes for its age.
    work::archive::set_keep_days(&hub, 0).unwrap();
    let kept = said("gone").await.1;
    assert!(kept.contains("deleted") && !kept.contains("days"), "{kept}");
    // Its task is still there, its thread isn't: what it came to can be read, and only a new one answers.
    hub.store.delete_bot("thread-m").unwrap();
    let lost = said("mine").await.1;
    assert!(lost.contains("thread_read") && lost.contains("thread_launch"), "{lost}");
}

/// Another session here started it: one that sees it (both are "a session on this computer") still only asks
/// it, as each session is a party of its own.
#[tokio::test]
async fn a_thread_another_session_started_is_that_sessions() {
    let hub = hub();
    hub.store.save_bot(&bot_cfg("b1")).unwrap();
    put_task(&hub, "b1", "mine", "thread-m", Some(("local", Level::Ask)), json!({}));
    let mut all: Vec<Value> = serde_json::from_str(&hub.store.kv_get("work.b1").unwrap()).unwrap();
    all[0]["startedBy"]["from"] = "session:one".into();
    hub.store.kv_set("work.b1", &json!(all).to_string()).unwrap();
    let session = |s: &str| {
        let rows = vec![Row::new("session:*", "*", Level::Auto)];
        Principal::new("local", s, Sender::Session(s.into()), rows)
    };
    let update = words("mine", &json!({}));
    assert!(call(&hub, &session("one"), "thread_update", &update).await.is_ok());
    assert_eq!(refused(&hub, &session("two"), "thread_update", update).await, Code::CapabilityDenied);
}

/// What `thread_update` does goes by how the work stands; the work the user stopped starts again for them alone, and a
/// name they gave stays.
#[tokio::test]
async fn an_app_gives_its_threads_work_new_words_in_every_state_but_the_users_stop() {
    let hub = hub();
    hub.store.save_bot(&bot_cfg("b1")).unwrap();
    let a = app("a", Level::Ask, &[Scope::Threads]);
    for id in ["waits", "works", "ended", "own-stop", "users-stop"] {
        put_task(&hub, "b1", id, &format!("thread-{id}"), Some(("a", Level::Ask)), json!({}));
    }
    let mut all: Vec<Value> = serde_json::from_str(&hub.store.kv_get("work.b1").unwrap()).unwrap();
    for task in &mut all {
        let id = task["id"].as_str().unwrap().to_owned();
        match id.as_str() {
            "waits" => (task["status"], task["thread"]) = (json!("waiting"), Value::Null),
            "ended" => (task["status"], task["endedAt"]) = (json!("done"), json!(5)),
            "own-stop" => {
                (task["status"], task["endedAt"], task["stoppedBy"]) = (json!("stopped"), json!(5), json!("app"));
            }
            "users-stop" => {
                (task["status"], task["endedAt"], task["stoppedBy"]) = (json!("stopped"), json!(5), json!("user"));
            }
            _ => task["titleBy"] = "user".into(),
        }
    }
    hub.store.kv_set("work.b1", &json!(all).to_string()).unwrap();
    let _busy = hub.attach_bot_for_test("thread-works");
    for (id, state) in [("waits", "waiting"), ("works", "working"), ("ended", "ended"), ("own-stop", "ended")] {
        let named = words(id, &json!({"title": "Renamed"}));
        let done = call(&hub, &a, "thread_update", &named).await.unwrap();
        assert_eq!((&done["state"], &done["titled"]), (&json!(state), &json!(id != "works")), "{id}: {done}");
        let boxed: Vec<Value> = serde_json::from_str(&hub.store.kv_get("work.b1").unwrap()).unwrap();
        let title = boxed.iter().find(|t| t["id"] == id).unwrap()["title"].clone();
        assert_eq!(title == "Renamed", id != "works", "{id}: {title}");
    }
    let refusal = call(&hub, &a, "thread_update", &words("users-stop", &json!({}))).await.expect_err("the user's");
    assert_eq!(code(&refusal), Code::CapabilityDenied);
    assert!(refusal.to_string().contains("only they start it again"), "{refusal:#}");
    let retry = json!({"botId": "b1", "taskId": "users-stop", "how": "retry"});
    assert_eq!(refused(&hub, &a, "thread_steer", retry).await, Code::CapabilityDenied);
}

/// A worker tool call from a client that doesn't take tasks.
async fn call(hub: &Arc<Hub>, p: &Principal, tool: &str, args: &Value) -> Result<Value> {
    super::super::call(hub, p, tool, args, super::super::tasks::Shape::Result).await
}
