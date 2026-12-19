//! An agent that can't load a session but can resume one, through a real host and a fixture agent: the conversation
//! carries on after the agent restarts.

use common::host::Host;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[tokio::test]
async fn an_agent_that_only_resumes_keeps_its_conversation() {
    if common::python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Resumes", "resume_agent.py", "").await;

    host.reply(&bot, "one").await;
    let opened = host.requests(&bot, "session/new");
    assert_eq!(opened.len(), 1);

    // The agent starts again with the host: the same session comes back, with its tools.
    host.restart(|_| {}).await;
    host.reply(&bot, "two").await;
    assert_eq!(host.requests(&bot, "session/new").len(), 1, "a new session would lose the conversation");
    assert!(host.requests(&bot, "session/load").is_empty(), "the agent didn't offer session/load");
    let resumed = host.requests(&bot, "session/resume");
    assert_eq!(resumed.len(), 1);
    assert!(resumed[0]["params"]["mcpServers"].as_array().is_some_and(|s| !s.is_empty()), "{resumed:?}");
}

#[tokio::test]
async fn a_model_refused_after_a_resume_leaves_the_session_to_resume_again() {
    if common::python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Resumes", "resume_agent.py", "").await;
    host.call("updateBot", json!({"id": bot, "model": "fixture"})).await;
    host.reply(&bot, "one").await;

    let refused = host.home.join("bots").join(&bot).join("workspace").join("model.refused");
    std::fs::write(&refused, "").unwrap();
    host.restart(|_| {}).await;
    host.call("send", json!({"botId": bot, "text": "two", "clientNonce": "n-two"})).await;
    common::eventually("the turn fails on its model", Duration::from_secs(30), async || {
        let history = host.call("history", json!({"botId": bot})).await;
        history["entries"].as_array().unwrap().iter().any(|e| e["data"]["style"] == "error")
    })
    .await;

    std::fs::remove_file(&refused).unwrap();
    host.reply(&bot, "three").await;
    assert_eq!(host.requests(&bot, "session/resume").len(), 2);
    assert_eq!(host.requests(&bot, "session/new").len(), 1, "the agent refused to resume a session it still held");
}

