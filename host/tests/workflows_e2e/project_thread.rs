//! A bot and an unrelated task call the same workflow via MCP and resume separately.
use common::host::Host;
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};

const WAIT: Duration = Duration::from_secs(30);

async fn answers(root: &Path, count: usize) -> Vec<Value> {
    let log = root.join("calls.jsonl");
    common::eventually("the MCP server answered", WAIT, async || {
        fs::read_to_string(&log).is_ok_and(|s| s.lines().count() == count)
    })
    .await;
    fs::read_to_string(log)
        .expect("read the fixture’s MCP replies")
        .lines()
        .map(|s| serde_json::from_str(s).expect("parse an MCP reply"))
        .collect()
}

fn reply(call: &Value) -> Value {
    serde_json::from_str(call["content"][0]["text"].as_str().expect("the MCP reply contains text"))
        .expect("parse the workflow response")
}

fn request(root: &Path, id: &Value, key: &str) {
    let steps = json!([
        {"when":"Try the linked workflow","calls":[
            ["workflows","list_workflows",{}],
            ["workflows","read_workflow",{"id":id}],
            ["workflows","save_workflow",{"id":id,"baseRevision":2,"script":"export const meta = {name:'Other'}\nreturn 0;"}],
            ["workflows","run_workflow",{"id":id,"args":{"input":json!({"ship":false,"key":key}).to_string()}}]
        ],"say":"Waiting on that run"},
        {"when":format!("{key}-OK"),"say":"Continued in the original chat"}
    ]);
    fs::write(root.join("script.json"), steps.to_string()).expect("write the caller’s fixture");
}

async fn approve_step(host: &Host, root: &Path, id: &Value) -> String {
    let calls = answers(root, 4).await;
    let listed = reply(&calls[0]);
    let entry = &listed["workflows"][0];
    assert_eq!(entry["id"], *id, "{listed}");
    assert_eq!(entry["runOnly"], true);
    for field in ["lastRun", "running", "script", "location", "graph", "ownerBotId"] {
        assert!(entry.get(field).is_none(), "{entry}");
    }
    assert_eq!(calls[1]["isError"], true);
    assert_eq!(calls[2]["isError"], true);
    assert_ne!(calls[3]["isError"], true, "{}", calls[3]);
    let receipt = reply(&calls[3]);
    let run = &receipt["run"];
    assert!(run.get("graph").is_none());
    assert_eq!(run["revision"], 2);
    assert_eq!(run["workflowId"], *id);
    let run = run["id"].as_str().expect("receipt includes a run ID").to_owned();
    let waiting = super::wait_status(host, &run, "approval").await;
    let approval = &waiting["run"]["steps"][0];
    host.call("decideWorkflowStep", json!({"stepId":approval["id"],"approved":true})).await;
    run
}

fn returned(root: &Path, run: &str, result: &str) -> bool {
    let seen = fs::read_to_string(root.join("prompts.jsonl")).expect("read the caller’s prompts");
    seen.lines().filter(|l| l.contains(run) && l.contains(result) && l.contains("stepResults")).count() == 1
}

