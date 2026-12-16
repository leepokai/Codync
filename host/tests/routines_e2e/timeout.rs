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
async fn a_timed_out_run_keeps_what_its_cut_off_turn_streamed() {
    let host = Host::start().await;
    let bot = host.stable_bot("timeout-stream").await;
    host.send(&bot, "WARMUP").await;
    host.wait_event("timeout-stream", "finished", "WARMUP").await;
    let note = "Lanzo la generación en segundo plano.";
    let hung =
        host.save(&bot, "hung", &format!("STREAM_FIRST[{note}] BLOCK[stream]"), json!([{"type":"webhook"}]), 2).await;
    let started = host.call("runRoutine", json!({"botId":bot,"id":hung})).await;
    let run_id = started["run"]["id"].as_str().expect("run id").to_owned();
    host.wait_event("timeout-stream", "started", "BLOCK[stream]").await;
    let failed = host.wait_status(&bot, &hung, "failed").await;
    assert_eq!(failed["id"], json!(run_id));
    // The run fails as soon as `watch` fires, before `Cmd::Stop` lets the turn flush its open segment.
    let row = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let listing = host.call("routines", json!({"botId": bot})).await;
            let row = listing["runs"]
                .as_array()
                .expect("runs is a list")
                .iter()
                .find(|r| r["id"] == json!(run_id))
                .expect("run listed")
                .clone();
            if row["streamed"]["segments"] == json!(1) {
                break row;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("the cut-off turn's fingerprint lands on the timed-out run");
    assert_eq!(row["streamed"]["chars"], json!(note.chars().count()));
}