#[tokio::test]
async fn stop_reaches_a_retry_after_an_unanswered_close_on_a_failed_resume() {
    if common::python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Resumes", "resume_agent.py", "").await;
    host.call("updateBot", json!({"id": bot, "model": "fixture"})).await;
    host.reply(&bot, "before restart").await;
    let original = host.requests(&bot, "session/prompt")[0]["params"]["sessionId"].clone();

    let workspace = host.workspace(&bot);
    let refused = workspace.join("model.refused");
    std::fs::write(&refused, "").unwrap();
    std::fs::write(workspace.join("close.unanswered"), "").unwrap();
    host.restart(|_| {}).await;
    host.call("send", json!({"botId": bot, "text": "refuse the resumed model", "clientNonce": "refuse"})).await;
    common::eventually("the refused resume to wait for close", Duration::from_secs(30), async || {
        host.requests(&bot, "session/close").iter().any(|e| e["params"]["sessionId"] == original)
    })
    .await;
    let closing = &host.requests(&bot, "session/close")[0];
    assert_eq!(closing["params"]["sessionId"], original);
    assert_eq!(closing["held"], json!([original]));
    assert_eq!(closing["pid"], host.requests(&bot, "session/resume")[0]["pid"]);

    std::fs::remove_file(&refused).unwrap();
    host.call("send", json!({"botId": bot, "text": "HOLD[resume-stop]", "clientNonce": "retry"})).await;
    let started = Instant::now();
    let cancelled = tokio::time::timeout(Duration::from_secs(15), async {
        host.call("stop", json!({"botId": bot})).await;
        loop {
            if let Some(cancel) = host.requests(&bot, "session/cancel").into_iter().next() {
                return cancel;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    eprintln!(
        "close unanswered on PID {} for session {original}, Stop reached ACP={} after {:.2?}",
        closing["pid"],
        cancelled.is_ok(),
        started.elapsed()
    );
    let cancelled = cancelled.expect("Stop reaches the ACP prompt within 15 seconds");
    assert_eq!(cancelled["params"]["sessionId"], original);
    assert_eq!(cancelled["held"], json!([original]));
    assert_ne!(cancelled["pid"], closing["pid"]);
    common::eventually("the agent that did not answer close to exit", Duration::from_secs(10), async || {
        host.requests(&bot, "exit").iter().any(|e| e["pid"] == closing["pid"])
    })
    .await;
    let exited = host.requests(&bot, "exit").into_iter().find(|e| e["pid"] == closing["pid"]).unwrap();
    let close_wait = Duration::from_secs_f64(exited["at"].as_f64().unwrap() - closing["at"].as_f64().unwrap());
    let history = host.call("history", json!({"botId": bot})).await;
    assert!(
        history["entries"].as_array().unwrap().iter().any(|e| {
            e["data"]["text"]
                .as_str()
                .is_some_and(|t| t.contains("Couldn't select model fixture: unknown model option"))
        }),
        "{history}"
    );

    host.reply(&bot, "after Stop").await;
    let prompts = host.requests(&bot, "session/prompt");
    let [_, retry, after]: [Value; 3] = prompts.try_into().unwrap();
    for prompt in [&retry, &after] {
        assert_eq!(prompt["params"]["sessionId"], original);
        assert_eq!(prompt["held"], json!([original]));
        assert_eq!(prompt["pid"], cancelled["pid"]);
    }
    assert_eq!(host.requests(&bot, "session/new").len(), 1);
    eprintln!(
        "retired PID {} after {close_wait:.2?}, cancellation and the later chat used PID {} holding {original}",
        closing["pid"], cancelled["pid"]
    );
}

#[tokio::test]
async fn a_failed_load_with_only_the_agents_own_listener_can_switch_agents() {
    if common::python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Loads", "resume_agent.py", "load without-close own-listener").await;
    let fallback = common::fixture_command("mode_agent.py", "");
    host.call(
        "updateBot",
        json!({"id": bot, "model": "fixture", "fallbacks": [{"backend": "codex", "command": fallback}]}),
    )
    .await;
    host.reply(&bot, "before restart").await;
    std::fs::write(host.workspace(&bot).join("model.refused"), "").unwrap();
    host.restart(|_| {}).await;

    host.reply(&bot, "after the loaded model is rejected").await;
    assert_eq!(host.requests(&bot, "session/load").len(), 1);
    assert_eq!(host.requests(&bot, "session/prompt").len(), 1);
    assert!(host.log(&bot, "calls.jsonl").iter().any(|call| call["method"] == "session/new"));
}

#[tokio::test]
async fn a_failed_reopen_keeps_a_shell_job_reported_during_mode_setup() {
    if common::python_missing() {
        return;
    }
    let mut host = Host::start_with(&[("CODYNC_IDLE_STOP_SECS", "1".as_ref())]).await;
    let bot = host.fixture_bot("Resumes", "resume_agent.py", "report-on-mode").await;
    host.call("updateBot", json!({"id": bot, "mode": "plan"})).await;
    host.reply(&bot, "before restart").await;
    let original = host.requests(&bot, "session/prompt")[0]["params"]["sessionId"].clone();

    let workspace = host.workspace(&bot);
    let refused = workspace.join("mode.refused");
    std::fs::write(&refused, "").unwrap();
    std::fs::write(workspace.join("close.refused"), "").unwrap();
    host.restart(|_| {}).await;
    let history_contains = async |text: &str| {
        let history = host.call("history", json!({"botId": bot})).await;
        history["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["data"]["text"].as_str().is_some_and(|entry| entry.contains(text)))
    };
    host.call("send", json!({"botId": bot, "text": "reopen with a mode refusal"})).await;
    common::eventually("reopened session setup to fail", Duration::from_secs(15), async || {
        history_contains("Fixture rejected the reopen mode").await
    })
    .await;
    let [resume]: [Value; 1] = host.requests(&bot, "session/resume").try_into().unwrap();
    assert_eq!(resume["params"]["sessionId"], original);
    assert!(host.requests(&bot, "session/close").is_empty(), "the live job owns the reopened session");
    assert!(workspace.join("background.ready").exists());

    std::fs::remove_file(refused).unwrap();
    host.call("send", json!({"botId": bot, "text": "retry while the job is running"})).await;
    common::eventually("the retry to defer or reach another agent", Duration::from_secs(10), async || {
        history_contains("Try again after its background work finishes").await
            || host.requests(&bot, "session/resume").len() > 1
    })
    .await;
    assert_eq!(host.requests(&bot, "session/resume").len(), 1, "the live job holds its agent");
    assert_eq!(host.requests(&bot, "session/prompt").len(), 1, "the failed session can't take a prompt");
    assert!(host.requests(&bot, "session/close").is_empty(), "retry must not close the job's session either");

    std::fs::write(workspace.join("background.release"), "").unwrap();
    common::eventually("the job to complete and the old agent to retire", Duration::from_secs(10), async || {
        workspace.join("background.finished").exists()
            && host.requests(&bot, "exit").iter().any(|exit| exit["pid"] == resume["pid"])
    })
    .await;
    let [close]: [Value; 1] = host.requests(&bot, "session/close").try_into().unwrap();
    assert_eq!(close["params"]["sessionId"], original);
    assert_eq!(close["pid"], resume["pid"]);
    host.reply(&bot, "retry after the job finishes").await;
    let [_, retry]: [Value; 2] = host.requests(&bot, "session/prompt").try_into().unwrap();
    assert_eq!(retry["params"]["sessionId"], original);
    assert_ne!(retry["pid"], close["pid"]);
}

#[cfg(unix)]
#[tokio::test]
async fn a_failed_workflow_start_leaves_the_chat_ready_to_retry() {
    if common::python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Loads", "resume_agent.py", "load without-close").await;
    host.call("updateBot", json!({"id": bot, "model": "fixture"})).await;
    host.reply(&bot, "before restart").await;
    let original = host.requests(&bot, "session/prompt")[0]["params"]["sessionId"].clone();
    let workspace = host.workspace(&bot);
    let refused = workspace.join("model.refused");
    std::fs::write(&refused, "").unwrap();
    std::fs::write(workspace.join("background.start"), "").unwrap();
    host.restart(|_| {}).await;
    host.call("send", json!({"botId": bot, "text": "try to load", "clientNonce": "refuse"})).await;
    common::eventually("the first reopen to fail after selecting a model", Duration::from_secs(15), async || {
        let history = host.call("history", json!({"botId": bot})).await;
        history["entries"].as_array().unwrap().iter().any(|e| {
            e["data"]["text"]
                .as_str()
                .is_some_and(|text| text.contains("Couldn't select model fixture: unknown model option"))
        })
    })
    .await;
    let old_pid = host.requests(&bot, "session/load")[0]["pid"].clone();

    let workflow = host.call("createWorkflow", json!({"title": "Busy agent"})).await;
    let id = &workflow["workflow"]["id"];
    let graph = json!({
        "nodes": [{"id": "agent", "kind": "agent", "at": {"x": 80, "y": 80},
            "fields": {"botId": bot, "task": "Try a workflow step"}}],
        "edges": []
    });
    let saved = host.call("saveWorkflowGraph", json!({"id": id, "baseRevision": 1, "graph": graph})).await;
    assert_eq!(saved["ok"], true);
    let started = host.call("runWorkflowStep", json!({"id": id, "nodeId": "agent", "requestId": "while-busy"})).await;
    let step = &started["step"]["id"];
    common::eventually(
        "the workflow to fail while the earlier work remains busy",
        Duration::from_secs(10),
        async || {
            let state = host.call("workflowStep", json!({"stepId": step})).await;
            state["step"]["status"] == "failed"
                && state["step"]["error"]
                    .as_str()
                    .is_some_and(|text| text.contains("Try again after its background work finishes"))
        },
    )
    .await;
    assert_eq!(host.requests(&bot, "session/prompt").len(), 1);

    std::fs::remove_file(refused).unwrap();
    std::fs::write(workspace.join("background.release"), "").unwrap();
    common::eventually("the earlier work to finish", Duration::from_secs(5), async || {
        workspace.join("background.finished").exists()
    })
    .await;
    host.reply(&bot, "chat after the failed workflow").await;
    let prompts: [Value; 2] = host.requests(&bot, "session/prompt").try_into().unwrap();
    assert_eq!(prompts[1]["params"]["sessionId"], original);
    assert_ne!(prompts[1]["pid"], old_pid);
}

#[cfg(unix)]
#[tokio::test]
async fn a_failed_workflow_reopen_keeps_live_work_from_the_loaded_chat() {
    use sha2::{Digest as _, Sha256};
    use std::fmt::Write as _;

    if common::python_missing() {
        return;
    }
    let host = Host::start_with(&[("CODYNC_IDLE_STOP_SECS", "30".as_ref())]).await;
    let args = "load without-close";
    let bot = host.fixture_bot("Loads", "resume_agent.py", args).await;
    let fallback = common::fixture_command("mode_agent.py", "");
    host.call(
        "updateBot",
        json!({"id": bot, "model": "fixture", "fallbacks": [{"backend": "codex", "command": fallback}]}),
    )
    .await;
    host.reply(&bot, "open the chat").await;
    let [opening]: [Value; 1] = host.requests(&bot, "session/prompt").try_into().unwrap();
    let workspace = host.workspace(&bot);
    std::fs::write(workspace.join("model.refused"), "").unwrap();
    std::fs::write(workspace.join("background.report-on-load"), "").unwrap();

    let db = rusqlite::Connection::open(host.home.join("codync.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    db.execute_batch(
        "CREATE TRIGGER load_workflow_session AFTER INSERT ON workflow_steps
         WHEN NEW.kind = 'agent' AND NEW.bot_id IS NOT NULL
         BEGIN
             INSERT INTO kv VALUES('lane.session.' || NEW.bot_id || '@' || NEW.bot_id || '/workflow-' || NEW.id,
                                   'workflow-reopen-fixture');
         END;",
    )
    .unwrap();
    let workflow = host.call("createWorkflow", json!({"title": "Failed reopen"})).await;
    let id = &workflow["workflow"]["id"];
    let graph = json!({
        "nodes": [{"id": "agent", "kind": "agent", "at": {"x": 80, "y": 80},
            "fields": {"botId": bot, "task": "Workflow work"}}],
        "edges": []
    });
    let saved = host.call("saveWorkflowGraph", json!({"id": id, "baseRevision": 1, "graph": graph})).await;
    assert_eq!(saved["ok"], true);
    let started =
        host.call("runWorkflowStep", json!({"id": id, "nodeId": "agent", "requestId": "failed-reopen"})).await;
    let step = &started["step"]["id"];
    common::eventually("the workflow model to be rejected", Duration::from_secs(15), async || {
        let state = host.call("workflowStep", json!({"stepId": step})).await;
        state["step"]["status"] == "failed"
            && state["step"]["error"].as_str().is_some_and(|error| error.contains("unknown model option"))
    })
    .await;
    let [load]: [Value; 1] = host.requests(&bot, "session/load").try_into().unwrap();
    assert_eq!(load["params"]["sessionId"], "workflow-reopen-fixture");
    assert_eq!(load["pid"], opening["pid"], "the workflow reused the agent process");
    assert!(workspace.join("background.ready").exists());

    let text = "use the loaded chat while the background work runs";
    host.call("send", json!({"botId": bot, "text": text})).await;
    common::eventually("a reply on the loaded chat or a rejection", Duration::from_secs(10), async || {
        let history = host.call("history", json!({"botId": bot})).await;
        history["entries"].as_array().unwrap().iter().any(|e| {
            e["data"]["text"]
                .as_str()
                .is_some_and(|value| value.contains("Try again after its background work finishes"))
        }) || host.requests(&bot, "session/prompt").len() > 1
    })
    .await;
    let [_, resumed]: [Value; 2] = host
        .requests(&bot, "session/prompt")
        .try_into()
        .expect("the chat's prepared session accepted the next message");
    assert_eq!(resumed["params"]["sessionId"], opening["params"]["sessionId"]);
    assert_eq!(resumed["pid"], opening["pid"]);
    assert!(resumed["params"]["prompt"][0]["text"].as_str().unwrap().contains(text));
    assert!(!workspace.join("background.finished").exists());

    common::eventually("both chat replies to finish", Duration::from_secs(10), async || {
        let history = host.call("history", json!({"botId": bot})).await;
        history["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["kind"] == "agent" && e["data"]["final"] == true)
            .count()
            == 2
    })
    .await;
    let command = common::fixture_command("resume_agent.py", args);
    let mut rest = String::from("rest.custom#");
    for byte in &Sha256::digest(command.trim())[..6] {
        write!(rest, "{byte:02x}").unwrap();
    }
    db.execute(
        "INSERT INTO kv VALUES(?1, ?2)",
        [rest, json!({"until": i64::MAX, "reason": "usageLimit", "failures": 1}).to_string()],
    )
    .unwrap();
    host.call("send", json!({"botId": bot, "text": "try the fallback while background work runs"})).await;
    let fallback_started = || workspace.join("calls.jsonl").exists();
    common::eventually("the fallback decision to reach the chat", Duration::from_secs(10), async || {
        let history = host.call("history", json!({"botId": bot})).await;
        fallback_started()
            || history["entries"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| {
                    e["data"]["text"]
                        .as_str()
                        .is_some_and(|value| value.contains("Try again after its background work finishes"))
                })
                .count()
                == 1
    })
    .await;
    std::fs::write(workspace.join("background.release"), "").unwrap();
    assert!(!fallback_started(), "the fallback must wait for the original agent's background work");
    common::eventually(
        "the job to finish and the agent to retire without holding replayed work",
        Duration::from_secs(10),
        async || {
            workspace.join("background.finished").exists()
                && host.requests(&bot, "exit").iter().any(|exit| exit["pid"] == opening["pid"])
        },
    )
    .await;
}

#[tokio::test]
async fn a_failed_load_keeps_background_work_when_the_session_cannot_close() {
    if common::python_missing() {
        return;
    }
    for close in ["unsupported", "refused", "unanswered"] {
        let mut host = Host::start().await;
        let args = if close == "unsupported" { "load without-close" } else { "load" };
        let bot = host.fixture_bot("Loads", "resume_agent.py", args).await;
        let fallback = common::fixture_command("mode_agent.py", "");
        host.call(
            "updateBot",
            json!({"id": bot, "model": "fixture", "fallbacks": [{"backend": "codex", "command": fallback}]}),
        )
        .await;
        host.reply(&bot, "before restart").await;
        let original = host.requests(&bot, "session/prompt")[0]["params"]["sessionId"].clone();

        let workspace = host.workspace(&bot);
        let refused = workspace.join("model.refused");
        std::fs::write(&refused, "").unwrap();
        std::fs::write(workspace.join("background.start"), "").unwrap();
        if close != "unsupported" {
            std::fs::write(workspace.join(format!("close.{close}")), "").unwrap();
        }
        host.restart(|_| {}).await;
        host.call("send", json!({"botId": bot, "text": "load with a rejected model", "clientNonce": "refuse"})).await;
        let history_contains = async |text: &str| {
            let history = host.call("history", json!({"botId": bot})).await;
            history["entries"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["data"]["text"].as_str().is_some_and(|entry| entry.contains(text)))
        };
        let fallback_started = || workspace.join("calls.jsonl").exists();
        common::eventually("the failed load to settle", Duration::from_secs(15), async || {
            history_contains("Couldn't select model fixture: unknown model option").await || fallback_started()
        })
        .await;
        assert!(!fallback_started(), "{close}: fallback replaced an agent with background work");
        let first_load = &host.requests(&bot, "session/load")[0];
        let first_pid = first_load["pid"].as_u64().unwrap();
        assert_eq!(first_load["params"]["sessionId"], original);
        assert_eq!(host.requests(&bot, "session/close").len(), usize::from(close != "unsupported"));
        let ready = std::fs::read_to_string(workspace.join("background.ready")).unwrap();
        assert!(ready.ends_with(&format!(" {first_pid}")), "{ready}");
        assert!(
            host.requests(&bot, "exit").iter().all(|exit| exit["pid"] != first_pid),
            "{close}: the failed load retired PID {first_pid} with background worker {ready}"
        );

        std::fs::remove_file(refused).unwrap();
        host.call("send", json!({"botId": bot, "text": "retry while busy", "clientNonce": "busy"})).await;
        common::eventually("the retry to wait for background work", Duration::from_secs(10), async || {
            history_contains("Try again after its background work finishes").await
        })
        .await;
        assert_eq!(host.requests(&bot, "session/load").len(), 1);
        assert_eq!(host.requests(&bot, "session/prompt").len(), 1);
        std::fs::write(workspace.join("background.release"), "").unwrap();
        common::eventually("the worker to finish with its original agent", Duration::from_secs(5), async || {
            workspace.join("background.finished").exists()
        })
        .await;

        host.reply(&bot, "retry after background completes").await;
        let loads: [Value; 2] = host.requests(&bot, "session/load").try_into().unwrap();
        assert_ne!(loads[1]["pid"], first_pid);
        assert_eq!(loads[1]["params"]["sessionId"], original);
        let prompts: [Value; 2] = host.requests(&bot, "session/prompt").try_into().unwrap();
        assert_eq!(prompts[1]["params"]["sessionId"], original);
        assert_eq!(prompts[1]["pid"], loads[1]["pid"]);
        assert_eq!(host.requests(&bot, "session/new").len(), 1);
        eprintln!("{close}: background worker {ready} completed before PID {} reopened {original}", loads[1]["pid"]);
    }
}
