//! A real host restarting mid-turn: a turn on an agent its shim keeps (`agent::shim`) goes on in the same agent
//! process, with nothing repeated, and the next host takes it over; an idle agent is kept too, with what it runs in the
//! background; a host that crashes leaves no agent behind, and its turn is resumed as before.

#![cfg(unix)]
use common::host::Host;
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A test host whose bots' agents run under shims.
async fn kept_host() -> Host {
    Host::start_with(&[("CODYNC_AGENT_SHIMS", OsStr::new("on"))]).await
}

async fn kept_bot(host: &Host) -> (String, PathBuf) {
    kept_bot_with(host, json!({"command": common::fixture_command("kept_agent.py", "")})).await
}

/// A kept bot with `fields` set on it (its `command` among them).
async fn kept_bot_with(host: &Host, fields: Value) -> (String, PathBuf) {
    let mut bot = json!({"name": "Kept", "backend": "custom", "notify": false});
    bot.as_object_mut().expect("an object").extend(fields.as_object().expect("an object").clone());
    let id = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    (id, common::folder(&host.home, "Kept"))
}

/// The pids its agent processes started with, in order.
fn starts(folder: &Path) -> Vec<String> {
    std::fs::read_to_string(folder.join("agent.pid")).unwrap_or_default().lines().map(str::to_owned).collect()
}

async fn entries(host: &Host, bot: &str) -> Vec<Value> {
    host.call("history", json!({"botId": bot})).await["entries"].as_array().expect("entries is a list").clone()
}

async fn wait_for(host: &Host, bot: &str, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let mut found = None;
    common::eventually(what, Duration::from_mins(1), async || {
        found = entries(host, bot).await.into_iter().rev().find(|e| pred(e));
        found.is_some()
    })
    .await;
    found.expect("eventually returned only once it was found")
}

fn says(text: &'static str) -> impl Fn(&Value) -> bool {
    move |e| e["kind"] == "agent" && e["data"]["text"].as_str().is_some_and(|t| t.contains(text))
}

async fn idle(host: &Host, bot: &str) {
    common::eventually("the turn ends", Duration::from_mins(1), async || {
        common::bot(&host.snapshot().await, bot)["status"] == "idle"
    })
    .await;
}

#[tokio::test]
async fn a_turn_goes_on_in_the_same_agent_across_a_host_restart() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "go"})).await;
    wait_for(&host, &bot, "the turn starts", says("Started.")).await;
    let pid = starts(&folder)[0].clone();

    // Two hours in: a turn its agent still works on is taken over however long it has run.
    host.restart(|home| {
        let db = rusqlite::Connection::open(home.join("codync.db")).unwrap();
        let hours_ago = chrono::Utc::now().timestamp_millis() - 2 * 60 * 60 * 1000;
        db.execute("UPDATE durable SET value = json_set(value, '$.started', ?1) WHERE kind = 'turn'", [hours_ago])
            .unwrap();
    })
    .await;
    assert!(common::alive(&pid), "the agent kept working while no host ran");
    std::fs::write(folder.join("release"), "").unwrap();
    wait_for(&host, &bot, "the kept turn finishes", says("Finished.")).await;
    idle(&host, &bot).await;

    assert_eq!(starts(&folder), [pid.as_str()], "no second agent started");
    let history = entries(&host, &bot).await;
    let count = |text| history.iter().filter(|e| says(text)(e)).count();
    assert_eq!((count("Started."), count("Finished."), count("Resumed.")), (1, 1, 0), "{history:#?}");
    // The reply it was streaming as the host stopped goes on in the same message, which ends the turn.
    let reply = history.iter().find(|e| says("Finished.")(e)).unwrap();
    assert!(says("Started.")(reply), "{history:#?}");
    assert_eq!(reply["data"]["final"], true, "{reply}");
    assert!(!history.iter().any(|e| e["kind"] == "notice" && e["data"]["style"] == "error"), "{history:#?}");

    // The next turn starts a process this host sets up, on the same session.
    host.call("send", json!({"botId": bot, "text": "again"})).await;
    common::eventually("the next turn starts", Duration::from_mins(1), async || starts(&folder).len() == 2).await;
    common::eventually("the kept agent stops", Duration::from_secs(40), async || !common::alive(&pid)).await;
    // Idle when the test's host stops, so it leaves nothing running.
    idle(&host, &bot).await;
}

