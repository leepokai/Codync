//! A real task calls the workflow MCP server, ends its turn, and acts on the result.
use common::{
    git::{git_in, git_repo},
    host::Host,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

const WAIT: Duration = Duration::from_secs(30);

async fn card(host: &Host, owner: &str) -> Value {
    let mut found = None;
    common::eventually("the task asks permission", WAIT, async || {
        found = common::steer::entries(host, owner)
            .await
            .into_iter()
            .find(|entry| entry["kind"] == "permission" && entry["data"]["status"] == "pending");
        found.is_some()
    })
    .await;
    found.unwrap()
}

struct Project {
    root: PathBuf,
    dir: PathBuf,
    host: Host,
    owner: String,
    id: Value,
}

impl Drop for Project {
    fn drop(&mut self) {
        common::remove_dir(&self.root);
    }
}

async fn project(script: &str) -> Option<Project> {
    if common::python_missing() {
        return None;
    }
    let root = std::env::temp_dir().join(format!("codync-project-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    let root = dunce::canonicalize(root).unwrap();
    if !git_repo(&root) {
        common::remove_dir(&root);
        return None;
    }
    let dir = root.join(".claude/worktrees/test");
    assert!(git_in(&root).args(["worktree", "add", "-q", "-b", "feat/test"]).arg(&dir).status().unwrap().success());
    // Git reports physical paths, even when the system temporary directory is a symlink.
    let home = dunce::canonicalize(std::env::temp_dir()).unwrap().join(format!("codync-home-{}", uuid::Uuid::new_v4()));
    let host = Host::start_in(home, &[]).await;
    let owner = host.able_bot("Developer").await;
    host.call("updateBot", json!({"id":owner,"projects":[root],"mode":"bypassPermissions"})).await;
    let script = script.replace("BOT", &owner);
    let saved = host
        .call(
            "workflowCall",
            json!({"botId":owner,"name":"save_workflow","arguments":{"title":"Check","script":script}}),
        )
        .await;
    let id = saved["workflow"]["id"].clone();
    host.call("moveWorkflowFile", json!({"id":id,"baseRevision":1,"project":root})).await;
    fs::copy(host.workspace(&owner).join("modes.json"), root.join("modes.json")).unwrap();
    Some(Project { root, dir, host, owner, id })
}

async fn answers(root: &Path, count: usize) -> Vec<Value> {
    let log = root.join("calls.jsonl");
    common::eventually("the MCP server answered", WAIT, async || {
        fs::read_to_string(&log).is_ok_and(|s| s.lines().count() == count)
    })
    .await;
    fs::read_to_string(log).unwrap().lines().map(|s| serde_json::from_str(s).unwrap()).collect()
}

fn reply(call: &Value) -> Value {
    serde_json::from_str(call["content"][0]["text"].as_str().unwrap()).unwrap()
}

#[tokio::test]
async fn project_thread_runs_its_parents_linked_script_and_resumes_with_the_result() {
    let script = r#"export const meta = {name:"Check"}
const input = JSON.parse(args.input);
if (input.ship !== false) throw Error("would publish");
await approval("Complete the test?");
const answer = await agent("Check the test directory", {bot:"BOT",required:true,label:"Check"});
return "FINISHED-" + answer;"#;
    let Some(test) = project(script).await else { return };
    let Project { host, root, dir, owner, id } = &test;
    let args = json!({"input":json!({"dir":dir,"ship":false}).to_string()});
    let steps = json!([
        {"when":"Try the linked workflow","calls":[
            ["workflows","list_workflows",{}],
            ["workflows","save_workflow",{"id":id,"baseRevision":2,"script":"export const meta = {name: 'Other'}\nreturn 0;"}],
            ["workflows","run_workflow",{"id":id,"args":args}]
        ],"say":"Waiting on that run"},
        {"when":"FINISHED-OK","say":"Continued in the original task"}
    ]);
    fs::write(root.join("script.json"), steps.to_string()).unwrap();
    fs::write(
        host.workspace(owner).join("script.json"),
        json!([
            {"when":"Reserve the test task","calls":[["chat","add_task",{"title":"Check project","brief":"Try the linked workflow","folder":root,"place":"here"}]],"say":"Reserved"},
            {"when":"Check the test directory","hold":true,"say":"OK"}
        ]).to_string(),
    )
    .unwrap();
    host.reply(owner, "Reserve the test task").await;
    let snap = host.snapshot().await;
    let task = &common::bot(&snap, owner)["work"][0]["id"];
    assert!(task.is_string());
    let permission = card(host, owner).await;
    assert!(permission.to_string().contains("feat/test"), "{permission}");
    assert_eq!(host.call("workflowRuns", json!({"id":id})).await["runs"], json!([]));
    host.call("respondPermission", json!({"entryId":permission["id"],"optionId":"allow"})).await;
    let calls = answers(root, 3).await;
    assert_eq!(reply(&calls[0])["workflows"][0]["id"], *id);
    assert_eq!(reply(&calls[0])["workflows"][0]["runOnly"], true);
    assert_eq!(calls[1]["isError"], true);
    assert!(reply(&calls[2])["run"].get("graph").is_none());
    assert_eq!(reply(&calls[2])["run"]["revision"], 2);
    let run = reply(&calls[2])["run"]["id"].as_str().unwrap().to_owned();
    let waiting = super::wait_status(host, &run, "approval").await;
    let approval = &waiting["run"]["steps"][0];
    host.call("decideWorkflowStep", json!({"stepId":approval["id"],"approved":true})).await;
    host.task(owner, "the caller ended its turn while the agent is held", |t| {
        t["id"] == *task && t["awaiting"] == "bot" && t["seat"] == false
    })
    .await;
    common::eventually("the agent started", WAIT, async || host.workspace(owner).join("script-1.used").exists()).await;
    fs::write(host.workspace(owner).join("release"), "").unwrap();
    let done = super::wait_done(host, &run).await;
    assert_eq!(done["run"]["output"], "FINISHED-OK", "{done}");
    host.task(owner, "the original task continued", |t| {
        t["id"] == *task && t["status"] == "done" && t.to_string().contains("Continued in the original task")
    })
    .await;
    let seen = fs::read_to_string(root.join("prompts.jsonl")).unwrap();
    assert_eq!(seen.lines().filter(|l| l.contains(&run) && l.contains("FINISHED-OK")).count(), 1);
    let snap = host.snapshot().await;
    let row = common::bot(&snap, owner)["work"].as_array().unwrap().iter().find(|t| t["id"] == *task).unwrap();
    assert_eq!(done["run"]["steps"].as_array().unwrap().len(), 2);
    println!(
        "caller={} task={task} workflow={id} run={run} yielded=bot status={} output={} continued={}",
        row["thread"], done["run"]["status"], done["run"]["output"], row["status"]
    );
}

#[tokio::test]
async fn project_thread_runs_nothing_across_projects_or_after_a_denial_or_revocation() {
    let Some(test) = project("export const meta = {name:'Local'}\nreturn 1;").await else { return };
    let Project { host, root, dir, owner, id } = &test;
    check_managed_scope(&test).await;
    let elsewhere = root.join("another");
    fs::create_dir(&elsewhere).unwrap();
    assert!(git_repo(&elsewhere));
    let other = host.able_bot("Unrelated").await;
    host.call("updateBot", json!({"id":other,"projects":[root]})).await;
    host.call("updateBot", json!({"id":owner,"projects":[root,elsewhere]})).await;
    let run = |path: &Path| json!(["workflows","run_workflow",{"id":id,"args":{"input":json!({"dir":path,"ship":false}).to_string()}}]);
    let probe = |label: &str| json!({"when":label,"calls":[["workflows","list_workflows",{}],run(dir)],"say":"Done"});
    let steps = json!([probe("Other owner"),{"when":"Same project","calls":[
        ["workflows","read_workflow",{"id":id}],
        run(root), run(&elsewhere), run(dir), run(dir), run(dir)
    ],"say":"Rejected"}]);
    fs::write(root.join("script.json"), steps.to_string()).unwrap();
    fs::write(elsewhere.join("script.json"), json!([probe("Other project")]).to_string()).unwrap();
    fs::copy(root.join("modes.json"), elsewhere.join("modes.json")).unwrap();
    for (bot, cwd, label) in
        [(&other, root, "Other owner"), (owner, &elsewhere, "Other project"), (owner, root, "Same project")]
    {
        let started =
            host.call("startThread", json!({"botId":bot,"text":label,"setup":{"cwd":cwd,"place":"here"}})).await;
        if label == "Same project" {
            let deny = card(host, owner).await;
            assert!(deny.to_string().contains("feat/test"));
            host.call("respondPermission", json!({"entryId":deny["id"],"optionId":"deny"})).await;
            let stale = card(host, owner).await;
            assert!(
                git_in(dir)
                    .args([
                        "-c",
                        "user.name=t",
                        "-c",
                        "user.email=t@t",
                        "commit",
                        "-q",
                        "--allow-empty",
                        "-m",
                        "changed"
                    ])
                    .status()
                    .unwrap()
                    .success()
            );
            host.call("respondPermission", json!({"entryId":stale["id"],"optionId":"allow"})).await;
            let revoked = card(host, owner).await;
            host.call("updateBot", json!({"id":owner,"projects":[elsewhere]})).await;
            host.call("respondPermission", json!({"entryId":revoked["id"],"optionId":"allow"})).await;
        }
        host.task(bot, "the probe completed", |t| t["id"] == started["taskId"] && t["status"] == "done").await;
        let calls = answers(cwd, if label == "Same project" { 8 } else { 2 }).await;
        assert_eq!(reply(&calls[0])["workflows"], json!([]));
        for call in &calls[1..] {
            assert_eq!(call["isError"], true, "{call}");
        }
        if label == "Same project" {
            assert!(calls[6].to_string().contains("worktree changed"), "{}", calls[6]);
            assert!(calls[7].to_string().contains("no linked script"), "{}", calls[7]);
        }
        assert_eq!(host.call("workflowRuns", json!({"id":id})).await["runs"], json!([]));
    }
}

async fn check_managed_scope(test: &Project) {
    let Project { host, root, dir, owner, id } = test;
    let start = host
        .call("startThread", json!({"botId":owner,"text":"BLOCK until ready","setup":{"cwd":root,"place":"worktree"}}))
        .await;
    let task = &start["taskId"];
    host.task(owner, "Codync made its checkout", |row| row["id"] == *task && row["worktree"].is_object()).await;
    let snap = host.snapshot().await;
    let row = common::bot(&snap, owner)["work"].as_array().unwrap().iter().find(|t| t["id"] == *task).unwrap();
    let outer = PathBuf::from(row["worktree"]["path"].as_str().unwrap());
    common::eventually("the thread started", WAIT, async || outer.join("prompts.jsonl").exists()).await;
    let nested = outer.join(".claude/worktrees/nested");
    assert!(
        git_in(&outer).args(["worktree", "add", "-q", "-b", "feat/nested"]).arg(&nested).status().unwrap().success()
    );
    let run = |path: &Path| json!(["workflows","run_workflow",{"id":id,"args":{"input":json!({"dir":path,"ship":false}).to_string()}}]);
    let steps = json!([{"when":"Check nested","calls":[run(dir),run(&nested)],"say":"Checked"}]);
    fs::write(outer.join("script.json"), steps.to_string()).unwrap();
    host.call("send", json!({"botId":owner,"taskId":task,"text":"Check nested"})).await;
    fs::write(outer.join("release"), "").unwrap();
    common::eventually("the nested request reached the tool", WAIT, async || {
        let log = fs::read_to_string(outer.join("calls.jsonl")).unwrap_or_default();
        assert!(log.lines().count() < 2, "unexpected refusal: {log}");
        !log.is_empty()
    })
    .await;
    let ask = card(host, owner).await;
    assert!(ask.to_string().contains("feat/nested"), "{ask}");
    host.call("respondPermission", json!({"entryId":ask["id"],"optionId":"deny"})).await;
    let calls = answers(&outer, 2).await;
    assert!(calls[0].to_string().contains("expected a worktree in this task"), "{}", calls[0]);
    assert_eq!(calls[1]["isError"], true);
    host.task(owner, "managed thread ended", |row| row["id"] == *task && row["status"] == "done").await;
}
