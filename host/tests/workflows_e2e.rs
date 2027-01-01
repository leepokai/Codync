//! Workflow create, save, conflict and a run that does not need an agent.

#[path = "workflows_e2e/project_thread.rs"]
mod project_thread;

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
    let step = run_step(&host, &bot).await;
    assert_eq!(step["status"], "running", "{step}");
    host.crash();
    host.restart(|home| std::fs::remove_file(home.join("agent.py")).unwrap()).await;
    ended_step(&host, &step["id"]).await;
    let refused = host.refused("workflowStep", json!({"stepId": "missing"})).await;
    assert!(refused.contains("deleted"), "{refused}");
}

/// A step whose agent refuses to open a session for it fails, and its bot answers the next message: the step's turn used
/// to go on for good, with everything sent after it waiting.
#[tokio::test]
async fn a_step_whose_agent_cant_start_fails_and_leaves_its_bot_free() {
    if common::python_missing() {
        return;
    }
    let host = common::host::Host::start().await;
    // It keeps the chat's session, which it couldn't open again, so it isn't started over for the step.
    let bot = host.fixture_bot("Solo", "broken_idle_agent.py", "").await;
    host.reply(&bot, "hello").await;
    let step = run_step(&host, &bot).await;
    let ended = ended_step(&host, &step["id"]).await;
    assert_eq!(ended["status"], "failed", "{ended}");
    assert_eq!(ended["canRetry"], true, "a failed standalone step can run again");
    assert!(ended["error"].as_str().is_some_and(|e| e.contains("ENOENT")), "{ended}");
    host.reply(&bot, "again").await;
}