/// An update from a released host, which kept its records as kv rows without the turn's own state: the new host takes
/// them over as it starts, and the turn goes on in the same agent.
#[tokio::test]
async fn a_turn_a_released_host_kept_goes_on_in_the_same_agent() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "go"})).await;
    wait_for(&host, &bot, "the turn starts", says("Started.")).await;
    let pid = starts(&folder)[0].clone();

    host.restart(|home| {
        let db = rusqlite::Connection::open(home.join("codync.db")).unwrap();
        let as_released = "INSERT INTO kv SELECT 'agent.kept.' || key,
                json_remove(value, '$.turn_text', '$.turn_entries', '$.turn_all_entries', '$.turn_call')
                FROM durable WHERE kind = 'actor';
            INSERT INTO kv SELECT 'turn.inflight.' || key, json_extract(value, '$.started')
                FROM durable WHERE kind = 'turn';";
        db.execute_batch(as_released).unwrap();
        assert_eq!(db.execute("DELETE FROM durable", []).unwrap(), 2);
    })
    .await;
    std::fs::write(folder.join("release"), "").unwrap();
    wait_for(&host, &bot, "the kept turn finishes", says("Finished.")).await;
    idle(&host, &bot).await;

    assert_eq!(starts(&folder), [pid.as_str()], "no second agent started");
    let history = entries(&host, &bot).await;
    assert!(!history.iter().any(|e| says("Resumed.")(e)), "{history:#?}");
}

/// A kept bot whose agent is out of usage once its turn goes on, with a fallback that answers.
async fn limited_bot(host: &Host) -> (String, PathBuf) {
    let standin = common::fixture_command("relay_agent.py", "standin");
    let command = common::fixture_command("kept_agent.py", "");
    let (bot, folder) =
        kept_bot_with(host, json!({"command": command, "fallbacks": [{"backend": "codex", "command": standin}]})).await;
    std::fs::write(folder.join("limit"), "").expect("write the flag file");
    (bot, folder)
}

/// The fallback carried the turn on: it answered, told the user's message, and the chat says why.
async fn carried_on(host: &Host, bot: &str, reason: &str) {
    wait_for(host, bot, "the fallback answers", says("standin answered")).await;
    idle(host, bot).await;
    let history = entries(host, bot).await;
    assert!(history.iter().any(|e| e["data"]["agentSwitch"]["reason"] == reason), "{history:#?}");
    assert!(!history.iter().any(|e| e["kind"] == "notice" && e["data"]["style"] == "error"), "{history:#?}");
    let prompts = host.log(bot, "standin.jsonl");
    let prompt = prompts.iter().rfind(|r| r["method"] == "session/prompt").expect("the fallback got a prompt");
    let text = prompt["params"]["prompt"][0]["text"].as_str().expect("text is a string");
    assert!(text.contains("go on with it"), "{text}");
}

#[tokio::test]
async fn a_turn_taken_over_after_a_restart_still_moves_to_the_fallback_at_a_usage_limit() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = limited_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "go on with it"})).await;
    wait_for(&host, &bot, "the turn starts", says("Started.")).await;
    host.restart(|_| {}).await;
    std::fs::write(folder.join("release"), "").unwrap();
    carried_on(&host, &bot, "usageLimit").await;
}

#[tokio::test]
async fn a_turn_resumed_after_a_crash_still_moves_to_the_fallback_at_a_usage_limit() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, _folder) = limited_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "go on with it"})).await;
    wait_for(&host, &bot, "the turn starts", says("Started.")).await;
    host.crash();
    host.restart(|_| {}).await;
    carried_on(&host, &bot, "usageLimit").await;
}

#[tokio::test]
async fn a_turn_resumed_after_a_crash_whose_agent_cant_start_moves_to_the_fallback() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = limited_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "go on with it"})).await;
    wait_for(&host, &bot, "the turn starts", says("Started.")).await;
    host.crash();
    std::fs::write(folder.join("broken"), "").unwrap();
    host.restart(|_| {}).await;
    carried_on(&host, &bot, "notStarting").await;
}

