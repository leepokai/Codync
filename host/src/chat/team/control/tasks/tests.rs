use super::*;
use crate::chat::calls::context::tests::hub;
use crate::chat::team::control::access::{Level, Scope};
use crate::chat::team::control::threads::tests::{app, bot_cfg, put_task};
use crate::store::{EntryKind, Lane};

async fn call(hub: &Arc<Hub>, p: &Principal, tool: &str, args: &Value) -> Result<Value> {
    super::super::call(hub, p, tool, args, Shape::Result).await
}

fn code(e: &anyhow::Error) -> Code {
    e.downcast_ref::<Refusal>().unwrap_or_else(|| panic!("not a refusal: {e:#}")).code
}

/// Sets task `id` of `bot`'s box to `status`, with `result`.
fn set_status(hub: &Hub, bot: &str, id: &str, status: &str, result: &str) {
    let key = format!("work.{bot}");
    let mut all: Vec<Value> = serde_json::from_str(&hub.store.kv_get(&key).unwrap()).unwrap();
    let task = all.iter_mut().find(|t| t["id"] == id).unwrap();
    task["status"] = status.into();
    task["result"] = result.into();
    task["endedAt"] = 9.into();
    hub.store.kv_set(&key, &json!(all).to_string()).unwrap();
}

/// A thread `mine` of bot `b1` that app `a` started at Ask, and `a`'s task on it.
fn launched(hub: &Arc<Hub>) -> (Principal, String) {
    hub.store.save_bot(&bot_cfg("b1")).unwrap();
    put_task(hub, "b1", "mine", "thread-m", Some(("a", Level::Ask)), json!({}));
    let a = app("a", Level::Auto, &[Scope::Threads]);
    let work = Work::Thread { bot: "b1".into(), task: "mine".into() };
    let made = create(hub, &a, "thread_launch", &work, "", "Thread started").unwrap();
    assert_eq!((&made["resultType"], &made["status"]), (&json!("task"), &json!("working")), "{made}");
    assert_eq!((made["ttlMs"].as_i64(), made["pollIntervalMs"].as_i64()), (Some(TTL_MS), Some(POLL_MS)));
    (a, made["taskId"].as_str().unwrap().to_owned())
}

#[test]
fn only_a_request_that_declares_the_extension_takes_a_task() {
    let caps = json!({"io.modelcontextprotocol/clientCapabilities": {"extensions": {EXTENSION: {}}}});
    assert!(declared(&caps));
    assert!(!declared(&json!({"io.modelcontextprotocol/clientCapabilities": {"extensions": {}}})));
    assert!(!declared(&Value::Null));
    assert_eq!((Shape::of(true), Shape::of(false)), (Shape::Task, Shape::Result));
}

