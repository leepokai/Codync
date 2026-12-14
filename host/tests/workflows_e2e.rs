//! Workflow create, save, conflict and a run that does not need an agent.

use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn graph() -> Value {
    let raw = include_str!("fixtures/workflow-graph.json");
    serde_json::from_str(raw).expect("valid JSON")
}

#[tokio::test]
async fn a_manual_run_finishes_and_a_stale_save_conflicts() {
    let host = common::host::Host::start().await;
    let created = host.call("createWorkflow", json!({"title": "Morning"})).await;
    let id = created["workflow"]["id"].as_str().unwrap().to_owned();
    assert_eq!(created["workflow"]["revision"], 1);
    assert_eq!(created["workflow"]["enabled"], true);
    assert!(created["workflow"]["graph"]["nodes"].as_array().unwrap().iter().any(|n| n["kind"] == "trigger"));

    let saved = host.call("saveWorkflowGraph", json!({"id": id, "baseRevision": 1, "graph": graph()})).await;
    assert_eq!(saved["ok"], true);
    let revision = saved["revision"].as_i64().unwrap();

    let stale = host.call("saveWorkflowGraph", json!({"id": id, "baseRevision": 1, "graph": graph()})).await;
    assert_eq!(stale["ok"], false);
    assert_eq!(stale["conflict"], true);
    assert_eq!(stale["workflow"]["revision"], revision);

    let empty = host.call("createWorkflow", json!({"title": "Empty", "graph": {"nodes": [], "edges": []}})).await;
    let empty_id = empty["workflow"]["id"].as_str().unwrap();
    let refused = host.refused("startWorkflowRun", json!({"id": empty_id, "requestId": "empty-1"})).await;
    assert!(refused.contains("Add a trigger first"), "{refused}");

    let run = host.call("startWorkflowRun", json!({"id": id, "requestId": "run-1"})).await;
    let run_id = run["run"]["id"].as_str().unwrap().to_owned();
    let finished = wait_done(&host, &run_id).await;
    assert_eq!(finished["run"]["status"], "done", "{finished}");
    let steps = finished["run"]["steps"].as_array().unwrap();
    assert!(steps.iter().any(|s| s["kind"] == "prompt" && s["status"] == "done"));
    assert!(steps.iter().any(|s| s["kind"] == "output" && s["status"] == "done"));

    let again = host.call("startWorkflowRun", json!({"id": id, "requestId": "run-1"})).await;
    assert_eq!(again["run"]["id"], run_id, "the same request id returns the same run");

    host.call("setWorkflowEnabled", json!({"id": id, "enabled": false})).await;
    let manual = host.call("startWorkflowRun", json!({"id": id, "requestId": "run-2"})).await;
    assert_ne!(manual["run"]["id"], run_id);
    let _ = wait_done(&host, manual["run"]["id"].as_str().unwrap()).await;

    let hello = host.call("hello", json!({})).await;
    assert_eq!(hello["workflows"], true);
}

#[tokio::test]
async fn an_approval_waits_until_someone_decides() {
    let host = common::host::Host::start().await;
    let created = host.call("createWorkflow", json!({"title": "Check"})).await;
    let id = created["workflow"]["id"].as_str().unwrap();
    let graph = json!({
        "nodes": [
            {"id": "t", "kind": "trigger", "at": {"x": 80, "y": 80}, "fields": {"trigger": "manual"}},
            {"id": "a", "kind": "approval", "at": {"x": 480, "y": 80}, "fields": {"question": "Ship it?"}}
        ],
        "edges": [{"id": "t>a:text", "from": "t", "to": "a", "type": "text"}]
    });
    host.call("saveWorkflowGraph", json!({"id": id, "baseRevision": 1, "graph": graph})).await;
    let run = host.call("startWorkflowRun", json!({"id": id, "requestId": "approve-1"})).await;
    let run_id = run["run"]["id"].as_str().unwrap();
    let waiting = wait_status(&host, run_id, "approval").await;
    let step = waiting["run"]["steps"].as_array().unwrap().iter().find(|s| s["kind"] == "approval").unwrap();
    host.call("decideWorkflowStep", json!({"stepId": step["id"], "approved": true})).await;
    let done = wait_done(&host, run_id).await;
    assert_eq!(done["run"]["status"], "done", "{done}");
}

