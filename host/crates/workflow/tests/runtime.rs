//! Standalone executor for trusted fixtures. Production runs only inside the capped child.
use codync_workflow::runtime::{Engine, WorkerCall, WorkerRequest, answer, rewrite};

fn reply(index: i64, status: &str, text: &str) -> WorkerCall {
    WorkerCall {
        index,
        status: status.into(),
        tokens: 3,
        schema: None,
        output: (status == "done").then(|| text.into()),
        error: (status == "failed").then(|| text.into()),
    }
}

#[test]
fn a_script_resumes_after_approval_and_replays_the_same_branch() {
    let source = r#"export const meta = { name: "Example", description: "" }
if (args.input !== "publish") return "skipped"
await approval("Publish?")
return await agent("Ship", {bot:"publisher", required:true})"#;
    let start = |input: &str, calls| WorkerRequest {
        script: rewrite(source).unwrap(),
        payload: serde_json::json!({"input":input}).to_string(),
        total: None,
        calls,
    };
    let mut engine = None;
    let first = answer(&mut engine, start("publish", vec![])).unwrap();
    assert!(first.pending);
    assert_eq!(first.fresh.len(), 1);
    assert_eq!(first.fresh[0].kind, "approval");
    let approved = first.fresh[0].index;
    let live = engine.as_mut().unwrap();
    let next = live.slice(vec![reply(approved, "done", "yes")]).unwrap();
    assert_eq!(next.fresh.len(), 1);
    assert_eq!(next.fresh[0].bot, "publisher");
    let job = next.fresh[0].index;
    let end = live.slice(vec![reply(job, "done", "sent")]).unwrap();
    assert_eq!(end.output.as_deref(), Some("sent"));
    assert!(!end.pending);
    drop(engine);
    let replay = start("publish", vec![reply(approved, "done", "yes"), reply(job, "done", "sent")]);
    let bytes = serde_json::to_vec(&replay).unwrap();
    let cold = answer(&mut None, serde_json::from_slice(&bytes).unwrap()).unwrap();
    assert_eq!(cold.output, end.output);
    let skipped = answer(&mut None, start("skip", vec![])).unwrap();
    assert_eq!(skipped.output.as_deref(), Some("skipped"));
    assert!(skipped.fresh.is_empty());
}

#[test]
fn another_realm_cannot_take_a_pending_reply_and_a_required_failure_stays_fatal() {
    let mut engine = Engine::start("agent('Review', {required:true})", "", None).unwrap();
    let request = engine.slice(vec![]).unwrap();
    assert!(Engine::start("approval('other')", "", None).is_err());
    let end = engine.slice(vec![reply(request.fresh[0].index, "failed", "refused")]).unwrap();
    assert!(end.fatal.as_deref().unwrap().contains("refused"));
    assert!(end.output.is_none());
    drop(engine);
    assert!(Engine::start("approval('other')", "", None).is_ok());
}
