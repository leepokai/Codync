//! A bot's projects as folders its agent may work in besides the bot's own (#803): it gets their files, and a project's
//! agent settings (`AGENTS.md`, skills) only while the user has the bot use them.

use common::host::Host;
use serde_json::{Value, json};
use std::path::PathBuf;

/// The answers about the default project's agent settings a bot goes through: none yet, off, on, and off again.
const ANSWERS: [Option<bool>; 4] = [None, Some(false), Some(true), Some(false)];

fn project(host: &Host, name: &str) -> PathBuf {
    let folder = host.home.join(name);
    std::fs::create_dir(&folder).expect("a project folder");
    folder
}

/// Gives `answer` about the default project's agent settings, then has `bot` start a session with it.
async fn session_with(host: &Host, bot: &str, answer: Option<bool>) {
    if let Some(on) = answer {
        host.call("setProjectSettings", json!({"botId": bot, "on": on})).await;
    }
    host.call("newSession", json!({"botId": bot})).await;
    host.reply(bot, "hello").await;
}

fn paths(folders: &Value) -> Vec<PathBuf> {
    folders.as_array().into_iter().flatten().map(|f| f.as_str().expect("a path").into()).collect()
}

/// The folders besides its own `bot`'s newest session was given.
fn given(host: &Host, bot: &str) -> Vec<PathBuf> {
    paths(&host.requests(bot, "session/new").last().expect("a session")["params"]["additionalDirectories"])
}

/// Issue #803: a bot is told to read its projects' files by path, so an agent that holds to its workspace
/// (Antigravity) gets them beside the memory folders, or it refuses every read outside the bot's own folder.
#[tokio::test]
async fn a_bots_projects_are_folders_its_agent_may_work_in() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Reader", "memory_files_agent.py", "").await;
    // A project moved away after it was added.
    let (project, gone) = (project(&host, "project"), project(&host, "gone"));
    host.call("updateBot", json!({"id": bot, "projects": [project, gone]})).await;
    std::fs::remove_dir(&gone).unwrap();

    host.reply(&bot, "hello").await;
    let folders = given(&host, &bot);
    for folder in [project, host.memory_folder(Some(&bot))] {
        assert!(folders.contains(&folder), "{folder:?} in {folders:?}");
    }
    assert!(!folders.contains(&gone), "a project that isn't a folder is left out: {folders:?}");
}

/// An agent that takes agent config from every folder it works in is given a project that has some only while the user
/// has its settings on. So with every folder below that config in its repository, the memory folders among them.
#[tokio::test]
async fn an_agent_that_takes_a_folders_settings_gets_it_while_they_are_on() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Reader", "memory_files_agent.py", "").await;
    let (configured, plain) = (project(&host, "configured"), project(&host, "plain"));
    std::fs::write(configured.join("AGENTS.md"), "Use tabs.").unwrap();
    host.call("updateBot", json!({"id": bot, "projects": [configured, plain]})).await;
    for answer in ANSWERS {
        session_with(&host, &bot, answer).await;
        let folders = given(&host, &bot);
        assert_eq!(folders.contains(&configured), answer == Some(true), "{answer:?}: {folders:?}");
        assert!(folders.contains(&plain), "a project without any: {folders:?}");
    }

    std::fs::create_dir(host.home.join(".git")).unwrap();
    std::fs::write(host.home.join("AGENTS.md"), "Use spaces.").unwrap();
    session_with(&host, &bot, Some(false)).await;
    assert_eq!(given(&host, &bot), [] as [PathBuf; 0]);
    session_with(&host, &bot, Some(true)).await;
    assert_eq!(given(&host, &bot), [configured]);
}