/// A failed step says why in words every app can translate: the agent's own error, or what cut its turn short. It used to
/// say "The agent didn't finish (error)" and "(refusal)".
#[tokio::test]
async fn a_failed_step_says_what_went_wrong_not_a_code() {
    if common::python_missing() {
        return;
    }
    let host = common::host::Host::start().await;
    let bot = json!({"name": "Solo", "backend": "custom", "command": common::fixture_command("relay_agent.py", "solo"),
        "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let failing = host.workspace(&bot).join("solo.error.json");
    std::fs::write(&failing, json!({"code": -32603, "message": "No space left on device"}).to_string()).unwrap();
    let step = run_step(&host, &bot).await;
    let ended = ended_step(&host, &step["id"]).await;
    let said = ended["error"].as_str().unwrap_or_default();
    assert!(said.starts_with("The agent failed: ") && said.contains("No space left on device"), "{ended}");
    std::fs::remove_file(failing).unwrap();
    std::fs::write(host.workspace(&bot).join("solo.refusal"), "").unwrap();
    let step = run_step(&host, &bot).await;
    assert_eq!(ended_step(&host, &step["id"]).await["error"], "The agent declined to continue.");
}

/// A step goes to the next agent in its bot's list when the bot's own can't start, as a message does.
#[tokio::test]
async fn a_step_whose_agent_cant_start_goes_to_its_bots_next_agent() {
    if common::python_missing() {
        return;
    }
    let host = common::host::Host::start().await;
    let agent = |name: &str| common::fixture_command("relay_agent.py", name);
    // Its own agent refuses its model as the session opens.
    let bot = json!({"name": "Relay", "backend": "custom", "command": agent("primary"), "model": "missing",
        "connectors": [], "notify": false, "fallbacks": [{"backend": "codex", "command": agent("standin")}]});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let step = run_step(&host, &bot).await;
    let ended = ended_step(&host, &step["id"]).await;
    assert_eq!(
        (ended["status"].as_str(), ended["output"].as_str()),
        (Some("done"), Some("standin answered")),
        "{ended}"
    );
}

/// A script step whose reply misses its schema is asked again with that reply and what was wrong with it: the agent that
/// gave it may have run out since, and the bot's next one never saw the step.
#[tokio::test]
async fn a_step_asked_again_tells_the_next_agent_the_step_the_reply_and_what_was_wrong() {
    if common::python_missing() {
        return;
    }
    let host = common::host::Host::start().await;
    // Observe the terminal transitions in the isolated test store, including any
    // briefly visible draft that a concurrent script replay could otherwise consume.
    let db = rusqlite::Connection::open(host.home.join("codync.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE observed_answers(answer TEXT);
         CREATE TRIGGER observe_answers AFTER UPDATE OF status ON workflow_steps
         WHEN NEW.status = 'done' AND NEW.schema_json IS NOT NULL
         BEGIN INSERT INTO observed_answers VALUES(NEW.output); END;",
    )
    .unwrap();
    let agent = |name: &str| common::fixture_command("relay_agent.py", name);
    let bot = json!({"name": "Relay", "backend": "custom", "command": agent("primary"), "connectors": [],
        "notify": false, "fallbacks": [{"backend": "codex", "command": agent("standin")}]});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let folder = host.workspace(&bot);
    std::fs::create_dir_all(&folder).expect("the bot's folder");
    for (file, holds) in [("primary.last", ""), ("primary.says", "Three files."), ("standin.says", r#"{"count":3}"#)] {
        std::fs::write(folder.join(file), holds).expect("write the flag file");
    }
    let script = r#"export const meta = { name: "Count", description: "", phases: [{ title: "Count" }] }
  phase("Count")
  const got = await agent("Count the files", { bot: "BOT", required: true, schema: { type: "object", properties: { count: { type: "number" } } } })
  return "found " + got.count
"#;
    let created = host.call("createWorkflow", json!({"title": "Count", "script": script.replace("BOT", &bot)})).await;
    let run = host.call("startWorkflowRun", json!({"id": created["workflow"]["id"], "requestId": "count-1"})).await;
    let run = run["run"]["id"].as_str().expect("id is a string").to_owned();
    let mut detail = Value::Null;
    common::eventually("the run ends", Duration::from_secs(30), async || {
        detail = host.call("workflowRun", json!({"runId": run})).await;
        detail["run"]["status"] != "running"
    })
    .await;
    assert_eq!((&detail["run"]["status"], &detail["run"]["output"]), (&json!("done"), &json!("found 3")), "{detail}");
    let first = host.log(&bot, "primary.jsonl");
    let sent = first.iter().find(|r| r["method"] == "session/prompt").unwrap();
    let task = sent["params"]["prompt"][0]["text"].as_str().unwrap();
    assert!(task.contains("count") && task.contains("number"), "{task}");
    assert!(sent["params"].get("_meta").is_none());
    let answers: i64 = db.query_row("SELECT COUNT(*) FROM observed_answers", [], |r| r.get(0)).unwrap();
    assert_eq!(answers, 1, "only the corrected answer settles the step");
    let log = host.log(&bot, "standin.jsonl");
    let prompt = log.iter().find(|r| r["method"] == "session/prompt").expect("the next agent got a prompt");
    let text = prompt["params"]["prompt"][0]["text"].as_str().expect("text is a string");
    for told in ["Count the files", "Three files.", "It isn't JSON alone", "\"count\""] {
        assert!(text.contains(told), "{told:?} isn't in {text}");
    }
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
    let script = "export const meta = { name: \"Ping\", description: \"\", phases: [{ title: \"Send\" }] }\n  phase(\"Send\")\n  await output({ target: \"notify\", text: args.input })\n  return \"ok\"\n";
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

/// Runs the one step of a new workflow by itself, an agent step on `bot`: the step as it starts.
async fn run_step(host: &common::host::Host, bot: &str) -> Value {
    start_solo(host, bot).await.1
}

async fn start_solo(host: &common::host::Host, bot: &str) -> (String, Value) {
    let created = host.call("createWorkflow", json!({"title": "Solo"})).await;
    let id = created["workflow"]["id"].as_str().expect("id is a string");
    let graph = json!({
        "nodes": [{"id": "a", "kind": "agent", "at": {"x": 80, "y": 80}, "fields": {"botId": bot, "task": "go"}}],
        "edges": []
    });
    host.call("saveWorkflowGraph", json!({"id": id, "baseRevision": 1, "graph": graph})).await;
    let step = host.call("runWorkflowStep", json!({"id": id, "nodeId": "a", "requestId": "solo-1"})).await;
    (id.to_owned(), step["step"].clone())
}

/// Step `id` once it no longer runs.
async fn ended_step(host: &common::host::Host, id: &Value) -> Value {
    let mut step = Value::Null;
    common::eventually("the step ends", Duration::from_secs(30), async || {
        step = host.call("workflowStep", json!({"stepId": id})).await["step"].clone();
        step["status"] != "running"
    })
    .await;
    step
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

#[tokio::test]
async fn a_migrated_canvas_runs_after_restart_and_shares_only_run_metadata() {
    let mut host = common::host::Host::start().await;
    let owner = host.bot("Owner", "echo").await;
    let other = host.bot("Other", "echo").await;
    let created = host.call("createWorkflow", json!({"title":"Morning","graph":graph()})).await;
    let id = created["workflow"]["id"].as_str().unwrap();
    host.restart(|home| {
        // Recreate the durable state of a schema 26 host, while the isolated host is stopped.
        let db = rusqlite::Connection::open(home.join("codync.db")).unwrap();
        db.execute("UPDATE workflows SET owner_bot_id=?1,script_text=?3 WHERE id=?2", [owner.as_str(),id,created["workflow"]["script"].as_str().unwrap()]).unwrap();
        db.execute("DELETE FROM workflow_files WHERE workflow_id=?1",[id]).unwrap();
        std::fs::remove_file(home.join("workflows").join(format!("{id}.js"))).unwrap();
        db.execute("DELETE FROM workflow_nodes WHERE workflow_id=?1",[id]).unwrap();
        for (index,node) in graph()["nodes"].as_array().unwrap().iter().enumerate(){
            db.execute("INSERT INTO workflow_nodes(workflow_id,node_id,position,kind,x,y,locked,fields_json) VALUES(?1,?2,?3,?4,?5,?6,0,?7)",
                rusqlite::params![id,node["id"].as_str(),i64::try_from(index).unwrap(),node["kind"].as_str(),node["at"]["x"].as_f64(),node["at"]["y"].as_f64(),node["fields"].to_string()]).unwrap();
        }
        for (index,edge) in graph()["edges"].as_array().unwrap().iter().enumerate(){
            db.execute("INSERT INTO workflow_edges(workflow_id,edge_id,position,from_node_id,to_node_id,port_type) VALUES(?1,?2,?3,?4,?5,'text')",
                rusqlite::params![id,edge["id"].as_str(),i64::try_from(index).unwrap(),edge["from"].as_str(),edge["to"].as_str()]).unwrap();
        }
        db.execute("UPDATE kv SET v='26' WHERE k='schema'", []).unwrap();
    })
    .await;
    let path = host.home.join("workflows").join(format!("{id}.js"));
    assert!(!host.home.join("bots").join(&owner).join("workflows").exists());
    assert!(std::fs::read_to_string(&path).unwrap().contains("export const meta"));
    assert_eq!(host.call("workflow", json!({"id":id})).await["workflow"]["graph"], created["workflow"]["graph"]);
    let listed = host.call("workflowCall", json!({"botId":other,"name":"list_workflows","arguments":{}})).await;
    assert_eq!(listed["workflows"][0]["id"], id);
    assert_eq!(listed["workflows"][0]["runOnly"], true);
    assert!(listed["workflows"][0].get("lastRun").is_none());
    let own = host.call("workflowCall", json!({"botId":owner,"name":"list_workflows","arguments":{}})).await;
    assert_eq!(own["workflows"][0]["id"], id);
    host.restart(|_| {}).await;
    let run = host.call("startWorkflowRun", json!({"id":id,"requestId":"migrated"})).await;
    assert_eq!(wait_done(&host, run["run"]["id"].as_str().unwrap()).await["run"]["status"], "done");
    std::fs::write(&path, b"{}").unwrap();
    let failure = host.refused("startWorkflowRun", json!({"id":id,"requestId":"tampered"})).await;
    assert!(failure.contains("edited somewhere else"), "{failure}");
}

#[tokio::test]
async fn parallel_approvals_preserve_settlement_order_across_restarts() {
    for restart in [false, true] {
        let mut host = common::host::Host::start().await;
        let script = r#"export const meta = { name: "Approvals" }
const order = [];
await parallel([
  async () => { await approval("A"); order.push("A") },
  async () => { await approval("B"); order.push("B") }
]);
await approval(order.join(""));
return order.join("");"#;
        let created = host.call("createWorkflow", json!({"title":"Approvals","script":script})).await;
        let run = host.call("startWorkflowRun", json!({"id":created["workflow"]["id"],"requestId":"reverse"})).await;
        let id = run["run"]["id"].as_str().expect("run");
        for index in [2, 1, 3] {
            let waiting = wait_status(&host, id, "approval").await;
            let steps = waiting["run"]["steps"].as_array().unwrap();
            let step =
                steps.iter().find(|s| s["nodeId"] == format!("call-{index}")).unwrap_or_else(|| panic!("{waiting}"));
            assert_eq!(step["status"], "approval", "{waiting}");
            host.call("decideWorkflowStep", json!({"stepId":step["id"],"approved":true})).await;
            if restart && index != 3 {
                host.restart(|_| {}).await;
            }
        }
        let done = wait_done(&host, id).await;
        assert_eq!(done["run"]["output"], "BA", "{done}");
        assert_eq!(done["run"]["steps"].as_array().unwrap().len(), 3, "{done}");
    }
}

#[tokio::test]
async fn a_pipeline_advances_the_fast_item_first_and_returns_input_order_after_restart() {
    let mut host = common::host::Host::start().await;
    let script = r#"export const meta = { name: "Pipeline" }
const items = Array.from(new Set(["A", "B", "A"]));
const names = new Map([["A", "aa"], ["B", "bb"]]);
const results = await pipeline(items,
    async (prev, item, index) => { await approval(item); return names.get(prev) },
    async (prev, item, index) => {
        const message = prev.replace(/b/g, "B") + item + index;
        console.log(message);
        await approval(message);
        return message;
    });
return results.join(",");"#;
    let created = host.call("createWorkflow", json!({"title":"Pipeline","script":script})).await;
    let run = host.call("startWorkflowRun", json!({"id":created["workflow"]["id"],"requestId":"stream"})).await;
    let id = run["run"]["id"].as_str().expect("script run");
    for (index, prompt) in [(2, "B"), (3, "BBB1"), (1, "A"), (4, "aaA0")] {
        let waiting = wait_status(&host, id, "approval").await;
        let steps = waiting["run"]["steps"].as_array().unwrap();
        let step = steps.iter().find(|s| s["nodeId"] == format!("call-{index}")).unwrap_or_else(|| panic!("{waiting}"));
        assert_eq!(step["input"], prompt, "{waiting}");
        host.call("decideWorkflowStep", json!({"stepId":step["id"],"approved":true})).await;
        if index != 4 {
            host.restart(|_| {}).await;
        }
    }
    let done = wait_done(&host, id).await;
    assert_eq!(done["run"]["output"], "aaA0,BBB1", "{done}");
    assert_eq!(done["run"]["steps"].as_array().unwrap().len(), 4);
}

#[tokio::test]
async fn a_failed_optional_agent_returns_null_but_keeps_the_error_on_its_step() {
    if common::python_missing() {
        return;
    }
    let host = common::host::Host::start().await;
    let bot = json!({"name":"Optional","backend":"custom","command":common::fixture_command("relay_agent.py", "optional"),
        "connectors":[],"notify":false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().unwrap().to_owned();
    std::fs::write(host.workspace(&bot).join("optional.refusal"), "").unwrap();
    let script = r#"export const meta = { name: "Optional" }
const answer = await agent("Read", {bot:"BOT", phase:"Read"});
return answer === null ? "no answer" : "unexpected";"#;
    let created = host.call("createWorkflow", json!({"title":"Optional","script":script.replace("BOT",&bot)})).await;
    let run = host.call("startWorkflowRun", json!({"id":created["workflow"]["id"],"requestId":"optional"})).await;
    let done = wait_done(&host, run["run"]["id"].as_str().unwrap()).await;
    assert_eq!(done["run"]["output"], "no answer", "{done}");
    assert_eq!(done["run"]["steps"][0]["status"], "failed");
    assert_eq!(done["run"]["steps"][0]["error"], "The agent declined to continue.");
    assert_eq!(done["run"]["steps"][0]["canRetry"], false);
    let error = host.refused("retryWorkflowStep", json!({"stepId":done["run"]["steps"][0]["id"]})).await;
    assert!(error.contains("optional step"), "{error}");
    assert_eq!(wait_done(&host, run["run"]["id"].as_str().unwrap()).await["run"]["output"], "no answer");
}

#[tokio::test]
async fn an_infinite_loop_times_out_only_its_own_child() {
    let host = common::host::Host::start().await;
    for (name, body, expected) in [("Loop", "while (true) {}", "failed"), ("Next", "return 'ok'", "done")] {
        let script = format!("export const meta = {{ name: '{name}' }}\nphase('Test'); {body}");
        let created = host.call("createWorkflow", json!({"title":name,"script":script})).await;
        let run = host.call("startWorkflowRun", json!({"id":created["workflow"]["id"],"requestId":name})).await;
        let detail = wait_status(&host, run["run"]["id"].as_str().unwrap(), expected).await;
        if expected == "done" {
            assert_eq!(detail["run"]["output"], "ok");
        } else {
            assert_eq!(detail["run"]["error"], "This workflow's script didn't finish");
        }
    }
}

#[tokio::test]
async fn explicit_json_arguments_survive_restart_and_parallel_errors_keep_their_position() {
    let mut host = common::host::Host::start().await;
    let script = r#"export const meta = {name:"Arguments"}
await approval("Next?");
const values = await parallel([() => { throw new Error("draft") }, () => args.items[0] + 1]);
return JSON.stringify([values, args.enabled, args.note]);"#;
    let created = host.call("createWorkflow", json!({"title":"Arguments","script":script})).await;
    let run = host
        .call(
            "startWorkflowRun",
            json!({"id":created["workflow"]["id"],"requestId":"typed",
        "args":{"items":[4],"enabled":false,"note":null}}),
        )
        .await;
    let id = run["run"]["id"].as_str().unwrap();
    let waiting = wait_status(&host, id, "approval").await;
    host.restart(|_| {}).await;
    host.call("decideWorkflowStep", json!({"stepId":waiting["run"]["steps"][0]["id"],"approved":true})).await;
    let done = wait_done(&host, id).await;
    assert_eq!(done["run"]["output"], "[[null,5],false,null]", "{done}");
}

#[tokio::test]
async fn a_timer_resumes_after_restart_and_a_cancelled_timer_never_fires() {
    let mut host = common::host::Host::start().await;
    let script = r#"export const meta = { name: "Later" }
let fired = false;
const id = setTimeout(() => { fired = true }, 50);
clearTimeout(id);
const value = await new Promise(resolve => setTimeout(resolve, 3000, "ready"));
return fired ? "wrong" : value;"#;
    let created = host.call("createWorkflow", json!({"title":"Later","script":script})).await;
    let run = host.call("startWorkflowRun", json!({"id":created["workflow"]["id"],"requestId":"timers"})).await;
    let id = run["run"]["id"].as_str().unwrap();
    assert_eq!(run["run"]["status"], "running");
    host.restart(|_| {}).await;
    let done = wait_done(&host, id).await;
    assert_eq!(done["run"]["output"], "ready", "{done}");
    assert_eq!(done["run"]["steps"], json!([]));
    host.call("deleteWorkflow", json!({"id":created["workflow"]["id"]})).await;
    let db = rusqlite::Connection::open(host.home.join("codync.db")).unwrap();
    for table in ["workflow_timers", "workflow_script_calls", "workflow_script_settled"] {
        let count: i64 = db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap();
        assert_eq!(count, 0, "{table}");
    }
}

#[tokio::test]
async fn overlapping_script_runs_keep_approvals_and_request_keys_separate() {
    let host = common::host::Host::start().await;
    let script = r#"export const meta = {name:"Overlap"}
phase("Ask");
await approval(args.input);
return args.input;"#;
    let made = host.call("createWorkflow", json!({"title":"Overlap","script":script})).await;
    let request = |key: &str| json!({"id":made["workflow"]["id"],"requestId":key,"input":key});
    let a = host.call("startWorkflowRun", request("A")).await;
    let b = host.call("startWorkflowRun", request("B")).await;
    assert_ne!(a["run"]["id"], b["run"]["id"]);
    assert_eq!(host.call("startWorkflowRun", request("A")).await["run"]["id"], a["run"]["id"]);
    host.call("decideWorkflowStep", json!({"stepId":b["run"]["steps"][0]["id"],"approved":true})).await;
    assert_eq!(wait_done(&host, b["run"]["id"].as_str().unwrap()).await["run"]["output"], "B");
    wait_status(&host, a["run"]["id"].as_str().unwrap(), "approval").await;
    host.call("deleteWorkflow", json!({"id":made["workflow"]["id"]})).await;
}

#[tokio::test]
async fn deleting_an_executor_during_approval_does_not_redirect_its_step() {
    let host = common::host::Host::start().await;
    let bot = json!({"name":"Gone","backend":"custom","command":common::fixture_command("relay_agent.py", "gone"),
        "connectors":[],"notify":false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().unwrap().to_owned();
    let script = r#"export const meta = { name: "Gone" }
await approval("Continue?");
const answer = await agent("Read", { bot: "BOT" });
return answer === null ? "unavailable" : "unexpected";"#;
    let created = host.call("createWorkflow", json!({"title":"Gone","script":script.replace("BOT",&bot)})).await;
    let run = host.call("startWorkflowRun", json!({"id":created["workflow"]["id"],"requestId":"gone"})).await;
    let id = run["run"]["id"].as_str().unwrap();
    let waiting = wait_status(&host, id, "approval").await;
    host.call("deleteBot", json!({"botId":bot})).await;
    host.call("decideWorkflowStep", json!({"stepId":waiting["run"]["steps"][0]["id"],"approved":true})).await;
    let done = wait_done(&host, id).await;
    assert_eq!(done["run"]["output"], "unavailable", "{done}");
    assert_eq!(done["run"]["steps"][1]["status"], "failed");
}

#[tokio::test]
async fn retrying_an_earlier_approval_keeps_the_later_answer_after_restart() {
    let mut host = common::host::Host::start().await;
    let script = r#"export const meta = { name: "Retry" }
phase("Ask");
await approval("First");
await approval("Second");
return "complete";"#;
    let made = host.call("createWorkflow", json!({"title":"Retry","script":script})).await;
    let run = host.call("startWorkflowRun", json!({"id":made["workflow"]["id"],"requestId":"first"})).await;
    let id = run["run"]["id"].as_str().unwrap();
    let mut first = Value::Null;
    for prompt in ["First", "Second"] {
        let waiting = wait_status(&host, id, "approval").await;
        let step = waiting["run"]["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["input"] == prompt)
            .unwrap_or_else(|| panic!("{waiting}"));
        if prompt == "First" {
            first = step["id"].clone();
        }
        host.call("decideWorkflowStep", json!({"stepId":step["id"],"approved":true})).await;
    }
    wait_done(&host, id).await;
    host.call("retryWorkflowStep", json!({"stepId":first})).await;
    host.restart(|_| {}).await;
    let waiting = wait_status(&host, id, "approval").await;
    let retry = waiting["run"]["steps"].as_array().unwrap().iter().find(|s| s["status"] == "approval").unwrap();
    assert_eq!(retry["input"], "First");
    host.call("decideWorkflowStep", json!({"stepId":retry["id"],"approved":true})).await;
    let done = wait_done(&host, id).await;
    assert_eq!(done["run"]["output"], "complete");
    assert_eq!(done["run"]["steps"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn a_failed_chat_output_still_fails_after_a_later_approval() {
    let host = common::host::Host::start().await;
    let bot = json!({"name":"Gone","backend":"custom","command":common::fixture_command("relay_agent.py","gone"),
        "connectors":[],"notify":false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().unwrap().to_owned();
    let script = r#"export const meta = { name: "Output" }
await approval("First");
await output({ target:"chat", bot:"BOT", text:"message" });
await approval("Last");
return "complete";"#;
    let made = host.call("createWorkflow", json!({"title":"Output","script":script.replace("BOT",&bot)})).await;
    let run = host.call("startWorkflowRun", json!({"id":made["workflow"]["id"],"requestId":"first"})).await;
    let id = run["run"]["id"].as_str().unwrap();
    host.call("deleteBot", json!({"botId":bot})).await;
    for prompt in ["First", "Last"] {
        let waiting = wait_status(&host, id, "approval").await;
        let step = waiting["run"]["steps"].as_array().unwrap().iter().find(|s| s["input"] == prompt).unwrap();
        host.call("decideWorkflowStep", json!({"stepId":step["id"],"approved":true})).await;
    }
    let failed = wait_status(&host, id, "failed").await;
    assert_eq!(failed["run"]["error"], "Choose a bot for this step");
    let actions: Vec<_> = failed["run"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["canRetry"] == true)
        .map(|s| s["kind"].as_str().unwrap())
        .collect();
    assert_eq!(actions, ["output"]);
}

#[tokio::test]
async fn a_computer_limit_holds_a_second_run_until_the_first_stops() {
    if common::python_missing() {
        return;
    }
    let mut host = common::host::Host::start().await;
    assert_eq!(host.call("workflowSettings", json!({})).await["stepsAtOnce"], 6);
    host.call("setWorkflowStepsAtOnce", json!({"stepsAtOnce":1})).await;
    host.restart(|_| {}).await;
    assert_eq!(host.call("workflowSettings", json!({})).await["stepsAtOnce"], 1);
    let mut runs = vec![];
    for name in ["first", "next"] {
        let bot = json!({"name":name,"backend":"custom","command":common::fixture_command("relay_agent.py",name),
            "connectors":[],"notify":false});
        let bot = host.call("createBot", bot).await["bot"]["id"].as_str().unwrap().to_owned();
        if name == "first" {
            std::fs::write(host.workspace(&bot).join("first.stuck"), "").unwrap();
        }
        let script = r#"export const meta = { name: "Limit" }
return await agent("Read", { bot:"BOT" });"#;
        let made = host.call("createWorkflow", json!({"title":name,"script":script.replace("BOT",&bot)})).await;
        let run = host.call("startWorkflowRun", json!({"id":made["workflow"]["id"],"requestId":name})).await;
        let id = run["run"]["id"].as_str().unwrap().to_owned();
        if name == "first" {
            common::eventually("the first agent receives its prompt", Duration::from_secs(20), async || {
                host.log(&bot, "first.jsonl").iter().any(|v| v["method"] == "session/prompt")
            })
            .await;
        } else {
            let detail = host.call("workflowRun", json!({"runId":id})).await;
            assert_eq!(detail["run"]["status"], "running");
            assert!(detail["run"]["steps"][0]["startedAt"].is_null());
        }
        runs.push(id);
    }
    host.call("stopWorkflowRun", json!({"runId":runs[0]})).await;
    let done = wait_done(&host, &runs[1]).await;
    assert_eq!(done["run"]["output"], "next answered", "{done}");
}

#[tokio::test]
async fn a_timer_callback_failure_never_marks_a_waiting_script_done() {
    let host = common::host::Host::start().await;
    for (name, callback) in [
        ("Throws", "() => { throw new Error('timer failed') }"),
        ("Rejects", "async () => { await Promise.resolve(); throw new Error('timer failed') }"),
    ] {
        let script = format!(
            "export const meta = {{name:'{name}'}}\nawait new Promise(resolve => setTimeout({callback}, 1)); return 'wrong';"
        );
        let created = host.call("createWorkflow", json!({"title":name,"script":script})).await;
        let run = host.call("startWorkflowRun", json!({"id":created["workflow"]["id"],"requestId":name})).await;
        let result = wait_status(&host, run["run"]["id"].as_str().unwrap(), "failed").await;
        assert_eq!(result["run"]["error"], "Error: timer failed", "{result}");
    }
}

#[tokio::test]
async fn returning_does_not_wait_for_an_unused_timer() {
    let host = common::host::Host::start().await;
    let script = "export const meta = {name:'Early'}\nsetTimeout(() => log('late'), 60000); return 'now';";
    let created = host.call("createWorkflow", json!({"title":"Early","script":script})).await;
    let run = host.call("startWorkflowRun", json!({"id":created["workflow"]["id"],"requestId":"early"})).await;
    assert_eq!(run["run"]["status"], "done", "{run}");
    assert_eq!(run["run"]["output"], "now");
    let db = rusqlite::Connection::open(host.home.join("codync.db")).unwrap();
    assert_eq!(
        db.query_row("SELECT status FROM workflow_timers WHERE run_id=?1", [run["run"]["id"].as_str().unwrap()], |r| r
            .get::<_, String>(0))
            .unwrap(),
        "skipped"
    );
}

#[tokio::test]
async fn deleting_active_and_waiting_solo_steps_frees_the_only_place() {
    if common::python_missing() {
        return;
    }
    let host = common::host::Host::start().await;
    host.call("setWorkflowStepsAtOnce", json!({"stepsAtOnce":1})).await;
    let first = host.fixture_bot("First", "relay_agent.py", "first").await;
    let next = host.fixture_bot("Next", "relay_agent.py", "next").await;
    std::fs::write(host.workspace(&first).join("first.stuck"), "").unwrap();
    let (active, _) = start_solo(&host, &first).await;
    common::eventually("the active step starts", Duration::from_secs(20), async || {
        host.log(&first, "first.jsonl").iter().any(|v| v["method"] == "session/prompt")
    })
    .await;
    let (waiting, _) = start_solo(&host, &next).await;
    host.call("deleteWorkflow", json!({"id":waiting})).await;
    let step = run_step(&host, &next).await;
    host.call("deleteWorkflow", json!({"id":active})).await;
    let done = ended_step(&host, &step["id"]).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(host.log(&next, "next.jsonl").iter().filter(|v| v["method"] == "session/prompt").count(), 1);
}

#[tokio::test]
async fn workflow_model_names_apply_after_restart_without_running_the_script() {
    if common::python_missing() {
        return;
    }
    let mut host = common::host::Host::start().await;
    let starter=host.call("createBot",json!({"name":"Starter","backend":"custom","command":common::fixture_command("relay_agent.py","preview"),"connectors":[],"notify":false})).await;
    let id = &starter["bot"]["id"];
    let table = host.call("workflowModelNames", json!({})).await;
    assert_eq!(table["modelNames"]["opus"]["id"], "claude");
    host.call("setWorkflowModelNames", json!({"modelNames":{"opus":{"id":"custom","model":"test-local"}}})).await;
    host.restart(|_| {}).await;
    let script = r#"export const meta = {name:"Preview"}
await agent("Read", {model:"opus", label:"review"})
await agent("Check", {bot:"missing"})
return await agent("Finish")"#;
    let preview = host.call("previewWorkflowExecution", json!({"starter":id,"script":script})).await;
    let steps = &preview["steps"];
    assert_eq!(steps[0]["source"], "mapping", "{preview}");
    assert_eq!(steps[0]["chain"][0]["model"], "test-local");
    assert!(steps[1]["problem"].is_string());
    assert_eq!(steps[2]["source"], "default");
    assert!(!preview.to_string().contains("relay_agent.py"));
}

#[tokio::test]
async fn a_pasted_agent_needs_a_local_starter_and_keeps_its_prompt_private() {
    if common::python_missing() {
        return;
    }
    let mut host = common::host::Host::start().await;
    let bot=host.call("createBot",json!({"name":"Starter","backend":"custom","command":common::fixture_command("relay_agent.py","single"),"connectors":[],"notify":false})).await;
    let starter = bot["bot"]["id"].as_str().unwrap();
    let script = r#"export const meta = {name:"Independent"}
return await agent("Read this step", {required:true})"#;
    let made = host.call("createWorkflow", json!({"title":"Independent","script":script})).await;
    let id = &made["workflow"]["id"];
    host.call("saveWorkflowScript", json!({"id":id,"baseRevision":made["workflow"]["revision"],"script":script})).await;
    let failure = host.refused("startWorkflowRun", json!({"id":id,"requestId":"before"})).await;
    assert!(failure.contains("starter"), "{failure}");
    let binding = json!({"id":id,"starter":starter,"baseRevision":made["workflow"]["revision"]});
    host.call("setWorkflowStarter", binding).await;
    host.restart(|_| {}).await;
    let run = host.call("startWorkflowRun", json!({"id":id,"requestId":"after"})).await;
    let done = wait_done(&host, run["run"]["id"].as_str().unwrap()).await;
    assert_eq!(done["run"]["output"], "single answered", "{done}");
    let log = host.log(starter, "single.jsonl");
    let prompt = log.iter().find(|e| e["method"] == "session/prompt").expect("a prompt").to_string();
    assert!(prompt.contains("Read this step"), "{prompt}");
    assert!(!prompt.contains("bot_profile") && !prompt.contains("bot_memory"), "{prompt}");
}

#[tokio::test]
async fn removing_the_starter_while_a_one_off_waits_never_picks_another_bot() {
    if common::python_missing() {
        return;
    }
    let mut host = common::host::Host::start().await;
    let bot=host.call("createBot",json!({"name":"Starter","backend":"custom","command":common::fixture_command("relay_agent.py","gone"),"connectors":[],"notify":false})).await;
    let starter = &bot["bot"]["id"];
    let script = r#"export const meta = {name:"Held"}
await approval("Continue?");
const answer = await agent("Read", {label:"review"});
return answer === null ? "unavailable" : "unexpected";"#;
    let made = host.call("createWorkflow", json!({"title":"Held","script":script})).await;
    let id = &made["workflow"]["id"];
    let binding = json!({"id":id,"starter":starter,"baseRevision":made["workflow"]["revision"],"overrides":{"steps":{"review":{"id":"custom"}}}});
    host.call("setWorkflowStarter", binding).await;
    let run = host.call("startWorkflowRun", json!({"id":id,"requestId":"held"})).await;
    let run_id = run["run"]["id"].as_str().unwrap();
    let waiting = wait_status(&host, run_id, "approval").await;
    host.restart(|_| {}).await;
    host.call("deleteBot", json!({"botId":starter})).await;
    host.call("decideWorkflowStep", json!({"stepId":waiting["run"]["steps"][0]["id"],"approved":true})).await;
    let done = wait_done(&host, run_id).await;
    assert_eq!(done["run"]["output"], "unavailable", "{done}");
    assert_eq!(done["run"]["steps"][1]["status"], "failed");
    assert!(done["run"]["steps"][1]["error"].as_str().unwrap().contains("starter"), "{done}");
    let failure = host.refused("startWorkflowRun", json!({"id":id,"requestId":"new"})).await;
    assert!(failure.contains("starter") || failure.contains("Choose a bot"), "{failure}");
}

#[tokio::test]
async fn a_one_off_hands_the_same_folder_and_unfinished_work_to_the_next_agent() {
    if common::python_missing() {
        return;
    }
    let host = common::host::Host::start().await;
    let bot = host
        .call(
            "createBot",
            json!({
                "name":"Starter", "backend":"custom",
                "command":common::fixture_command("relay_agent.py","first"), "connectors":[], "notify":false
            }),
        )
        .await;
    let starter = bot["bot"]["id"].as_str().unwrap();
    let chain = json!([{"backend":"codex","command":common::fixture_command("relay_agent.py","second")}]);
    host.call("updateBot", json!({"id":starter,"fallbacks":chain})).await;
    std::fs::create_dir_all(host.workspace(starter)).unwrap();
    std::fs::write(host.workspace(starter).join("first.limit"), "").unwrap();
    let script = r#"export const meta = {name:"Relay"}
phase("Verify"); return await agent("Finish the changes", {label:"Check changes", required:true})"#;
    let made = host.call("createWorkflow", json!({"title":"Relay","script":script})).await;
    let id = &made["workflow"]["id"];
    host.call("setWorkflowStarter", json!({"id":id,"starter":starter,"baseRevision":made["workflow"]["revision"]}))
        .await;
    let run = host.call("startWorkflowRun", json!({"id":id,"requestId":"relay"})).await;
    let done = wait_done(&host, run["run"]["id"].as_str().unwrap()).await;
    assert_eq!(done["run"]["output"], "second answered", "{done}");
    let step = &done["run"]["steps"][0];
    assert_eq!(step["phase"], "Verify");
    assert_eq!(step["title"], "Check changes");
    let agents = step["agents"].as_array().unwrap();
    assert_eq!(agents.len(), 2, "{step}");
    assert_ne!(agents[0], agents[1]);
    let log = host.log(starter, "second.jsonl");
    let prompt = log.iter().find(|e| e["method"] == "session/prompt").expect("handoff").to_string();
    assert!(prompt.contains("Finish the changes") && prompt.contains("a.txt"), "{prompt}");
}

#[tokio::test]
async fn changing_or_deleting_the_starter_ends_an_active_private_step() {
    if common::python_missing() {
        return;
    }
    let host = common::host::Host::start().await;
    for change in ["computer", "delete", "harnessMcp"] {
        let bot=host.call("createBot",json!({"name":"Starter","backend":"custom","command":common::fixture_command("relay_agent.py","held"),"connectors":[],"notify":false})).await;
        let starter = bot["bot"]["id"].as_str().unwrap();
        std::fs::create_dir_all(host.workspace(starter)).unwrap();
        std::fs::write(host.workspace(starter).join("held.stuck"), "").unwrap();
        let script = r#"export const meta = {name:"Revocation"}
return await agent("Wait here", {required:true})"#;
        let made = host.call("createWorkflow", json!({"title":"Revocation","script":script})).await;
        let id = &made["workflow"]["id"];
        host.call("setWorkflowStarter", json!({"id":id,"starter":starter,"baseRevision":made["workflow"]["revision"]}))
            .await;
        let run = host.call("startWorkflowRun", json!({"id":id,"requestId":format!("held-{change}")})).await;
        let deadline = Instant::now() + Duration::from_secs(10);
        while !host.log(starter, "held.jsonl").iter().any(|e| e["method"] == "session/prompt") {
            assert!(Instant::now() < deadline, "step never reached the worker");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        if change == "delete" {
            host.call("deleteBot", json!({"botId":starter})).await;
        } else {
            let before = bot["bot"][change].as_bool().expect("starter setting");
            host.call("updateBot", json!({"id":starter, change: !before})).await;
        }
        let done = wait_status(&host, run["run"]["id"].as_str().unwrap(), "failed").await;
        assert!(done["run"]["steps"][0]["error"].as_str().unwrap().contains("starter"), "{done}");
        if change == "harnessMcp" {
            let failure = host.refused("startWorkflowRun", json!({"id":id,"requestId":"changed"})).await;
            assert!(failure.contains("starter"), "{failure}");
        }
    }
}

#[tokio::test]
async fn named_steps_keep_their_replies_with_the_run_and_out_of_home() {
    if common::python_missing() {
        return;
    }
    let mut host = common::host::Host::start().await;
    let bot = host
        .call(
            "createBot",
            json!({
                "name":"Reader", "backend":"custom",
                "command":common::fixture_command("relay_agent.py","separate"), "connectors":[], "notify":false
            }),
        )
        .await;
    let owner = bot["bot"]["id"].as_str().unwrap();
    let script = r#"export const meta = {name:"Independent"}
return await agent("Check the file", {bot:"BOT",required:true});"#
        .replace("BOT", owner);
    let made = host.call("createWorkflow", json!({"title":"Independent","script":script})).await;
    let id = &made["workflow"]["id"];
    let started = host.call("startWorkflowRun", json!({"id":id,"requestId":"private"})).await;
    let done = wait_done(&host, started["run"]["id"].as_str().unwrap()).await;
    let agent = done["run"]["steps"].as_array().unwrap().iter().find(|s| s["kind"] == "agent").unwrap();
    assert_eq!(agent["supportsActivity"], true);
    assert_eq!(agent["output"], "separate answered", "{done}");
    let step = &agent["id"];
    host.restart(|_| {}).await;
    let history = host.call("workflowStepEntries", json!({"stepId":step})).await;
    assert!(history["entries"].to_string().contains("separate answered"), "{history}");
    assert!(history["text"].as_str().unwrap().contains("separate answered"));
    assert_eq!(history["before"], Value::Null);
    let seq = history["entries"][0]["seq"].as_i64().unwrap();
    let older = host.call("workflowStepEntries", json!({"stepId":step,"before":seq})).await;
    assert_eq!(older["entries"], json!([]));
    let db =
        rusqlite::Connection::open_with_flags(host.home.join("codync.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let leaked:i64=db.query_row("SELECT count(*) FROM entries WHERE bot_id=?1 AND (data LIKE '%separate answered%' OR data LIKE '%Check the file%')",[owner],|r|r.get(0)).unwrap();
    assert_eq!(leaked, 0);
    assert!(
        !common::steer::entries(&host, owner)
            .await
            .iter()
            .any(|e| e["data"]["stepId"] == *step && e["data"]["notice"] == "workflow")
    );
    host.call("deleteWorkflow", json!({"id":id})).await;
    host.refused("workflowStepEntries", json!({"stepId":step})).await;
    // Simulate a final message racing the asynchronous stop, in this test host only.
    let writer = rusqlite::Connection::open(host.home.join("codync.db")).unwrap();
    let lane = format!("thread-workflow-log-{}", step.as_str().unwrap());
    assert_eq!(writer.execute("INSERT INTO entries(id,bot_id,rev,kind,turn,data,created_at,updated_at) VALUES('late',?1,42,'notice',1,'{}',1,1)",[lane]).unwrap(),0);
    let remaining: i64 = db
        .query_row("SELECT count(*) FROM entries WHERE bot_id GLOB 'thread-workflow-log-*'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(remaining, 0);
}

#[tokio::test]
async fn a_workflow_permission_reaches_the_actor_from_the_visible_chat() {
    if common::python_missing() {
        return;
    }
    let host = common::host::Host::start().await;
    for named in [true, false] {
        let bot = host
            .call(
                "createBot",
                json!({"name":"Reviewer","backend":"custom",
            "command":common::fixture_command("turbo_agent.py","acp"),"connectors":[],"notify":false}),
            )
            .await;
        let id = bot["bot"]["id"].as_str().unwrap();
        let options = if named { json!({"bot":id}) } else { json!({}) };
        let script = format!(
            r#"export const meta = {{name:"Review"}}
return await agent("Check", {options});"#
        );
        let made = host.call("createWorkflow", json!({"title":"Review","script":script})).await;
        let wf = &made["workflow"]["id"];
        if !named {
            host.call("setWorkflowStarter", json!({"id":wf,"starter":id,"baseRevision":made["workflow"]["revision"]}))
                .await;
        }
        let run = host.call("startWorkflowRun", json!({"id":wf,"requestId":id})).await;
        let deadline = Instant::now() + Duration::from_secs(15);
        let card = loop {
            let entries = common::steer::entries(&host, id).await;
            if let Some(card) = entries.iter().find(|e| e["data"]["workflowStepId"].is_string()) {
                break card.clone();
            }
            assert!(Instant::now() < deadline, "no approval for {named}: {entries:?}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        host.call("respondPermission", json!({"entryId":card["id"],"optionId":"allow"})).await;
        let done = wait_done(&host, run["run"]["id"].as_str().unwrap()).await;
        assert!(
            done["run"]["steps"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["id"] == card["data"]["workflowStepId"] && s["output"] == "turbo: False, asked: allow"),
            "{done}"
        );
    }
}

#[tokio::test]
async fn a_completed_workflow_returns_after_restart_through_the_starting_chats_fork_once() {
    if common::python_missing() {
        return;
    }
    let mut host = common::host::Host::start().await;
    let bot = host
        .call(
            "createBot",
            json!({"name":"Origin","backend":"custom",
        "command":common::fixture_command("relay_agent.py","reader"),"connectors":[],"notify":false}),
        )
        .await;
    let home = bot["bot"]["id"].as_str().unwrap();
    let script = r#"export const meta = {name:"Report"}
return args.answer;"#;
    // Only a bot running its own workflow uses a conversation fork.
    host.call("updateBot", json!({"id":home,"mode":"bypassPermissions"})).await;
    let made = host
        .call(
            "workflowCall",
            json!({"botId":home,"name":"save_workflow",
        "arguments":{"title":"Report","script":script}}),
        )
        .await;
    let id = &made["workflow"]["id"];
    let started = host
        .call(
            "startWorkflowRun",
            json!({"id":id,"requestId":"done","home":home,"args":{"answer":"final-only","private":"never-share"}}),
        )
        .await;
    let run = started["run"]["id"].as_str().unwrap();
    let done = wait_done(&host, run).await;
    assert_eq!(done["run"]["output"], "final-only");
    host.restart(|dir| {
        // A client cannot choose a destination. Recreate the instant after
        // a chat-launched run settled but before the next delivery sweep.
        let db = rusqlite::Connection::open(dir.join("codync.db")).unwrap();
        db.execute("INSERT INTO workflow_returns(run_id,home,title) VALUES(?1,?2,'Report')", [run, home]).unwrap();
    })
    .await;
    common::eventually("the side session reads only the result", Duration::from_secs(20), async || {
        host.log(home, "reader.jsonl").iter().any(|line| {
            let prompt = line.to_string();
            prompt.contains("final-only") && !prompt.contains("never-share")
        })
    })
    .await;
    let record = format!("workflow-{run}");
    let count = |host: &common::host::Host| {
        let db = rusqlite::Connection::open_with_flags(
            host.home.join("codync.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        db.query_row("SELECT count(*) FROM records WHERE home=?1 AND id=?2", [home, record.as_str()], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap()
    };
    common::eventually("one record reaches home", Duration::from_secs(20), async || count(&host) == 1).await;
    host.restart(|_| {}).await;
    assert_eq!(count(&host), 1);
}

#[tokio::test]
async fn a_drawable_script_returns_the_named_answer_even_when_another_agent_finishes_last() {
    if common::python_missing() {
        return;
    }
    let host = common::host::Host::start().await;
    let first = host.fixture_bot("First", "relay_agent.py", "first").await;
    let last = host.fixture_bot("Last", "relay_agent.py", "last").await;
    let script = format!(
        r#"export const meta = {{name:"Choose"}}
const answer = await agent("first", {{bot:"{first}",required:true}});
await agent(answer, {{bot:"{last}",required:true}});
return answer;"#
    );
    let made = host.call("createWorkflow", json!({"title":"Choose","script":script})).await;
    let started = host.call("startWorkflowRun", json!({"id":made["workflow"]["id"],"requestId":"choose"})).await;
    let done = wait_done(&host, started["run"]["id"].as_str().unwrap()).await;
    assert_eq!(done["run"]["exec"], "graph", "{done}");
    assert_eq!(done["run"]["output"], "first answered", "{done}");
}

#[tokio::test]
async fn a_workflow_chat_card_and_run_view_decide_the_same_step_after_restart() {
    let mut host = common::host::Host::start().await;
    let home = host.bot("Origin", "echo").await;
    let script = r#"export const meta = {name:"Publish"}
await approval(args.input);
return "finished";"#;
    let made = host.call("createWorkflow", json!({"title":"Publish","script":script})).await;
    let started = host
        .call("startWorkflowRun", json!({"id":made["workflow"]["id"],"requestId":"card","input":"Publish now?"}))
        .await;
    let run = started["run"]["id"].as_str().unwrap();
    let waiting = wait_status(&host, run, "approval").await;
    let step = waiting["run"]["steps"][0]["id"].as_str().unwrap();
    host.restart(|dir| {
        let db = rusqlite::Connection::open(dir.join("codync.db")).unwrap();
        db.execute("INSERT INTO workflow_returns(run_id,home,title) VALUES(?1,?2,'Publish')", [run, &home]).unwrap();
    })
    .await;
    common::eventually("a card in the starting chat", Duration::from_secs(15), async || {
        common::steer::entries(&host, &home).await.iter().any(|e| e["data"]["workflowApproval"] == step)
    })
    .await;
    host.restart(|_| {}).await;
    let entries = common::steer::entries(&host, &home).await;
    let cards: Vec<_> = entries.iter().filter(|e| e["data"]["workflowApproval"] == step).collect();
    assert_eq!(cards.len(), 1);
    let card = cards[0];
    assert_eq!(card["data"]["status"], "pending");
    assert_eq!(card["data"]["detail"], "Publish now?");
    host.call("respondPermission", json!({"entryId":card["id"],"optionId":"allow"})).await;
    host.call("decideWorkflowStep", json!({"stepId":step,"approved":false})).await;
    let done = wait_done(&host, run).await;
    assert_eq!(done["run"]["output"], "finished");
    assert_eq!(common::steer::entry(&host, &home, card["id"].as_str().unwrap()).await["data"]["status"], "answered");
}

#[tokio::test]
async fn an_executors_permission_returns_from_the_originating_chat() {
    route_permission(false).await;
}

#[tokio::test]
async fn an_executors_permission_stays_with_the_executor_after_the_origin_is_deleted() {
    route_permission(true).await;
}

async fn route_permission(delete_origin: bool) {
    if common::python_missing() {
        return;
    }
    let mut host = common::host::Host::start().await;
    let home = host.bot("Origin", "echo").await;
    let bot = host
        .call(
            "createBot",
            json!({"name":"Runner","backend":"custom",
        "command":common::fixture_command("turbo_agent.py","acp"),"connectors":[],"notify":false}),
        )
        .await;
    let actor = bot["bot"]["id"].as_str().expect("executor id");
    let script = r#"export const meta = {name:"Check"}
await approval(args.input);
const answer = await agent("Check", { bot:"BOT" });
return answer;"#
        .replace("BOT", actor);
    let made = host.call("createWorkflow", json!({"title":"Check","script":script})).await;
    let started = host
        .call("startWorkflowRun", json!({"id":made["workflow"]["id"],"requestId":"route","input":"Continue?"}))
        .await;
    let run = started["run"]["id"].as_str().expect("run id");
    let waiting = wait_status(&host, run, "approval").await;
    host.restart(|dir| {
        let db = rusqlite::Connection::open(dir.join("codync.db")).expect("sandbox database");
        db.execute("INSERT INTO workflow_returns(run_id,home,title) VALUES(?1,?2,'Check')", [run, &home])
            .expect("record the origin");
    })
    .await;
    let destination = if delete_origin {
        host.call("deleteBot", json!({"botId":home})).await;
        actor
    } else {
        &home
    };
    host.call("decideWorkflowStep", json!({"stepId":waiting["run"]["steps"][0]["id"],"approved":true})).await;
    let mut card = None;
    common::eventually("the permission reaches the live chat", Duration::from_secs(15), async || {
        card = common::steer::entries(&host, destination)
            .await
            .into_iter()
            .find(|e| e["kind"] == "permission" && e["data"]["workflowStepId"].is_string());
        card.is_some()
    })
    .await;
    let card = card.expect("pending permission in the live chat");
    if !delete_origin {
        assert_eq!(card["data"]["workflowActor"], actor);
        assert!(!common::steer::entries(&host, actor).await.iter().any(|e| e["kind"] == "permission"));
    }
    host.call("respondPermission", json!({"entryId":card["id"],"optionId":"allow"})).await;
    let done = wait_done(&host, run).await;
    assert_eq!(done["run"]["output"], "turbo: False, asked: allow");
}

#[tokio::test]
async fn reported_tokens_survive_restart_and_prevent_another_agent_at_the_limit() {
    if common::python_missing() {
        return;
    }
    let mut host = common::host::Host::start().await;
    let bot = host.fixture_bot("Meter", "instructions_agent.py", "standard").await;
    let script = r#"export const meta = {name:"Meter"}
await agent("WROTE 5m",{bot:"BOT",required:true});
await approval(String(budget.spent()));
try { await agent("Must not run",{bot:"BOT"}); }
catch (error) { return [budget.total,budget.spent(),budget.remaining()].join("/"); }
return "unexpected";"#;
    let created = host.call("createWorkflow", json!({"title":"Meter","script":script.replace("BOT",&bot)})).await;
    let run =
        host.call("startWorkflowRun", json!({"id":created["workflow"]["id"],"requestId":"meter","budget":908})).await;
    let id = run["run"]["id"].as_str().unwrap();
    let waiting = wait_status(&host, id, "approval").await;
    let approval = waiting["run"]["steps"].as_array().unwrap().iter().find(|s| s["status"] == "approval").unwrap();
    assert_eq!(approval["input"], "908");
    host.restart(|_| {}).await;
    host.call("decideWorkflowStep", json!({"stepId":approval["id"],"approved":true})).await;
    let done = wait_done(&host, id).await;
    assert_eq!(done["run"]["output"], "908/908/0", "{done}");
    assert_eq!(done["run"]["steps"].as_array().unwrap().len(), 2);
    assert_eq!(done["run"]["budget"], json!({"total":908,"spent":908,"incomplete":false}));
}

#[tokio::test]
async fn missing_usage_is_visible_and_context_occupancy_never_spends_tokens() {
    if common::python_missing() {
        return;
    }
    let host = common::host::Host::start().await;
    let bot = host.fixture_bot("Unmetered", "instructions_agent.py", "standard").await;
    let script = r#"export const meta = {name:"Unmetered"}
await agent("USAGE 10000",{bot:"BOT",required:true});
return budget.total === null && budget.remaining() === Infinity ? String(budget.spent()) : "unexpected";"#;
    let created = host.call("createWorkflow", json!({"title":"Unmetered","script":script.replace("BOT",&bot)})).await;
    let run = host.call("startWorkflowRun", json!({"id":created["workflow"]["id"],"requestId":"unmetered"})).await;
    let done = wait_done(&host, run["run"]["id"].as_str().unwrap()).await;
    assert_eq!(done["run"]["output"], "0", "{done}");
    assert_eq!(done["run"]["budget"], json!({"total":null,"spent":0,"incomplete":true}));
}

#[tokio::test]
async fn previewing_script_branches_does_not_save_or_run_them() {
    let host = common::host::Host::start().await;
    let script = r#"export const meta = { name: "Review" }
const step = async (label) => { await agent("Check", {label:label}) }
await step("Plan")
if (args.input) {
    await approval("Ship " + args.input)
    await step("Ship")
} else {
    await step("Keep")
}
return "done""#;
    let created = host.call("createWorkflow", json!({"title":"Review","script":script})).await;
    let id = &created["workflow"]["id"];
    let detail = host.call("workflow", json!({"id":id})).await;
    let workflow = &detail["workflow"];
    assert_eq!(workflow["script"], script);
    assert_eq!(workflow["revision"], 1);
    assert_eq!(workflow["graph"]["nodes"].as_array().unwrap().len(), 1);
    let preview = &workflow["preview"];
    let nodes = preview["nodes"].as_array().expect("preview nodes");
    assert_eq!(nodes.len(), 7);
    assert_eq!(nodes[1]["fields"]["label"], "Plan");
    assert_eq!(nodes[3]["fields"]["sourceLine"], 5);
    assert_eq!(nodes[3]["fields"]["label"], "Ship …");
    let edges = preview["edges"].as_array().unwrap();
    for (side, index) in [("yes", 3), ("no", 5)] {
        assert!(
            edges.iter().any(|e| e["from"] == nodes[2]["id"] && e["branch"] == side && e["to"] == nodes[index]["id"]),
            "{edges:?}"
        );
    }
    assert_eq!(edges.iter().filter(|e| e["to"] == nodes[6]["id"]).count(), 2);
    assert_eq!(host.call("workflowRuns", json!({"id":id,"limit":1})).await["runs"], json!([]));
}

#[tokio::test]
async fn a_changed_agent_definition_needs_fresh_approval_before_a_prompt() {
    if common::python_missing() {
        return;
    }
    let host = common::host::Host::start().await;
    let bot=host.call("createBot",json!({"name":"Starter","backend":"custom","command":common::fixture_command("relay_agent.py","profile"),"connectors":[],"notify":false})).await;
    let starter = bot["bot"]["id"].as_str().unwrap();
    let repo = host.home.join("profile-project");
    let dir = repo.join(".claude/agents");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("checker.md");
    let definition = "---\nname: checker\ndescription: Check changes\n---\nCheck for broken links.";
    std::fs::write(&path, definition).unwrap();
    host.call("updateBot", json!({"id":starter,"projects":[repo]})).await;
    let script =
        "export const meta = {name:'Profile'}\nreturn await agent('Read the docs',{agentType:'checker',required:true})";
    let made = host.call("createWorkflow", json!({"title":"Profile","script":script})).await;
    let id = &made["workflow"]["id"];
    let binding = json!({"id":id,"starter":starter,"baseRevision":made["workflow"]["revision"]});
    host.call("setWorkflowStarter", binding.clone()).await;
    std::fs::write(&path, definition.replace("broken links", "missing chapters")).unwrap();
    let failure = host.refused("startWorkflowRun", json!({"id":id,"requestId":"before"})).await;
    assert!(failure.contains("review changed"), "{failure}");
    host.call("setWorkflowStarter", binding).await;
    let run = host.call("startWorkflowRun", json!({"id":id,"requestId":"after"})).await;
    let done = wait_done(&host, run["run"]["id"].as_str().unwrap()).await;
    assert_eq!(done["run"]["output"], "profile answered", "{done}");
    let log = host.log(starter, "profile.jsonl");
    let prompt = log.iter().find(|e| e["method"] == "session/prompt").unwrap().to_string();
    assert!(prompt.contains("Check for missing chapters.") && prompt.contains("Read the docs"), "{prompt}");
}

#[tokio::test]
async fn approving_a_project_file_runs_in_place_and_removing_it_leaves_the_checkout_alone() {
    if common::python_missing() {
        return;
    }
    let mut host = common::host::Host::start().await;
    let starter = host.fixture_bot("Project", "instructions_agent.py", "standard").await;
    let repo = std::env::temp_dir().join(format!("codync-source-{}", uuid::Uuid::new_v4()));
    let dir = repo.join(".claude/workflows");
    std::fs::create_dir_all(&dir).unwrap();
    let root = dunce::canonicalize(&repo).unwrap();
    let path = dir.join("sample.js");
    let original = "export const meta = {name:'Sample'}\nreturn args.value";
    std::fs::write(&path, original).unwrap();
    host.call("updateBot", json!({"id":starter,"projects":[root]})).await;
    let list = host.call("workflowProjectFiles", json!({})).await;
    assert_eq!(list["files"][0]["file"], "sample.js", "{list}");
    assert_eq!(list["files"][0]["path"], json!(dunce::canonicalize(&path).unwrap()));
    assert_eq!(list["reviewFiles"], list["files"]);
    let mut file = json!({"root":root,"file":"sample.js"});
    let preview = host.call("previewProjectWorkflow", file.clone()).await;
    file["digest"] = preview["digest"].clone();
    let made = host.call("approveProjectWorkflow", file).await;
    let id = &made["id"];
    host.restart(|_| {}).await;
    let info = host.call("workflow", json!({"id":id})).await;
    assert_eq!(info["workflow"]["location"]["readOnly"], true, "{info}");
    assert_eq!(info["workflow"]["location"]["file"], list["files"][0]["path"]);
    let registered = host.call("workflowProjectFiles", json!({})).await;
    assert_eq!(registered["reviewFiles"], json!([{"workflowId":id,"file":info["workflow"]["location"]["file"]}]));
    let run = host.call("startWorkflowRun", json!({"id":id,"requestId":"first","args":{"value":"expected"}})).await;
    let done = wait_done(&host, run["run"]["id"].as_str().unwrap()).await;
    assert_eq!(done["run"]["output"], "expected", "{done}");
    let changed = original.replace("args.value", "'updated'");
    std::fs::write(&path, &changed).unwrap();
    host.refused("startWorkflowRun", json!({"id":id,"requestId":"second"})).await;
    host.call("deleteWorkflow", json!({"id":id})).await;
    assert_eq!(std::fs::read_to_string(path).unwrap(), changed);
    std::fs::remove_dir_all(repo).unwrap();
}

#[tokio::test]
async fn a_nested_call_uses_approved_bytes_and_a_private_argument_scope() {
    if common::python_missing() {
        return;
    }
    let host = common::host::Host::start().await;
    let starter = host.fixture_bot("Nested", "instructions_agent.py", "standard").await;
    let child = "export const meta = {name:'Child'}\nreturn args.value + 1";
    let made = host.call("createWorkflow", json!({"title":"Child","script":child})).await;
    let child_id = &made["workflow"]["id"];
    let parent = "export const meta = {name:'Parent'}\nconst value=await workflow('Child',{value:args.start});return value+args.start";
    let outer = host.call("createWorkflow", json!({"title":"Parent","script":parent})).await;
    let id = &outer["workflow"]["id"];
    let binding = json!({"id":id,"starter":starter,"baseRevision":outer["workflow"]["revision"]});
    host.call("setWorkflowStarter", binding.clone()).await;
    let run = host.call("startWorkflowRun", json!({"id":id,"requestId":"one","args":{"start":4}})).await;
    let done = wait_done(&host, run["run"]["id"].as_str().unwrap()).await;
    assert_eq!(done["run"]["output"], "9", "{done}");
    let file = host.home.join("workflows").join(format!("{}.js", child_id.as_str().unwrap()));
    let old = std::fs::read_to_string(&file).unwrap();
    assert_eq!(host.call("previewWorkflowFile", json!({"id":child_id})).await["changed"], false);
    std::fs::write(&file, old.replace("value + 1", "value + 2")).unwrap();
    host.refused("startWorkflowRun", json!({"id":id,"requestId":"two"})).await;
    let preview = host.call("previewWorkflowFile", json!({"id":child_id})).await;
    assert_eq!(preview["changed"], true);
    host.call(
        "approveWorkflowFile",
        json!({"id":child_id,"baseRevision":preview["revision"],"digest":preview["digest"]}),
    )
    .await;
    let reason = host.refused("startWorkflowRun", json!({"id":id,"requestId":"three"})).await;
    assert!(reason.contains("nested"), "{reason}");
    host.call("setWorkflowStarter", binding).await;
    let run = host.call("startWorkflowRun", json!({"id":id,"requestId":"four","args":{"start":4}})).await;
    let done = wait_done(&host, run["run"]["id"].as_str().unwrap()).await;
    assert_eq!(done["run"]["output"], "10", "{done}");
}

#[tokio::test]
async fn a_reviewed_run_pins_the_plan_and_only_remembers_an_explicit_grant() {
    if common::python_missing() {
        return;
    }
    let mut host = common::host::Host::start().await;
    let bot = host.call("createBot",json!({"name":"Review","backend":"custom","command":common::fixture_command("relay_agent.py","review"),"connectors":[],"notify":false})).await;
    let script = r#"export const meta = {name:"Check"}
return await agent(args.input, {label:"Read", required:true})"#;
    let made = host.call("createWorkflow", json!({"title":"Check","script":script})).await;
    let id = &made["workflow"]["id"];
    let mut body = json!({"id":id,"starter":bot["bot"]["id"],"baseRevision":made["workflow"]["revision"],"args":{"input":"help"},"requestId":"once","remember":false});
    let preview = host.call("previewWorkflowRun", body.clone()).await;
    assert_eq!(preview["steps"][0]["label"], "Read");
    assert!(!preview.to_string().contains("relay_agent.py"));
    assert!(host.refused("startReviewedWorkflowRun", body.clone()).await.contains("edited"));
    body["digest"] = preview["digest"].clone();
    let mut missing_choice = body.clone();
    missing_choice.as_object_mut().unwrap().remove("remember");
    assert!(host.refused("startReviewedWorkflowRun", missing_choice).await.contains("remember"));
    let history = host.call("workflowRuns", json!({"id":id})).await;
    assert_eq!(history["runs"], json!([]));
    host.call("setWorkflowModelNames", json!({"modelNames":{"opus":{"id":"custom"}}})).await;
    assert!(host.refused("startReviewedWorkflowRun", body.clone()).await.contains("edited"));
    body["digest"] = host.call("previewWorkflowRun", body.clone()).await["digest"].clone();
    let run = host.call("startReviewedWorkflowRun", body.clone()).await;
    let done = wait_done(&host, run["run"]["id"].as_str().unwrap()).await;
    assert_eq!(done["run"]["output"], "review answered");
    assert!(host.refused("startWorkflowRun", json!({"id":id,"requestId":"unapproved"})).await.contains("starter"));
    body["remember"] = json!(true);
    body["requestId"] = json!("always");
    let run = host.call("startReviewedWorkflowRun", body).await;
    wait_done(&host, run["run"]["id"].as_str().unwrap()).await;
    let legacy = |home: &std::path::Path| {
        let db = rusqlite::Connection::open(home.join("codync.db")).unwrap();
        let key = format!("workflow.starter.{}", id.as_str().unwrap());
        assert_eq!(db.execute("UPDATE kv SET v=json_remove(v,'$.mapping') WHERE k=?1", [key]).unwrap(), 1);
    };
    host.restart(legacy).await;
    let run = host.call("startWorkflowRun", json!({"id":id,"requestId":"next","input":"again"})).await;
    wait_done(&host, run["run"]["id"].as_str().unwrap()).await;
    // Even an edit before the first post-upgrade run must invalidate the grant.
    host.restart(legacy).await;
    host.call("setWorkflowModelNames", json!({"modelNames":{}})).await;
    assert!(host.refused("startWorkflowRun", json!({"id":id,"requestId":"changed"})).await.contains("review"));
}

#[tokio::test]
async fn retrying_an_isolated_failure_uses_a_new_checkout_and_leaves_the_old_attempt_alone() {
    if common::python_missing() {
        return;
    }
    let host = common::host::Host::start().await;
    let repo = host.home.join("project");
    std::fs::create_dir(&repo).unwrap();
    let refusal = repo.join("isolated.refusal");
    std::fs::write(&refusal, "").unwrap();
    if !common::git::git_repo(&repo) {
        return;
    }
    let starter = host.fixture_bot("Isolated", "relay_agent.py", "isolated").await;
    host.call("updateBot", json!({"id":starter,"projects":[repo]})).await;
    let script =
        "export const meta = {name:'Separate'}\nreturn await agent('check', { isolation:'worktree',required:true });";
    let made = host.call("createWorkflow", json!({"title":"Separate","script":script})).await;
    let id = &made["workflow"]["id"];
    host.call("setWorkflowStarter", json!({"id":id,"starter":starter,"baseRevision":made["workflow"]["revision"]}))
        .await;
    let started = host.call("startWorkflowRun", json!({"id":id,"requestId":"first"})).await;
    let run = started["run"]["id"].as_str().unwrap();
    let failed = wait_status(&host, run, "failed").await;
    let step = &failed["run"]["steps"][0];
    assert_eq!(step["canRetry"], true, "{failed}");
    assert_eq!(step["error"], "The agent declined to continue.");
    std::fs::remove_file(refusal).unwrap();
    assert!(
        common::git::git_in(&repo)
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qam", "allow the next attempt"])
            .status()
            .unwrap()
            .success()
    );
    host.call("retryWorkflowStep", json!({"stepId":step["id"]})).await;
    let done = wait_status(&host, run, "done").await;
    let steps = done["run"]["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0]["id"], step["id"]);
    assert_eq!(steps[0]["status"], "failed");
    assert_ne!(steps[0]["canRetry"], true);
    assert_eq!(steps[1]["status"], "done");
    assert_ne!(steps[1]["id"], step["id"]);
}