/// A quota notice streamed before the restart still makes the taken-over turn's refusal a usage limit, not a plain
/// "declined" (#639).
#[tokio::test]
async fn a_quota_notice_before_a_restart_still_ends_the_turn_as_a_usage_limit() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "quota"})).await;
    wait_for(&host, &bot, "the quota notice", says("Usage Limit Reached")).await;

    host.restart(|_| {}).await;
    std::fs::write(folder.join("release"), "").unwrap();
    let end = wait_for(&host, &bot, "the turn's end", |e| e["kind"] == "notice").await;
    assert!(end["data"]["text"].as_str().is_some_and(|t| t.contains("Usage Limit Reached")), "{end}");
    common::eventually("the turn fails", Duration::from_mins(1), async || {
        common::bot(&host.snapshot().await, &bot)["status"] == "failed"
    })
    .await;
}

/// An Antigravity `"\n⚠ Individual quota reached...\n"` chunk held before a host handover survives into the next host,
/// so a trailing `end_turn` still moves the turn to the fallback instead of completing with `"Started."`.
#[tokio::test]
async fn an_antigravity_quota_chunk_before_a_restart_still_falls_back_on_end_turn() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let standin = common::fixture_command("relay_agent.py", "standin");
    let command = common::fixture_command("kept_agent.py", "");
    let (bot, folder) = kept_bot_with(
        &host,
        json!({
            "backend": "antigravity",
            "command": command,
            "fallbacks": [{"backend": "codex", "command": standin}],
        }),
    )
    .await;
    host.call("send", json!({"botId": bot, "text": "go on with it agy_quota"})).await;
    wait_for(&host, &bot, "the plan update after the quota chunk", |e| e["kind"] == "plan").await;

    host.restart(|_| {}).await;
    std::fs::write(folder.join("release"), "").unwrap();
    carried_on(&host, &bot, "usageLimit").await;
    let history = entries(&host, &bot).await;
    assert!(!history.iter().any(says("Individual quota reached")), "{history:#?}");
}

/// The card the agent's permission request waits on stays the same through host restarts: the request its shim sends
/// again to each next host comes back to it, no second card shows, and the answer reaches the agent once.
#[tokio::test]
async fn a_permission_the_agent_waits_on_keeps_its_card_across_restarts() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "ask"})).await;
    let pending = |e: &Value| e["kind"] == "permission" && e["data"]["status"] == "pending";
    let first = wait_for(&host, &bot, "the card", pending).await;

    // Unanswered through two restarts, past the time its request has to come back.
    for _ in 0..2 {
        host.restart(|_| {}).await;
        tokio::time::sleep(Duration::from_secs(12)).await;
    }
    let history = entries(&host, &bot).await;
    let cards: Vec<&Value> = history.iter().filter(|e| e["kind"] == "permission").collect();
    assert_eq!(cards.len(), 1, "no second card: {cards:#?}");
    assert_eq!((&cards[0]["id"], &cards[0]["data"]["status"]), (&first["id"], &json!("pending")), "{cards:#?}");
    host.call("respondPermission", json!({"entryId": first["id"], "optionId": "allow"})).await;
    let reply = wait_for(&host, &bot, "the answer reaches the agent", says("Answered:")).await;
    assert!(reply["data"]["text"].as_str().unwrap().contains("\"allow\""), "{reply}");
    idle(&host, &bot).await;
    let answered = entries(&host, &bot).await.iter().filter(|e| says("Answered:")(e)).count();
    assert_eq!(answered, 1, "the answer reached the agent once");
    assert_eq!(starts(&folder).len(), 1, "no second agent started");
}