/// Claude Code is given every project whatever the answer, for its files alone: the launch names it in the session's
/// permissions, and the project's skills are in the bot's own folder only while its settings are on.
#[cfg(unix)]
#[tokio::test]
async fn claude_code_gets_a_projects_files_and_its_skills_while_they_are_on() {
    let host = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let claude = host.join("tests/fixtures/fake_claude.py");
    let turn = host.join("crates/agent/src/native/fixtures/claude-2.1.337-background-heard.jsonl");
    let host = Host::start_with(&[
        ("FAKE_CLAUDE_LINES", turn.as_os_str()),
        ("FAKE_CLAUDE_LAUNCHES", "launches.jsonl".as_ref()),
    ])
    .await;
    let command = format!("'{}' agent-native claude '{}'", env!("CARGO_BIN_EXE_codync-host"), claude.display());
    let bot = json!({"name": "Claude", "backend": "claude", "command": command, "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("an id").to_owned();
    let project = project(&host, "project");
    std::fs::create_dir_all(project.join(".claude/skills/review")).unwrap();
    std::fs::write(project.join(".claude/skills/review/SKILL.md"), "Review it.").unwrap();
    host.call("updateBot", json!({"id": bot, "projects": [project]})).await;
    let skill = host.workspace(&bot).join(".claude/skills/review/SKILL.md");
    for answer in ANSWERS {
        let before = host.log(&bot, "launches.jsonl").len();
        session_with(&host, &bot, answer).await;
        let launches = host.log(&bot, "launches.jsonl");
        assert!(launches.len() > before, "{answer:?}: started again");
        let args: Vec<&str> = launches.last().unwrap().as_array().unwrap().iter().filter_map(Value::as_str).collect();
        let settings = args.iter().position(|a| *a == "--settings").expect("settings");
        let settings: Value = serde_json::from_str(args[settings + 1]).expect("JSON");
        let folders = paths(&settings["permissions"]["additionalDirectories"]);
        assert_eq!(folders, [host.memory_folder(Some(&bot)), host.memory_folder(None), project.clone()], "{answer:?}");
        assert!(!args.contains(&"--add-dir"), "{answer:?}: {args:?}");
        assert_eq!(skill.exists(), answer == Some(true), "{answer:?}");
    }
}

/// Trust changes outside Codync must replace a warm Pi session before it can use a stale server.
#[tokio::test]
async fn pi_restarts_on_trust_changes_and_keeps_project_servers_out_of_acp() {
    let home = std::env::temp_dir().join(format!("codync-pi-e2e-{}", uuid::Uuid::new_v4()));
    let login = home.join("pi-login");
    let host = Host::start_in(home, &[("PI_CODING_AGENT_DIR", login.as_os_str())]).await;
    let project = project(&host, "project");
    std::fs::create_dir_all(project.join(".pi")).unwrap();
    std::fs::write(project.join("AGENTS.md"), "Project instructions").unwrap();
    std::fs::write(project.join(".pi/mcp.json"), r#"{"mcpServers":{"projectdb":{"command":"fixture"}}}"#).unwrap();
    let command = common::fixture_command("memory_files_agent.py", "");
    let created = host
        .call(
            "createBot",
            json!({
                "name":"Pi", "backend":"pi", "command":command, "projects":[project], "connectors":[], "notify":false
            }),
        )
        .await;
    let id = created["bot"]["id"].as_str().unwrap();
    host.call("setProjectSettings", json!({"botId":id,"on":true})).await;
    std::fs::create_dir_all(&login).unwrap();
    let real = dunce::canonicalize(&project).unwrap();
    for (trusted, launches) in [(false, 1), (true, 2), (true, 2), (false, 3)] {
        std::fs::write(login.join("trust.json"), json!({real.to_string_lossy():trusted}).to_string()).unwrap();
        host.reply(id, "hello").await;
        assert_eq!(host.requests(id, "initialize").len(), launches);
        assert!(host.workspace(id).join("AGENTS.md").exists());
        assert!(!host.workspace(id).join(".pi/mcp.json").exists());
        let sessions = host.requests(id, "session/new");
        assert!(!sessions.last().unwrap()["params"]["mcpServers"].to_string().contains("projectdb"));
    }
    host.call("setProjectSettings", json!({"botId":id,"on":false})).await;
    assert!(!host.workspace(id).join("AGENTS.md").exists());
}
