//! A bot's fallback chain through a real host and two fixture agents: the bot's own agent runs out of usage
//! mid-turn, the fallback carries the same turn on with what it did, the bot goes back on request with a catch-up (a
//! recap when its session is gone), a new session carries nothing over, and a chain that's used up says so.

use common::host::Host;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn agent(name: &str) -> String {
    common::fixture_command("relay_agent.py", name)
}

/// The newest entry of `bot`'s chat that `found` picks, within 30 s.
async fn wait_for(host: &Host, bot: &str, what: &str, found: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let history = host.call("history", json!({"botId": bot})).await;
        if let Some(e) = history["entries"].as_array().expect("entries is a list").iter().rev().find(|e| found(e)) {
            return e.clone();
        }
        assert!(Instant::now() < deadline, "no {what}: {history}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The last prompt `agent` got in `bot`'s workspace.
fn last_prompt(host: &Host, bot: &str, agent: &str) -> String {
    let log = host.log(bot, &format!("{agent}.jsonl"));
    let prompt = log.iter().rfind(|r| r["method"] == "session/prompt").expect("the agent got a prompt");
    prompt["params"]["prompt"][0]["text"].as_str().expect("text is a string").to_owned()
}

async fn bot_value(host: &Host, bot: &str) -> Value {
    let snapshot = host.snapshot().await;
    snapshot["bots"]
        .as_array()
        .expect("bots is a list")
        .iter()
        .find(|b| b["id"] == bot)
        .cloned()
        .expect("the bot is in the snapshot")
}

#[tokio::test]
async fn the_next_agent_carries_the_turn_on_and_the_bot_goes_back() {
    let host = Host::start().await;
    let bot =
        json!({"name": "Relay", "backend": "custom", "command": agent("primary"), "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let fallbacks = json!([{"backend": "codex", "command": agent("standin")}]);
    let saved = host.call("updateBot", json!({"id": bot, "fallbacks": fallbacks})).await["bot"].clone();
    assert_eq!(saved["selfFallbacks"], true, "a bot may set its own fallbacks unless the user says no");
    let folder = host.home.join("bots").join(&bot).join("workspace");
    std::fs::write(folder.join("primary.limit"), "").unwrap();

    host.reply(&bot, "Fix the login tests").await;
    let reply = wait_for(&host, &bot, "reply", |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(reply["data"]["text"], "standin answered");
    let line = wait_for(&host, &bot, "switch line", |e| e["data"]["agentSwitch"].is_object()).await;
    let switch = &line["data"]["agentSwitch"];
    assert_eq!((switch["from"].as_str(), switch["to"].as_str()), (Some("custom"), Some("codex")));
    assert_eq!(switch["reason"], "usageLimit");
    assert_eq!(line["data"]["text"], "Custom command reached its usage limit (resets in 1 hour). Codex carried on.");
    assert!(switch["carried"].as_str().is_some_and(|c| c.contains("partway through this turn")), "{switch}");
    let prompt = last_prompt(&host, &bot, "standin");
    assert!(prompt.contains("Custom command reached its usage limit partway through this turn"), "{prompt}");
    assert!(prompt.contains("Files changed:\n- a.txt (created)"), "{prompt}");
    assert!(prompt.contains("Commands run:\n- npm test (failed)"), "{prompt}");
    assert!(prompt.contains("Last progress note:\n- \"Edited a.txt\""), "{prompt}");
    assert!(prompt.contains("Fix the login tests"), "{prompt}");

    let on = bot_value(&host, &bot).await;
    assert_eq!(on["agentStep"]["agent"], "codex");
    assert_eq!(on["resting"][0]["agent"], "custom");
    assert_eq!(on["resting"][0]["reason"], "usageLimit");

    // Still resting: the next message goes straight to the fallback, which resumes its own session.
    std::fs::write(folder.join("standin.work"), "").unwrap();
    host.reply(&bot, "And the signup tests").await;
    std::fs::remove_file(folder.join("standin.work")).unwrap();
    let standin = host.log(&bot, "standin.jsonl");
    assert_eq!(standin.iter().filter(|r| r["method"] == "session/new").count(), 1);

    std::fs::remove_file(folder.join("primary.limit")).unwrap();
    host.call("switchBack", json!({"botId": bot})).await;
    wait_for(&host, &bot, "back line", |e| e["data"]["text"] == "Back on Custom command.").await;
    assert!(bot_value(&host, &bot).await["agentStep"].is_null());
    host.reply(&bot, "Thanks").await;
    let last = last_prompt(&host, &bot, "primary");
    assert!(last.contains("<catch_up>") && last.contains("\"standin answered\""), "{last}");
    assert!(last.contains("And the signup tests"), "{last}");
    assert!(last.find("</catch_up>") < last.find("Thanks"), "the catch-up comes before the message: {last}");
    // What the fallback changed meanwhile is named; what this agent did itself before it left is not news to it.
    assert!(last.contains("Files changed, newest first:\n- standin.txt (modified)\n</ledger>"), "{last}");
    assert!(!last.contains("a.txt (created)") && !last.contains("npm test"), "{last}");
    let primary = host.log(&bot, "primary.jsonl");
    assert!(primary.iter().any(|r| r["method"] == "session/resume"), "it resumes the session it had");

    // Both out of usage: the turn fails, and says how each agent is.
    std::fs::write(folder.join("primary.limit"), "").unwrap();
    std::fs::write(folder.join("standin.limit"), "").unwrap();
    host.call("send", json!({"botId": bot, "text": "Once more", "clientNonce": "n-last"})).await;
    let failed = wait_for(&host, &bot, "failure", |e| e["data"]["style"] == "error").await;
    let text = failed["data"]["text"].as_str().unwrap();
    assert!(
        text.contains("No agent in this bot's list could answer:\nCustom command: Usage limit (resets in "),
        "{text}"
    );
    assert!(text.contains("\nCodex: Usage limit (resets in 1 hour)"), "{text}");
}

/// #783: the chat says the next agent carried on only once it started; a start that fails says so instead.
#[tokio::test]
async fn a_next_agent_that_cant_start_is_not_said_to_carry_on() {
    let host = Host::start().await;
    let bot =
        json!({"name": "Relay", "backend": "custom", "command": agent("primary"), "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    // The fallback's script isn't there yet.
    let script = host.home.join("standin.py");
    let standin = format!("{} standin", common::python_agent(&script));
    host.call("updateBot", json!({"id": bot, "fallbacks": [{"backend": "codex", "command": standin}]})).await;
    std::fs::write(host.workspace(&bot).join("primary.limit"), "").unwrap();

    host.call("send", json!({"botId": bot, "text": "Fix the login tests"})).await;
    let failed = wait_for(&host, &bot, "failure", |e| e["data"]["style"] == "error").await;
    let text = failed["data"]["text"].as_str().expect("text is a string");
    assert!(text.starts_with("Couldn't start the agent"), "{text}");
    let switches = |history: &Value| -> Vec<Value> {
        let entries = history["entries"].as_array().expect("entries is a list");
        entries.iter().filter(|e| e["data"]["agentSwitch"].is_object()).map(|e| e["data"]["text"].clone()).collect()
    };
    let history = host.call("history", json!({"botId": bot})).await;
    assert_eq!(switches(&history), [] as [Value; 0], "no agent carried on: {history}");

    // It can start now: the next message says the move once, when the fallback answers it.
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/relay_agent.py");
    std::fs::copy(fixture, &script).unwrap();
    host.reply(&bot, "Fix the login tests").await;
    let reply = wait_for(&host, &bot, "reply", |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(reply["data"]["text"], "standin answered");
    let history = host.call("history", json!({"botId": bot})).await;
    let line = "Custom command reached its usage limit (resets in 1 hour). Codex carried on.";
    assert_eq!(switches(&history), vec![json!(line)], "{history}");
}

/// #783: a fallback that can't start passes the turn on, and the one line names the agent the turn first left.
#[tokio::test]
async fn a_move_past_an_agent_that_cant_start_is_told_once_from_the_first_agent() {
    let host = Host::start().await;
    let bot =
        json!({"name": "Relay", "backend": "custom", "command": agent("primary"), "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let missing = format!("{} middle", common::python_agent(&host.home.join("middle.py")));
    let fallbacks =
        json!([{"backend": "gemini", "command": missing}, {"backend": "codex", "command": agent("standin")}]);
    host.call("updateBot", json!({"id": bot, "fallbacks": fallbacks})).await;
    std::fs::write(host.workspace(&bot).join("primary.limit"), "").unwrap();

    host.reply(&bot, "Fix the login tests").await;
    let reply = wait_for(&host, &bot, "reply", |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(reply["data"]["text"], "standin answered");
    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().expect("entries is a list");
    let lines: Vec<_> = entries.iter().filter(|e| e["data"]["agentSwitch"].is_object()).collect();
    assert_eq!(lines.len(), 1, "{history}");
    assert_eq!(
        lines[0]["data"]["text"],
        "Custom command reached its usage limit (resets in 1 hour). Codex carried on."
    );
    assert_eq!(lines[0]["data"]["agentSwitch"]["from"], "custom");
}

/// #785: a fallback whose registry build couldn't be installed ended the turn, with the agents after it never asked.
#[tokio::test]
async fn a_fallback_that_cant_be_installed_passes_the_turn_on() {
    let home = std::env::temp_dir().join(format!("codync-memory-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&home).expect("the host's folder");
    // Its download is refused unread, as it isn't HTTPS.
    let build = json!({"archive": "http://127.0.0.1:9/broken.tar.gz", "cmd": "broken"});
    let platforms =
        ["darwin-aarch64", "darwin-x86_64", "linux-aarch64", "linux-x86_64", "windows-aarch64", "windows-x86_64"];
    let binary: serde_json::Map<_, _> = platforms.map(|p| (p.to_owned(), build.clone())).into_iter().collect();
    let broken =
        json!({"id": "broken-agent", "name": "Broken", "version": "1.0.0", "distribution": {"binary": binary}});
    std::fs::write(home.join("registry.json"), json!({"agents": [broken]}).to_string()).expect("the saved registry");
    // The registry can't be downloaded, so the saved one stays.
    let host = Host::start_in(home, &[("HTTPS_PROXY", "http://127.0.0.1:9".as_ref())]).await;
    let bot =
        json!({"name": "Relay", "backend": "custom", "command": agent("primary"), "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let fallbacks = json!([{"backend": "broken-agent"}, {"backend": "codex", "command": agent("standin")}]);
    host.call("updateBot", json!({"id": bot, "fallbacks": fallbacks})).await;
    std::fs::write(host.workspace(&bot).join("primary.limit"), "").expect("the primary is out of usage");

    host.reply(&bot, "Fix the login tests").await;
    let reply = wait_for(&host, &bot, "reply", |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(reply["data"]["text"], "standin answered");
    let resting = bot_value(&host, &bot).await["resting"].clone();
    let broken = resting.as_array().expect("resting is a list").iter().find(|r| r["agent"] == "broken-agent");
    assert_eq!(broken.map(|r| &r["reason"]), Some(&json!("notStarting")), "{resting}");
}

/// A bot that skips an agent another bot found out of usage says so, though that rest ends while the next agent starts.
#[tokio::test]
async fn a_move_past_a_resting_agent_keeps_its_reason_while_the_next_one_starts() {
    let host = Host::start().await;
    // The fallback starts once `go` exists, as a slow one would.
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/relay_agent.py");
    let (script, starting, go) = (host.home.join("slow.py"), host.home.join("starting"), host.home.join("go"));
    let slow = format!(
        "import os, runpy, time\nopen({starting:?}, 'w').close()\nwhile not os.path.exists({go:?}):\n    time.sleep(0.02)\nrunpy.run_path({fixture:?}, run_name='__main__')\n"
    );
    std::fs::write(&script, slow).expect("write the test file");
    let standin = format!("{} standin", common::python_agent(&script));
    let mut bots = Vec::new();
    for name in ["First", "Second"] {
        let bot = json!({"name": name, "backend": "custom", "command": agent("primary"), "connectors": [],
            "notify": false, "fallbacks": [{"backend": "codex", "command": standin}]});
        bots.push(host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned());
    }
    let (first, second) = (&bots[0], &bots[1]);
    std::fs::write(&go, "").expect("write the test file");
    std::fs::write(host.workspace(first).join("primary.limit"), "").expect("write the test file");
    host.reply(first, "Fix the login tests").await;
    std::fs::remove_file(&go).expect("remove the test file");
    std::fs::remove_file(&starting).expect("remove the test file");

    host.call("send", json!({"botId": second, "text": "Fix the signup tests"})).await;
    let deadline = Instant::now() + Duration::from_secs(30);
    while !starting.exists() {
        assert!(Instant::now() < deadline, "the fallback never started");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    host.call("switchBack", json!({"botId": first})).await;
    wait_for(&host, first, "back line", |e| e["data"]["text"] == "Back on Custom command.").await;
    assert_eq!(bot_value(&host, second).await["resting"], json!([]), "the login's rest is over");
    std::fs::write(&go, "").expect("write the test file");

    let line = wait_for(&host, second, "switch line", |e| e["data"]["agentSwitch"].is_object()).await;
    assert_eq!(line["data"]["text"], "Custom command reached its usage limit (resets in 1 hour). Codex carried on.");
    let switch = &line["data"]["agentSwitch"];
    assert_eq!(switch["reason"], "usageLimit");
    assert!(switch["resetsAt"].is_number(), "{switch}");
}

/// #783: a move that never reached a started agent, whose next turn comes back round to the agent it left, says
/// nothing: the bot is where it was.
#[tokio::test]
async fn a_move_that_comes_back_round_to_the_agent_it_left_says_nothing() {
    let host = Host::start().await;
    let missing = format!("{} standin", common::python_agent(&host.home.join("standin.py")));
    let bot = json!({
        "name": "Relay", "backend": "custom", "command": agent("primary"), "model": "missing", "connectors": [],
        "notify": false, "fallbacks": [{"backend": "codex", "command": missing}],
    });
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    host.call("send", json!({"botId": bot, "text": "Hello"})).await;
    wait_for(&host, &bot, "failure", |e| e["data"]["style"] == "error").await;

    // The bot's own agent has its model now: the next message goes back to it.
    host.call("updateBot", json!({"id": bot, "model": null})).await;
    host.reply(&bot, "Now").await;
    let reply = wait_for(&host, &bot, "reply", |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(reply["data"]["text"], "primary answered");
    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().expect("entries is a list");
    assert!(!entries.iter().any(|e| e["data"]["agentSwitch"].is_object()), "no agent carried on: {history}");
}

#[tokio::test]
async fn a_vibe_budget_error_hands_the_turn_to_the_next_agent() {
    for error in [
        json!({"code": -31001, "message": "You're out of Vibe allowance.", "data": {"reason": "usage_limit"}}),
        json!({"code": -32603, "message": "Vibe budget exhausted."}),
    ] {
        let host = Host::start().await;
        let bot =
            json!({"name": "Relay", "backend": "vibe", "command": agent("vibe"), "connectors": [], "notify": false});
        let bot = host.call("createBot", bot).await["bot"]["id"].as_str().unwrap().to_owned();
        host.call("updateBot", json!({"id": bot, "fallbacks": [{"backend": "codex", "command": agent("standin")}]}))
            .await;
        std::fs::write(host.workspace(&bot).join("vibe.error.json"), error.to_string()).unwrap();

        let request = "Finish the login tests";
        host.call("send", json!({"botId": bot, "text": request})).await;
        let reply = wait_for(&host, &bot, "finished turn", |e| {
            e["data"]["style"] == "error" || (e["kind"] == "agent" && e["data"]["final"] == true)
        })
        .await;
        assert_eq!(reply["data"]["text"], "standin answered", "{reply}");
        let notice = wait_for(&host, &bot, "switch line", |e| e["data"]["agentSwitch"].is_object()).await;
        let switch = &notice["data"]["agentSwitch"];
        assert_eq!(switch["from"], "vibe");
        assert_eq!(switch["to"], "codex");
        assert_eq!(switch["reason"], "usageLimit");
        assert!(last_prompt(&host, &bot, "standin").contains(request));
    }
}

#[tokio::test]
async fn a_fallback_without_the_bots_mode_doesnt_take_the_turn() {
    let host = Host::start().await;
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mode_agent.py");
    let bot = json!({"name": "Moded", "backend": "custom", "command": common::python_agent(&script),
        "connectors": [], "notify": false, "mode": "read-only"});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    host.call("updateBot", json!({"id": bot, "fallbacks": [{"backend": "codex", "command": agent("standin")}]})).await;
    let folder = host.home.join("bots").join(&bot).join("workspace");
    std::fs::write(folder.join("limit"), "").unwrap();

    host.call("send", json!({"botId": bot, "text": "Fix the login tests"})).await;
    let failed = wait_for(&host, &bot, "failure", |e| e["data"]["style"] == "error").await;
    let text = failed["data"]["text"].as_str().unwrap();
    assert!(text.contains("Codex doesn't have read-only, the mode this bot works in"), "{text}");
    let standin = host.log(&bot, "standin.jsonl");
    assert!(!standin.iter().any(|r| r["method"] == "session/prompt"), "the fallback never works in its own mode");
}

fn moded(args: &str) -> String {
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/named_mode_agent.py");
    format!("{} {args}", common::python_agent(&script))
}

/// A bot in `mode` on agent `primary` (`named_mode_agent.py` args) with `fallbacks`, the files in `blocked` made in
/// its folder, after its first message.
async fn moded_bot(host: &Host, mode: &str, primary: &str, fallbacks: Value, blocked: &[&str]) -> String {
    let bot = json!({"name": "Moded", "backend": "custom", "command": moded(primary), "connectors": [],
        "notify": false, "mode": mode});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    host.call("updateBot", json!({"id": bot, "fallbacks": fallbacks})).await;
    let folder = host.home.join("bots").join(&bot).join("workspace");
    for file in blocked {
        std::fs::write(folder.join(file), "").expect("write the test file");
    }
    host.call("send", json!({"botId": bot, "text": "Fix the login tests"})).await;
    bot
}

fn prompted(host: &Host, bot: &str, agent: &str) -> bool {
    host.log(bot, &format!("{agent}.jsonl")).iter().any(|r| r["method"] == "session/prompt")
}

#[tokio::test]
async fn a_step_without_the_bots_mode_lets_the_next_one_answer() {
    let host = Host::start().await;
    let fallbacks = json!([{"backend": "codex", "command": agent("standin")},
        {"backend": "gemini", "command": moded("third read-only agent")}]);
    let bot = moded_bot(&host, "read-only", "primary read-only agent", fallbacks, &["primary.limit"]).await;
    wait_for(&host, &bot, "the third agent's answer", |e| e["data"]["text"] == "third mode read-only").await;
    assert!(!prompted(&host, &bot, "standin"));
}

#[tokio::test]
async fn a_step_without_the_bots_mode_runs_in_its_freest_one_no_freer() {
    let host = Host::start().await;
    let fallbacks = json!([{"backend": "codex", "command": moded("standin agent read-only agent-full-access")}]);
    let bot = moded_bot(&host, "plan", "primary plan agent", fallbacks, &["primary.limit"]).await;
    wait_for(&host, &bot, "the stand-in's answer", |e| e["data"]["text"] == "standin mode read-only").await;
    let notice = wait_for(&host, &bot, "a notice", |e| {
        e["data"]["text"].as_str().is_some_and(|t| t.contains("doesn't have plan") && t.contains("as read-only"))
    })
    .await;
    assert_eq!(notice["data"]["style"], "info", "{notice}");
}

/// A bot on its own agent that lacks its mode keeps the user's pick unless the stand-in is as free: the stored mode
/// becomes the one in effect, so clients list it, but never a lower one (switching back would lose the pick).
#[tokio::test]
async fn a_stand_in_as_free_as_the_bots_mode_is_stored_and_a_lower_one_is_not() {
    let host = Host::start().await;
    let same = moded_bot(&host, "bypassPermissions", "own read-only agent-full-access", json!([]), &[]).await;
    wait_for(&host, &same, "the stand-in's answer", |e| e["data"]["text"] == "own mode agent-full-access").await;
    assert_eq!(bot_value(&host, &same).await["mode"], "agent-full-access");

    let lower = moded_bot(&host, "acceptEdits", "own read-only default", json!([]), &[]).await;
    wait_for(&host, &lower, "the stand-in's answer", |e| e["data"]["text"] == "own mode default").await;
    assert_eq!(bot_value(&host, &lower).await["mode"], "acceptEdits", "the pick stays");
}

/// A thread on an agent without its bot's mode runs in the stand-in but never stores it: its mode is its bot's, which
/// every host start gives back, so a stored stand-in was "put right" at each start (`approvals_sync_failed` `stale`).
#[tokio::test]
async fn a_threads_stand_in_mode_is_not_stored_on_it() {
    let host = Host::start().await;
    let bot = json!({"name": "Moded", "backend": "custom", "command": moded("own read-only agent-full-access"),
        "connectors": [], "notify": false, "mode": "bypassPermissions"});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let folder = host.home.join("project");
    std::fs::create_dir_all(&folder).expect("create the test folder");
    let started =
        host.call("startThread", json!({"botId": bot, "text": "Fix the login tests", "setup": {"cwd": folder}}));
    let task = started.await["taskId"].clone();
    let deadline = Instant::now() + Duration::from_secs(30);
    let thread = loop {
        let work = bot_value(&host, &bot).await["work"].clone();
        let thread = work.as_array().expect("a list").iter().find(|t| t["id"] == task).map(|t| t["thread"].clone());
        if let Some(thread) = thread.filter(Value::is_string) {
            let entries = host.call("threadEntries", json!({"botId": bot, "threadId": thread})).await;
            let ran = entries["entries"].as_array().expect("a list").iter();
            if ran.clone().any(|e| e["data"]["text"] == "own mode agent-full-access") {
                break thread.as_str().expect("a string").to_owned();
            }
        }
        assert!(Instant::now() < deadline, "the thread never ran: {work}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let db = rusqlite::Connection::open(host.home.join("codync.db")).expect("open the host's database");
    let mode: Option<String> =
        db.query_row("SELECT json_extract(config, '$.mode') FROM bots WHERE id = ?1", [&thread], |r| r.get(0)).unwrap();
    assert_eq!(mode.as_deref(), Some("bypassPermissions"), "the thread keeps its bot's mode");
}

#[tokio::test]
async fn a_step_with_only_freer_modes_moves_on_to_the_next() {
    let host = Host::start().await;
    let fallbacks = json!([{"backend": "codex", "command": moded("standin build agent")},
        {"backend": "gemini", "command": moded("third agent plan")}]);
    let bot = moded_bot(&host, "plan", "primary plan agent", fallbacks, &["primary.limit"]).await;
    wait_for(&host, &bot, "the third agent's answer", |e| e["data"]["text"] == "third mode plan").await;
    assert!(!prompted(&host, &bot, "standin"), "the fallback never works more freely than the bot");
}

#[tokio::test]
async fn a_step_that_refuses_the_switch_moves_on_to_the_next() {
    let host = Host::start().await;
    let fallbacks = json!([{"backend": "codex", "command": moded("standin agent read-only")},
        {"backend": "gemini", "command": moded("third agent plan")}]);
    let bot = moded_bot(&host, "plan", "primary plan agent", fallbacks, &["primary.limit", "standin.stuck"]).await;
    wait_for(&host, &bot, "the third agent's answer", |e| e["data"]["text"] == "third mode plan").await;
    assert!(!prompted(&host, &bot, "standin"));
    let history = host.call("history", json!({"botId": bot})).await;
    assert!(!history.to_string().contains("runs this bot as"), "no stand-in notice for a refused switch: {history}");
}

#[tokio::test]
async fn the_bots_own_agent_without_its_mode_runs_its_stand_in_never_a_freer_one() {
    let host = Host::start().await;
    let fallbacks = json!([{"backend": "codex", "command": moded("standin plan")}]);
    let bot = moded_bot(&host, "plan", "primary read-only agent", fallbacks, &[]).await;
    let notice = wait_for(&host, &bot, "stand-in notice", |e| {
        e["data"]["text"].as_str().is_some_and(|t| t.contains("doesn't have plan, the mode this bot works in"))
    })
    .await;
    let text = notice["data"]["text"].as_str().unwrap();
    assert!(text.contains("runs this bot as"), "{text}");
    wait_for(&host, &bot, "its own agent in read-only", |e| e["data"]["text"] == "primary mode read-only").await;
    assert!(!prompted(&host, &bot, "standin"), "the chain doesn't move on");
}

#[tokio::test]
async fn a_command_right_after_going_back_leaves_the_catch_up_for_the_next_message() {
    let host = Host::start().await;
    let bot =
        json!({"name": "Relay", "backend": "custom", "command": agent("primary"), "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let fallbacks = json!([{"backend": "codex", "command": agent("standin")}]);
    host.call("updateBot", json!({"id": bot, "fallbacks": fallbacks})).await;
    let folder = host.home.join("bots").join(&bot).join("workspace");
    std::fs::write(folder.join("primary.commands"), "").unwrap();
    std::fs::write(folder.join("primary.limit"), "").unwrap();
    host.reply(&bot, "Fix the login tests").await;
    wait_for(&host, &bot, "reply", |e| e["data"]["text"] == "standin answered").await;

    std::fs::remove_file(folder.join("primary.limit")).unwrap();
    host.call("switchBack", json!({"botId": bot})).await;
    wait_for(&host, &bot, "back line", |e| e["data"]["text"] == "Back on Custom command.").await;
    host.reply(&bot, "/review the login tests").await;
    assert_eq!(last_prompt(&host, &bot, "primary"), "/review the login tests", "the command goes as typed");
    host.reply(&bot, "Thanks").await;
    let last = last_prompt(&host, &bot, "primary");
    assert!(last.contains("<catch_up>") && last.contains("\"standin answered\""), "{last}");
}

#[tokio::test]
async fn an_agent_back_in_a_new_session_hears_the_conversation_unless_the_user_started_over() {
    let host = Host::start().await;
    let bot =
        json!({"name": "Relay", "backend": "custom", "command": agent("primary"), "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let fallbacks = json!([{"backend": "codex", "command": agent("standin")}]);
    host.call("updateBot", json!({"id": bot, "fallbacks": fallbacks})).await;
    let folder = host.home.join("bots").join(&bot).join("workspace");
    std::fs::write(folder.join("primary.limit"), "").unwrap();
    host.reply(&bot, "Fix the login tests").await;

    // Its own session won't load: the new one gets a recap, not a catch-up.
    std::fs::remove_file(folder.join("primary.limit")).unwrap();
    std::fs::write(folder.join("primary.noload"), "").unwrap();
    host.call("switchBack", json!({"botId": bot})).await;
    host.reply(&bot, "Thanks").await;
    let last = last_prompt(&host, &bot, "primary");
    assert!(last.contains("<handoff>") && !last.contains("<catch_up>"), "{last}");
    assert!(last.contains("Fix the login tests") && last.contains("\"standin answered\""), "{last}");
    // The handoff carries the ledger of the turns before: an index of what changed and ran, never the contents.
    let ledger = &last[last.find("<ledger>").unwrap()..last.find("</ledger>").unwrap()];
    assert!(ledger.contains("Files changed, newest first:\n- a.txt (created)"), "{ledger}");
    assert!(ledger.contains("Commands run, failed ones first:\n- npm test (failed)"), "{ledger}");
    assert!(!last.contains("the edit's own text"), "paths only: {last}");

    // After New session, no agent is told what came before it.
    std::fs::write(folder.join("primary.limit"), "").unwrap();
    host.reply(&bot, "One more").await;
    host.call("newSession", json!({"botId": bot})).await;
    std::fs::remove_file(folder.join("primary.limit")).unwrap();
    host.call("switchBack", json!({"botId": bot})).await;
    host.reply(&bot, "Fresh start").await;
    let last = last_prompt(&host, &bot, "primary");
    assert!(last.contains("Fresh start"), "{last}");
    assert!(!last.contains("<handoff>") && !last.contains("Fix the login tests"), "{last}");
}

/// An agent started again because it refused the message as busy, then out of usage: the next agent takes the message,
/// in a new session told the conversation when it can't reopen its own.
#[tokio::test]
async fn an_agent_started_again_that_runs_out_hands_over_to_one_whose_session_is_gone() {
    let host = Host::start().await;
    let bot =
        json!({"name": "Relay", "backend": "custom", "command": agent("primary"), "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let fallbacks = json!([{"backend": "codex", "command": agent("standin")}]);
    host.call("updateBot", json!({"id": bot, "fallbacks": fallbacks})).await;
    let folder = host.workspace(&bot);
    // The fallback answers once, so it has a session to go back to.
    std::fs::write(folder.join("primary.limit"), "").unwrap();
    host.reply(&bot, "Fix the login tests").await;
    std::fs::remove_file(folder.join("primary.limit")).unwrap();
    host.call("switchBack", json!({"botId": bot})).await;
    host.reply(&bot, "Thanks").await;

    std::fs::write(folder.join("primary.stuck"), "").unwrap();
    host.call("send", json!({"botId": bot, "text": "Stop this one"})).await;
    let deadline = Instant::now() + Duration::from_secs(30);
    while !last_prompt(&host, &bot, "primary").contains("Stop this one") {
        assert!(Instant::now() < deadline, "the agent never got the message");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    host.call("stop", json!({"botId": bot})).await;
    wait_for(&host, &bot, "stop", |e| e["data"]["stopReason"] == "cancelled").await;
    std::fs::remove_file(folder.join("primary.stuck")).unwrap();

    std::fs::write(folder.join("primary.limit"), "").unwrap();
    std::fs::write(folder.join("standin.noload"), "").unwrap();
    host.reply(&bot, "And the signup tests").await;
    let last = last_prompt(&host, &bot, "standin");
    assert!(last.contains("And the signup tests") && last.contains("Fix the login tests"), "{last}");
    let new = host.log(&bot, "standin.jsonl").iter().filter(|r| r["method"] == "session/new").count();
    assert_eq!(new, 2, "its old session is gone, so a new one took the message");
}

#[tokio::test]
async fn a_recap_for_an_agent_whose_window_is_known_reaches_back_to_the_users_earlier_words() {
    let host = Host::start().await;
    let bot =
        json!({"name": "Relay", "backend": "custom", "command": agent("primary"), "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    host.call("updateBot", json!({"id": bot, "fallbacks": [{"backend": "codex", "command": agent("standin")}]})).await;
    let folder = host.home.join("bots").join(&bot).join("workspace");
    // The bot's agent reports its window while it works through a chat longer than a recap repeats in full, in
    // messages longer than a chat line carries.
    std::fs::write(folder.join("primary.window"), "").unwrap();
    std::fs::write(folder.join("primary.work"), "").unwrap();
    for n in 0..16 {
        host.reply(&bot, &format!("Step {n} of the migration{}", ", then the next table".repeat(70))).await;
    }
    std::fs::remove_file(folder.join("primary.work")).unwrap();
    std::fs::write(folder.join("primary.limit"), "").unwrap();
    host.reply(&bot, "Fix the login tests").await;

    // The unknown window fits the latest exchange and some earlier inputs, but not all sixteen.
    let standin = last_prompt(&host, &bot, "standin");
    assert!(standin.contains("<handoff>") && standin.contains("Step 15 of the migration"), "{standin}");
    assert!(
        !standin.contains("Step 0 of the migration") && standin.contains("Earlier inputs with their original speakers"),
        "{standin}"
    );
    assert!(standin.contains("Not every earlier message is repeated here"), "{standin}");
    assert!(standin.contains("Some words are missing"), "{standin}");
    // The ledger is of the turns before; what the agent did in this one before it stopped is in the takeover alone.
    let ledger = &standin[standin.find("<ledger>").unwrap()..standin.find("</ledger>").unwrap()];
    assert!(ledger.contains("Files changed, newest first:\n- primary.txt (modified)\n"), "{ledger}");
    assert!(!ledger.contains("a.txt") && !ledger.contains("npm test"), "{ledger}");
    assert_eq!(standin.matches("- a.txt (created)").count(), 1, "{standin}");
    // The chat line unfolds to the start and the end of a handoff too long for it: what only it says stays.
    let line = wait_for(&host, &bot, "switch line", |e| e["data"]["agentSwitch"].is_object()).await;
    let carried = line["data"]["agentSwitch"]["carried"].as_str().unwrap();
    assert!(carried.len() < 8_100 && carried.starts_with("<handoff>") && carried.contains("\n…\n"), "{carried}");
    assert!(carried.contains("<ledger>") && carried.contains("partway through this turn"), "{carried}");

    // The bot's own agent did: in a new session it also hears what the user said before those, shortened.
    std::fs::remove_file(folder.join("primary.limit")).unwrap();
    std::fs::write(folder.join("primary.noload"), "").unwrap();
    host.call("switchBack", json!({"botId": bot})).await;
    host.reply(&bot, "Thanks").await;
    let last = last_prompt(&host, &bot, "primary");
    let earlier = last.find("Earlier inputs with their original speakers").expect(&last);
    let step = last.find("\"Step 0 of the migration").expect(&last);
    assert!(earlier < step && step < last.find("The latest messages").unwrap(), "{last}");
    assert!(last.contains("- Bot: \"standin answered\""), "{last}");
}

#[tokio::test]
async fn an_agent_without_the_bots_model_is_skipped_until_the_settings_change() {
    let host = Host::start().await;
    let bot = json!({
        "name": "Relay", "backend": "custom", "command": agent("primary"), "model": "missing", "connectors": [],
        "notify": false, "fallbacks": [{"backend": "codex", "command": agent("standin")}],
    });
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    host.reply(&bot, "Hello").await;
    host.reply(&bot, "Again").await;
    let new_sessions =
        |host: &Host| host.log(&bot, "primary.jsonl").iter().filter(|r| r["method"] == "session/new").count();
    assert_eq!(new_sessions(&host), 1, "the second message stays on the fallback");
    assert!(last_prompt(&host, &bot, "standin").contains("Again"));

    host.call("updateBot", json!({"id": bot, "model": null})).await;
    host.reply(&bot, "Now").await;
    assert!(last_prompt(&host, &bot, "primary").contains("Now"), "the bot's own agent again");
}

#[tokio::test]
async fn a_bot_without_fallbacks_offers_to_add_one() {
    let host = Host::start().await;
    let bot =
        json!({"name": "Solo", "backend": "custom", "command": agent("primary"), "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    std::fs::write(host.home.join("bots").join(&bot).join("workspace").join("primary.limit"), "").unwrap();
    host.call("send", json!({"botId": bot, "text": "Hello", "clientNonce": "n1"})).await;
    let failed = wait_for(&host, &bot, "failure", |e| e["data"]["style"] == "error").await;
    assert_eq!(failed["data"]["addFallback"], true);
    assert!(failed["data"]["text"].as_str().unwrap().contains("You've hit your limit"));
}

#[tokio::test]
async fn a_signed_out_agent_hands_the_turn_over_and_asks_to_sign_in() {
    let host = Host::start().await;
    // A harness Codync knows (it gets a sign-in card) that no machine running the tests has installed.
    let bot =
        json!({"name": "Signed", "backend": "kimi", "command": agent("primary"), "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let fallbacks = json!([{"backend": "codex", "command": agent("standin")}]);
    host.call("updateBot", json!({"id": bot, "fallbacks": fallbacks})).await;
    let folder = host.home.join("bots").join(&bot).join("workspace");
    std::fs::write(folder.join("primary.signedout"), "").unwrap();

    host.reply(&bot, "Fix the build").await;
    let reply = wait_for(&host, &bot, "reply", |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(reply["data"]["text"], "standin answered");
    let card = wait_for(&host, &bot, "sign-in card", |e| e["data"]["connectionRequest"]["kind"] == "agent").await;
    let request = &card["data"]["connectionRequest"];
    assert_eq!((request["backend"].as_str(), request["status"].as_str()), (Some("kimi"), Some("pending")));
    assert_eq!(request["entryIds"], json!([]), "the fallback answered: nothing waits for the sign-in");
    let line = wait_for(&host, &bot, "switch line", |e| e["data"]["agentSwitch"].is_object()).await;
    assert_eq!(line["data"]["text"], "Kimi Code is signed out. Codex carried on.");
    assert_eq!(bot_value(&host, &bot).await["resting"][0]["reason"], "signedOut");

    // Another bot on the same agent skips it while it rests, and asks to sign in too.
    let second = json!({"name": "Second", "backend": "kimi", "command": agent("primary"), "connectors": [],
        "notify": false, "fallbacks": fallbacks});
    let second = host.call("createBot", second).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    host.reply(&second, "Fix the tests").await;
    let line = wait_for(&host, &second, "switch line", |e| e["data"]["agentSwitch"].is_object()).await;
    assert_eq!(line["data"]["text"], "Kimi Code is signed out. Codex carried on.");
    let card = wait_for(&host, &second, "sign-in card", |e| e["data"]["connectionRequest"]["kind"] == "agent").await;
    assert_eq!(card["data"]["connectionRequest"]["backend"], "kimi");

    // One that starts on an agent before it skips it when that agent fails, and asks to sign in too.
    let chain = json!([{"backend": "kimi", "command": agent("primary")}, fallbacks[0]]);
    let third = json!({"name": "Third", "backend": "custom", "command": agent("limited"), "connectors": [],
        "notify": false, "fallbacks": chain});
    let third = host.call("createBot", third).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    std::fs::write(host.home.join("bots").join(&third).join("workspace").join("limited.limit"), "").unwrap();
    host.reply(&third, "Fix the docs").await;
    let card = wait_for(&host, &third, "sign-in card", |e| e["data"]["connectionRequest"]["kind"] == "agent").await;
    assert_eq!(card["data"]["connectionRequest"]["backend"], "kimi");

    // A turn of the agent elsewhere means it's signed in (with a command of its own, too): the bot goes back.
    let solo =
        json!({"name": "Solo", "backend": "kimi", "command": agent("helper"), "connectors": [], "notify": false});
    let solo = host.call("createBot", solo).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    host.reply(&solo, "Hello").await;
    wait_for(&host, &bot, "the card to complete", |e| e["data"]["connectionRequest"]["status"] == "ready").await;
    std::fs::remove_file(folder.join("primary.signedout")).unwrap();
    host.reply(&bot, "Thanks").await;
    wait_for(&host, &bot, "back line", |e| e["data"]["text"] == "Back on Kimi Code.").await;
    assert!(last_prompt(&host, &bot, "primary").contains("Thanks"));
}

/// A bot on `model` of agent `primary`, as `backend`, with another agent to move on to.
async fn on_model(host: &Host, backend: &str, model: &str) -> String {
    let bot = json!({"name": model, "backend": backend, "command": agent("primary"), "model": model, "connectors": [],
        "notify": false, "fallbacks": [{"backend": "codex", "command": agent("standin")}]});
    host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned()
}

/// #840: `OpenCode` answers any provider's 401 as ACP's auth-required error. One provider's key refused rests that
/// model alone: the login stays signed in for the bots on its other providers.
#[tokio::test]
async fn one_providers_refusal_rests_its_model_and_not_the_login() {
    let host = Host::start().await;
    let (refused, other) =
        (on_model(&host, "opencode", "gateway/glm").await, on_model(&host, "opencode", "other/mini").await);
    let asks = r#"{"code": -32000, "message": "Authentication required: provider authentication required"}"#;
    std::fs::write(host.workspace(&refused).join("primary.error.json"), asks).unwrap();

    host.reply(&refused, "Hello").await;
    let line = wait_for(&host, &refused, "switch line", |e| e["data"]["agentSwitch"].is_object()).await;
    assert_eq!(line["data"]["text"], "OpenCode was refused by its model's provider. Codex carried on.");
    let resting = bot_value(&host, &refused).await["resting"].clone();
    assert_eq!(
        (resting[0]["model"].as_str(), resting[0]["reason"].as_str()),
        (Some("gateway/glm"), Some("providerAuth"))
    );
    assert_eq!(resting.as_array().map(Vec::len), Some(1), "the login itself doesn't rest: {resting}");
    let history = host.call("history", json!({"botId": refused})).await;
    let cards = history["entries"].as_array().unwrap().iter().filter(|e| e["data"]["connectionRequest"].is_object());
    assert_eq!(cards.count(), 0, "signing in to OpenCode doesn't give another provider its key: {history}");

    host.reply(&other, "Hello").await;
    let reply = wait_for(&host, &other, "reply", |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(reply["data"]["text"], "primary answered", "a bot on another provider stays on OpenCode");
    let resting = bot_value(&host, &refused).await["resting"].clone();
    assert_eq!(resting[0]["reason"], "providerAuth", "OpenCode being signed in says nothing of that provider's key");

    // With no other agent to try, the failure names the provider.
    host.call("updateBot", json!({"id": refused, "fallbacks": []})).await;
    host.call("send", json!({"botId": refused, "text": "Again"})).await;
    let failed = wait_for(&host, &refused, "failure", |e| e["data"]["style"] == "error").await;
    assert!(failed["data"]["text"].as_str().unwrap().contains("The provider gateway refused"), "{failed}");
}

/// `OpenRouter` refuses a request that asks for more tokens than the account's credit covers. There is credit left, so
/// only that model rests: a bot on a cheaper one of the login is still answered there.
#[tokio::test]
async fn a_model_too_dear_for_the_credit_left_rests_and_not_the_login() {
    let host = Host::start().await;
    let (dear, cheap) = (on_model(&host, "custom", "big").await, on_model(&host, "custom", "small").await);
    let words = "Internal error: This request requires more credits, or fewer max_tokens. You requested up to 32000 \
                 tokens, but can only afford 1200.";
    let refused = json!({"code": -32603, "message": words}).to_string();
    std::fs::write(host.workspace(&dear).join("primary.error.json"), refused).expect("write the test file");

    host.reply(&dear, "Hello").await;
    let line = wait_for(&host, &dear, "switch line", |e| e["data"]["agentSwitch"].is_object()).await;
    assert_eq!(line["data"]["agentSwitch"]["reason"], "outOfCredits", "{line}");
    let resting = bot_value(&host, &cheap).await["resting"].clone();
    let rests: Vec<_> = resting.as_array().expect("resting is a list").iter().map(|r| r["model"].as_str()).collect();
    assert_eq!(rests, [Some("big")], "the login itself doesn't rest: {resting}");

    host.reply(&cheap, "Hello").await;
    let reply = wait_for(&host, &cheap, "reply", |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(reply["data"]["text"], "primary answered", "a bot on a cheaper model stays on the login");
}

/// How `CodeBuddy`'s CLI (`WorkBuddy`'s) says it's signed out: a refusal with the error in its meta.
const SIGNED_OUT_REFUSAL: &str = r#"{"code":-32000,"message":"Authentication required","data":{"details":"Please use /login command to sign in to your account","category":"auth"}}"#;

#[tokio::test]
async fn a_sign_in_error_inside_a_refusal_hands_the_turn_over() {
    let host = Host::start().await;
    let bot = json!({"name": "Hidden", "backend": "kimi", "command": agent("primary"), "connectors": [],
        "notify": false, "fallbacks": [{"backend": "codex", "command": agent("standin")}]});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    std::fs::write(host.home.join("bots").join(&bot).join("workspace").join("primary.refusal"), SIGNED_OUT_REFUSAL)
        .unwrap();

    host.reply(&bot, "Fix the build").await;
    let reply = wait_for(&host, &bot, "reply", |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(reply["data"]["text"], "standin answered");
    let line = wait_for(&host, &bot, "switch line", |e| e["data"]["agentSwitch"].is_object()).await;
    assert_eq!(line["data"]["text"], "Kimi Code is signed out. Codex carried on.");
    wait_for(&host, &bot, "sign-in card", |e| e["data"]["connectionRequest"]["kind"] == "agent").await;
    assert_eq!(bot_value(&host, &bot).await["resting"][0]["reason"], "signedOut");
}

#[tokio::test]
async fn a_quota_notice_before_a_refusal_hands_the_turn_over() {
    let host = Host::start().await;
    let bot = json!({"name": "Anti", "backend": "custom", "command": agent("primary"), "connectors": [],
        "notify": false, "fallbacks": [{"backend": "codex", "command": agent("standin")}]});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    std::fs::write(host.workspace(&bot).join("primary.quota"), "").unwrap();

    host.reply(&bot, "Fix the build").await;
    let reply = wait_for(&host, &bot, "turn end", |e| {
        (e["kind"] == "agent" && e["data"]["final"] == true) || e["data"]["text"] == "The agent declined to continue."
    })
    .await;
    assert_eq!(reply["data"]["text"], "standin answered", "{reply}");
    let line = wait_for(&host, &bot, "switch line", |e| e["data"]["agentSwitch"].is_object()).await;
    assert_eq!(line["data"]["agentSwitch"]["reason"], "usageLimit");
    assert_eq!(bot_value(&host, &bot).await["resting"][0]["reason"], "usageLimit");
}

#[tokio::test]
async fn an_error_inside_a_refusal_holds_the_message_or_says_what_it_is() {
    let host = Host::start().await;
    let bot =
        json!({"name": "Solo", "backend": "kimi", "command": agent("primary"), "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let refusal = host.home.join("bots").join(&bot).join("workspace").join("primary.refusal");
    std::fs::write(&refusal, SIGNED_OUT_REFUSAL).unwrap();

    // Signed out: the sign-in card holds the message and sends it again once the agent is signed in.
    host.call("send", json!({"botId": bot, "text": "Fix the build", "clientNonce": "n1"})).await;
    let card = wait_for(&host, &bot, "sign-in card", |e| e["data"]["connectionRequest"]["kind"] == "agent").await;
    assert_eq!(card["data"]["connectionRequest"]["entryIds"].as_array().map(Vec::len), Some(1), "{card}");
    std::fs::remove_file(&refusal).unwrap();
    let helper =
        json!({"name": "Helper", "backend": "kimi", "command": agent("helper"), "connectors": [], "notify": false});
    let helper = host.call("createBot", helper).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    host.reply(&helper, "Hello").await;
    let reply = wait_for(&host, &bot, "the held message's reply", |e| e["data"]["final"] == true).await;
    assert_eq!(reply["data"]["text"], "primary answered");
    assert!(last_prompt(&host, &bot, "primary").contains("Fix the build"));

    // Any other error is shown as the agent words it, with no sign-in card: signing in doesn't fix a bad key.
    let custom_model = r#"{"code":-32603,"message":"Internal error","data":{"details":"Authentication failed for custom model my-model. Check if the apiKey in your models.json is correct","category":"custom_model_auth"}}"#;
    std::fs::write(&refusal, custom_model).unwrap();
    host.call("send", json!({"botId": bot, "text": "Again", "clientNonce": "n2"})).await;
    let failed = wait_for(&host, &bot, "failure", |e| e["data"]["style"] == "error").await;
    assert!(failed["data"]["text"].as_str().unwrap().contains("Check if the apiKey in your models.json"), "{failed}");
    let history = host.call("history", json!({"botId": bot})).await;
    let cards = history["entries"].as_array().unwrap().iter().filter(|e| e["data"]["connectionRequest"].is_object());
    assert_eq!(cards.count(), 1, "no new sign-in card: {history}");

    // A refusal with nothing in it is still the agent declining.
    std::fs::write(&refusal, "").unwrap();
    host.call("send", json!({"botId": bot, "text": "Once more", "clientNonce": "n3"})).await;
    wait_for(&host, &bot, "declined notice", |e| e["data"]["text"] == "The agent declined to continue.").await;
}

#[tokio::test]
async fn a_process_with_a_replaced_sign_in_starts_again_before_asking_to_sign_in() {
    let host = Host::start().await;
    let bot =
        json!({"name": "Solo", "backend": "kimi", "command": agent("primary"), "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let folder = host.home.join("bots").join(&bot).join("workspace");
    host.reply(&bot, "Hello").await;
    wait_for(&host, &bot, "first reply", |e| e["data"]["final"] == true).await;
    let prompts = || host.log(&bot, "primary.jsonl").iter().filter(|r| r["method"] == "session/prompt").count();
    let answered = |history: &Value| {
        history["entries"].as_array().unwrap().iter().filter(|e| e["data"]["text"] == "primary answered").count()
    };

    // The running process holds a sign-in replaced since (Claude's revoked token): a new process answers, no card.
    std::fs::write(folder.join("primary.revoked"), "").unwrap();
    host.call("send", json!({"botId": bot, "text": "Fix the build", "clientNonce": "n1"})).await;
    let deadline = Instant::now() + Duration::from_secs(30);
    while answered(&host.call("history", json!({"botId": bot})).await) < 2 {
        assert!(Instant::now() < deadline, "the message wasn't answered again");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(last_prompt(&host, &bot, "primary").contains("Fix the build"));
    assert_eq!(prompts(), 3, "the old process's try and the new one's");
    let opened = |method: &str| host.log(&bot, "primary.jsonl").iter().filter(|r| r["method"] == method).count();
    assert_eq!(
        (opened("session/new"), opened("session/resume")),
        (1, 1),
        "the new process goes on in the chat's session"
    );
    let history = host.call("history", json!({"botId": bot})).await;
    assert!(!history["entries"].as_array().unwrap().iter().any(|e| e["data"]["connectionRequest"].is_object()));

    // Signed out for real: the new process is refused too, and only then the card holds the message.
    std::fs::write(folder.join("primary.signedout"), "").unwrap();
    host.call("send", json!({"botId": bot, "text": "Again", "clientNonce": "n2"})).await;
    let card = wait_for(&host, &bot, "sign-in card", |e| e["data"]["connectionRequest"]["kind"] == "agent").await;
    assert_eq!(card["data"]["connectionRequest"]["entryIds"].as_array().map(Vec::len), Some(1), "{card}");
    assert_eq!(prompts(), 5, "tried once more on a new process, then no more");
}

#[tokio::test]
async fn a_new_process_that_cant_start_signed_out_keeps_the_chats_session() {
    let host = Host::start().await;
    let bot =
        json!({"name": "Solo", "backend": "kimi", "command": agent("primary"), "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let folder = host.home.join("bots").join(&bot).join("workspace");
    host.reply(&bot, "Hello").await;

    // The running process holds a sign-in replaced since, and the new one quits as it starts: no process is left.
    std::fs::write(folder.join("primary.revoked"), "").unwrap();
    std::fs::write(folder.join("primary.nostart"), "").unwrap();
    host.call("send", json!({"botId": bot, "text": "Fix the build", "clientNonce": "n1"})).await;
    wait_for(&host, &bot, "sign-in card", |e| e["data"]["connectionRequest"]["kind"] == "agent").await;

    // Signed in, the next process goes on in the chat's session.
    std::fs::remove_file(folder.join("primary.nostart")).unwrap();
    host.reply(&bot, "Again").await;
    let opened = |method: &str| host.log(&bot, "primary.jsonl").iter().filter(|r| r["method"] == method).count();
    assert_eq!((opened("session/new"), opened("session/resume")), (1, 1));
}

/// #470: pi's model request fails (a 503 after a provider queue), and pi-acp ends the turn as `end_turn` with no
/// reply; pi's error comes only as Codync's extension's notification. The turn still fails: the next agent takes it.
#[tokio::test]
async fn a_turn_pi_ended_in_an_error_moves_on_to_the_next_agent() {
    let host = Host::start().await;
    let bot = json!({"name": "Pi", "backend": "pi", "command": agent("primary"), "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    host.call("updateBot", json!({"id": bot, "fallbacks": [{"backend": "codex", "command": agent("standin")}]})).await;
    let folder = host.home.join("bots").join(&bot).join("workspace");
    std::fs::write(folder.join("primary.errored"), "").unwrap();

    host.call("send", json!({"botId": bot, "text": "Fix the login tests", "clientNonce": "n-470"})).await;
    let reply = wait_for(&host, &bot, "fallback reply", |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(reply["data"]["text"], "standin answered");
    wait_for(&host, &bot, "switch line", |e| e["data"]["agentSwitch"].is_object()).await;
}

/// #470 without a fallback: the turn pi ended in an error says so in the chat instead of going silent.
#[tokio::test]
async fn a_turn_pi_ended_in_an_error_says_so() {
    let host = Host::start().await;
    let bot = json!({"name": "Pi", "backend": "pi", "command": agent("primary"), "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let folder = host.home.join("bots").join(&bot).join("workspace");
    std::fs::write(folder.join("primary.errored"), "").unwrap();

    host.call("send", json!({"botId": bot, "text": "Fix the login tests", "clientNonce": "n-470"})).await;
    let notice = wait_for(&host, &bot, "error notice", |e| e["data"]["style"] == "error").await;
    assert!(notice["data"]["text"].as_str().unwrap().contains("upstream busy"), "{notice}");
}

/// #1313: pi runs with none of Codync's tools. The chat says so once, and the extension's words stay out of the reply.
#[tokio::test]
async fn a_pi_without_codyncs_tools_says_so_once() {
    let host = Host::start().await;
    let bot = json!({"name": "Pi", "backend": "pi", "command": agent("primary"), "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    std::fs::write(host.workspace(&bot).join("primary.toolless"), "").expect("write the test file");

    host.reply(&bot, "Fix the login tests").await;
    host.reply(&bot, "And the signup tests").await;
    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().expect("entries is a list");
    let texts = |kind: &str| -> Vec<&str> {
        entries.iter().filter(|e| e["kind"] == kind).filter_map(|e| e["data"]["text"].as_str()).collect()
    };
    assert_eq!(texts("agent"), ["primary answered", "primary answered"], "{history}");
    let told = texts("notice").into_iter().filter(|text| text.contains("without Codync's tools")).count();
    assert_eq!(told, 1, "{history}");
}

#[tokio::test]
async fn a_switch_the_user_makes_carries_the_conversation_and_says_so() {
    let host = Host::start().await;
    let bot = relay_bot(&host).await;
    host.reply(&bot, "Fix the login tests").await;

    host.call("updateBot", json!({"id": bot, "backend": "codex", "command": agent("standin")})).await;
    let line = wait_for(&host, &bot, "pending line", manual).await;
    assert_eq!(line["data"]["agentSwitch"]["state"], "pending", "{line}");
    assert_eq!(line["data"]["text"], "Context handoff pending: Custom command → Codex");

    host.reply(&bot, "And the signup tests").await;
    let prompt = last_prompt(&host, &bot, "standin");
    assert!(prompt.contains("<handoff>") && prompt.contains("Fix the login tests"), "{prompt}");
    let done = wait_for(&host, &bot, "handed-off line", |e| state(e, "handedOff")).await;
    assert_eq!(done["id"], line["id"], "the same line moves on");
    assert_eq!(done["data"]["text"], "Context handed off: Custom command → Codex");
    assert!(done["data"]["agentSwitch"]["carried"].as_str().is_some_and(|c| c.contains("Fix the login tests")));

    // Switched back, then a new session: nothing is carried, and the line says so.
    host.call("updateBot", json!({"id": bot, "backend": "custom", "command": agent("primary")})).await;
    let back = wait_for(&host, &bot, "second line", |e| manual(e) && e["id"] != line["id"]).await;
    host.call("newSession", json!({"botId": bot})).await;
    host.reply(&bot, "Fresh start").await;
    let last = last_prompt(&host, &bot, "primary");
    assert!(!last.contains("<handoff>") && !last.contains("Fix the login tests"), "{last}");
    let dropped = wait_for(&host, &bot, "dropped line", |e| e["id"] == back["id"] && state(e, "switched")).await;
    assert_eq!(dropped["data"]["text"], "Switched: Codex → Custom command");
}

#[tokio::test]
async fn ten_switches_keep_the_original_limit_and_the_correction_without_nesting_recaps() {
    let host = Host::start().await;
    let bot = relay_bot(&host).await;
    host.reply(&bot, "Inspect only, never publish. Use shard 1.").await;
    host.reply(&bot, "Correction: use shard 2.").await;
    for hop in 0..10 {
        let (backend, name) = if hop % 2 == 0 { ("codex", "standin") } else { ("custom", "primary") };
        host.call("updateBot", json!({"id": bot, "backend": backend, "command": agent(name)})).await;
        let request = format!("Check status for hop {hop}.");
        host.reply(&bot, &request).await;
        let prompt = last_prompt(&host, &bot, name);
        assert_eq!(prompt.matches("<handoff>").count(), 1, "hop {hop}");
        assert_eq!(prompt.matches(&request).count(), 1);
        assert!(prompt.contains("Inspect only, never publish.") && prompt.contains("Correction: use shard 2."));
        println!("hop {hop}: {} input bytes", prompt.len());
    }
}

#[tokio::test]
async fn a_switch_the_user_makes_outlives_a_second_switch_and_a_host_restart() {
    let mut host = Host::start().await;
    let bot = relay_bot(&host).await;
    host.reply(&bot, "Fix the login tests").await;

    host.call("updateBot", json!({"id": bot, "backend": "codex", "command": agent("standin")})).await;
    let line = wait_for(&host, &bot, "pending line", manual).await;
    // Only the model: the same login, so nothing more is said, and the recap stays owed.
    host.call("updateBot", json!({"id": bot, "model": "bigger"})).await;
    host.call("updateBot", json!({"id": bot, "model": null})).await;
    // Back before the next message: the same line names the login it just left.
    host.call("updateBot", json!({"id": bot, "backend": "custom", "command": agent("primary")})).await;
    let moved =
        wait_for(&host, &bot, "moved line", |e| e["data"]["text"] == "Context handoff pending: Codex → Custom command")
            .await;
    assert_eq!(moved["id"], line["id"], "one line per handoff");
    let history = host.call("history", json!({"botId": bot})).await;
    assert_eq!(history["entries"].as_array().unwrap().iter().filter(|e| manual(e)).count(), 1, "{history}");

    host.restart(|_| {}).await;
    host.reply(&bot, "And the signup tests").await;
    let prompt = last_prompt(&host, &bot, "primary");
    assert!(prompt.contains("<handoff>") && prompt.contains("Fix the login tests"), "{prompt}");
    let done = wait_for(&host, &bot, "handed-off line", |e| state(e, "handedOff")).await;
    assert_eq!(done["id"], line["id"]);
}

#[tokio::test]
async fn a_command_right_after_the_users_switch_leaves_the_recap_for_the_next_message() {
    let host = Host::start().await;
    let bot = relay_bot(&host).await;
    std::fs::write(host.workspace(&bot).join("standin.commands"), "").unwrap();
    host.reply(&bot, "Fix the login tests").await;

    host.call("updateBot", json!({"id": bot, "backend": "codex", "command": agent("standin")})).await;
    wait_for(&host, &bot, "pending line", manual).await;
    host.reply(&bot, "/review the login tests").await;
    assert_eq!(last_prompt(&host, &bot, "standin"), "/review the login tests", "the command goes as typed");
    let line = wait_for(&host, &bot, "line", manual).await;
    assert_eq!(line["data"]["agentSwitch"]["state"], "pending", "{line}");
    host.reply(&bot, "Thanks").await;
    let last = last_prompt(&host, &bot, "standin");
    assert!(last.contains("<handoff>") && last.contains("Fix the login tests"), "{last}");
    wait_for(&host, &bot, "handed-off line", |e| state(e, "handedOff")).await;
}

#[tokio::test]
async fn a_switch_of_model_carries_the_conversation_as_its_own_without_a_line() {
    let host = Host::start().await;
    let bot = relay_bot(&host).await;
    host.reply(&bot, "Fix the login tests").await;

    // The same login on another model: a new session, told the chat so far as its own.
    host.call("updateBot", json!({"id": bot, "model": "bigger"})).await;
    host.reply(&bot, "And the signup tests").await;
    let prompt = last_prompt(&host, &bot, "primary");
    assert!(prompt.contains("<handoff>\nThis chat has been going on with you on another model"), "{prompt}");
    assert!(prompt.contains("Fix the login tests") && !prompt.contains("another agent"), "{prompt}");
    host.reply(&bot, "Thanks").await;
    assert!(!last_prompt(&host, &bot, "primary").contains("<handoff>"), "carried once");
    let history = host.call("history", json!({"botId": bot})).await;
    assert!(!history["entries"].as_array().unwrap().iter().any(manual), "a model switch shows no line: {history}");

    // A bot with no session yet has no conversation to carry.
    let fresh = relay_bot(&host).await;
    host.call("updateBot", json!({"id": fresh, "model": "bigger"})).await;
    host.reply(&fresh, "Hello").await;
    assert!(!last_prompt(&host, &fresh, "primary").contains("<handoff>"));
}

/// Another login of the same agent, on a Gemini CLI that is a shell script (Unix only).
#[cfg(unix)]
mod other_logins {
    use super::*;

    /// A host whose Gemini CLI is the relay fixture (`primary`): an agent whose logins share their sessions, run as itself
    /// (a custom command has no login profiles).
    async fn gemini_host() -> Host {
        use std::os::unix::fs::PermissionsExt as _;
        let bin = std::env::temp_dir().join(format!("codync-gemini-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&bin).expect("create the test folder");
        let gemini = bin.join("gemini");
        std::fs::write(&gemini, format!("#!/bin/sh\nexec {}\n", agent("primary"))).expect("write the test file");
        std::fs::set_permissions(&gemini, std::fs::Permissions::from_mode(0o755)).expect("make the script executable");
        Host::start_with(&[(common::PATH_FIRST, bin.as_os_str())]).await
    }

    /// A bot on Gemini CLI, moved by the user to a login profile of it after one message.
    async fn on_another_login(host: &Host) -> String {
        let bot = json!({"name": "Relay", "backend": "gemini", "connectors": [], "notify": false});
        let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
        host.reply(&bot, "Fix the login tests").await;
        let added = host.call("addLoginProfile", json!({"backend": "gemini", "kind": "apiKey"})).await;
        let profile = added["loginProfile"]["id"].as_str().expect("id is a string").to_owned();
        let saved = host.call("updateBot", json!({"id": bot, "loginProfile": profile})).await;
        assert_eq!(saved["bot"]["loginProfile"], profile.as_str(), "{saved}");
        bot
    }

    #[tokio::test]
    async fn another_login_of_the_same_agent_carries_on_in_the_same_session() {
        let host = gemini_host().await;
        let bot = on_another_login(&host).await;
        let line = wait_for(&host, &bot, "pending line", manual).await;

        host.reply(&bot, "And the signup tests").await;
        let log = host.log(&bot, "primary.jsonl");
        let calls = |method: &str| log.iter().filter(|r| r["method"] == method).count();
        assert_eq!((calls("session/new"), calls("session/resume")), (1, 1), "the new login reopened the session");
        let prompt = last_prompt(&host, &bot, "primary");
        assert!(!prompt.contains("<handoff>") && !prompt.contains("Fix the login tests"), "nothing to tell: {prompt}");
        let done = wait_for(&host, &bot, "same-session line", |e| e["id"] == line["id"] && state(e, "switched")).await;
        assert_eq!(done["data"]["agentSwitch"]["resumed"], true, "{done}");
        assert!(
            done["data"]["text"].as_str().unwrap().starts_with("Same session: Gemini CLI → Gemini CLI ("),
            "{done}"
        );
    }

    #[tokio::test]
    async fn another_login_that_cant_reopen_the_session_hears_the_conversation() {
        let host = gemini_host().await;
        let bot = on_another_login(&host).await;
        let line = wait_for(&host, &bot, "pending line", manual).await;
        // The session doesn't open on the new login: it starts a new one, told the chat so far.
        std::fs::write(host.workspace(&bot).join("primary.noload"), "").unwrap();

        host.reply(&bot, "And the signup tests").await;
        let prompt = last_prompt(&host, &bot, "primary");
        assert!(prompt.contains("<handoff>") && prompt.contains("Fix the login tests"), "{prompt}");
        let done = wait_for(&host, &bot, "handed-off line", |e| e["id"] == line["id"] && state(e, "handedOff")).await;
        assert!(done["data"]["agentSwitch"]["resumed"].is_null(), "{done}");
    }

    /// A bot on Gemini CLI with `fallbacks`, and a thread of it that worked in its own folder and is done: the bot, the
    /// thread's task and that folder.
    async fn a_done_thread(host: &Host, fallbacks: Value) -> (String, Value, PathBuf) {
        let bot = json!({"name": "Relay", "backend": "gemini", "connectors": [], "notify": false,
            "fallbacks": fallbacks});
        let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
        let folder = host.home.join("project");
        std::fs::create_dir_all(&folder).expect("create the test folder");
        let started =
            host.call("startThread", json!({"botId": bot, "text": "Fix the login tests", "setup": {"cwd": folder}}));
        let id = started.await["taskId"].clone();
        let deadline = Instant::now() + Duration::from_secs(30);
        let task = loop {
            let work = bot_value(host, &bot).await["work"].clone();
            if let Some(task) = work.as_array().expect("a list").iter().find(|t| t["id"] == id && t["status"] == "done")
            {
                break task.clone();
            }
            assert!(Instant::now() < deadline, "the thread never finished: {work}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        (bot, task, folder)
    }

    /// A new login profile of Gemini CLI, with a key.
    async fn gemini_profile(host: &Host) -> String {
        let added = host.call("addLoginProfile", json!({"backend": "gemini", "kind": "apiKey"})).await;
        let profile = added["loginProfile"]["id"].as_str().expect("id is a string").to_owned();
        host.call("setLoginProfileKeys", json!({"loginProfile": profile, "vars": {"GEMINI_API_KEY": "key"}})).await;
        profile
    }

    /// `a_done_thread`, moved by the user to a login profile of Gemini CLI (`setThreadModel`).
    async fn a_thread_on_another_login(host: &Host) -> (String, Value, PathBuf) {
        let (bot, task, folder) = a_done_thread(host, json!([])).await;
        let (id, profile) = (&task["id"], gemini_profile(host).await);
        let model = json!({"id": null, "options": {}});
        let picked = json!({"botId": bot, "taskId": id, "model": model, "backend": "gemini", "loginProfile": profile});
        let switched = host.call("setThreadModel", picked).await;
        assert_eq!((&switched["agentChanged"], &switched["loginChanged"]), (&json!(false), &json!(true)), "{switched}");
        (bot, task, folder)
    }

    /// The entry of `task`'s thread that `found` picks, within 30 s.
    async fn in_thread(host: &Host, bot: &str, task: &Value, what: &str, found: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let entries = host.call("threadEntries", json!({"botId": bot, "threadId": task["thread"]})).await;
            if let Some(e) = entries["entries"].as_array().expect("entries is a list").iter().rev().find(|e| found(e)) {
                return e.clone();
            }
            assert!(Instant::now() < deadline, "no {what}: {entries}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// The user writes `text` to `task`'s thread.
    async fn tell(host: &Host, bot: &str, task: &Value, text: &str) {
        let nonce = uuid::Uuid::new_v4().to_string();
        host.call("send", json!({"botId": bot, "taskId": task["id"], "text": text, "clientNonce": nonce})).await;
    }

    /// The fixture agent's requests in `folder`, and the last prompt it got there once it has `prompts` of them.
    async fn heard_in(folder: &std::path::Path, prompts: usize) -> (Vec<Value>, String) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let log = std::fs::read_to_string(folder.join("primary.jsonl")).unwrap_or_default();
            let log: Vec<Value> = log.lines().map(|l| serde_json::from_str(l).expect("valid JSON")).collect();
            let asked: Vec<&Value> = log.iter().filter(|r| r["method"] == "session/prompt").collect();
            if asked.len() >= prompts {
                let text =
                    asked[prompts - 1]["params"]["prompt"][0]["text"].as_str().expect("text is a string").to_owned();
                return (log, text);
            }
            assert!(Instant::now() < deadline, "the agent got {} prompts", asked.len());
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// The bot moves to another login while a thread of it runs on the user's pick: the pick's limit hands the thread
    /// to the bot's new login, not the one it left.
    #[tokio::test]
    async fn a_thread_falls_back_to_the_login_its_bot_moved_to() {
        let host = gemini_host().await;
        let standin = json!([{"backend": "codex", "command": agent("standin")}]);
        let (bot, task, folder) = a_done_thread(&host, standin).await;
        let pick = json!({"botId": bot, "taskId": task["id"], "model": {"id": null, "options": {}},
            "backend": "codex", "loginProfile": null});
        host.call("setThreadModel", pick).await;
        let profile = gemini_profile(&host).await;
        host.call("updateBot", json!({"id": bot, "loginProfile": profile})).await;

        std::fs::write(folder.join("standin.limit"), "").expect("write the test file");
        tell(&host, &bot, &task, "And the signup tests").await;
        let moved = |e: &Value| e["data"]["agentSwitch"]["reason"] == "usageLimit";
        let line = in_thread(&host, &bot, &task, "fallback line", moved).await;
        let text = line["data"]["text"].as_str().expect("text is a string");
        assert!(text.starts_with("Codex reached its usage limit"), "{text}");
        assert!(text.contains("Gemini CLI (") && text.ends_with("carried on."), "on the bot's new login: {text}");
        let work = bot_value(&host, &bot).await["work"].clone();
        let row = work.as_array().expect("a list").iter().find(|t| t["id"] == task["id"]).expect("its row");
        assert_eq!((&row["runsOn"], &row["loginProfile"]), (&json!("gemini"), &json!(profile)), "{row}");
        assert_eq!((&row["pinned"], &row["fallback"]["head"]["agent"]), (&json!(true), &json!("codex")), "{row}");
    }

    #[tokio::test]
    async fn a_thread_moved_to_another_login_of_its_agent_carries_on_in_its_session() {
        let host = gemini_host().await;
        let (bot, task, folder) = a_thread_on_another_login(&host).await;
        let line = in_thread(&host, &bot, &task, "pending line", |e| state(e, "pending")).await;

        tell(&host, &bot, &task, "And the signup tests").await;
        let (log, prompt) = heard_in(&folder, 2).await;
        assert!(log.iter().any(|r| r["method"] == "session/resume"), "the new login reopened the session");
        assert!(!prompt.contains("<handoff>") && !prompt.contains("Fix the login tests"), "nothing to tell: {prompt}");
        let done =
            in_thread(&host, &bot, &task, "same-session line", |e| e["id"] == line["id"] && state(e, "switched")).await;
        assert_eq!(done["data"]["agentSwitch"]["resumed"], true, "{done}");
    }

    #[tokio::test]
    async fn a_thread_on_a_login_that_cant_reopen_its_session_picks_its_work_up_in_a_new_one() {
        let host = gemini_host().await;
        let (bot, task, folder) = a_thread_on_another_login(&host).await;
        let line = in_thread(&host, &bot, &task, "pending line", |e| state(e, "pending")).await;
        std::fs::write(folder.join("primary.noload"), "").unwrap();

        tell(&host, &bot, &task, "And the signup tests").await;
        let (log, prompt) = heard_in(&folder, 2).await;
        assert!(log.iter().any(|r| r["method"] == "session/resume"), "the new login tried the session");
        // A new session: the thread picks its work up from what it was (`work::picked_up`), not as the same session.
        assert!(prompt.contains("Fix the login tests") && prompt.contains("primary answered"), "{prompt}");
        let ended = |e: &Value| e["id"] == line["id"] && (state(e, "handedOff") || state(e, "switched"));
        let done = in_thread(&host, &bot, &task, "line no longer pending", ended).await;
        assert!(done["data"]["agentSwitch"]["resumed"].is_null(), "{done}");
        assert!(!done["data"]["text"].as_str().unwrap().starts_with("Same session"), "{done}");
    }
}

/// The host moves `bot`, which works in a project, to its own folder (`hub::projects::migrate`, at a host start):
/// its store is set back to before projects, and the host starts again.
async fn moved_home(host: &mut Host, bot: &str) {
    let project = host.home.join("project");
    std::fs::create_dir_all(&project).expect("create the test folder");
    host.restart(|home| {
        let db = rusqlite::Connection::open(home.join("codync.db")).expect("open the host's store");
        let old = "UPDATE bots SET config = json_set(config, '$.cwd', ?2, '$.projects', json('[]')) WHERE id = ?1";
        db.execute(old, rusqlite::params![bot, project.to_string_lossy()]).expect("write the host's store");
        db.execute("DELETE FROM kv WHERE k = 'projects.migrated'", []).expect("write the host's store");
    })
    .await;
}

#[tokio::test]
async fn a_move_to_its_own_folder_carries_the_conversation_once() {
    let mut host = Host::start().await;
    let bot = relay_bot(&host).await;
    host.reply(&bot, "Fix the login tests").await;

    // The agent starts again in its own folder, in a new session: the next message carries the chat.
    moved_home(&mut host, &bot).await;
    host.reply(&bot, "And the signup tests").await;
    let prompt = last_prompt(&host, &bot, "primary");
    assert!(prompt.contains("<handoff>") && prompt.contains("Fix the login tests"), "{prompt}");
    assert!(prompt.contains("in another working folder") && !prompt.contains("another agent"), "{prompt}");
    host.reply(&bot, "Thanks").await;
    assert!(!last_prompt(&host, &bot, "primary").contains("<handoff>"), "carried once");
    let history = host.call("history", json!({"botId": bot})).await;
    assert!(!history["entries"].as_array().unwrap().iter().any(manual), "a move shows no switch line: {history}");
}

#[tokio::test]
async fn a_thread_mid_turn_fallback_summarizes_progress_and_does_not_duplicate_context() {
    let host = Host::start().await;

    // Turn 1 mid-turn fallback in a thread: preserves the open plan, summarizes edits/commands concisely, skips the
    // streamed quota error from progress notes, and doesn't falsely prepend "You worked on ... before".
    let proj1 = host.home.join("proj1");
    std::fs::create_dir_all(&proj1).unwrap();
    std::fs::write(proj1.join("primary.limit_rich"), "").unwrap();
    let bot1 = host.call(
        "createBot",
        json!({"name": "ThreadRelay1", "backend": "custom", "command": agent("primary"), "connectors": [], "notify": false}),
    )
    .await["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    host.call("updateBot", json!({"id": bot1, "fallbacks": [{"backend": "codex", "command": agent("standin")}]})).await;
    let started1 =
        host.call("startThread", json!({"botId": bot1, "text": "Build the MCP card", "setup": {"cwd": proj1}})).await;
    let task1_id = started1["taskId"].clone();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let work = bot_value(&host, &bot1).await["work"].clone();
        if work.as_array().unwrap().iter().any(|t| t["id"] == task1_id && t["status"] == "done") {
            break;
        }
        assert!(Instant::now() < deadline, "turn 1 thread never finished: {work}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let log1 = std::fs::read_to_string(proj1.join("standin.jsonl")).unwrap();
    let prompt1 = log1
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .rfind(|r| r["method"] == "session/prompt")
        .unwrap()["params"]["prompt"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        prompt1.contains("<handoff>") && prompt1.contains("The open plan:\n- [completed] Build MCP card"),
        "{prompt1}"
    );
    assert!(prompt1.contains("Files changed:\n- src/McpCard.tsx (modified)"), "{prompt1}");
    assert!(prompt1.contains("Commands run:\n- cargo test (failed)\n"), "a failure comes first: {prompt1}");
    let heredoc = "- Capture MCP screenshot: cd /repo cat > shot.ts <<'E' line1 line2 E npm run e2e (×2)";
    assert!(prompt1.contains(heredoc), "repeated heredoc on one line, counted: {prompt1}");
    assert!(!prompt1.lines().any(|l| l == "line1"), "multiline bash collapsed to one line: {prompt1}");
    assert_eq!(prompt1.matches("git commit -m").count(), 1, "retried commit listed once: {prompt1}");
    assert!(prompt1.contains("- git commit -m \"feat: MCP card Shows the connect error in full.\" (×3)"), "{prompt1}");
    assert_eq!(prompt1.matches("Build the MCP card").count(), 1, "the task once: {prompt1}");
    assert!(prompt1.contains("Finished UI updates; committing next."), "real progress note preserved: {prompt1}");
    assert!(!prompt1.contains("5-hour limit"), "quota text excluded from progress notes: {prompt1}");
    assert!(!prompt1.contains("You worked on \"Build the MCP card\" before"), "no false Turn 1 pickup: {prompt1}");

    // Turn 2 mid-turn fallback on a reopened thread: `<handoff>` carries history once without duplicating via
    // `work::picked_up`, and the current Turn 2 message isn't repeated in task notes.
    let proj2 = host.home.join("proj2");
    std::fs::create_dir_all(&proj2).unwrap();
    let bot2 = host.call(
        "createBot",
        json!({"name": "ThreadRelay2", "backend": "custom", "command": agent("primary2"), "connectors": [], "notify": false}),
    )
    .await["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    host.call("updateBot", json!({"id": bot2, "fallbacks": [{"backend": "codex", "command": agent("standin2")}]}))
        .await;
    let started2 =
        host.call("startThread", json!({"botId": bot2, "text": "Build the MCP card", "setup": {"cwd": proj2}})).await;
    let task2_id = started2["taskId"].clone();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let work = bot_value(&host, &bot2).await["work"].clone();
        if work.as_array().unwrap().iter().any(|t| t["id"] == task2_id && t["status"] == "done") {
            break;
        }
        assert!(Instant::now() < deadline, "turn 1 of thread 2 never finished: {work}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    std::fs::write(proj2.join("primary2.limit"), "").unwrap();
    host.call(
        "send",
        json!({"botId": bot2, "taskId": task2_id, "text": "Also update iOS strings", "clientNonce": "t2-n1"}),
    )
    .await;
    let deadline = Instant::now() + Duration::from_secs(30);
    let prompt2 = loop {
        if let Ok(raw) = std::fs::read_to_string(proj2.join("standin2.jsonl"))
            && let Some(p) = raw
                .lines()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .rfind(|r| r["method"] == "session/prompt")
        {
            break p["params"]["prompt"][0]["text"].as_str().unwrap().to_owned();
        }
        assert!(Instant::now() < deadline, "standin2 never got turn 2 prompt");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let after_profile = prompt2.split_once("</bot_profile>").map_or(prompt2.as_str(), |(_, rest)| rest);
    assert!(after_profile.contains("<handoff>"), "{after_profile}");
    assert!(!after_profile.contains("You worked on"), "no duplicate work::picked_up: {after_profile}");
    assert_eq!(after_profile.matches("Build the MCP card").count(), 1, "turn 1 brief once: {after_profile}");
    assert_eq!(after_profile.matches("primary2 answered").count(), 1, "turn 1 reply once: {after_profile}");
    assert_eq!(after_profile.matches("Also update iOS strings").count(), 1, "turn 2 message once: {after_profile}");
    assert!(after_profile.contains("Files changed:\n- a.txt (created)"), "{after_profile}");
    assert!(after_profile.contains("Last progress note:\n- \"Edited a.txt\""), "{after_profile}");
}

#[tokio::test]
async fn a_switch_after_a_move_to_its_own_folder_says_so_and_names_the_agent_left() {
    let mut host = Host::start().await;
    let bot = relay_bot(&host).await;
    host.reply(&bot, "Fix the login tests").await;

    moved_home(&mut host, &bot).await;
    host.call("updateBot", json!({"id": bot, "backend": "codex", "command": agent("standin")})).await;
    wait_for(&host, &bot, "pending line", manual).await;
    host.reply(&bot, "And the signup tests").await;
    let prompt = last_prompt(&host, &bot, "standin");
    assert!(prompt.contains("<handoff>") && prompt.contains("Fix the login tests"), "{prompt}");
    assert!(prompt.contains("another agent") && !prompt.contains("another working folder"), "{prompt}");
    let history = host.call("history", json!({"botId": bot})).await;
    assert_eq!(history["entries"].as_array().unwrap().iter().filter(|e| manual(e)).count(), 1, "{history}");
}

#[tokio::test]
async fn a_new_session_after_a_move_to_its_own_folder_carries_nothing() {
    let mut host = Host::start().await;
    let bot = relay_bot(&host).await;
    host.reply(&bot, "Fix the login tests").await;

    moved_home(&mut host, &bot).await;
    host.call("newSession", json!({"botId": bot})).await;
    host.reply(&bot, "Fresh start").await;
    let prompt = last_prompt(&host, &bot, "primary");
    assert!(!prompt.contains("<handoff>") && !prompt.contains("Fix the login tests"), "{prompt}");
}

async fn relay_bot(host: &Host) -> String {
    let bot =
        json!({"name": "Relay", "backend": "custom", "command": agent("primary"), "connectors": [], "notify": false});
    host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned()
}

/// A line of a switch the user made.
fn manual(e: &Value) -> bool {
    e["data"]["agentSwitch"]["manual"] == true
}

/// A line of a switch the user made, in `state`.
fn state(e: &Value, state: &str) -> bool {
    manual(e) && e["data"]["agentSwitch"]["state"] == state
}

/// Fallbacks `s1`…`s5`, each a login of its own (its own command).
fn five_standins(prefix: &str) -> Value {
    json!((1..=5).map(|i| json!({"backend": "codex", "command": agent(&format!("{prefix}{i}"))})).collect::<Vec<_>>())
}

/// No limit on how many fallbacks: past three, the turn still goes down the list one agent at a time, each tried once.
#[tokio::test]
async fn a_long_chain_hands_the_turn_down_every_step_once() {
    let host = Host::start().await;
    let bot = relay_bot(&host).await;
    let saved = host.call("updateBot", json!({"id": bot, "fallbacks": five_standins("s")})).await["bot"].clone();
    assert_eq!(saved["fallbacks"].as_array().map(Vec::len), Some(5), "{saved}");
    let folder = host.home.join("bots").join(&bot).join("workspace");
    for name in ["primary", "s1", "s2", "s3", "s4"] {
        std::fs::write(folder.join(format!("{name}.limit")), "").unwrap();
    }
    host.reply(&bot, "Fix the login tests").await;
    let reply = wait_for(&host, &bot, "reply", |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(reply["data"]["text"], "s5 answered");
    for name in ["s1", "s2", "s3", "s4", "s5"] {
        let prompts =
            host.log(&bot, &format!("{name}.jsonl")).iter().filter(|r| r["method"] == "session/prompt").count();
        assert_eq!(prompts, 1, "{name} is tried once");
    }
    assert_eq!(bot_value(&host, &bot).await["agentStep"]["step"], 5);
}

/// The same for a thread on Thread settings' own chain: its agent and five fallbacks, the last one answering.
#[tokio::test]
async fn a_threads_long_chain_hands_the_turn_down_every_step_once() {
    let host = Host::start().await;
    let bot = relay_bot(&host).await;
    let settings = json!({"id": bot, "threadAgent": {"backend": "codex", "command": agent("t0")}, "threadFallbacks": five_standins("t")});
    let saved = host.call("updateBot", settings).await["bot"].clone();
    assert_eq!(saved["threadFallbacks"].as_array().map(Vec::len), Some(5), "{saved}");
    let folder = host.home.join("project");
    std::fs::create_dir_all(&folder).unwrap();
    for name in ["t0", "t1", "t2", "t3", "t4"] {
        std::fs::write(folder.join(format!("{name}.limit")), "").unwrap();
    }
    let started =
        host.call("startThread", json!({"botId": bot, "text": "Fix the login tests", "setup": {"cwd": folder}}));
    let id = started.await["taskId"].clone();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let work = bot_value(&host, &bot).await["work"].clone();
        if work.as_array().unwrap().iter().any(|t| t["id"] == id && t["status"] == "done") {
            break;
        }
        assert!(Instant::now() < deadline, "the thread never finished: {work}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    for name in ["t1", "t2", "t3", "t4", "t5"] {
        let log = std::fs::read_to_string(folder.join(format!("{name}.jsonl"))).unwrap_or_default();
        assert_eq!(log.matches("\"session/prompt\"").count(), 1, "{name} is tried once");
    }
}

/// A bot set to a model its agent no longer offers works on the agent's default instead of failing every turn
/// (`turn_finished` `no_model` at start): the stored model is cleared and the chat says why.
#[tokio::test]
async fn a_model_the_agent_no_longer_offers_gives_way_to_its_default() {
    let host = Host::start().await;
    let bot = json!({"name": "Dropped", "backend": "custom", "command": common::fixture_command("refusing_model_agent.py", ""),
        "connectors": [], "notify": false, "model": "gone-model", "modelOptions": {"effort": "max"}});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    host.call("send", json!({"botId": bot, "text": "Fix the login tests"})).await;
    wait_for(&host, &bot, "the default model's answer", |e| e["data"]["text"] == "on current-a").await;
    let notice = wait_for(&host, &bot, "a notice", |e| {
        e["data"]["text"].as_str().is_some_and(|t| t.contains("no longer offers gone-model"))
    })
    .await;
    assert_eq!(notice["data"]["style"], "info", "{notice}");
    let saved = bot_value(&host, &bot).await;
    assert!(saved["model"].is_null(), "the refused model is cleared: {saved}");
    assert_eq!(saved["modelOptions"], json!({}), "with its options: {saved}");
}

#[tokio::test]
async fn antigravity_end_turn_individual_quota_falls_back_with_reset_duration() {
    let host = Host::start().await;
    let bot = json!({
        "name": "Agy", "backend": "antigravity", "command": agent("primary"), "connectors": [],
        "notify": false, "fallbacks": [{"backend": "codex", "command": agent("standin")}],
    });
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    std::fs::write(host.workspace(&bot).join("primary.agy_quota"), "").unwrap();

    let before_ms = chrono::Utc::now().timestamp_millis();
    host.reply(&bot, "Check PR status").await;
    let reply = wait_for(&host, &bot, "fallback reply", |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(reply["data"]["text"], "standin answered", "{reply}");

    let line = wait_for(&host, &bot, "switch line", |e| e["data"]["agentSwitch"].is_object()).await;
    let switch = &line["data"]["agentSwitch"];
    assert_eq!((switch["from"].as_str(), switch["to"].as_str()), (Some("antigravity"), Some("codex")));
    assert_eq!(switch["reason"], "usageLimit");
    let resets_at = switch["resetsAt"].as_i64().expect("resetsAt parsed from Resets in 3h50m12s");
    let wait_ms = resets_at - before_ms;
    assert!(
        wait_ms > (3 * 3600 + 45 * 60) * 1000 && wait_ms < 4 * 3600 * 1000,
        "rest should match 3h50m12s, not default 1h: {wait_ms}ms ({line})"
    );

    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().expect("entries is a list");
    assert!(
        !entries.iter().any(|e| e["kind"] == "agent"
            && e["data"]["text"].as_str().is_some_and(|t| t.contains("Individual quota reached"))),
        "quota notice must not be saved as an agent reply: {history}"
    );
    let resting = &bot_value(&host, &bot).await["resting"][0];
    assert_eq!(resting["reason"], "usageLimit");
    assert_eq!(resting["until"].as_i64(), Some(resets_at));
}

#[tokio::test]
async fn antigravity_out_of_its_third_party_quota_falls_back_and_rests_until_the_reset() {
    let host = Host::start().await;
    let bot = json!({
        "name": "AgyClaude", "backend": "antigravity", "command": agent("primary"), "connectors": [],
        "notify": false, "fallbacks": [{"backend": "codex", "command": agent("standin")}],
    });
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    std::fs::write(host.workspace(&bot).join("primary.agy_quota"), "Third-party quota reached.").unwrap();

    host.reply(&bot, "Check PR status").await;
    let reply = wait_for(&host, &bot, "a final reply", |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(reply["data"]["text"], "standin answered", "{reply}");
    let line = wait_for(&host, &bot, "switch line", |e| e["data"]["agentSwitch"].is_object()).await;
    assert_eq!(line["data"]["agentSwitch"]["reason"], "usageLimit", "{line}");
    let resting = &bot_value(&host, &bot).await["resting"][0];
    assert_eq!(resting["until"], line["data"]["agentSwitch"]["resetsAt"], "{resting}");
    assert!(resting["until"].is_i64(), "the notice's reset time: {resting}");
}

#[tokio::test]
async fn antigravity_mid_turn_individual_quota_hands_over_work_without_leaking_notice() {
    let host = Host::start().await;
    let bot = json!({
        "name": "AgyMid", "backend": "antigravity", "command": agent("primary"), "connectors": [],
        "notify": false, "fallbacks": [{"backend": "codex", "command": agent("standin")}],
    });
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    std::fs::write(host.workspace(&bot).join("primary.agy_quota_mid"), "").unwrap();

    let before_ms = chrono::Utc::now().timestamp_millis();
    host.reply(&bot, "Finish PR checks").await;
    let reply = wait_for(&host, &bot, "fallback reply", |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(reply["data"]["text"], "standin answered", "{reply}");

    let line = wait_for(&host, &bot, "switch line", |e| e["data"]["agentSwitch"].is_object()).await;
    assert_eq!(line["data"]["agentSwitch"]["reason"], "usageLimit");
    let resets_at = line["data"]["agentSwitch"]["resetsAt"].as_i64().expect("resetsAt parsed from 3h35m26s");
    let wait_ms = resets_at - before_ms;
    assert!(
        wait_ms > (3 * 3600 + 30 * 60) * 1000 && wait_ms < (3 * 3600 + 45 * 60) * 1000,
        "rest should match 3h35m26s: {wait_ms}ms"
    );

    let prompt = last_prompt(&host, &bot, "standin");
    assert!(prompt.contains("partway through this turn"), "{prompt}");
    assert!(prompt.contains("Files changed:\n- a.txt (created)"), "{prompt}");
    assert!(prompt.contains("CI checks still running."), "prior progress note kept: {prompt}");
    assert!(!prompt.contains("Individual quota reached"), "quota notice must not leak into takeover: {prompt}");

    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().expect("entries is a list");
    assert!(
        !entries.iter().any(|e| e["kind"] == "agent"
            && e["data"]["text"].as_str().is_some_and(|t| t.contains("Individual quota reached"))),
        "quota notice must not pollute the prior text entry: {history}"
    );
}

#[tokio::test]
async fn antigravity_prose_quoting_quota_notice_does_not_trigger_fallback() {
    let host = Host::start().await;
    let bot = json!({
        "name": "AgyProse", "backend": "antigravity", "command": agent("primary"), "connectors": [],
        "notify": false, "fallbacks": [{"backend": "codex", "command": agent("standin")}],
    });
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    std::fs::write(host.workspace(&bot).join("primary.agy_quota_prose"), "").unwrap();

    host.reply(&bot, "Explain the quota bug").await;
    let reply = wait_for(&host, &bot, "normal reply", |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    let text = reply["data"]["text"].as_str().expect("reply text");
    assert!(text.contains("Individual quota reached"), "quoted chunk preserved: {text}");
    assert!(text.contains("This reply only quotes it."), "trailing prose preserved: {text}");

    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().expect("entries is a list");
    assert!(!entries.iter().any(|e| e["data"]["agentSwitch"].is_object()), "no false fallback: {history}");
    assert_eq!(bot_value(&host, &bot).await["resting"], json!([]), "antigravity must not rest");
}

#[tokio::test]
async fn antigravity_end_turn_quota_without_fallback_fails_turn_instead_of_finishing() {
    let host = Host::start().await;
    let bot = json!({
        "name": "AgySolo", "backend": "antigravity", "command": agent("primary"), "connectors": [],
        "notify": false,
    });
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    std::fs::write(host.workspace(&bot).join("primary.agy_quota"), "").unwrap();

    host.call("send", json!({"botId": bot, "text": "Check status"})).await;
    let notice = wait_for(&host, &bot, "error notice", |e| e["data"]["style"] == "error").await;
    assert!(
        notice["data"]["text"].as_str().is_some_and(|t| t.contains("Individual quota reached")),
        "error notice names quota failure: {notice}"
    );
    assert_eq!(notice["data"]["addFallback"], true, "offers adding a fallback: {notice}");
    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().expect("entries is a list");
    assert!(
        !entries.iter().any(|e| e["kind"] == "agent" && e["data"]["final"] == true),
        "must not emit a final agent reply: {history}"
    );
}

#[tokio::test]
async fn antigravity_thread_mid_turn_quota_falls_back_to_codex_instead_of_finishing_task() {
    let host = Host::start().await;
    let proj = host.home.join("proj-agy");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(proj.join("primary.agy_quota_mid"), "").unwrap();

    let bot = json!({
        "name": "AgyThread", "backend": "antigravity", "command": agent("primary"), "connectors": [],
        "notify": false, "fallbacks": [{"backend": "codex", "command": agent("standin")}],
    });
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let started =
        host.call("startThread", json!({"botId": bot, "text": "Wait for CI and merge", "setup": {"cwd": proj}})).await;
    let task_id = started["taskId"].clone();
    let deadline = Instant::now() + Duration::from_secs(30);
    let task = loop {
        let work = bot_value(&host, &bot).await["work"].clone();
        if let Some(t) = work.as_array().unwrap().iter().find(|t| t["id"] == task_id && t["status"] == "done") {
            break t.clone();
        }
        assert!(Instant::now() < deadline, "thread never finished: {work}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(task["result"].as_str(), Some("standin answered"), "task report must come from Codex: {task}");
    let standin_log = std::fs::read_to_string(proj.join("standin.jsonl")).expect("codex ran");
    assert!(standin_log.contains("CI checks still running."), "{standin_log}");
    assert!(!standin_log.contains("Individual quota reached"), "{standin_log}");
}

/// A turn the host starts in the bot's chat with no message of the user's (here a follow-up the bot set) moves to the
/// next agent too, which hears what it was about.
#[tokio::test]
async fn a_follow_up_out_of_usage_moves_to_the_next_agent() {
    let mut host = Host::start().await;
    let bot = relay_bot(&host).await;
    let fallbacks = json!([{"backend": "codex", "command": agent("standin")}]);
    host.call("updateBot", json!({"id": bot, "fallbacks": fallbacks})).await;
    host.reply(&bot, "Watch the build").await;
    let note = json!({"minutes": 1, "note": "Check the build"});
    host.call("routineCall", json!({"botId": bot, "name": "follow_up", "arguments": note})).await;
    std::fs::write(host.workspace(&bot).join("primary.limit"), "").expect("write the flag file");
    // It came due while the computer was off.
    host.restart(|home| {
        let db = rusqlite::Connection::open(home.join("codync.db")).expect("open the host's store");
        let due = "UPDATE kv SET v = json_set(v, '$.follow_ups[0].at', 0) WHERE k = 'routines.v1'";
        assert_eq!(db.execute(due, []).expect("write the host's store"), 1);
    })
    .await;
    wait_for(&host, &bot, "the fallback's reply", |e| e["data"]["text"] == "standin answered").await;
    let heard = last_prompt(&host, &bot, "standin");
    assert!(heard.contains("Check the build") && heard.contains("Watch the build"), "{heard}");
}

#[tokio::test]
async fn a_removed_fallback_readded_after_new_session_never_resumes_the_old_chat() {
    let host = Host::start().await;
    let fallbacks = json!([{"backend": "codex", "command": agent("standin")}]);
    let cfg = json!({"name":"Relay","backend":"custom","command":agent("primary"),
        "connectors":[],"notify":false,"fallbacks":fallbacks});
    let bot = host.call("createBot", cfg).await["bot"]["id"].as_str().unwrap().to_owned();
    let folder = host.home.join("bots").join(&bot).join("workspace");
    std::fs::write(folder.join("primary.limit"), "").unwrap();
    host.reply(&bot, "First conversation").await;
    assert!(last_prompt(&host, &bot, "standin").contains("First conversation"));
    host.call("updateBot", json!({"id":bot,"fallbacks":[]})).await;
    host.call("newSession", json!({"botId":bot})).await;
    host.call("updateBot", json!({"id":bot,"fallbacks":fallbacks})).await;
    host.reply(&bot, "Fresh conversation").await;
    let log = host.log(&bot, "standin.jsonl");
    assert!(last_prompt(&host, &bot, "standin").contains("Fresh conversation"));
    assert_eq!(log.iter().filter(|r| r["method"] == "session/resume").count(), 0);
    assert_eq!(log.iter().filter(|r| r["method"] == "session/new").count(), 2);
}