/// A press on a kept card as soon as the next host is up, before the request its shim sends again may have come back
/// to it, still answers the agent, once.
#[tokio::test]
async fn a_kept_permission_card_pressed_right_after_a_restart_answers_the_agent() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "ask"})).await;
    let pending = |e: &Value| e["kind"] == "permission" && e["data"]["status"] == "pending";
    let first = wait_for(&host, &bot, "the card", pending).await;

    host.restart(|_| {}).await;
    host.call("respondPermission", json!({"entryId": first["id"], "optionId": "allow"})).await;
    let reply = wait_for(&host, &bot, "the answer reaches the agent", says("Answered:")).await;
    assert!(reply["data"]["text"].as_str().unwrap().contains("\"allow\""), "{reply}");
    idle(&host, &bot).await;
    let history = entries(&host, &bot).await;
    assert_eq!(history.iter().filter(|e| says("Answered:")(e)).count(), 1, "the answer reached the agent once");
    let cards: Vec<&Value> = history.iter().filter(|e| e["kind"] == "permission").collect();
    assert_eq!(cards.len(), 1, "no second card: {cards:#?}");
    assert_eq!(cards[0]["data"]["status"], "answered", "{cards:#?}");
    assert_eq!(starts(&folder).len(), 1, "no second agent started");
}

/// A kept question pressed as soon as the next host is up, as [the permission
/// card](a_kept_permission_card_pressed_right_after_a_restart_answers_the_agent).
#[tokio::test]
async fn a_kept_question_pressed_right_after_a_restart_answers_the_agent() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) =
        kept_bot_with(&host, json!({"command": common::fixture_command("elicitation_agent.py", "")})).await;
    let pending =
        |e: &Value| e["kind"] == "notice" && e["data"]["decision"] == true && e["data"]["status"] == "pending";
    host.call("send", json!({"botId": bot, "text": "ASK_CHOICE"})).await;
    let first = wait_for(&host, &bot, "the question", pending).await;

    host.restart(|_| {}).await;
    host.call("respondDecision", json!({"entryId": first["id"], "option": "sqlite"})).await;
    wait_for(&host, &bot, "the answer reaches the agent", says("Reply:")).await;
    idle(&host, &bot).await;
    let replies: Vec<Value> = std::fs::read_to_string(folder.join("responses.jsonl"))
        .expect("the agent logged its reply")
        .lines()
        .map(|line| serde_json::from_str(line).expect("a JSON line"))
        .collect();
    assert_eq!(replies.len(), 1, "the answer reached the agent once: {replies:?}");
    assert_eq!(replies[0]["result"], json!({"action": "accept", "content": {"answer": "sqlite"}}));
    let history = entries(&host, &bot).await;
    let questions: Vec<&Value> = history.iter().filter(|e| e["data"]["decision"] == true).collect();
    assert_eq!(questions.len(), 1, "no second card: {questions:#?}");
    assert_eq!(questions[0]["data"]["status"], "answered", "{questions:#?}");
}

/// The agent's own question (`elicitation/create`) keeps its card as its permission request does: the same card, the
/// answer reaching the agent once.
#[tokio::test]
async fn a_question_the_agent_waits_on_keeps_its_card_across_a_restart() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) =
        kept_bot_with(&host, json!({"command": common::fixture_command("elicitation_agent.py", "")})).await;
    let pending =
        |e: &Value| e["kind"] == "notice" && e["data"]["decision"] == true && e["data"]["status"] == "pending";
    host.call("send", json!({"botId": bot, "text": "ASK_CHOICE"})).await;
    let first = wait_for(&host, &bot, "the question", pending).await;

    host.restart(|_| {}).await;
    tokio::time::sleep(Duration::from_secs(12)).await;
    let history = entries(&host, &bot).await;
    let questions: Vec<&Value> = history.iter().filter(|e| e["data"]["decision"] == true).collect();
    assert_eq!(questions.len(), 1, "no second card: {questions:#?}");
    assert_eq!(questions[0]["data"]["status"], "pending", "{questions:#?}");
    host.call("respondDecision", json!({"entryId": first["id"], "option": "sqlite"})).await;
    wait_for(&host, &bot, "the answer reaches the agent", says("Reply:")).await;
    idle(&host, &bot).await;
    let replies: Vec<Value> = std::fs::read_to_string(folder.join("responses.jsonl"))
        .expect("the agent logged its reply")
        .lines()
        .map(|line| serde_json::from_str(line).expect("a JSON line"))
        .collect();
    assert_eq!(replies.len(), 1, "the answer reached the agent once: {replies:?}");
    assert_eq!(replies[0]["result"], json!({"action": "accept", "content": {"answer": "sqlite"}}));
}