#[tokio::test]
async fn a_task_reads_its_thread_where_it_stands_and_only_for_whoever_made_it() {
    let hub = hub();
    let (a, id) = launched(&hub);
    let get = json!({"taskId": id});
    let task = call(&hub, &a, "tasks_get", &get).await.unwrap();
    assert_eq!((&task["status"], &task["taskId"]), (&json!("working"), &json!(id)));
    assert!(task["createdAt"].as_str().is_some_and(|t| t.ends_with('Z')), "{task}");
    // A retry that started the same thread finds the same task.
    let again =
        create(&hub, &a, "thread_launch", &Work::Thread { bot: "b1".into(), task: "mine".into() }, "", "").unwrap();
    assert_eq!(again["taskId"], json!(id));
    // Another app, the same app as another session, or a made-up id: no such task.
    for (who, id) in [
        (app("b", Level::Allow, &[Scope::Threads]), id.clone()),
        (Principal { session: Some("other".into()), ..a.clone() }, id.clone()),
        (a.clone(), "f".repeat(64)),
        (a.clone(), "../work.b1".into()),
    ] {
        let refused = call(&hub, &who, "tasks_get", &json!({"taskId": id})).await.expect_err("not found");
        assert_eq!(code(&refused), Code::NotFound);
    }
    // Ended: done is completed with the thread's result, failed completed with isError, stopped cancelled.
    set_status(&hub, "b1", "mine", "done", "All green");
    let done = call(&hub, &a, "tasks_get", &get).await.unwrap();
    assert_eq!((&done["status"], &done["result"]["isError"]), (&json!("completed"), &json!(false)));
    let body: Value = serde_json::from_str(done["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!((&body["result"], &body["thread"]["taskId"]), (&json!("All green"), &json!("mine")));
    set_status(&hub, "b1", "mine", "failed", "tests failed");
    let failed = call(&hub, &a, "tasks_get", &get).await.unwrap();
    assert_eq!((&failed["status"], &failed["result"]["isError"]), (&json!("completed"), &json!(true)));
    set_status(&hub, "b1", "mine", "stopped", "");
    let stopped = call(&hub, &a, "tasks_get", &get).await.unwrap();
    assert_eq!(stopped["status"], "cancelled");
    assert!(stopped["result"].is_null());
    // Past its time it is gone.
    let key = format!("{RECORDS}{id}");
    let mut record: Value = serde_json::from_str(&hub.store.kv_get(&key).unwrap()).unwrap();
    record["created"] = (now_ms() - TTL_MS - 1).into();
    hub.store.kv_set(&key, &record.to_string()).unwrap();
    assert_eq!(code(&call(&hub, &a, "tasks_get", &get).await.unwrap_err()), Code::NotFound);
}

#[tokio::test]
async fn a_choice_card_is_an_input_request_and_an_approval_only_a_status_message() {
    let hub = hub();
    let (a, id) = launched(&hub);
    let get = json!({"taskId": id});
    hub.add_entry(
        &Lane::main("b1"),
        EntryKind::Permission,
        1,
        &json!({"status": "pending", "title": "Run npm test", "thread": {"id": "thread-m"}}),
    )
    .unwrap();
    let waits = call(&hub, &a, "tasks_get", &get).await.unwrap();
    assert_eq!(waits["status"], "working", "an approval is the user's: {waits}");
    assert!(waits["statusMessage"].as_str().is_some_and(|m| m.contains("Run npm test")), "{waits}");
    let mut data = crate::chat::decision::card(
        "Which branch?",
        &["main".into(), "dev".into()],
        None,
        crate::chat::decision::Answers::OptionsOrOwnWords,
    );
    data["thread"] = json!({"id": "thread-m"});
    let card = hub.add_entry(&Lane::main("b1"), EntryKind::Notice, 1, &data).unwrap();
    let asks = call(&hub, &a, "tasks_get", &get).await.unwrap();
    assert_eq!(asks["status"], "input_required");
    let request = &asks["inputRequests"][&card.id];
    assert_eq!(request["method"], "elicitation/create");
    assert_eq!(request["params"]["requestedSchema"]["properties"]["option"]["enum"], json!(["main", "dev"]));
    // Keys that aren't open and declined requests are left alone; an option that isn't one is refused.
    let ignored = json!({"taskId": id, "inputResponses": {"nope": {"action": "accept", "content": {"option": "main"}},
        card.id.clone(): {"action": "decline"}}});
    assert_eq!(call(&hub, &a, "tasks_update", &ignored).await.unwrap(), json!({}));
    let wrong =
        json!({"taskId": id, "inputResponses": {card.id.clone(): {"action": "accept", "content": {"option": "x"}}}});
    assert_eq!(code(&call(&hub, &a, "tasks_update", &wrong).await.unwrap_err()), Code::InvalidRequest);
    // Reading only: never an answer.
    let reader = Principal { approved: Level::Read, ..a.clone() };
    let answer =
        json!({"taskId": id, "inputResponses": {card.id.clone(): {"action": "accept", "content": {"option": "main"}}}});
    assert_eq!(code(&call(&hub, &reader, "tasks_update", &answer).await.unwrap_err()), Code::CapabilityDenied);
}

/// `tasks_update` is another way to answer a card: a rule between the two apps closes it as it does `thread_pending`.
#[tokio::test]
async fn a_rule_between_two_apps_holds_answers_through_tasks_update_too() {
    use crate::access::{self, Row};
    let hub = hub();
    hub.store.save_bot(&bot_cfg("b1")).unwrap();
    put_task(&hub, "b1", "theirs", "thread-y", Some(("y", Level::Ask)), json!({}));
    let x = app("x", Level::Auto, &[Scope::Threads, Scope::AllThreads]);
    crate::chat::team::control::clients::let_in(&hub.store, &["x", "y"], &[Scope::Threads, Scope::AllThreads]);
    let choices = ["main".into(), "dev".into()];
    let mut data =
        crate::chat::decision::card("Which?", &choices, None, crate::chat::decision::Answers::OptionsOrOwnWords);
    data["thread"] = json!({"id": "thread-y"});
    let card = hub.add_entry(&Lane::main("b1"), EntryKind::Notice, 1, &data).unwrap().id;
    // X wrote to Y's thread, so X has a task on it.
    let work = Work::Thread { bot: "b1".into(), task: "theirs".into() };
    let id = create(&hub, &x, "send_message", &work, "e1", "Message sent").unwrap()["taskId"].clone();
    let answer = |option: &str| json!({"taskId": id, "inputResponses": {card.clone(): {"action": "accept", "content": {"option": option}}}});
    let rule = |from: &str, to: &str, level| {
        access::change(&hub.store, |rows| {
            *rows = vec![Row::new(format!("app:{from}"), format!("app:{to}"), level)];
            Ok(())
        })
    };

    rule("x", "y", Level::Deny).unwrap();
    let refused = call(&hub, &x, "tasks_update", &answer("main")).await.unwrap_err();
    assert_eq!(code(&refused), Code::ModeEscalationDenied, "{refused:#}");
    // The other direction's row closes nothing here: the call gets as far as reading the option.
    rule("y", "x", Level::Deny).unwrap();
    let wrong = call(&hub, &x, "tasks_update", &answer("nope")).await.unwrap_err();
    assert_eq!(code(&wrong), Code::InvalidRequest, "{wrong:#}");
}

#[tokio::test]
async fn cancelling_stops_the_apps_own_thread_never_the_owners_work() {
    let hub = hub();
    let (a, id) = launched(&hub);
    assert_eq!(call(&hub, &a, "tasks_cancel", &json!({"taskId": id})).await.unwrap(), json!({}));
    let task = call(&hub, &a, "tasks_get", &json!({"taskId": id})).await.unwrap();
    assert_eq!(task["status"], "cancelled");
    let full = app("a", Level::Allow, &[Scope::Threads, Scope::Routines, Scope::Workflows]);
    let run = create(&hub, &full, "workflow_run", &Work::Workflow { run: "r1".into() }, "", "");
    // A workflow run it can't see any more is no task of its; one it made is refused anyway.
    let record = Record {
        work: Work::Routine { bot: "b1".into(), run: "r1".into() },
        owner: owner(&full),
        created: now_ms(),
        outcome: None,
        delivered: false,
    };
    let rid = "b".repeat(64);
    save(&hub, &rid, &record).unwrap();
    let refused = call(&hub, &full, "tasks_cancel", &json!({"taskId": rid})).await.unwrap_err();
    assert_eq!(code(&refused), Code::CapabilityDenied, "{refused:#}");
    assert!(run.is_err(), "no such run: nothing to follow");
}

#[tokio::test]
async fn a_watch_answers_what_changed_since_its_cursors_and_what_is_gone() {
    let hub = hub();
    let (a, id) = launched(&hub);
    let all = call(&hub, &a, "tasks_watch", &json!({"tasks": [id, "c".repeat(64)], "waitSecs": 0})).await.unwrap();
    assert_eq!(all["tasks"][0]["task"]["taskId"], json!(id));
    assert_eq!(all["gone"], json!(["c".repeat(64)]));
    let cursor = all["tasks"][0]["cursor"].clone();
    let watch = json!({"tasks": [{"taskId": id, "cursor": cursor}], "waitSecs": 0});
    let quiet = call(&hub, &a, "tasks_watch", &watch).await.unwrap();
    assert_eq!(quiet["tasks"], json!([]), "nothing changed");
    set_status(&hub, "b1", "mine", "done", "ok");
    let moved = call(&hub, &a, "tasks_watch", &watch).await.unwrap();
    assert_eq!(moved["tasks"][0]["task"]["status"], "completed");
    // Only the cloud listens: a session here watches.
    let listen = json!({"sub": "s1", "tasks": [id], "user": "u"});
    assert_eq!(code(&call(&hub, &a, "tasks_listen", &listen).await.unwrap_err()), Code::InvalidRequest);
}

#[tokio::test]
async fn polling_counts_apart_from_the_calls_that_do_something() {
    use crate::chat::team::control::access::{class, follows_tasks};
    assert!(follows_tasks("tasks_get") && follows_tasks("tasks_watch") && !follows_tasks("tasks_cancel"));
    for tool in ["tasks_get", "tasks_update", "tasks_cancel", "tasks_watch", "tasks_listen"] {
        assert!(class(tool, &Value::Null).is_some() && method(tool), "{tool}");
    }
    // A poll that answered leaves no line in the audit; a refused one does.
    let hub = hub();
    let (a, id) = launched(&hub);
    call(&hub, &a, "tasks_get", &json!({"taskId": id})).await.unwrap();
    call(&hub, &a, "tasks_watch", &json!({"tasks": [id], "waitSecs": 0})).await.unwrap();
    let audit = || hub.store.kv_get("mcp.audit").unwrap_or_default();
    assert!(!audit().contains("tasks_"), "{}", audit());
    call(&hub, &a, "tasks_get", &json!({"taskId": "f".repeat(64)})).await.unwrap_err();
    assert!(audit().contains("tasks_get"), "{}", audit());
}

#[tokio::test]
async fn without_the_threads_scope_a_thread_task_is_neither_answered_nor_cancelled() {
    let hub = hub();
    let (a, id) = launched(&hub);
    let unscoped = Principal { scopes: vec![], ..a.clone() };
    for tool in ["tasks_update", "tasks_cancel"] {
        let args = json!({"taskId": id, "inputResponses": {"x": {"action": "accept"}}});
        assert_eq!(code(&call(&hub, &unscoped, tool, &args).await.unwrap_err()), Code::NotFound, "{tool}");
    }
    assert_eq!(call(&hub, &a, "tasks_get", &json!({"taskId": id})).await.unwrap()["status"], "working");
}