#[tokio::test]
async fn project_thread_runs_the_same_linked_script_as_an_independent_bot_and_resumes() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let owner = host.able_bot("Developer").await;
    let project = std::env::temp_dir().join(format!("codync-project-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&project).unwrap();
    let project = dunce::canonicalize(project).unwrap();
    let agent = host.workspace(&owner);
    host.call("updateBot", json!({"id":owner,"projects":[project],"mode":"bypassPermissions"})).await;
    let script = r#"export const meta = {name:"Check"}
const input = JSON.parse(args.input);
if (input.ship !== false) throw Error("would publish");
await approval("Complete the test?");
const answer = await agent("Check the test directory", {bot:"BOT",required:true,label:"Check"});
return input.key + "-" + answer;"#
        .replace("BOT", &owner);
    let saved = host
        .call(
            "workflowCall",
            json!({"botId":owner,"name":"save_workflow","arguments":{"title":"Check","script":script}}),
        )
        .await;
    let id = &saved["workflow"]["id"];
    host.call("moveWorkflowFile", json!({"id":id,"baseRevision":1,"project":project})).await;
    fs::write(
        agent.join("script.json"),
        json!([
            {"when":"Check the test directory","say":"OK"},
            {"when":"Check the test directory","hold":true,"say":"OK"}
        ])
        .to_string(),
    )
    .unwrap();

    let bot = host.able_bot("Independent").await;
    host.call("updateBot", json!({"id":bot,"mode":"bypassPermissions"})).await;
    let workspace = host.workspace(&bot);
    request(&workspace, id, "BOT");
    host.reply(&bot, "Try the linked workflow").await;
    let first = approve_step(&host, &workspace, id).await;
    let done = super::wait_done(&host, &first).await;
    assert_eq!(done["run"]["output"], "BOT-OK");
    common::eventually("the independent bot resumes", WAIT, async || workspace.join("script-1.used").exists()).await;
    assert!(returned(&workspace, &first, "BOT-OK"));
    println!("caller={bot} workflow={id} run={first} status=done output=BOT-OK resumed=true");

    let parent = host.able_bot("Unrelated").await;
    let root = host.workspace(&parent).join("other-project");
    fs::create_dir(&root).unwrap();
    host.call("updateBot", json!({"id":parent,"projects":[root],"mode":"bypassPermissions"})).await;
    fs::copy(host.workspace(&parent).join("modes.json"), root.join("modes.json")).unwrap();
    request(&root, id, "THREAD");
    fs::write(host.workspace(&parent).join("script.json"),json!([
        {"when":"Reserve the test task","calls":[["chat","add_task",{"title":"Check project","brief":"Try the linked workflow","folder":root,"place":"here"}]],"say":"Reserved"}
    ]).to_string()).unwrap();
    host.reply(&parent, "Reserve the test task").await;
    let snap = host.snapshot().await;
    let task = &common::bot(&snap, &parent)["work"][0]["id"];
    assert!(task.is_string());
    let run = approve_step(&host, &root, id).await;
    host.task(&parent, "the caller ended its turn while the agent is held", |t| {
        t["id"] == *task && t["awaiting"] == "bot" && t["seat"] == false
    })
    .await;
    common::eventually("the agent started", WAIT, async || agent.join("script-1.used").exists()).await;
    fs::write(agent.join("release"), "").unwrap();
    let done = super::wait_done(&host, &run).await;
    assert_eq!(done["run"]["output"], "THREAD-OK", "{done}");
    host.task(&parent, "the original task continued", |t| {
        t["id"] == *task && t["status"] == "done" && t.to_string().contains("Continued in the original chat")
    })
    .await;
    assert!(returned(&root, &run, "THREAD-OK"));
    assert!(!fs::read_to_string(root.join("prompts.jsonl")).unwrap().contains(&first));
    assert!(!fs::read_to_string(workspace.join("prompts.jsonl")).unwrap().contains(&run));
    common::remove_dir(&project);
    let snap = host.snapshot().await;
    let row = common::bot(&snap, &parent)["work"].as_array().unwrap().iter().find(|t| t["id"] == *task).unwrap();
    assert_eq!(done["run"]["steps"].as_array().unwrap().len(), 2);
    assert_eq!(host.call("workflowRuns", json!({"id":id})).await["runs"].as_array().unwrap().len(), 2);
    println!(
        "caller={} task={task} workflow={id} run={run} yielded=bot status={} output={} continued={}",
        row["thread"], done["run"]["status"], done["run"]["output"], row["status"]
    );
}

#[tokio::test]
async fn project_thread_runs_a_human_local_script_only_after_normal_tool_permission() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let owner = host.able_bot("Caller").await;
    host.call("updateBot", json!({"id":owner,"mode":"default"})).await;
    let created = host
        .call(
            "createWorkflow",
            json!({"title":"Local","script":"export const meta = {name:'Local'}\nreturn 'LOCAL-OK';"}),
        )
        .await;
    let id = &created["workflow"]["id"];
    let root = host.workspace(&owner).join("project");
    fs::create_dir(&root).unwrap();
    fs::copy(host.workspace(&owner).join("modes.json"), root.join("modes.json")).unwrap();
    let run = json!(["workflows","run_workflow",{"id":id}]);
    fs::write(
        root.join("script.json"),
        json!([
            {"when":"Try local","calls":[["workflows","list_workflows",{}],run,run],"say":"Done"},
            {"when":"LOCAL-OK","say":"Received local result"}
        ])
        .to_string(),
    )
    .unwrap();
    let started =
        host.call("startThread", json!({"botId":owner,"text":"Try local","setup":{"cwd":root,"place":"here"}})).await;
    for choice in ["deny", "allow"] {
        let mut found = None;
        common::eventually("the task asks permission", WAIT, async || {
            found = common::steer::entries(&host, &owner)
                .await
                .into_iter()
                .find(|entry| entry["kind"] == "permission" && entry["data"]["status"] == "pending");
            found.is_some()
        })
        .await;
        assert_eq!(host.call("workflowRuns", json!({"id":id})).await["runs"], json!([]));
        host.call("respondPermission", json!({"entryId":found.unwrap()["id"],"optionId":choice})).await;
    }
    let calls = answers(&root, 3).await;
    assert_eq!(reply(&calls[0])["workflows"][0]["id"], *id);
    assert_eq!(calls[1]["isError"], true);
    let receipt = reply(&calls[2]);
    let run = receipt["run"]["id"].as_str().unwrap();
    assert_eq!(super::wait_done(&host, run).await["run"]["output"], "LOCAL-OK");
    host.task(&owner, "the thread received its result", |t| {
        t["id"] == started["taskId"] && t["status"] == "done" && t.to_string().contains("Received local result")
    })
    .await;
    assert_eq!(host.call("workflowRuns", json!({"id":id})).await["runs"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn deleting_a_workflow_returns_the_stopped_run_to_the_waiting_thread_once() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let parent = host.able_bot("Caller").await;
    host.call("updateBot", json!({"id":parent,"mode":"bypassPermissions"})).await;
    let created = host
        .call(
            "createWorkflow",
            json!({"title":"Waiting",
        "script":"export const meta = {name:'Waiting'}\nawait approval('Continue?'); return 'unused';"}),
        )
        .await;
    let id = &created["workflow"]["id"];
    let root = host.workspace(&parent).join("project");
    fs::create_dir(&root).unwrap();
    fs::copy(host.workspace(&parent).join("modes.json"), root.join("modes.json")).unwrap();
    fs::write(
        root.join("script.json"),
        json!([
            {"when":"Try waiting","calls":[["workflows","run_workflow",{"id":id}]],"say":"Waiting for a result"},
            {"when":"stopped","say":"The workflow was cancelled"}
        ])
        .to_string(),
    )
    .unwrap();
    let started = host
        .call("startThread", json!({"botId":parent,"text":"Try waiting","setup":{"cwd":root,"place":"here"}}))
        .await;
    let calls = answers(&root, 1).await;
    let receipt = reply(&calls[0]);
    let run = receipt["run"]["id"].as_str().unwrap();
    super::wait_status(&host, run, "approval").await;
    host.task(&parent, "the thread yielded while the workflow was waiting", |t| {
        t["id"] == started["taskId"] && t["awaiting"] == "bot" && t["seat"] == false
    })
    .await;
    host.call("deleteWorkflow", json!({"id":id})).await;
    common::eventually("the thread got the stopped result once", WAIT, async || returned(&root, run, "stopped")).await;
    host.task(&parent, "the original task finished", |t| {
        t["id"] == started["taskId"] && t["status"] == "done" && t.to_string().contains("The workflow was cancelled")
    })
    .await;
}