/// A host that crashes keeps no agent, so no request comes back to its card: it expires, and the turn resumes.
#[tokio::test]
async fn a_card_left_by_a_crashed_host_expires() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "ask"})).await;
    let card =
        wait_for(&host, &bot, "the card", |e| e["kind"] == "permission" && e["data"]["status"] == "pending").await;
    let pid = starts(&folder)[0].clone();

    host.crash();
    common::eventually("the agent stops with its host", Duration::from_secs(40), async || !common::alive(&pid)).await;
    host.restart(|_| {}).await;
    wait_for(&host, &bot, "the turn resumes", says("Resumed.")).await;
    idle(&host, &bot).await;
    let history = entries(&host, &bot).await;
    let old = history.iter().find(|e| e["id"] == card["id"]).expect("the card is in the chat");
    assert_eq!(old["data"]["status"], "expired", "{old}");
}

#[tokio::test]
async fn a_host_that_crashes_leaves_no_agent_and_its_turn_resumes() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "go"})).await;
    wait_for(&host, &bot, "the turn starts", says("Started.")).await;
    let pid = starts(&folder)[0].clone();

    host.crash();
    common::eventually("the agent stops with its host", Duration::from_secs(40), async || !common::alive(&pid)).await;
    host.restart(|_| {}).await;
    wait_for(&host, &bot, "the turn resumes", says("Resumed.")).await;
    idle(&host, &bot).await;
    let started = starts(&folder);
    assert_eq!(started.len(), 2, "{started:?}");
    assert!(!common::alive(&pid));
}

#[tokio::test]
async fn a_kept_turn_that_cant_be_taken_over_stops_its_agent_and_resumes() {
    if common::python_missing() {
        return;
    }
    // The bot runs another agent now; the record can't be read.
    for change in [
        "UPDATE durable SET value = json_set(value, '$.backend', 'other') WHERE kind = 'actor'",
        "UPDATE durable SET value = 'x' WHERE kind = 'actor'",
    ] {
        let mut host = kept_host().await;
        let (bot, folder) = kept_bot(&host).await;
        host.call("send", json!({"botId": bot, "text": "go"})).await;
        wait_for(&host, &bot, "the turn starts", says("Started.")).await;
        let pid = starts(&folder)[0].clone();

        host.restart(|home| {
            let db = rusqlite::Connection::open(home.join("codync.db")).unwrap();
            assert_eq!(db.execute(change, []).unwrap(), 1, "{change}");
        })
        .await;
        wait_for(&host, &bot, "the turn resumes", says("Resumed.")).await;
        idle(&host, &bot).await;
        assert!(!common::alive(&pid), "{change}: the kept agent stopped before the turn resumed");
        assert_eq!(starts(&folder).len(), 2, "{change}");
    }
}

#[tokio::test]
async fn a_plan_threads_agent_kept_by_an_earlier_host_is_stopped_not_taken_over() {
    if common::python_missing() {
        return;
    }
    // An earlier host may have run a plan thread's agent outside the OS sandbox: this one never takes it over, and the
    // turn goes on only as a new start would, which plan mode refuses where the sandbox can't hold it.
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "go"})).await;
    wait_for(&host, &bot, "the turn starts", says("Started.")).await;
    let pid = starts(&folder)[0].clone();

    host.restart(|home| {
        let db = rusqlite::Connection::open(home.join("codync.db")).unwrap();
        let plan = "UPDATE bots SET config = json_set(config, '$.plan', json('true')) WHERE id = ?1";
        assert_eq!(db.execute(plan, [&bot]).unwrap(), 1);
    })
    .await;
    common::eventually("the kept agent stops", Duration::from_mins(1), async || !common::alive(&pid)).await;
    assert!(!entries(&host, &bot).await.iter().any(says("Resumed.")), "no agent outside the sandbox goes on");
    assert_eq!(starts(&folder).len(), 1, "no agent starts where the sandbox can't hold a plan");
}