#[tokio::test]
async fn a_late_rejection_leaves_the_run_going() {
    let host = common::host::Host::start().await;
    let created = host.call("createWorkflow", json!({"title": "Twice"})).await;
    let id = created["workflow"]["id"].as_str().unwrap();
    let graph = json!({
        "nodes": [
            {"id": "t", "kind": "trigger", "at": {"x": 80, "y": 80}, "fields": {"trigger": "manual"}},
            {"id": "a", "kind": "approval", "at": {"x": 480, "y": 80}, "fields": {"question": "First?"}},
            {"id": "b", "kind": "approval", "at": {"x": 880, "y": 80}, "fields": {"question": "Second?"}}
        ],
        "edges": [
            {"id": "t>a:text", "from": "t", "to": "a", "type": "text"},
            {"id": "a>b:text", "from": "a", "to": "b", "type": "text"}
        ]
    });
    host.call("saveWorkflowGraph", json!({"id": id, "baseRevision": 1, "graph": graph})).await;
    let run = host.call("startWorkflowRun", json!({"id": id, "requestId": "twice-1"})).await;
    let run_id = run["run"]["id"].as_str().unwrap();
    let waiting = wait_status(&host, run_id, "approval").await;
    let first = waiting["run"]["steps"].as_array().unwrap().iter().find(|s| s["nodeId"] == "a").unwrap()["id"].clone();
    host.call("decideWorkflowStep", json!({"stepId": first, "approved": true})).await;
    let deadline = Instant::now() + Duration::from_secs(10);
    while !host.call("workflowRun", json!({"runId": run_id})).await["run"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["nodeId"] == "b" && s["status"] == "approval")
    {
        assert!(Instant::now() < deadline, "the second approval never came");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    host.call("decideWorkflowStep", json!({"stepId": first, "approved": false})).await;
    let after = host.call("workflowRun", json!({"runId": run_id})).await;
    assert_eq!(after["run"]["status"], "approval", "{after}");
}

#[tokio::test]
async fn a_step_run_on_its_own_is_picked_up_after_a_restart() {
    let mut host = common::host::Host::start().await;
    // The agent asks for a permission no one gives, then can't start again: the step is running when the host
    // stops and can only end once the host picks it up again.
    let agent = host.home.join("agent.py");
    std::fs::copy(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake_agent.py"), &agent).unwrap();
    let bot = host
        .call(
            "createBot",
            json!({"name": "Solo", "backend": "custom", "command": common::python_agent(&agent),
                "cwd": host.home.to_string_lossy(), "connectors": []}),
        )
        .await["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let created = host.call("createWorkflow", json!({"title": "Solo"})).await;
    let id = created["workflow"]["id"].as_str().unwrap();
    let graph = json!({
        "nodes": [{"id": "a", "kind": "agent", "at": {"x": 80, "y": 80}, "fields": {"botId": bot, "task": "go"}}],
        "edges": []
    });
    host.call("saveWorkflowGraph", json!({"id": id, "baseRevision": 1, "graph": graph})).await;
    let step = host.call("runWorkflowStep", json!({"id": id, "nodeId": "a", "requestId": "solo-1"})).await;
    let step_id = step["step"]["id"].clone();
    assert_eq!(step["step"]["status"], "running", "{step}");
    host.crash();
    host.restart(|home| std::fs::remove_file(home.join("agent.py")).unwrap()).await;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let read = host.call("workflowStep", json!({"stepId": step_id})).await;
        if read["step"]["status"] != "running" {
            break;
        }
        assert!(Instant::now() < deadline, "the step stayed running: {read}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let refused = host.refused("workflowStep", json!({"stepId": "missing"})).await;
    assert!(refused.contains("deleted"), "{refused}");
}

#[tokio::test]
async fn a_step_that_cannot_save_instructions_forgets_its_session() {
    if common::python_missing() {
        return;
    }
    let host = common::host::Host::start().await;
    let bot = host.fixture_bot("Workflow", "resume_agent.py", "load").await;
    let db = rusqlite::Connection::open(host.home.join("codync.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_workflow_instructions BEFORE INSERT ON kv
         WHEN NEW.k GLOB 'context.*'
         BEGIN SELECT RAISE(FAIL, 'fixture refused to save instructions'); END;",
    )
    .unwrap();

    let workflow = host.call("createWorkflow", json!({"title": "Failed start"})).await;
    let id = &workflow["workflow"]["id"];
    let graph = json!({
        "nodes": [{"id": "agent", "kind": "agent", "at": {"x": 80, "y": 80},
            "fields": {"botId": bot, "task": "Start a workflow step"}}],
        "edges": []
    });
    let saved = host.call("saveWorkflowGraph", json!({"id": id, "baseRevision": 1, "graph": graph})).await;
    assert_eq!(saved["ok"], true);
    let started = host.call("runWorkflowStep", json!({"id": id, "nodeId": "agent", "requestId": "cannot-save"})).await;
    let step = &started["step"]["id"];
    common::eventually("the workflow to fail when saving instructions", Duration::from_secs(10), async || {
        let state = host.call("workflowStep", json!({"stepId": step})).await;
        state["step"]["status"] == "failed"
            && state["step"]["error"]
                .as_str()
                .is_some_and(|error| error.contains("fixture refused to save instructions"))
    })
    .await;
    assert_eq!(host.requests(&bot, "session/new").len(), 1);
    assert_eq!(host.requests(&bot, "session/prompt"), [] as [Value; 0]);

    db.execute_batch("DROP TRIGGER reject_workflow_instructions;").unwrap();
    host.reply(&bot, "chat after the workflow fails").await;
    let count: i64 =
        db.query_row("SELECT COUNT(*) FROM kv WHERE k GLOB 'lane.session.*/workflow-*'", [], |r| r.get(0)).unwrap();
    assert_eq!(count, 0, "the failed step left its session in the store");
}

#[tokio::test]
async fn a_step_recovers_its_session_when_saving_the_result_fails() {
    if common::python_missing() {
        return;
    }
    let mut host = common::host::Host::start().await;
    let bot = host.fixture_bot("Workflow", "resume_agent.py", "load").await;
    let db = rusqlite::Connection::open(host.home.join("codync.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_workflow_result BEFORE UPDATE OF status ON workflow_steps
         WHEN OLD.status = 'running' AND NEW.status = 'done'
         BEGIN SELECT RAISE(FAIL, 'fixture refused to save result'); END;",
    )
    .unwrap();

    let workflow = host.call("createWorkflow", json!({"title": "Recover the step"})).await;
    let id = &workflow["workflow"]["id"];
    let task = "Finish the workflow step";
    let graph = json!({
        "nodes": [{"id": "agent", "kind": "agent", "at": {"x": 80, "y": 80},
            "fields": {"botId": bot, "task": task}}],
        "edges": []
    });
    host.call("saveWorkflowGraph", json!({"id": id, "baseRevision": 1, "graph": graph})).await;
    let started = host.call("runWorkflowStep", json!({"id": id, "nodeId": "agent", "requestId": "recover-step"})).await;
    let step = &started["step"]["id"];
    send_after_workflow(&host, &bot).await;
    let state = host.call("workflowStep", json!({"stepId": step})).await;
    assert_eq!(state["step"]["status"], "running", "{state}");
    assert!(state["step"]["startedAt"].is_number(), "{state}");
    let workflow_sessions = |host: &common::host::Host| {
        host.requests(&bot, "session/prompt")
            .into_iter()
            .filter(|request| request["params"]["prompt"][0]["text"].as_str().is_some_and(|text| text.contains(task)))
            .map(|request| request["params"]["sessionId"].clone())
            .collect::<Vec<_>>()
    };
    let sessions = workflow_sessions(&host);
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    let session = &sessions[0];
    assert!(session.is_string());
    assert_eq!(state["step"]["output"], "", "{state}");
    assert_eq!(workflow_session(&db, &bot, step.as_str().unwrap()).as_deref(), session.as_str());

    host.crash();
    db.execute_batch("DROP TRIGGER reject_workflow_result;").unwrap();
    drop(db);
    host.restart(|_| {}).await;
    common::eventually("the workflow step to settle after restart", Duration::from_secs(20), async || {
        host.call("workflowStep", json!({"stepId": step})).await["step"]["status"] != "running"
    })
    .await;
    let finished = host.call("workflowStep", json!({"stepId": step})).await;
    assert_eq!(finished["step"]["status"], "done", "{finished}");
    assert_eq!(workflow_sessions(&host), [session.clone(), session.clone()]);
    let loads = host.requests(&bot, "session/load");
    assert!(loads.iter().any(|request| &request["params"]["sessionId"] == session), "{loads:?}");
}

#[tokio::test]
async fn a_saved_step_forgets_its_session_when_advancing_the_run_fails() {
    if common::python_missing() {
        return;
    }
    let mut host = common::host::Host::start().await;
    let bot = host.fixture_bot("Workflow", "resume_agent.py", "load").await;
    let db = rusqlite::Connection::open(host.home.join("codync.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_next_step BEFORE INSERT ON workflow_steps
         WHEN NEW.kind = 'approval'
         BEGIN SELECT RAISE(FAIL, 'fixture refused to record the next step'); END;",
    )
    .unwrap();

    let graph = json!({
        "nodes": [
            {"id": "agent", "kind": "agent", "at": {"x": 80, "y": 80},
                "fields": {"botId": bot, "task": "Finish the workflow step"}},
            {"id": "review", "kind": "approval", "at": {"x": 480, "y": 80},
                "fields": {"question": "Continue?"}}
        ],
        "edges": [{"id": "agent>review:text", "from": "agent", "to": "review", "type": "text"}]
    });
    let workflow = host.call("createWorkflow", json!({"title": "Recover the run", "graph": graph})).await;
    let run =
        host.call("startWorkflowRun", json!({"id": workflow["workflow"]["id"], "requestId": "recover-run"})).await;
    let run_id = run["run"]["id"].as_str().unwrap();
    let step_id = run["run"]["steps"][0]["id"].as_str().unwrap();
    send_after_workflow(&host, &bot).await;
    let stalled = host.call("workflowRun", json!({"runId": run_id})).await;
    assert_eq!(stalled["run"]["status"], "running", "{stalled}");
    assert_eq!(stalled["run"]["steps"].as_array().unwrap().len(), 1, "{stalled}");
    let saved = host.call("workflowStep", json!({"stepId": step_id})).await;
    assert_eq!(saved["step"]["status"], "done", "{saved}");
    assert_eq!(saved["step"]["output"], "ok", "{saved}");
    let before_restart = workflow_session(&db, &bot, step_id);

    host.restart(|_| db.execute_batch("DROP TRIGGER reject_next_step;").unwrap()).await;
    let waiting = wait_status(&host, run_id, "approval").await;
    assert!(waiting["run"]["steps"].as_array().unwrap().iter().any(|step| step["status"] == "approval"), "{waiting}");
    assert_eq!(
        (before_restart, workflow_session(&db, &bot, step_id)),
        (None, None),
        "the saved step's session should be gone before restart, without waiting for the run to close"
    );
}

fn workflow_session(db: &rusqlite::Connection, bot: &str, step: &str) -> Option<String> {
    use rusqlite::OptionalExtension as _;
    db.query_row("SELECT v FROM kv WHERE k = ?1", [format!("lane.session.{bot}@{bot}/workflow-{step}")], |r| r.get(0))
        .optional()
        .expect("read the workflow step's session")
}

async fn send_after_workflow(host: &common::host::Host, bot: &str) {
    let text = "Ordinary chat after the workflow turn";
    host.call("send", json!({"botId": bot, "text": text, "clientNonce": "after-workflow"})).await;
    common::eventually(
        "the bot to start ordinary chat after settling the workflow",
        Duration::from_secs(10),
        async || host.prompts(bot).iter().any(|prompt| prompt.contains(text)),
    )
    .await;
}

#[tokio::test]
async fn a_manual_run_starts_from_the_steps_when_there_is_no_trigger() {
    let host = common::host::Host::start().await;
    let created = host.call("createWorkflow", json!({"title": "Plain", "graph": {"nodes": [], "edges": []}})).await;
    let id = created["workflow"]["id"].as_str().unwrap();
    let graph = json!({
        "nodes": [
            {"id": "p", "kind": "prompt", "at": {"x": 80, "y": 80}, "fields": {"text": "hello"}},
            {"id": "o", "kind": "output", "at": {"x": 400, "y": 80}, "fields": {"target": "notify"}}
        ],
        "edges": [{"id": "p>o:text", "from": "p", "to": "o", "type": "text"}]
    });
    host.call("saveWorkflowGraph", json!({"id": id, "baseRevision": 1, "graph": graph})).await;
    let run = host.call("startWorkflowRun", json!({"id": id, "requestId": "plain-1"})).await;
    let done = wait_done(&host, run["run"]["id"].as_str().unwrap()).await;
    assert_eq!(done["run"]["status"], "done", "{done}");
    let output = done["run"]["steps"].as_array().unwrap().iter().find(|s| s["kind"] == "output").unwrap();
    assert_eq!(output["status"], "done");
    assert_eq!(output["output"], "hello");
}

#[tokio::test]
async fn a_script_notifies_and_a_graph_save_cannot_add_a_step() {
    let host = common::host::Host::start().await;
    let script = "export const meta = { name: \"Ping\", description: \"\", phases: [{ title: \"Send\" }] }\nexport default async function ({ output, args, phase }) {\n  phase(\"Send\")\n  await output({ target: \"notify\", text: args.input })\n  return \"ok\"\n}\n";
    let created = host.call("createWorkflow", json!({"title": "Ping", "script": script})).await;
    let id = created["workflow"]["id"].as_str().unwrap();
    assert_eq!(created["workflow"]["source"], "script");
    assert_eq!(created["workflow"]["editMode"], "script");
    let run = host.call("startWorkflowRun", json!({"id": id, "requestId": "script-1", "input": "hello"})).await;
    let done = wait_done(&host, run["run"]["id"].as_str().unwrap()).await;
    assert_eq!(done["run"]["status"], "done", "{done}");
    assert_eq!(done["run"]["output"], "ok");
    let graph = created["workflow"]["graph"].clone();
    let mut nodes = graph["nodes"].as_array().unwrap().clone();
    nodes
        .push(json!({"id": "a", "kind": "agent", "at": {"x": 480, "y": 80}, "fields": {"botId": "bot", "task": "Hi"}}));
    let refused = host
        .refused(
            "saveWorkflowGraph",
            json!({"id": id, "baseRevision": created["workflow"]["revision"], "graph": {"nodes": nodes, "edges": []}}),
        )
        .await;
    assert!(refused.contains("This workflow is a script"), "{refused}");
}

async fn wait_done(host: &common::host::Host, run_id: &str) -> Value {
    wait_status(host, run_id, "done").await
}

async fn wait_status(host: &common::host::Host, run_id: &str, status: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let detail = host.call("workflowRun", json!({"runId": run_id})).await;
        if detail["run"]["status"] == status {
            return detail;
        }
        assert!(Instant::now() < deadline, "run stayed {}: {detail}", detail["run"]["status"]);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
