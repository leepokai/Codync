//! The five pause orderings on `feat/bot-pause`. Each test holds the actor at the gap the
//! ordering needs (`CODYNC_RACE_GATE_DIR`, inert when unset) and asserts the invariant.

#![expect(clippy::unwrap_used, reason = "test code: a panic is the failure report")]

use common::host::Host;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::{Duration, Instant};

struct Gates {
    dir: PathBuf,
}

impl Gates {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("codync-race-gates-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    async fn host(&self) -> Host {
        Host::start_with(&[("CODYNC_RACE_GATE_DIR", self.dir.as_os_str())]).await
    }

    fn arm(&self, name: &str) {
        std::fs::write(self.dir.join(format!("{name}.hold")), "").unwrap();
    }

    fn release(&self, name: &str) {
        let path = self.dir.join(format!("{name}.hold"));
        if path.exists() {
            std::fs::remove_file(path).unwrap();
        }
    }

    async fn entered(&self, name: &str) {
        let path = self.dir.join(format!("{name}.entered"));
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if path.exists() {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for the {name} gate");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

async fn wait_for(what: &str, mut check: impl AsyncFnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if check().await {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn prompt_blob(host: &Host) -> String {
    let Ok(bots) = std::fs::read_dir(host.home.join("bots")) else { return String::new() };
    let mut out = String::new();
    for bot in bots.flatten() {
        let path = bot.path().join("workspace").join("prompts.jsonl");
        if let Ok(text) = std::fs::read_to_string(path) {
            out.push_str(&text);
            out.push('\n');
        }
    }
    out
}

fn around(text: &str, needle: &str) -> String {
    let Some(at) = text.find(needle) else { return text.chars().take(240).collect() };
    let start = text.floor_char_boundary(at.saturating_sub(80));
    let end = text.ceil_char_boundary((at + needle.len() + 160).min(text.len()));
    text[start..end].to_owned()
}

/// Whether one request *turn* prompt in `bot`'s own log carries `needle`: a single logged prompt that says "sent you
/// this request" and the words. The asker's own `MESSAGE ...|needle` prompt never says that, and — unlike [`leaked`] —
/// a box row never counts, so neither can satisfy it. `bot` is the bot that was asked: its threads work in its folder
/// and log there, so another bot's log (the asker's own turn, say) cannot stand in for the target's.
fn in_a_request_turn(host: &Host, bot: &str, needle: &str) -> bool {
    let path = host.workspace(bot).join("prompts.jsonl");
    std::fs::read_to_string(path).is_ok_and(|log| {
        log.lines().any(|line| {
            let Some(entry) = serde_json::from_str::<Value>(line).ok() else { return false };
            // The fixtures log a prompt as `text`; some log the ACP request shape.
            let text =
                entry["text"].as_str().or_else(|| entry["params"]["prompt"][0]["text"].as_str()).unwrap_or_default();
            text.contains("sent you this request") && text.contains(needle)
        })
    })
}

/// A bot-request turn that carries `needle`. The asker's own `MESSAGE ...|needle` prompt does not count: that line
/// never says "sent you this request".
async fn leaked(host: &Host, bot: &str, needle: &str) -> Option<String> {
    let Ok(bots) = std::fs::read_dir(host.home.join("bots")) else { return None };
    for entry in bots.flatten() {
        let path = entry.path().join("workspace").join("prompts.jsonl");
        let Ok(text) = std::fs::read_to_string(path) else { continue };
        if text.contains("sent you this request") && text.contains(needle) {
            return Some(around(&text, needle));
        }
    }
    let snapshot = host.snapshot().await;
    let row = snapshot["bots"].as_array()?.iter().find(|b| b["id"] == bot)?;
    let work = row["work"].as_array()?;
    work.iter().find(|task| task.to_string().contains(needle)).map(ToString::to_string)
}

/// The cut-off turn's continuation. The fixture answers by quoting the resume prompt, and the
/// prompt log keeps the same sentence. Neither is a bot-request turn.
async fn resumed_within(host: &Host, bot: &str, secs: u64) -> Option<String> {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        let prompts = prompt_blob(host);
        if prompts.contains("Codync restarted") {
            return Some(around(&prompts, "Codync restarted"));
        }
        let history = host.call("history", json!({"botId": bot})).await;
        let text = history.to_string();
        if text.contains("Codync restarted") {
            return Some(around(&text, "Codync restarted"));
        }
        if Instant::now() >= deadline {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn leaked_within(host: &Host, bot: &str, needle: &str, secs: u64) -> Option<String> {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        if let Some(found) = leaked(host, bot, needle).await {
            return Some(found);
        }
        if Instant::now() >= deadline {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The client shows Pause when hello says `botPause`.
///
/// `hello.version` is `CARGO_PKG_VERSION` for this build and for a release build of the same
/// commit, so a version comparison cannot say that the updater must leave this host alone.
#[tokio::test]
async fn a_host_that_honours_paused_says_so_in_hello() {
    let host = Host::start().await;
    let hello = host.call("hello", json!({})).await;
    assert_eq!(hello["botPause"], true, "{hello}");
}

async fn routine(host: &Host, bot: &str, name: &str, instruction: &str) -> String {
    let body = json!({"botId": bot, "name": name, "instruction": instruction, "triggers": [{"type": "webhook"}]});
    host.call("saveRoutine", body).await["routine"]["id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn a_request_queued_before_a_pause_does_not_start_after_resume() {
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let asker = host.fixture_bot("Ada", "work_agent.py", "").await;
    host.reply(&asker, "hello").await;

    host.call("send", json!({"botId": bot, "text": "HOLD:chat", "clientNonce": "hold-chat"})).await;
    wait_for("the held turn's prompt", async || prompt_blob(&host).contains("HOLD:chat")).await;

    // The request arrives while the target is unpaused, and the bot's box takes it; the pause then lands before the
    // box starts it. `before_boxed_request_insert` is where a pause's cleanup can run after the epoch check has passed
    // (`#798` boxes every request, so this is the only intake left). `work::paused` clears the waiting request of the
    // pause's own generation, so it is refused: the asker hears "paused", and the target's agent never sees it.
    gates.arm("before_boxed_request_insert");
    host.call(
        "send",
        json!({"botId": asker, "text": format!("MESSAGE {bot}|PRE_PAUSE_REQUEST"), "clientNonce": "pre-pause"}),
    )
    .await;
    gates.entered("before_boxed_request_insert").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    gates.release("before_boxed_request_insert");
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    std::fs::write(host.workspace(&bot).join("release-chat"), "").unwrap();

    let leaked = leaked_within(&host, &bot, "PRE_PAUSE_REQUEST", 15).await;
    assert!(leaked.is_none(), "a request queued before the pause started after resume: {leaked:?}");
    // A task a paused box keeps and starts on resume would show up as a request still sitting (or running) in the box.
    let snapshot = host.snapshot().await;
    let kept = snapshot["bots"].as_array().unwrap().iter().find(|b| b["id"] == bot).and_then(|bot| {
        bot["work"]
            .as_array()?
            .iter()
            .find(|task| task["source"]["kind"] == "request" && task.to_string().contains("PRE_PAUSE_REQUEST"))
            .cloned()
    });
    assert!(kept.is_none(), "a refused request was kept in the paused bot's box: {kept:?}");
}

/// A request caught by a pause is refused at once, not left waiting: the asker hears the refusal while the target is
/// still paused, the box keeps nothing, nothing starts on the resume, and the freed slot takes a new request then.
/// This is the fail-fast + rollback rule for code that only coordinates other bots (a review request, here a bot
/// request): unlike a scheduled message of the user's, it must not be held for the resume.
#[tokio::test]
async fn a_request_caught_by_a_pause_is_refused_at_once_and_the_slot_takes_a_new_one_after_resume() {
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let asker = host.fixture_bot("Ada", "work_agent.py", "").await;
    host.reply(&asker, "hello").await;

    gates.arm("before_boxed_request_insert");
    host.call(
        "send",
        json!({"botId": asker, "text": format!("MESSAGE {bot}|PRE_PAUSE_REQUEST"), "clientNonce": "refused"}),
    )
    .await;
    gates.entered("before_boxed_request_insert").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    gates.release("before_boxed_request_insert");

    // The asker is told while the target is still paused: the request's lifetime is completed by the refusal, so no
    // other bot waits on a turn that will never start.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let history = host.call("history", json!({"botId": asker})).await;
        let refused = history["entries"].as_array().is_some_and(|entries| {
            entries.iter().any(|e| {
                e["kind"] == "notice"
                    && e["data"]["status"] == "failed"
                    && e["data"]["text"].as_str().is_some_and(|text| text.contains("this bot is paused"))
            })
        });
        if refused {
            break;
        }
        assert!(Instant::now() < deadline, "the asker was never told the request was refused: {history}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Nothing of it runs on the resume, and the box holds nothing of it.
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    let ran = leaked_within(&host, &bot, "PRE_PAUSE_REQUEST", 10).await;
    assert!(ran.is_none(), "a refused request ran after the resume: {ran:?}");
    let snapshot = host.snapshot().await;
    let kept = snapshot["bots"].as_array().unwrap().iter().find(|b| b["id"] == bot).and_then(|bot| {
        bot["work"].as_array()?.iter().find(|task| task.to_string().contains("PRE_PAUSE_REQUEST")).cloned()
    });
    assert!(kept.is_none(), "a refused request stayed in the box: {kept:?}");

    // The slot it held is free: a new request after the resume is answered. `in_a_request_turn` reads the target's
    // own log only — one turn that says "sent you this request" and carries the words — so neither the asker's
    // outgoing message nor a box row can satisfy it.
    host.call(
        "send",
        json!({"botId": asker, "text": format!("MESSAGE {bot}|AFTER_PAUSE_REQUEST"), "clientNonce": "after"}),
    )
    .await;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if in_a_request_turn(&host, &bot, "AFTER_PAUSE_REQUEST") {
            break;
        }
        assert!(Instant::now() < deadline, "the new request never reached the target's agent");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A request that was already waiting in the box when the pause lands is refused at the pause too: the asker hears it
/// while the bot is still paused, and the row is gone rather than waiting for a resume. (The other path, a request
/// refused as the box takes it, is `a_request_caught_by_a_pause_is_refused_at_once_and_the_slot_takes_a_new_one_after_resume`.)
#[tokio::test]
async fn a_request_waiting_in_the_box_is_refused_at_the_pause() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.call("updateBot", json!({"id": bot, "maxThreads": 1})).await;
    let asker = host.fixture_bot("Ada", "work_agent.py", "").await;
    host.reply(&asker, "hello").await;

    // The bot's only thread slot is held, so the request waits in the box.
    host.reply(&bot, "ADD Held|HOLD:work|place=here").await;
    wait_for("the holding thread's prompt", async || prompt_blob(&host).contains("HOLD:work")).await;
    host.call(
        "send",
        json!({"botId": asker, "text": format!("MESSAGE {bot}|WAITING_REQUEST"), "clientNonce": "waiting"}),
    )
    .await;
    wait_for("the request to wait in the box", async || {
        let snapshot = host.snapshot().await;
        snapshot["bots"].as_array().is_some_and(|bots| {
            bots.iter().any(|b| {
                b["id"] == bot
                    && b["work"].as_array().is_some_and(|work| {
                        work.iter()
                            .any(|task| task["status"] == "waiting" && task.to_string().contains("WAITING_REQUEST"))
                    })
            })
        })
    })
    .await;

    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    // The asker is told while the bot is still paused.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let history = host.call("history", json!({"botId": asker})).await;
        let refused = history["entries"].as_array().is_some_and(|entries| {
            entries.iter().any(|e| {
                e["kind"] == "notice"
                    && e["data"]["status"] == "failed"
                    && e["data"]["text"].as_str().is_some_and(|text| text.contains("this bot is paused"))
            })
        });
        if refused {
            break;
        }
        assert!(Instant::now() < deadline, "the asker was never told the waiting request was refused: {history}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    std::fs::write(host.workspace(&bot).join("release-work"), "").unwrap();
    let leaked = leaked_within(&host, &bot, "WAITING_REQUEST", 10).await;
    assert!(leaked.is_none(), "a request refused at the pause ran after the resume: {leaked:?}");
}

#[tokio::test]
async fn a_request_that_missed_pause_cleanup_does_not_start_after_resume() {
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let asker = host.fixture_bot("Ada", "work_agent.py", "").await;
    host.reply(&asker, "hello").await;

    gates.arm("before_boxed_request_insert");
    host.call(
        "send",
        json!({"botId": asker, "text": format!("MESSAGE {bot}|MISSED_CLEANUP_REQUEST"), "clientNonce": "missed"}),
    )
    .await;
    gates.entered("before_boxed_request_insert").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    gates.release("before_boxed_request_insert");

    let leaked = leaked_within(&host, &bot, "MISSED_CLEANUP_REQUEST", 15).await;
    assert!(leaked.is_none(), "a request that missed pause cleanup started after resume: {leaked:?}");
}

#[tokio::test]
async fn a_routine_admitted_after_resume_survives_a_stale_pause() {
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let old = routine(&host, &bot, "Old", "SHOULD_NOT_RUN").await;
    let fresh = routine(&host, &bot, "Fresh", "PASS").await;

    host.call("send", json!({"botId": bot, "text": "HOLD:chat", "clientNonce": "hold-chat"})).await;
    wait_for("the held turn's prompt", async || prompt_blob(&host).contains("HOLD:chat")).await;

    // Every run waits in the box now (`#798`), so the pause's own cleanup is where a stale notice must not reach a
    // run admitted after the resume. Wait until the scheduler has moved it there: a run still waiting for its box is
    // not what the pause's cleanup cancels, so without this the test could pass on the timing alone.
    host.call("runRoutine", json!({"botId": bot, "id": old})).await;
    wait_for("the routine to wait in the box", async || {
        host.call("routines", json!({"botId": bot})).await["runs"]
            .as_array()
            .is_some_and(|runs| runs.iter().any(|run| run["routineId"] == old.as_str() && run["boxed"] == true))
    })
    .await;

    gates.arm("before_refuse_paused");
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    gates.entered("before_refuse_paused").await;
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    let started = host.call("runRoutine", json!({"botId": bot, "id": fresh})).await;
    let run_id = started["run"]["id"].as_str().unwrap().to_owned();
    gates.release("before_refuse_paused");

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut run;
    loop {
        run = host.call("routines", json!({"botId": bot})).await["runs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == run_id)
            .cloned()
            .unwrap_or(Value::Null);
        if run["status"] != "pending" || Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_ne!(
        run["status"], "cancelled",
        "a routine admitted after resume was cancelled by a stale pause notification: {run}"
    );
}

#[tokio::test]
async fn a_failed_turn_from_before_a_pause_is_not_retried_after_resume() {
    let gates = Gates::new();
    let host = gates.host().await;
    let command = common::fixture_command("relay_agent.py", "primary");
    let bot = host
        .call(
            "createBot",
            json!({"name": "Relay", "backend": "custom", "command": command, "connectors": [], "notify": false}),
        )
        .await["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let fallbacks = json!([{"backend": "codex", "command": common::fixture_command("relay_agent.py", "standin")}]);
    host.call("updateBot", json!({"id": bot, "fallbacks": fallbacks})).await;
    std::fs::write(host.workspace(&bot).join("primary.limit"), "").unwrap();

    gates.arm("before_fallback");
    host.call("send", json!({"botId": bot, "text": "Fix the login tests", "clientNonce": "limit"})).await;
    gates.entered("before_fallback").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    gates.release("before_fallback");

    let deadline = Instant::now() + Duration::from_secs(20);
    let mut carried;
    loop {
        let log = host.log(&bot, "standin.jsonl");
        carried = log.into_iter().find_map(|row| {
            let text = row["params"]["prompt"][0]["text"].as_str().unwrap_or("");
            (row["method"] == "session/prompt" && text.contains("Fix the login tests"))
                .then(|| around(text, "usage limit"))
        });
        if carried.is_some() || Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(carried.is_none(), "a turn that failed before the pause was retried after resume: {carried:?}");
}

#[tokio::test]
async fn a_turn_cut_off_while_paused_is_not_resumed_if_resume_wins_startup() {
    let gates = Gates::new();
    let mut host = gates.host().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "hello").await;

    gates.arm("after_inflight_marked");
    host.call("send", json!({"botId": bot, "text": "CUT_OFF_TURN", "clientNonce": "cut-off"})).await;
    gates.entered("after_inflight_marked").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;

    gates.arm("before_startup_pause_read");
    host.crash();
    gates.release("after_inflight_marked");
    host.restart(|_| {}).await;
    gates.entered("before_startup_pause_read").await;
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    gates.release("before_startup_pause_read");

    let leaked = resumed_within(&host, &bot, 15).await;
    assert!(leaked.is_none(), "a turn cut off while paused was resumed because resume won startup: {leaked:?}");
}

/// A workflow step queued behind a running turn is stopped when the bot is paused. It is not
/// started after the resume, and it is not recorded as a failure.
#[tokio::test]
async fn a_workflow_step_queued_before_a_pause_ends_cancelled() {
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;

    host.call("send", json!({"botId": bot, "text": "HOLD:chat", "clientNonce": "hold-chat"})).await;
    wait_for("the held turn's prompt", async || prompt_blob(&host).contains("HOLD:chat")).await;

    let created =
        host.call("createWorkflow", json!({"title": "Pause step", "graph": {"nodes": [], "edges": []}})).await;
    let workflow = created["workflow"]["id"].as_str().unwrap();
    let graph = json!({
        "nodes": [{
            "id": "a",
            "kind": "agent",
            "at": {"x": 80, "y": 80},
            "fields": {"botId": bot, "task": "WORKFLOW_SHOULD_NOT_RUN"}
        }],
        "edges": []
    });
    host.call(
        "saveWorkflowGraph",
        json!({"id": workflow, "baseRevision": created["workflow"]["revision"], "graph": graph}),
    )
    .await;

    gates.arm("workflow_step_queued");
    let run = host.call("startWorkflowRun", json!({"id": workflow, "requestId": "pause-step-1"})).await;
    let run_id = run["run"]["id"].as_str().unwrap().to_owned();
    gates.entered("workflow_step_queued").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    gates.release("workflow_step_queued");

    let deadline = Instant::now() + Duration::from_secs(20);
    let detail = loop {
        let detail = host.call("workflowRun", json!({"runId": run_id})).await;
        let status = detail["run"]["steps"]
            .as_array()
            .and_then(|steps| steps.iter().find(|step| step["kind"] == "agent"))
            .and_then(|step| step["status"].as_str())
            .unwrap_or("");
        if status != "running" || Instant::now() >= deadline {
            break detail;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let step = detail["run"]["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|step| step["kind"] == "agent"))
        .cloned()
        .unwrap_or(Value::Null);
    assert_eq!(
        step["status"], "stopped",
        "a workflow step queued before the pause failed at admission instead of being cancelled: {detail}"
    );
    assert!(step["error"].is_null(), "a cancelled workflow step carries an error: {step}");
    assert_eq!(detail["run"]["status"], "stopped", "{detail}");
    assert!(!prompt_blob(&host).contains("WORKFLOW_SHOULD_NOT_RUN"), "a cancelled workflow step was sent to the agent");
}

/// A workflow step the actor reads only after a pause and a resume still ends stopped: the
/// generation it was sent with has moved, so it is finished as cancelled instead of starting.
#[tokio::test]
async fn a_workflow_step_read_after_pause_and_resume_is_cancelled() {
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;

    let created =
        host.call("createWorkflow", json!({"title": "Pause step", "graph": {"nodes": [], "edges": []}})).await;
    let workflow = created["workflow"]["id"].as_str().unwrap();
    let graph = json!({
        "nodes": [{
            "id": "a",
            "kind": "agent",
            "at": {"x": 80, "y": 80},
            "fields": {"botId": bot, "task": "WORKFLOW_SHOULD_NOT_RUN"}
        }],
        "edges": []
    });
    host.call(
        "saveWorkflowGraph",
        json!({"id": workflow, "baseRevision": created["workflow"]["revision"], "graph": graph}),
    )
    .await;

    gates.arm("before_cmd");
    let run = host.call("startWorkflowRun", json!({"id": workflow, "requestId": "pause-step-read"})).await;
    let run_id = run["run"]["id"].as_str().unwrap().to_owned();
    gates.entered("before_cmd").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    gates.release("before_cmd");

    let deadline = Instant::now() + Duration::from_secs(20);
    let detail = loop {
        let detail = host.call("workflowRun", json!({"runId": run_id})).await;
        let status = detail["run"]["steps"]
            .as_array()
            .and_then(|steps| steps.iter().find(|step| step["kind"] == "agent"))
            .and_then(|step| step["status"].as_str())
            .unwrap_or("");
        if status != "running" || Instant::now() >= deadline {
            break detail;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let step = detail["run"]["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|step| step["kind"] == "agent"))
        .cloned()
        .unwrap_or(Value::Null);
    assert_eq!(
        step["status"], "stopped",
        "a workflow step read after the resume failed at admission instead of being cancelled: {detail}"
    );
    assert!(step["error"].is_null(), "a cancelled workflow step carries an error: {step}");
    assert_eq!(detail["run"]["status"], "stopped", "{detail}");
    assert!(!prompt_blob(&host).contains("WORKFLOW_SHOULD_NOT_RUN"), "a cancelled workflow step was sent to the agent");
}

/// The send generation already matched, and the step is not queued yet. A pause and a resume in
/// that gap must not let the later stamp admit the step under the new generation.
#[tokio::test]
async fn a_pause_between_the_step_guard_and_its_stamp_cancels_it() {
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;

    let created =
        host.call("createWorkflow", json!({"title": "Pause step", "graph": {"nodes": [], "edges": []}})).await;
    let workflow = created["workflow"]["id"].as_str().unwrap();
    let graph = json!({
        "nodes": [{
            "id": "a",
            "kind": "agent",
            "at": {"x": 80, "y": 80},
            "fields": {"botId": bot, "task": "WORKFLOW_SHOULD_NOT_RUN"}
        }],
        "edges": []
    });
    host.call(
        "saveWorkflowGraph",
        json!({"id": workflow, "baseRevision": created["workflow"]["revision"], "graph": graph}),
    )
    .await;

    gates.arm("before_workflow_step_stamp");
    let run = host.call("startWorkflowRun", json!({"id": workflow, "requestId": "pause-step-stamp"})).await;
    let run_id = run["run"]["id"].as_str().unwrap().to_owned();
    gates.entered("before_workflow_step_stamp").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    gates.release("before_workflow_step_stamp");

    let deadline = Instant::now() + Duration::from_secs(20);
    let detail = loop {
        let detail = host.call("workflowRun", json!({"runId": run_id})).await;
        let status = detail["run"]["steps"]
            .as_array()
            .and_then(|steps| steps.iter().find(|step| step["kind"] == "agent"))
            .and_then(|step| step["status"].as_str())
            .unwrap_or("");
        if status != "running" || Instant::now() >= deadline {
            break detail;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let step = detail["run"]["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|step| step["kind"] == "agent"))
        .cloned()
        .unwrap_or(Value::Null);
    assert_eq!(
        step["status"], "stopped",
        "a workflow step stamped after the resume started under the new generation: {detail}"
    );
    assert!(step["error"].is_null(), "a cancelled workflow step carries an error: {step}");
    assert_eq!(detail["run"]["status"], "stopped", "{detail}");
    assert!(!prompt_blob(&host).contains("WORKFLOW_SHOULD_NOT_RUN"), "a cancelled workflow step was sent to the agent");
}

/// The actor was spawned paused and has not reached its startup branch. A resume and a new routine
/// land in that gap. Startup must not cancel the new run, and it must not resume the cut-off turn.
#[tokio::test]
async fn a_routine_admitted_during_paused_startup_is_not_cancelled() {
    let gates = Gates::new();
    let mut host = gates.host().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "hello").await;
    let fresh = routine(&host, &bot, "Fresh", "PASS").await;

    gates.arm("after_inflight_marked");
    host.call("send", json!({"botId": bot, "text": "CUT_OFF_TURN", "clientNonce": "cut-off"})).await;
    gates.entered("after_inflight_marked").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;

    gates.arm("before_startup_pause_read");
    host.crash();
    gates.release("after_inflight_marked");
    host.restart(|_| {}).await;
    gates.entered("before_startup_pause_read").await;
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    let started = host.call("runRoutine", json!({"botId": bot, "id": fresh})).await;
    let run_id = started["run"]["id"].as_str().unwrap().to_owned();
    gates.release("before_startup_pause_read");

    let deadline = Instant::now() + Duration::from_secs(15);
    let run = loop {
        let run = host.call("routines", json!({"botId": bot})).await["runs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == run_id)
            .cloned()
            .unwrap_or(Value::Null);
        if run["status"] != "pending" || Instant::now() >= deadline {
            break run;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_ne!(run["status"], "cancelled", "a routine admitted after resume was cancelled by paused startup: {run}");
    let leaked = resumed_within(&host, &bot, 5).await;
    assert!(leaked.is_none(), "paused startup resumed the cut-off turn because resume won the branch: {leaked:?}");
}

/// A run that was already active when startup read the pause flag is cancelled. A run admitted in the
/// gap after that read is not. The two reads are one pair: cancelling both, or cancelling neither, is wrong.
#[tokio::test]
async fn a_paused_startup_cancels_only_the_runs_captured_with_the_flag() {
    let gates = Gates::new();
    let mut host = gates.host().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let already = routine(&host, &bot, "Already", "ALREADY_ACTIVE").await;
    let fresh = routine(&host, &bot, "Fresh", "ADMITTED_LATER").await;

    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    let started = host.call("runRoutine", json!({"botId": bot, "id": already})).await;
    let captured = started["run"]["id"].as_str().unwrap().to_owned();

    gates.arm("before_startup_pause_read");
    host.crash();
    host.restart(|_| {}).await;
    gates.entered("before_startup_pause_read").await;
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    let later = host.call("runRoutine", json!({"botId": bot, "id": fresh})).await;
    let admitted = later["run"]["id"].as_str().unwrap().to_owned();
    gates.release("before_startup_pause_read");

    let deadline = Instant::now() + Duration::from_secs(15);
    let (captured_run, admitted_run) = loop {
        let runs = host.call("routines", json!({"botId": bot})).await["runs"].as_array().unwrap().clone();
        let captured_run = runs.iter().find(|row| row["id"] == captured).cloned().unwrap_or(Value::Null);
        let admitted_run = runs.iter().find(|row| row["id"] == admitted).cloned().unwrap_or(Value::Null);
        let captured_settled = captured_run["status"] == "cancelled";
        let admitted_cancelled = admitted_run["status"] == "cancelled";
        if captured_settled || admitted_cancelled || Instant::now() >= deadline {
            break (captured_run, admitted_run);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(
        captured_run["status"], "cancelled",
        "a run active at the startup read was not cancelled: {captured_run}"
    );
    assert_ne!(
        admitted_run["status"], "cancelled",
        "a run admitted after the startup read was cancelled with the captured ids: {admitted_run}"
    );
}

fn user_status(history: &Value, text: &str) -> Option<String> {
    history["entries"].as_array()?.iter().find_map(|entry| {
        (entry["kind"] == "user" && entry["data"]["text"] == text)
            .then(|| entry["data"]["status"].as_str().unwrap_or("").to_owned())
    })
}

/// A user message queued behind a running turn is delivered after resume.
/// A message sent while the bot is paused stays cancelled.
#[tokio::test]
async fn a_user_message_queued_before_a_pause_is_delivered_on_resume() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;

    host.call("send", json!({"botId": bot, "text": "HOLD:chat", "clientNonce": "hold-chat"})).await;
    wait_for("the held turn's prompt", async || prompt_blob(&host).contains("HOLD:chat")).await;

    host.call("send", json!({"botId": bot, "text": "QUEUED_BEFORE_PAUSE", "clientNonce": "queued-before"})).await;
    wait_for("the second message to queue behind the turn", async || {
        let history = host.call("history", json!({"botId": bot})).await;
        user_status(&history, "QUEUED_BEFORE_PAUSE").as_deref() == Some("queued")
    })
    .await;

    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    std::fs::write(host.workspace(&bot).join("release-chat"), "").unwrap();
    wait_for("the paused bot to be idle", async || common::bot(&host.snapshot().await, &bot)["status"] == "idle").await;

    host.call("send", json!({"botId": bot, "text": "WHILE_PAUSED", "clientNonce": "while-paused"})).await;
    wait_for("a message sent while paused to be cancelled", async || {
        let history = host.call("history", json!({"botId": bot})).await;
        user_status(&history, "WHILE_PAUSED").as_deref() == Some("cancelled")
    })
    .await;

    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    wait_for("the message queued before the pause to reach the agent", async || {
        prompt_blob(&host).contains("QUEUED_BEFORE_PAUSE")
    })
    .await;

    let history = host.call("history", json!({"botId": bot})).await;
    assert_ne!(
        user_status(&history, "QUEUED_BEFORE_PAUSE").as_deref(),
        Some("cancelled"),
        "a message queued before the pause was cancelled instead of delivered: {history}"
    );
    let prompts = prompt_blob(&host);
    assert!(
        !prompts.contains("WHILE_PAUSED"),
        "a message sent while paused was delivered after resume: {}",
        around(&prompts, "WHILE_PAUSED")
    );
}

/// A pause that lands while a turn is being set up is refused at admission, and the drain comes round again with the
/// queue it was about to work through. What waits there arrived before the pause, so it keeps waiting for the resume:
/// working through it now cancels or drops it during the pause. The workflow's step is queued first (its run returns
/// only after the step's command is sent), and the message is queued behind it, so the second item the drain would
/// work through is the message. `before_prompt_admission` holds the step's setup still while the pause lands.
#[tokio::test]
async fn a_pause_that_lands_in_a_turns_setup_leaves_the_queue_for_the_resume() {
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let created = host.call("createWorkflow", json!({"title": "Step"})).await;
    let workflow = created["workflow"]["id"].as_str().unwrap().to_owned();
    let graph = json!({
        "nodes": [
            {"id": "t", "kind": "trigger", "at": {"x": 80, "y": 80}, "fields": {"trigger": "manual"}},
            {"id": "a", "kind": "agent", "at": {"x": 80, "y": 300}, "fields": {"botId": bot, "task": "WORKFLOW_STEP"}},
            {"id": "o", "kind": "output", "at": {"x": 480, "y": 180}, "fields": {"target": "notify"}}
        ],
        "edges": [
            {"id": "t>a:text", "from": "t", "to": "a", "type": "text"},
            {"id": "a>o:text", "from": "a", "to": "o", "type": "text"}
        ]
    });
    host.call("saveWorkflowGraph", json!({"id": workflow, "baseRevision": 1, "graph": graph})).await;

    host.call("send", json!({"botId": bot, "text": "HOLD:chat", "clientNonce": "hold-chat"})).await;
    wait_for("the held turn's prompt", async || prompt_blob(&host).contains("HOLD:chat")).await;
    host.call("startWorkflowRun", json!({"id": workflow, "requestId": "drain"})).await;
    host.call("send", json!({"botId": bot, "text": "QUEUED_BEFORE_PAUSE", "clientNonce": "queued"})).await;
    wait_for("the message to wait behind the turn", async || {
        let history = host.call("history", json!({"botId": bot})).await;
        user_status(&history, "QUEUED_BEFORE_PAUSE").as_deref() == Some("queued")
    })
    .await;

    // The step's turn ends the running one, and its setup waits at the admission gate until the test lets it go.
    gates.arm("before_prompt_admission");
    std::fs::write(host.workspace(&bot).join("release-chat"), "").unwrap();
    gates.entered("before_prompt_admission").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    gates.release("before_prompt_admission");
    wait_for("the paused bot to be idle", async || common::bot(&host.snapshot().await, &bot)["status"] == "idle").await;

    let history = host.call("history", json!({"botId": bot})).await;
    assert_eq!(
        user_status(&history, "QUEUED_BEFORE_PAUSE").as_deref(),
        Some("queued"),
        "the paused drain cancelled a message that should have waited for the resume: {history}"
    );
    let prompts = prompt_blob(&host);
    assert!(
        !prompts.contains("QUEUED_BEFORE_PAUSE"),
        "the paused drain sent the message to the agent: {}",
        around(&prompts, "QUEUED_BEFORE_PAUSE")
    );

    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    wait_for("the message to reach the agent after the resume", async || {
        prompt_blob(&host).contains("QUEUED_BEFORE_PAUSE")
    })
    .await;
}

/// The pending choice card in `bot`'s chat, once it shows.
async fn card(host: &Host, bot: &str) -> Value {
    let mut found = Value::Null;
    wait_for("the choice card", async || {
        let history = host.call("history", json!({"botId": bot})).await;
        found = history["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|e| e["kind"] == "notice" && e["data"]["decision"] == true && e["data"]["status"] == "pending")
            .cloned()
            .unwrap_or(Value::Null);
        !found.is_null()
    })
    .await;
    found
}

/// What the question's asker logged it got.
fn answered_log(host: &Host, bot: &str) -> Vec<Value> {
    host.log(bot, "responses.jsonl")
}

/// A typed message this actor reads only after the pause began is an ordinary message: it must not answer the card
/// that waits (`try_decision_message` before the cancel did), which would release the asker into a turn the pause is
/// stopping, and it waits for the resume as any message that arrived before the pause does.
#[tokio::test]
async fn a_typed_answer_read_during_a_pause_does_not_answer_the_agents_question() {
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Hermes", "elicitation_agent.py", "").await;
    host.call("send", json!({"botId": bot, "text": "ASK_TEXT", "clientNonce": "ask"})).await;
    let asked = card(&host, &bot).await;

    // The answer is read by the actor, and the pause lands before it acts on it.
    gates.arm("before_cmd");
    host.call("send", json!({"botId": bot, "text": "Postgres, the one we run", "clientNonce": "answer"})).await;
    gates.entered("before_cmd").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    gates.release("before_cmd");
    wait_for("the paused bot to be idle", async || common::bot(&host.snapshot().await, &bot)["status"] == "idle").await;

    let history = host.call("history", json!({"botId": bot})).await;
    let now = history["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|e| e["id"] == asked["id"])
        .cloned()
        .unwrap_or(Value::Null);
    assert_ne!(now["data"]["status"], "answered", "the paused bot answered the question: {history}");
    let responses = answered_log(&host, &bot);
    assert!(
        responses.iter().all(|r| r["result"]["action"] != "accept"),
        "the paused bot released the asker with the user's answer: {responses:?}"
    );
    assert_eq!(
        user_status(&history, "Postgres, the one we run").as_deref(),
        Some("queued"),
        "the answer was not kept for the resume: {history}"
    );
}

/// A grant the actor reads after the pause began must not reach the agent: it would let the turn the pause is stopping
/// go on spending. The pause's own cleanup answers the card as cancelled instead.
#[tokio::test]
async fn a_permission_grant_read_during_a_pause_does_not_answer_the_card() {
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Kept", "kept_agent.py", "").await;
    host.call("send", json!({"botId": bot, "text": "ask", "clientNonce": "ask"})).await;
    let mut card = Value::Null;
    wait_for("the approval card", async || {
        let history = host.call("history", json!({"botId": bot})).await;
        card = history["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|e| e["kind"] == "permission" && e["data"]["status"] == "pending")
            .cloned()
            .unwrap_or(Value::Null);
        !card.is_null()
    })
    .await;

    gates.arm("before_cmd");
    host.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
    gates.entered("before_cmd").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    gates.release("before_cmd");
    wait_for("the paused bot to be idle", async || common::bot(&host.snapshot().await, &bot)["status"] == "idle").await;

    let history = host.call("history", json!({"botId": bot})).await;
    let now = history["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|e| e["id"] == card["id"])
        .cloned()
        .unwrap_or(Value::Null);
    assert_ne!(now["data"]["status"], "answered", "the paused bot's agent was let through: {history}");
}

/// A group has no actor and no admission of its own, so a pause on it would be saved and honoured by nothing. Creating
/// one paused is refused, as updating one to paused is, and no row is left.
#[tokio::test]
async fn a_group_cannot_be_created_paused() {
    let host = Host::start().await;
    let member = host.fixture_bot("Mika", "work_agent.py", "").await;
    let error =
        host.refused("createBot", json!({"name": "Crew", "kind": "group", "members": [member], "paused": true})).await;
    assert!(error.contains("a group can't be paused"), "{error}");
    let snapshot = host.snapshot().await;
    assert!(
        !snapshot["bots"].as_array().is_some_and(|bots| bots.iter().any(|b| b["kind"] == "group")),
        "a refused group was saved: {snapshot}"
    );
}

/// A pause that lands before a lead change and a fallback change are delivered is still the pause that stands: those
/// saves install a whole config snapshot, and a snapshot carries no pause (`Cmd::Reconfigure`); the notice is the only
/// carrier. The gate stays closed, and the resume starts what waited through the pause and not what came after it.
#[tokio::test]
async fn a_pause_survives_a_lead_and_fallback_save_delivered_after_it() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;

    // Work that waits through the pause: a message queued behind a running turn.
    host.call("send", json!({"botId": bot, "text": "HOLD:chat", "clientNonce": "hold-saves"})).await;
    wait_for("the held turn's prompt", async || prompt_blob(&host).contains("HOLD:chat")).await;
    host.call("send", json!({"botId": bot, "text": "QUEUED_BEFORE_SAVES", "clientNonce": "queued-saves"})).await;
    wait_for("the second message to queue behind the turn", async || {
        let history = host.call("history", json!({"botId": bot})).await;
        user_status(&history, "QUEUED_BEFORE_SAVES").as_deref() == Some("queued")
    })
    .await;

    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    // Two whole-row saves reach the actor after the pause: the lead's flag, and a fallback change.
    host.call("setLead", json!({"botId": bot})).await;
    let fallbacks = json!([{"backend": "codex", "command": common::fixture_command("relay_agent.py", "standin")}]);
    host.call("updateBot", json!({"id": bot, "fallbacks": fallbacks})).await;

    // The saved pause stands, and so does the gate: a message sent now is refused, not answered on resume.
    let snapshot = host.snapshot().await;
    assert_eq!(common::bot(&snapshot, &bot)["paused"], true, "a save after the pause resumed the bot: {snapshot}");
    host.call("send", json!({"botId": bot, "text": "WHILE_PAUSED_AFTER_SAVES", "clientNonce": "after-saves"})).await;
    wait_for("a message sent after the saves to be cancelled", async || {
        let history = host.call("history", json!({"botId": bot})).await;
        user_status(&history, "WHILE_PAUSED_AFTER_SAVES").as_deref() == Some("cancelled")
    })
    .await;

    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    wait_for("the message queued before the pause to reach the agent", async || {
        prompt_blob(&host).contains("QUEUED_BEFORE_SAVES")
    })
    .await;
    let prompts = prompt_blob(&host);
    assert!(
        !prompts.contains("WHILE_PAUSED_AFTER_SAVES"),
        "a message sent while paused was delivered after resume: {}",
        around(&prompts, "WHILE_PAUSED_AFTER_SAVES")
    );
}

/// A boxed routine is admitted while the scheduler holds the pause transition, and that
/// admission starts a thread. The thread's startup snapshot is one read of the pause flag
/// and the active runs. It must not take the transition again: `std::sync::Mutex` is not
/// reentrant, so the same thread would wait forever and the run would never reach the agent.
/// The wait is bounded. A deadlock fails here. It does not hang the suite.
#[tokio::test]
async fn a_boxed_routine_starts_while_the_scheduler_holds_the_pause_transition() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let id = routine(&host, &bot, "Boxed", "BOXED_ROUTINE_MUST_START").await;

    host.call("runRoutine", json!({"botId": bot, "id": id})).await;

    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if prompt_blob(&host).contains("BOXED_ROUTINE_MUST_START") {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "a boxed routine never started; the scheduler's pause transition was taken twice on one thread"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A message handed on while the bot is running stays queued when the actor reads it only after
/// a pause has begun. The chat delivers it on resume.
#[tokio::test]
async fn a_message_that_arrived_while_running_is_held_when_read_during_a_pause() {
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;

    gates.arm("after_inflight_marked");
    host.call("send", json!({"botId": bot, "text": "HOLD:chat", "clientNonce": "hold-early"})).await;
    gates.entered("after_inflight_marked").await;
    host.call("send", json!({"botId": bot, "text": "ARRIVED_WHILE_RUNNING", "clientNonce": "early"})).await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    // The pause notice sits behind the message. Reaching it means the actor has already decided the message.
    gates.arm("after_pause_changed");
    gates.release("after_inflight_marked");
    gates.entered("after_pause_changed").await;

    let history = host.call("history", json!({"botId": bot})).await;
    assert_ne!(
        user_status(&history, "ARRIVED_WHILE_RUNNING").as_deref(),
        Some("cancelled"),
        "a message that arrived while the bot was running was cancelled because the actor read it during the pause: {history}"
    );
    gates.release("after_pause_changed");

    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    wait_for("the held message to reach the agent after resume", async || {
        prompt_blob(&host).contains("ARRIVED_WHILE_RUNNING")
    })
    .await;
    let history = host.call("history", json!({"botId": bot})).await;
    assert_ne!(
        user_status(&history, "ARRIVED_WHILE_RUNNING").as_deref(),
        Some("cancelled"),
        "a message held through the pause was cancelled on resume: {history}"
    );
}

/// A message handed on while admission is closed stays cancelled even when a resume lands before
/// the actor reads the command.
#[tokio::test]
async fn a_message_that_arrived_during_a_pause_is_refused_after_resume() {
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;

    gates.arm("after_inflight_marked");
    host.call("send", json!({"botId": bot, "text": "HOLD:chat", "clientNonce": "hold-during"})).await;
    gates.entered("after_inflight_marked").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    host.call("send", json!({"botId": bot, "text": "ARRIVED_WHILE_PAUSED", "clientNonce": "during"})).await;
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    gates.release("after_inflight_marked");

    wait_for("the message sent during the pause to be decided", async || {
        let history = host.call("history", json!({"botId": bot})).await;
        let status = user_status(&history, "ARRIVED_WHILE_PAUSED");
        status.as_deref() == Some("cancelled")
            || status.as_deref() == Some("sent")
            || prompt_blob(&host).contains("ARRIVED_WHILE_PAUSED")
    })
    .await;
    let history = host.call("history", json!({"botId": bot})).await;
    let prompts = prompt_blob(&host);
    assert_eq!(
        user_status(&history, "ARRIVED_WHILE_PAUSED").as_deref(),
        Some("cancelled"),
        "a message that arrived during the pause was accepted after resume: {history}"
    );
    assert!(
        !prompts.contains("ARRIVED_WHILE_PAUSED"),
        "a message that arrived during the pause was delivered after resume: {}",
        around(&prompts, "ARRIVED_WHILE_PAUSED")
    );
}

/// A paused member's in-flight group-room turn is cancelled too: the room runs it in the member's reply thread,
/// outside its box, so the pause notice has to reach that thread as well (`work::pause_targets`).
#[tokio::test]
async fn pausing_a_member_cancels_its_running_group_room_turn() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let member = host.fixture_bot("Mika", "team_agent.py", "").await;
    let group =
        host.call("createBot", json!({"name": "Room", "kind": "group", "members": [member]})).await["bot"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
    host.call("send", json!({"botId": group, "text": "@Mika BLOCK hold the room"})).await;
    wait_for("the member's room turn to start", async || prompt_blob(&host).contains("BLOCK")).await;

    host.call("updateBot", json!({"id": member, "paused": true})).await;
    wait_for("the room turn the pause stopped", async || {
        let history = host.call("history", json!({"botId": group})).await;
        history["entries"]
            .as_array()
            .is_some_and(|entries| entries.iter().any(|e| e["kind"] == "notice" && e["data"]["text"] == "Stopped."))
    })
    .await;

    // Released after the pause, the stopped turn must not answer the room.
    std::fs::write(host.workspace(&member).join("release"), "").unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    let history = host.call("history", json!({"botId": group})).await;
    let entries = history["entries"].as_array().cloned().unwrap_or_default();
    assert!(
        !entries.iter().any(|e| e["kind"] == "agent" && e["data"]["final"] == true),
        "a paused member's group-room turn answered the room: {entries:?}"
    );
}

/// Resume, a second pause and another resume all commit while the actor is still finishing the
/// previous turn. The turn those resumes start must not be cancelled by the older pause notice,
/// and the message must still be answered.
#[tokio::test]
async fn a_stale_pause_notice_does_not_cancel_a_turn_a_later_resume_started() {
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;

    host.call("send", json!({"botId": bot, "text": "HOLD:chat", "clientNonce": "hold-stale"})).await;
    wait_for("the held turn's prompt", async || prompt_blob(&host).contains("HOLD:chat")).await;
    host.call("send", json!({"botId": bot, "text": "HOLD:kept", "clientNonce": "kept"})).await;
    wait_for("the second message to queue behind the turn", async || {
        let history = host.call("history", json!({"botId": bot})).await;
        user_status(&history, "HOLD:kept").as_deref() == Some("queued")
    })
    .await;

    gates.arm("before_next_in_queue");
    std::fs::write(host.workspace(&bot).join("release-chat"), "").unwrap();
    gates.entered("before_next_in_queue").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    gates.arm("after_pause_changed");
    gates.release("before_next_in_queue");
    for _ in 0..4 {
        gates.entered("after_pause_changed").await;
        gates.release("after_pause_changed");
    }

    std::fs::write(host.workspace(&bot).join("release-kept"), "").unwrap();
    wait_for("the kept turn to finish", async || {
        prompt_blob(&host).contains("HOLD:kept") && common::bot(&host.snapshot().await, &bot)["status"] == "idle"
    })
    .await;
    let history = host.call("history", json!({"botId": bot})).await;
    let text = history.to_string();
    assert!(
        !text.contains("Stopped."),
        "a stale pause notice cancelled the turn a later resume started: {}",
        around(&text, "Stopped.")
    );
    assert_ne!(
        user_status(&history, "HOLD:kept").as_deref(),
        Some("cancelled"),
        "the message a later resume started was lost: {history}"
    );
    assert!(prompt_blob(&host).contains("HOLD:kept"), "the message a later resume started never reached the agent");
}

/// A steer already handed to the running turn when pause closes admission must not send
/// `_session/steering`. The message stays queued and goes out on resume.
#[tokio::test]
async fn a_steer_paused_before_it_is_sent_stays_queued_until_resume() {
    if common::python_missing() {
        return;
    }
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "steer").await;
    let queued = "after the pause";

    host.call("send", json!({"botId": bot, "text": "HOLD:chat", "clientNonce": "hold-chat"})).await;
    wait_for("the held turn's prompt", async || prompt_blob(&host).contains("HOLD:chat")).await;
    host.call("send", json!({"botId": bot, "text": queued, "clientNonce": "queued"})).await;
    wait_for("the second message to queue behind the turn", async || {
        let history = host.call("history", json!({"botId": bot})).await;
        user_status(&history, queued).as_deref() == Some("queued")
    })
    .await;
    let history = host.call("history", json!({"botId": bot})).await;
    let entry_id = history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["kind"] == "user" && entry["data"]["text"] == queued)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    gates.arm("before_steer_write");
    host.call("steer", json!({"botId": bot, "entryId": entry_id})).await;
    gates.entered("before_steer_write").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    gates.release("before_steer_write");

    // The turn ends only after the steer task answers (`turn_ended` holds it), so this wait is
    // after the write was sent or skipped.
    wait_for("the pause to stop the turn", async || {
        let history = host.call("history", json!({"botId": bot})).await;
        history["entries"]
            .as_array()
            .is_some_and(|entries| entries.iter().any(|e| e["kind"] == "notice" && e["data"]["text"] == "Stopped."))
    })
    .await;

    let steered = host.log(&bot, "steering.jsonl");
    assert!(
        steered.iter().all(|line| !line.to_string().contains(queued)),
        "pause had closed admission and the steer still reached the agent: {steered:?}"
    );
    let history = host.call("history", json!({"botId": bot})).await;
    assert_eq!(
        user_status(&history, queued).as_deref(),
        Some("queued"),
        "the paused steer marked the message sent: {history}"
    );

    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    wait_for("the queued message to go out after resume", async || prompt_blob(&host).contains(queued)).await;
    let history = host.call("history", json!({"botId": bot})).await;
    assert_eq!(user_status(&history, queued).as_deref(), Some("sent"), "{history}");
}

/// Reopening admission cannot make a spawned steer from the cancelled turn current again.
#[tokio::test]
async fn a_steer_from_before_a_pause_is_refused_even_after_resume() {
    if common::python_missing() {
        return;
    }
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Steers", "steer_agent.py", "steer 30").await;
    let (first, second) = common::steer::queue_behind_a_turn(&host, &bot).await;

    gates.arm("before_steer_write");
    host.call("steer", json!({"botId": bot, "entryId": second})).await;
    gates.entered("before_steer_write").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    gates.release("before_steer_write");

    // The old turn cannot finish while its steer is in flight. A new prompt proves that the
    // refused steer settled its bookkeeping and left the message queued for resume.
    wait_for("the held steer to be decided", async || {
        host.requests(&bot, "session/prompt").len() == 2 || !host.requests(&bot, "_session/steering").is_empty()
    })
    .await;
    assert!(host.requests(&bot, "_session/steering").is_empty(), "a resumed owner admitted a steer from the old turn");
    let prompts = host.requests(&bot, "session/prompt");
    assert_eq!(prompts.len(), 2, "the refused steer's message gets its own turn");
    assert!(prompts[1]["params"]["prompt"].to_string().contains("second"), "{prompts:?}");
    assert_eq!(common::steer::status(&host, &bot, &second).await, "sent");
    assert_ne!(
        common::steer::entry(&host, &bot, &first).await["turn"],
        common::steer::entry(&host, &bot, &second).await["turn"],
        "the queued message belongs to a new turn"
    );
}

#[tokio::test]
async fn a_pause_waits_for_the_steer_write_but_not_its_answer() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Slow answer", "steer_agent.py", "steer 30 10").await;
    let (_, second) = common::steer::queue_behind_a_turn(&host, &bot).await;
    host.call("steer", json!({"botId": bot, "entryId": second})).await;
    wait_for("the agent to receive the steer", async || !host.requests(&bot, "_session/steering").is_empty()).await;

    // The fixture waits ten seconds to answer. Pause must finish before either that answer
    // or the five-second admission deadline, because the request is already written.
    tokio::time::timeout(Duration::from_secs(3), host.call("updateBot", json!({"id": bot, "paused": true})))
        .await
        .expect("pause must not wait for the agent's steering response");
    wait_for("pause to cancel the running turn", async || !host.requests(&bot, "session/cancel").is_empty()).await;
}

/// A press queued before a pause is refused even when a resume has already run: the card belongs to the turn the
/// pause cancelled, so the press is admitted against **that** turn's generation, not the current one.
#[tokio::test]
async fn a_press_queued_before_a_pause_is_refused_after_the_resume() {
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Hermes", "elicitation_agent.py", "").await;
    host.call("send", json!({"botId": bot, "text": "ASK_CHOICE", "clientNonce": "ask"})).await;
    let asked = card(&host, &bot).await;

    gates.arm("before_cmd");
    let (base, token) = (host.base.clone(), host.token.clone());
    let entry = asked["id"].as_str().unwrap().to_owned();
    let press = tokio::spawn(async move {
        let response = reqwest::Client::new()
            .post(format!("{base}/api/respondDecision"))
            .bearer_auth(token)
            .json(&json!({"entryId": entry, "option": "sqlite"}))
            .timeout(Duration::from_secs(60))
            .send()
            .await
            .expect("the press reaches the host");
        let status = response.status().as_u16();
        let body = response.text().await.unwrap_or_default();
        (status, body)
    });
    gates.entered("before_cmd").await;
    // The actor is held here, so the press it has read is handled before either pause notice (one command at a time,
    // and the notices were queued behind it): `self.turn` is still the running turn and its generation is the
    // pre-pause one, which is exactly the state the binding must refuse.
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    gates.release("before_cmd");
    let (status, body) = press.await.expect("the press task ran");

    // The press reached the actor and was refused there: the API answers an error that says why, which the pause's
    // own cleanup (which would only expire the card) cannot produce.
    assert!(status >= 400, "the press was accepted after the resume: {status} {body}");
    assert!(body.contains("paused"), "the refusal does not say why: {body}");
    let history = host.call("history", json!({"botId": bot})).await;
    let now = history["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|e| e["id"] == asked["id"])
        .cloned()
        .unwrap_or(Value::Null);
    assert!(!now.is_null(), "the card is gone rather than refused: {history}");
    assert_ne!(
        now["data"]["status"], "answered",
        "a press from the turn the pause cancelled was answered after the resume: {history}"
    );
}

/// The same for a grant: an Allow click held at the actor, with a pause and resume completed before it is read, must
/// not reach the agent — the turn it belonged to is gone.
#[tokio::test]
async fn a_grant_queued_before_a_pause_is_refused_after_the_resume() {
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Kept", "kept_agent.py", "").await;
    host.call("send", json!({"botId": bot, "text": "ask", "clientNonce": "ask"})).await;
    let mut card = Value::Null;
    wait_for("the approval card", async || {
        let history = host.call("history", json!({"botId": bot})).await;
        card = history["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|e| e["kind"] == "permission" && e["data"]["status"] == "pending")
            .cloned()
            .unwrap_or(Value::Null);
        !card.is_null()
    })
    .await;

    gates.arm("before_cmd");
    host.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
    gates.entered("before_cmd").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    gates.release("before_cmd");
    wait_for("the bot to go idle", async || common::bot(&host.snapshot().await, &bot)["status"] == "idle").await;

    let history = host.call("history", json!({"botId": bot})).await;
    let now = history["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|e| e["id"] == card["id"])
        .cloned()
        .unwrap_or(Value::Null);
    // The click was dropped (no error channel), and the pause's own cleanup is what resolved the card — as cancelled
    // for the turn the pause stopped. "answered" would mean the grant reached the agent.
    assert_eq!(
        now["data"]["status"], "cancelled",
        "a grant from the turn the pause cancelled was not refused as cancelled: {history}"
    );
}

/// A press on `request_decision`'s card, which outlives its turn and waits through the pause, by generation: the card
/// a turn raised belongs to the generation it was raised in, so a pause since — and the resume after it — refuses the
/// press. Without that the card takes the generation now (`self.turn` is `None` between turns) and is answered as if
/// nothing had stopped its turn.
#[tokio::test]
async fn a_press_on_a_card_that_outlived_its_turn_is_refused_after_a_pause() {
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Ada", "team_agent.py", "").await;
    host.call("send", json!({"botId": bot, "text": "ASK Which?|Left|Right", "clientNonce": "ask"})).await;
    let asked = card(&host, &bot).await;
    // The turn that asked ends with the card open: it is a bot's own chat's card, answered whenever the user gets to
    // it (`no_longer_asks` reads the chat idle between turns).
    wait_for("the asking turn to end", async || common::bot(&host.snapshot().await, &bot)["status"] == "idle").await;

    gates.arm("before_cmd");
    let (base, token) = (host.base.clone(), host.token.clone());
    let entry = asked["id"].as_str().unwrap().to_owned();
    let press = tokio::spawn(async move {
        let response = reqwest::Client::new()
            .post(format!("{base}/api/respondDecision"))
            .bearer_auth(token)
            .json(&json!({"entryId": entry, "option": "Left"}))
            .timeout(Duration::from_secs(60))
            .send()
            .await
            .expect("the press reaches the host");
        let status = response.status().as_u16();
        let body = response.text().await.unwrap_or_default();
        (status, body)
    });
    gates.entered("before_cmd").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    gates.release("before_cmd");
    let (status, body) = press.await.expect("the press task ran");

    // Refused at the actor, not expired by the pause's cleanup: the API answers an error that says why.
    assert!(status >= 400, "a press on a card from before the pause was accepted after the resume: {status} {body}");
    assert!(body.contains("paused"), "the refusal does not say why: {body}");
    // And the pause's own cleanup ends the card (`pause_changed` → `expire_open_card`), rather than leaving it pending
    // for ever with no turn to answer it. That is also what pins the expiry: without it the card stays pending.
    wait_for("the pause to end the card", async || {
        let history = host.call("history", json!({"botId": bot})).await;
        history["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|e| e["id"] == asked["id"])
            .is_some_and(|e| e["data"]["status"] == "expired")
    })
    .await;
    let history = host.call("history", json!({"botId": bot})).await;
    let now = history["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|e| e["id"] == asked["id"])
        .cloned()
        .unwrap_or(Value::Null);
    assert_ne!(now["data"]["status"], "answered", "the pre-pause card was answered after the resume: {history}");
    assert!(
        !history["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|e| e["kind"] == "user" && e["data"]["from"] == "decision"),
        "the choice ran as the user's next message after the resume: {history}"
    );
}

/// A typed answer the actor reads only after a pause *and* its resume have both completed does not answer the agent's
/// question either: the pause caught the message, and the epoch says so while `paused_now` does not (a finished pause
/// leaves the flag clear). The words wait as an ordinary message and go out after the resume; the card, and the call
/// waiting on it, end with the turn the pause stopped.
#[tokio::test]
async fn a_typed_answer_read_after_a_resume_does_not_answer_the_agents_question() {
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Hermes", "elicitation_agent.py", "").await;
    host.call("send", json!({"botId": bot, "text": "ASK_CHOICE", "clientNonce": "ask"})).await;
    let asked = card(&host, &bot).await;

    gates.arm("before_cmd");
    host.call("send", json!({"botId": bot, "text": "postgres", "clientNonce": "answer"})).await;
    gates.entered("before_cmd").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    gates.release("before_cmd");
    // Its turn ran after the resume: the answer arrived before the pause, so the words are the user's message then,
    // not the card's answer.
    wait_for("the answer to go out as a message after the resume", async || {
        let history = host.call("history", json!({"botId": bot})).await;
        user_status(&history, "postgres").as_deref() == Some("sent")
    })
    .await;

    let history = host.call("history", json!({"botId": bot})).await;
    let now = history["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|e| e["id"] == asked["id"])
        .cloned()
        .unwrap_or(Value::Null);
    assert_ne!(
        now["data"]["status"], "answered",
        "the question the pause stopped was answered after the resume: {history}"
    );
    let responses = answered_log(&host, &bot);
    assert!(
        responses.iter().all(|r| r["result"]["action"] != "accept"),
        "the question's asker was released with the user's answer after the resume: {responses:?}"
    );
}

/// A request's brief that reached the new thread's actor before the pause, and is read only after the pause and its
/// resume, is refused at once: the entry is cancelled, the bot that asked hears "this bot is paused" rather than
/// waiting on a turn nothing runs, the task ends as stopped, and nothing of it reaches the target's agent.
#[tokio::test]
async fn a_brief_a_pause_caught_before_the_thread_read_it_is_refused() {
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let asker = host.fixture_bot("Ada", "work_agent.py", "").await;
    host.reply(&asker, "hello").await;

    // The thread's actor holds its startup, so dispatch spawns it and posts the brief while it waits.
    gates.arm("before_startup_pause_read");
    host.call("send", json!({"botId": asker, "text": format!("MESSAGE {bot}|CAUGHT_BRIEF"), "clientNonce": "brief"}))
        .await;
    gates.entered("before_startup_pause_read").await;
    // The brief is in the actor's channel. `before_cmd` is after the dequeue, so the actor has taken it.
    gates.arm("before_cmd");
    gates.release("before_startup_pause_read");
    gates.entered("before_cmd").await;

    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    gates.release("before_cmd");

    // The asker is told while nothing of the request runs.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let history = host.call("history", json!({"botId": asker})).await;
        let refused = history["entries"].as_array().is_some_and(|entries| {
            entries.iter().any(|e| {
                e["kind"] == "notice"
                    && e["data"]["status"] == "failed"
                    && e["data"]["text"].as_str().is_some_and(|text| text.contains("this bot is paused"))
            })
        });
        if refused {
            break;
        }
        assert!(Instant::now() < deadline, "the asker was never told the caught brief was refused: {history}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        assert!(
            !in_a_request_turn(&host, &bot, "CAUGHT_BRIEF"),
            "a brief the pause caught reached the target's agent after the resume"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // And the box keeps nothing of it alive.
    let snapshot = host.snapshot().await;
    let live = common::bot(&snapshot, &bot)["work"].as_array().and_then(|work| {
        work.iter()
            .find(|task| {
                matches!(task["status"].as_str(), Some("working" | "waiting" | "needsYou"))
                    && task.to_string().contains("CAUGHT_BRIEF")
            })
            .cloned()
    });
    assert!(live.is_none(), "a refused brief's task still works: {live:?}");
}

/// A pause that lands after a box pass has marked a request's task working, and before the pass posts its brief, hands
/// nothing on: read at the post, the generation the pass planned under is not the one now, so the brief is never
/// posted, the bot that asked hears why, and no prompt reaches the target's agent. (The queue's own case — a brief
/// already posted when the pause lands — is `a_brief_a_pause_caught_before_the_thread_read_it_is_refused`.)
#[tokio::test]
async fn a_pause_between_a_pass_planning_a_request_and_its_brief_stops_it() {
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let asker = host.fixture_bot("Ada", "work_agent.py", "").await;
    host.reply(&asker, "hello").await;

    // The pass planned the request (its task is working, its thread made) and has not posted the brief.
    gates.arm("before_brief_post");
    host.call(
        "send",
        json!({"botId": asker, "text": format!("MESSAGE {bot}|PLANNED_BRIEF"), "clientNonce": "planned"}),
    )
    .await;
    gates.entered("before_brief_post").await;
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    host.call("updateBot", json!({"id": bot, "paused": false})).await;
    gates.release("before_brief_post");

    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let history = host.call("history", json!({"botId": asker})).await;
        let refused = history["entries"].as_array().is_some_and(|entries| {
            entries.iter().any(|e| {
                e["kind"] == "notice"
                    && e["data"]["status"] == "failed"
                    && e["data"]["text"].as_str().is_some_and(|text| text.contains("this bot is paused"))
            })
        });
        if refused {
            break;
        }
        assert!(Instant::now() < deadline, "the asker was never told the brief was refused: {history}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        assert!(
            !in_a_request_turn(&host, &bot, "PLANNED_BRIEF"),
            "a brief posted after the pause reached the target's agent"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// A thread between turns, in the gap after its background workflow ended and before the agent
/// begins its own turn, stays paused. The pause notice has already been handled (`cancel_turn`
/// returns immediately because `self.turn` is none), so that later turn must be refused: the task
/// does not finish with the agent's report, and admission stays closed.
#[tokio::test]
async fn a_pause_in_the_workflow_gap_refuses_the_agents_own_turn() {
    if common::python_missing() {
        return;
    }
    let gates = Gates::new();
    let host = gates.host().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    // The agent's own turn begins 20s after the workflow ends, which is long enough to pause first.
    host.reply(&bot, "ADD Review|WORKFLOW:review GAP:20").await;

    wait_for("the workflow to hold the task between turns", async || {
        let row = review_row(&host, &bot).await;
        let Some(thread) = row["thread"].as_str() else { return false };
        row["status"] == "working"
            && row["background"][0]["name"] == "after-change"
            && thread_text(&host, &bot, thread, "started the workflow, waiting for it to finish").await
    })
    .await;

    std::fs::write(host.workspace(&bot).join("release-review"), "").unwrap();
    wait_for("the workflow to end before the agent's own turn", async || {
        let row = review_row(&host, &bot).await;
        let background = row["background"].as_array();
        row["status"] == "working"
            && background.is_none_or(Vec::is_empty)
            && !row.to_string().contains("the workflow passed")
    })
    .await;

    // Owner and thread each get a notice. The gate is after the notice's effects, so both
    // have finished before the gap's turn is allowed to start.
    gates.arm("after_pause_changed");
    host.call("updateBot", json!({"id": bot, "paused": true})).await;
    for _ in 0..2 {
        gates.entered("after_pause_changed").await;
        gates.release("after_pause_changed");
    }

    tokio::time::sleep(Duration::from_secs(22)).await;
    let row = review_row(&host, &bot).await;
    assert!(
        !row.to_string().contains("the workflow passed"),
        "a paused bot spent on the turn its agent began after the pause: {row}"
    );
    if let Some(thread) = row["thread"].as_str() {
        let details = host.call("threadEntries", json!({"botId": bot, "threadId": thread})).await;
        assert!(
            !details.to_string().contains("the workflow passed"),
            "the agent's own turn was recorded while the bot was paused: {details}"
        );
    }
    let snapshot = host.snapshot().await;
    assert_eq!(common::bot(&snapshot, &bot)["paused"], true, "the agent's turn resumed the bot: {snapshot}");

    host.call("send", json!({"botId": bot, "text": "WHILE_PAUSED_AFTER_GAP", "clientNonce": "gap-paused"})).await;
    wait_for("a message sent after the gap to be cancelled", async || {
        let history = host.call("history", json!({"botId": bot})).await;
        user_status(&history, "WHILE_PAUSED_AFTER_GAP").as_deref() == Some("cancelled")
    })
    .await;
    let snapshot = host.snapshot().await;
    assert_eq!(common::bot(&snapshot, &bot)["paused"], true, "admission reopened after the refused turn: {snapshot}");
}

async fn review_row(host: &Host, bot: &str) -> Value {
    let snapshot = host.snapshot().await;
    common::bot(&snapshot, bot)["work"]
        .as_array()
        .and_then(|work| work.iter().find(|task| task["title"] == "Review").cloned())
        .unwrap_or(Value::Null)
}

async fn thread_text(host: &Host, bot: &str, thread: &str, needle: &str) -> bool {
    let details = host.call("threadEntries", json!({"botId": bot, "threadId": thread})).await;
    details["entries"].as_array().is_some_and(|entries| {
        entries.iter().any(|entry| entry["data"]["text"].as_str().is_some_and(|text| text.contains(needle)))
    })
}