#[tokio::test]
async fn a_taken_over_turn_keeps_its_number_past_a_queued_message() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "go with a tool"})).await;
    let started = wait_for(&host, &bot, "the turn starts", says("Started.")).await;
    let pid = starts(&folder)[0].clone();
    // Queued behind the running turn, it holds the turn after it.
    host.call("send", json!({"botId": bot, "text": "later"})).await;

    host.restart(|_| {}).await;
    std::fs::write(folder.join("release"), "").unwrap();
    let tool = wait_for(&host, &bot, "the kept turn's tool call", |e| e["kind"] == "tool").await;
    assert_eq!(tool["turn"], started["turn"], "{tool}");
    // The queued message runs next, in an agent this host starts as the kept turn ends: wait for it instead of racing
    // it, then count what started.
    let later = wait_for(&host, &bot, "the queued turn", |e| says("Started.")(e) && e["turn"] != started["turn"]).await;
    assert!(later["turn"].as_i64() > started["turn"].as_i64(), "{later}");
    idle(&host, &bot).await;
    let history = entries(&host, &bot).await;
    assert!(!history.iter().any(says("Resumed.")), "the kept turn was taken over, not resumed: {history:#?}");
    let agents = starts(&folder);
    assert_eq!((agents.len(), agents[0].as_str()), (2, pid.as_str()), "only the queued turn started an agent");
}

#[tokio::test]
async fn a_switch_waiting_for_the_turn_stops_its_agent_and_the_turn_resumes() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "go"})).await;
    wait_for(&host, &bot, "the turn starts", says("Started.")).await;
    let pid = starts(&folder)[0].clone();
    // Another command, same backend: the switch waits for the turn to end.
    host.call("updateBot", json!({"id": bot, "command": common::fixture_command("kept_agent.py", "switched")})).await;

    host.restart(|_| {}).await;
    wait_for(&host, &bot, "the turn resumes", says("Resumed.")).await;
    idle(&host, &bot).await;
    assert!(!common::alive(&pid), "the old agent stopped with the host");
    assert_eq!(starts(&folder).len(), 2);
    let log = std::fs::read_to_string(host.home.join("host.log")).unwrap();
    let stopped = log.lines().find(|l| l.contains("the agent stops with the host")).unwrap_or_default();
    assert!(stopped.contains("\"restart\""), "the host said why the agent stopped with it: {stopped}");
}

#[tokio::test]
async fn an_idle_agent_and_its_background_work_outlive_a_host_restart() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "bg"})).await;
    wait_for(&host, &bot, "the turn ends", says("In the background.")).await;
    idle(&host, &bot).await;
    let (pid, bg) = (starts(&folder)[0].clone(), std::fs::read_to_string(folder.join("bg.pid")).unwrap());

    // What the agent asks while no host runs reaches the next one.
    host.restart(|_| std::fs::write(folder.join("ping"), "").unwrap()).await;
    assert!(common::alive(&pid), "the idle agent outlived its host");
    assert!(common::alive(&bg), "so did what it runs in the background");
    common::eventually("the next host answers the agent", Duration::from_mins(1), async || {
        folder.join("pinged").exists()
    })
    .await;

    // The next turn goes on in the same agent, as a restart would end what it runs in the background.
    std::fs::write(folder.join("release"), "").unwrap();
    host.call("send", json!({"botId": bot, "text": "again"})).await;
    wait_for(&host, &bot, "the next turn", says("Finished.")).await;
    idle(&host, &bot).await;
    assert_eq!(starts(&folder), [pid.as_str()], "no second agent started");
    assert!(common::alive(&bg));
    drop(host);
    common::eventually("the killed host's agent stops", Duration::from_secs(40), async || !common::alive(&pid)).await;
    common::kill(&bg);
}

