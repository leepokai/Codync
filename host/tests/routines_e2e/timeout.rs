//! Timeout recovery after the agent has finished cold startup.

use super::*;

#[tokio::test]
async fn a_hung_routine_times_out_and_the_next_task_still_runs() {
    let host = Host::start().await;
    let bot = host.stable_bot("timeout").await;
    // Exercise a hung prompt, not cold process startup (which can exceed 2 s on Windows).
    host.send(&bot, "WARMUP").await;
    host.wait_event("timeout", "finished", "WARMUP").await;
    let hung = host.save(&bot, "hung", "BLOCK[forever] IGNORE_CANCEL", json!([{"type":"webhook"}]), 2).await;
    let next = host.save(&bot, "next", "AFTER_TIMEOUT", json!([{"type":"webhook"}]), 30).await;
    host.call("runRoutine", json!({"botId":bot,"id":hung})).await;
    host.wait_event("timeout", "started", "BLOCK[forever]").await;
    host.call("runRoutine", json!({"botId":bot,"id":next})).await;
    let failed = host.wait_status(&bot, &hung, "failed").await;
    assert!(failed["detail"].as_str().unwrap().contains("time limit"));
    host.wait_status(&bot, &next, "succeeded").await;
    host.wait_event("timeout", "finished", "AFTER_TIMEOUT").await;
}

#[tokio::test]
async fn a_rejected_routine_model_with_a_hung_close_retires_its_agent() {
    resume_setup_failure("close").await;
}

#[tokio::test]
async fn a_resume_setup_deadline_during_model_selection_closes_its_session() {
    resume_setup_failure("model").await;
}

#[tokio::test]
async fn a_resume_setup_deadline_during_mode_selection_closes_its_session() {
    resume_setup_failure("mode").await;
}

#[tokio::test]
async fn a_rejected_routine_model_releases_its_reopened_session() {
    resume_setup_failure("close-ack").await;
}