#[tokio::test]
async fn an_idle_agent_kept_through_a_restart_starts_again_before_its_next_turn() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host).await;
    std::fs::write(folder.join("release"), "").unwrap();
    host.call("send", json!({"botId": bot, "text": "go"})).await;
    wait_for(&host, &bot, "the turn ends", says("Finished.")).await;
    idle(&host, &bot).await;
    let pid = starts(&folder)[0].clone();

    host.restart(|_| {}).await;
    assert!(common::alive(&pid), "the idle agent outlived its host");
    // Nothing runs in the background: the next turn starts a process this host sets up, on the same session.
    host.call("send", json!({"botId": bot, "text": "again"})).await;
    common::eventually("the next turn starts", Duration::from_mins(1), async || starts(&folder).len() == 2).await;
    common::eventually("the kept agent stops", Duration::from_secs(40), async || !common::alive(&pid)).await;
    idle(&host, &bot).await;
}

/// The modes the agent was switched to, in order.
fn switches(folder: &Path) -> Vec<String> {
    std::fs::read_to_string(folder.join("modes.log")).unwrap_or_default().lines().map(str::to_owned).collect()
}

/// A Bypass permissions bot's idle agent kept through a restart, with work in the background, still takes its next
/// turn in Bypass permissions: the agent lists modes only as a session opens, so the next host holds them as the last
/// one did.
#[tokio::test]
async fn a_kept_session_keeps_the_bots_mode_across_a_host_restart() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let fields = json!({"command": common::fixture_command("kept_agent.py", "modes"), "mode": "bypassPermissions"});
    let (bot, folder) = kept_bot_with(&host, fields).await;
    host.call("send", json!({"botId": bot, "text": "bg"})).await;
    wait_for(&host, &bot, "the turn ends", says("In the background.")).await;
    idle(&host, &bot).await;
    assert_eq!(switches(&folder), ["bypassPermissions"], "set once as the session opened");
    let (pid, bg) = (starts(&folder)[0].clone(), std::fs::read_to_string(folder.join("bg.pid")).unwrap());

    host.restart(|_| {}).await;
    std::fs::write(folder.join("release"), "").unwrap();
    host.call("send", json!({"botId": bot, "text": "again"})).await;
    wait_for(&host, &bot, "the next turn", says("Finished.")).await;
    idle(&host, &bot).await;

    let history = entries(&host, &bot).await;
    assert!(!history.iter().any(|e| e["kind"] == "notice" && e["data"]["style"] == "error"), "{history:#?}");
    assert_eq!(starts(&folder), [pid.as_str()], "the kept agent took the turn");
    assert_eq!(switches(&folder), ["bypassPermissions"]);
    drop(host);
    common::eventually("the killed host's agent stops", Duration::from_secs(40), async || !common::alive(&pid)).await;
    common::kill(&bg);
}

/// A bot whose mode the last host didn't pass on to its kept session (the bot's row changed, as a thread's is at host
/// start to follow its bot) is switched to it before its next turn: the session isn't held as already in the bot's mode.
#[tokio::test]
async fn a_kept_session_takes_the_mode_its_bot_has_after_the_restart() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let fields = json!({"command": common::fixture_command("kept_agent.py", "modes"), "mode": "bypassPermissions"});
    let (bot, folder) = kept_bot_with(&host, fields).await;
    host.call("send", json!({"botId": bot, "text": "bg"})).await;
    wait_for(&host, &bot, "the turn ends", says("In the background.")).await;
    idle(&host, &bot).await;
    let (pid, bg) = (starts(&folder)[0].clone(), std::fs::read_to_string(folder.join("bg.pid")).unwrap());

    host.restart(|home| {
        let db = rusqlite::Connection::open(home.join("codync.db")).unwrap();
        let manual = "UPDATE bots SET config = json_set(config, '$.mode', 'default') WHERE id = ?1";
        assert_eq!(db.execute(manual, [&bot]).unwrap(), 1);
    })
    .await;
    std::fs::write(folder.join("release"), "").unwrap();
    host.call("send", json!({"botId": bot, "text": "again"})).await;
    wait_for(&host, &bot, "the next turn", says("Finished.")).await;
    idle(&host, &bot).await;

    assert_eq!(starts(&folder), [pid.as_str()], "the kept agent took the turn");
    assert_eq!(switches(&folder), ["bypassPermissions", "default"]);
    drop(host);
    common::eventually("the killed host's agent stops", Duration::from_secs(40), async || !common::alive(&pid)).await;
    common::kill(&bg);
}