#[tokio::test]
async fn a_reopened_chat_closes_on_mode_timeout_and_sets_the_mode_once_on_retry() {
    let mut host = Host::start().await;
    let name = "chat-mode-retry";
    let bot = host.stable_bot(name).await;
    let folder = common::folder(&host.home, name);
    std::fs::write(folder.join("fixture-modes"), "").unwrap();
    host.call("updateBot", json!({"id":bot,"mode":"default"})).await;
    host.send(&bot, "BEFORE_REOPEN").await;
    let first = host.wait_event(name, "finished", "BEFORE_REOPEN").await;
    let session = first["session"].as_str().unwrap();
    tokio::time::timeout(Duration::from_secs(25), async {
        while finals(&entries(&host, &bot).await) == 0 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    std::fs::write(folder.join("resume-setup-fault"), format!("{session}\nmode\n")).unwrap();
    host.restart().await;
    host.send(&bot, "MODE_TIMES_OUT").await;
    let waiting = host.wait_event(name, "mode_waiting", "default").await;
    let closed = host.wait_event(name, "closed", "").await;
    assert_eq!(closed["session"], session);
    assert_eq!(closed["pid"], waiting["pid"]);
    assert_eq!(closed["held"], json!([]));

    std::fs::write(folder.join("accept-mode"), "").unwrap();
    host.send(&bot, "AFTER_MODE_TIMEOUT").await;
    let reply = host.wait_event(name, "finished", "AFTER_MODE_TIMEOUT").await;
    assert_eq!(reply["session"], session);
    assert_eq!(reply["pid"], closed["pid"]);
    let events = host.agent_events(name);
    assert_eq!(events.iter().filter(|e| e["event"] == "mode_selected" && e["text"] == "default").count(), 1);
    assert!(!events.iter().any(|e| e["event"] == "started" && e["text"].as_str().unwrap().contains("MODE_TIMES_OUT")));
}

async fn resume_setup_failure(stage: &str) {
    let mut host = Host::start().await;
    let name = "resume-deadline";
    let bot = host.stable_bot(name).await;
    if stage == "mode" {
        std::fs::write(common::folder(&host.home, name).join("fixture-modes"), "")
            .expect("enable approval modes in the routine fixture");
        host.call("updateBot", json!({"id":bot,"mode":"default"})).await;
    } else {
        host.call("updateBot", json!({"id":bot,"model":"fixture"})).await;
    }
    host.send(&bot, "MAIN_BEFORE_RESUME").await;
    let chat = host.wait_event(name, "finished", "MAIN_BEFORE_RESUME").await;
    let limit = if stage == "close" { 30 } else { 4 };
    let id = host.save(&bot, "resume-deadline", "BLOCK[resume-deadline]", json!([{"type":"webhook"}]), limit).await;
    host.call("runRoutine", json!({"botId":bot,"id":id})).await;
    let started = host.wait_event(name, "started", "BLOCK[resume-deadline]").await;
    let running = host.wait_status(&bot, &id, "running").await;
    let session = started["session"].as_str().expect("the started routine has a session");
    std::fs::write(common::folder(&host.home, name).join("resume-setup-fault"), format!("{session}\n{stage}\n"))
        .expect("write the resume setup fault for the fixture");

    let recovery = std::time::Instant::now();
    host.restart().await;
    let resumed = host.wait_event(name, "resume_accepted", "").await;
    assert_eq!(resumed["session"], session);
    assert_eq!(resumed["held"], json!([session]));
    let (event, value) = match stage {
        "mode" => ("mode_waiting", "default"),
        "model" => ("model_waiting", "fixture"),
        _ => ("model_refused", "fixture"),
    };
    let setting = host.wait_event(name, event, value).await;
    assert_eq!(setting["session"], session);
    assert_eq!(setting["pid"], resumed["pid"]);
    let failed = host.wait_status(&bot, &id, "failed").await;
    let elapsed = recovery.elapsed();
    let retired = stage == "close";
    let close_event = if retired { "close_waiting" } else { "closed" };
    // The routine watchdog can publish failure before the actor closes the session.
    let close = host
        .wait_matching_event(name, &format!("{close_event} for session {session}"), |e| {
            e["event"] == close_event && e["session"] == session
        })
        .await;
    assert_eq!(close["pid"], resumed["pid"]);
    assert_eq!(close["held"], if retired { json!([session]) } else { json!([]) });
    assert_eq!(failed["id"], running["id"]);
    let detail = failed["detail"].as_str().expect("the failed routine has a detail");
    let setup_deadline = matches!(stage, "model" | "mode");
    let expected = if setup_deadline { "time limit" } else { "Fixture rejected the model" };
    assert!(detail.contains(expected), "{failed}");
    assert_eq!(failed["retryAt"].is_number(), !setup_deadline, "only a setup timeout should suppress retry: {failed}");
    assert!(elapsed < Duration::from_secs(15), "{elapsed:?}: {failed}");

    host.send(&bot, "MAIN_AFTER_RESUME_DEADLINE").await;
    let next = host.wait_event(name, "finished", "MAIN_AFTER_RESUME_DEADLINE").await;
    assert_eq!(next["session"], chat["session"]);
    let events = host.agent_events(name);
    assert_eq!(events.iter().filter(|e| e["event"] == "close_waiting").count(), usize::from(stage == "close"));
    assert!(!events.iter().any(|e| e["event"] == "resumed" && e["session"] == session));
    eprintln!(
        "resume setup {stage}: routine {session} on PID {}, {detail} after {elapsed:.2?}, next chat {} on PID {} held {}",
        resumed["pid"], next["session"], next["pid"], next["held"]
    );
    assert_ne!(next["pid"], resumed["pid"], "the owner chat runs in its own actor");
    assert_eq!(next["held"], json!([next["session"]]));
    if retired {
        common::eventually("the rejected session’s agent to exit", Duration::from_secs(15), async || {
            host.agent_events(name).iter().any(|e| e["event"] == "exit" && e["pid"] == resumed["pid"])
        })
        .await;
    }
}
