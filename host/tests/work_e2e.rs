//! A bot's box against a real host and its `chat` MCP server, with a scripted ACP agent: the bot adds tasks, threads
//! take them up to `maxThreads` (each from its brief, in a session of its own), raise their approval cards in the
//! chat and report back as turns there; the user and the bot move, cut in, replace, stop and retry tasks.

#![expect(clippy::unwrap_used, reason = "test code: a panic is the failure report")]

#[path = "work_e2e/skill_delivery.rs"]
mod skill_delivery;
#[path = "work_e2e/startup_skills.rs"]
mod startup_skills;

use codync_agent::acp::Reopen;
use common::host::{Host, fixture_log_entries};
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

async fn wait<T>(what: &str, check: impl AsyncFnMut() -> Option<T>) -> T {
    wait_within(what, Duration::from_secs(30), check).await
}

async fn wait_within<T>(what: &str, within: Duration, mut check: impl AsyncFnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + within;
    loop {
        if let Some(found) = check().await {
            return found;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn history(host: &Host, bot: &str) -> Vec<Value> {
    host.call("history", json!({"botId": bot})).await["entries"].as_array().expect("entries is a list").clone()
}

/// The bot's chat-visible reply that starts with `prefix`, once it is there.
async fn reply(host: &Host, bot: &str, prefix: &str) -> String {
    wait(prefix, async || {
        let entries = history(host, bot).await;
        let found = entries.iter().find(|e| {
            e["kind"] == "agent"
                && e["data"]["final"] == true
                && e["data"]["text"].as_str().is_some_and(|t| t.starts_with(prefix))
        });
        found.map(|e| e["data"]["text"].as_str().expect("text is a string").to_owned())
    })
    .await
}

/// The bot's `work` on the wire.
async fn work(host: &Host, bot: &str) -> Vec<Value> {
    let snapshot = host.snapshot().await;
    let row = snapshot["bots"]
        .as_array()
        .expect("bots is a list")
        .iter()
        .find(|b| b["id"] == bot)
        .expect("the bot is in the snapshot");
    row["work"].as_array().expect("work is a list").clone()
}

/// The bot's task called `title`, once it reads `status`.
async fn task(host: &Host, bot: &str, title: &str, status: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let rows = work(host, bot).await;
        if let Some(row) = rows.iter().find(|i| i["title"] == title && i["status"] == status) {
            return row.clone();
        }
        assert!(Instant::now() < deadline, "timed out waiting for {title} to be {status}: {rows:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// `bot`'s task `title` once `found` picks its row.
async fn wait_for_row(host: &Host, bot: &str, title: &str, found: impl Fn(&Value) -> bool) -> Value {
    wait(&format!("{title}'s row"), async || {
        work(host, bot).await.into_iter().find(|i| i["title"] == title && found(i))
    })
    .await
}

fn id(task: &Value) -> &str {
    task["id"].as_str().expect("id is a string")
}

/// Lets the thread holding on `HOLD:<name>` finish.
fn release(host: &Host, bot: &str, name: &str) {
    std::fs::write(host.workspace(bot).join(format!("release-{name}")), "").expect("write the test file");
}

/// A bot on `work_agent.py` that runs at most `agents` threads at once.
async fn bot_with(host: &Host, agents: u8) -> String {
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.call("updateBot", json!({"id": bot, "maxThreads": agents})).await;
    bot
}

/// The chat-visible `Relayed:` replies, oldest first.
async fn relayed(host: &Host, bot: &str) -> Vec<String> {
    // What the bot said: a settled conversation's line quotes the other side's conclusion, which isn't the bot's.
    let said = history(host, bot).await.into_iter().filter(|e| e["kind"] != "notice");
    let texts = said.filter_map(|e| e["data"]["text"].as_str().map(str::to_owned));
    texts.filter(|t| t.starts_with("Relayed:")).collect()
}

/// The prompts the bot's threads got for `title`, oldest first.
fn task_prompts(host: &Host, bot: &str, title: &str) -> Vec<Value> {
    task_prompts_in(&host.workspace(bot), title)
}

/// The servers the session `prompt` went to was given, by name.
fn servers_of(host: &Host, bot: &str, prompt: &Value) -> Vec<String> {
    let started = host
        .log(bot, "servers.jsonl")
        .into_iter()
        .find(|s| s["session"] == prompt["session"])
        .expect("the prompt's session was logged");
    started["servers"]
        .as_array()
        .expect("servers is a list")
        .iter()
        .map(|s| s.as_str().expect("a string").to_owned())
        .collect()
}

/// The prompts the threads working in `dir` got for `title`, oldest first.
fn task_prompts_in(dir: &Path, title: &str) -> Vec<Value> {
    let named = format!("title=\"{title}\"");
    let of_title = |p: &Value| p["text"].as_str().is_some_and(|t| t.contains("<task_brief ") && t.contains(&named));
    logged(dir, "prompts.jsonl").into_iter().filter(of_title).collect()
}

/// Log `file` once a fixture agent finished writing a line to it: it opens the file (made empty) before it writes.
fn whole_lines(file: &Path) -> Option<String> {
    std::fs::read_to_string(file).ok().filter(|log| log.ends_with('\n'))
}

/// The JSON lines a fixture agent working in `dir` logged to `file` there.
fn logged(dir: &Path, file: &str) -> Vec<Value> {
    let log = std::fs::read_to_string(dir.join(file)).unwrap_or_default();
    fixture_log_entries(&log)
}

/// No client ever hears of a thread as a bot, or of its transcript as a chat's.
async fn no_thread_bot_reached(events: &mut tokio::sync::mpsc::UnboundedReceiver<Value>) -> Vec<String> {
    let mut threads = Vec::new();
    while let Ok(Some(event)) = tokio::time::timeout(Duration::from_millis(300), events.recv()).await {
        let listed = |id: &Value| !id.as_str().unwrap_or_default().starts_with("thread-");
        assert!(event["type"] != "entry" || listed(&event["entry"]["botId"]), "{event}");
        assert!(event["type"] != "bot" || listed(&event["bot"]["id"]), "{event}");
        if event["type"] == "threadEntry" {
            threads.extend(event["thread"].as_str().map(str::to_owned));
        }
    }
    threads
}

#[tokio::test]
async fn a_thread_that_makes_one_call_again_and_again_gets_its_bot_one_watchdog_turn() {
    // The watchdog looks every second here, not every five minutes.
    let host = Host::start_with(&[("CODYNC_WORK_WATCH_SECS", OsStr::new("1"))]).await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    // Spaced out by the bot's watchdog limit (off by default: then every look may wake it).
    host.call("updateBot", json!({"id": bot, "limits": {"watchdogWakes": {"on": true, "at": 60}}})).await;
    host.reply(&bot, "ADD Tail the log|LOOP HOLD:tail").await;

    let looked = reply(&host, &bot, "Watchdog:").await;
    assert_eq!(looked, "Watchdog: it has called \"Read the log\" 6 times in a row");
    // It went on looking meanwhile: the bot is woken for a thread at most once in the limit's 60 minutes.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let woken: Vec<Value> = logged(&host.workspace(&bot), "prompts.jsonl")
        .into_iter()
        .filter(|p| p["text"].as_str().is_some_and(|t| t.contains("<watchdog ")))
        .collect();
    assert_eq!(woken.len(), 1, "{woken:?}");
    let task = task(&host, &bot, "Tail the log", "working").await;
    assert!(woken[0]["text"].as_str().unwrap().contains(&format!("Task \"Tail the log\" ({})", id(&task))));

    release(&host, &bot, "tail");
    reply(&host, &bot, "Relayed: Report Tail the log").await;
}

#[tokio::test]
async fn a_watchdog_turn_that_passes_leaves_nothing_in_the_chat() {
    let host = Host::start_with(&[("CODYNC_WORK_WATCH_SECS", OsStr::new("1"))]).await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    // One wake: unlimited, every one-second look starts another turn and a slow machine's chat is never seen idle.
    host.call("updateBot", json!({"id": bot, "limits": {"watchdogWakes": {"on": true, "at": 60}}})).await;
    host.reply(&bot, "ADD Tail PASS|LOOP HOLD:tail").await;
    let replies = || async {
        let entries = history(&host, &bot).await;
        entries.into_iter().filter(|e| e["kind"] == "agent" && e["data"]["final"] == true).count()
    };
    let before = replies().await;

    wait("the watchdog's turn", async || {
        let prompts = logged(&host.workspace(&bot), "prompts.jsonl");
        prompts.iter().any(|p| p["text"].as_str().is_some_and(|t| t.contains("<watchdog "))).then_some(())
    })
    .await;
    wait("the chat to be idle", async || common::steer::idle(&host, &bot).await.then_some(())).await;
    assert_eq!(replies().await, before, "(pass) says nothing");

    release(&host, &bot, "tail");
    reply(&host, &bot, "Relayed: Report Tail PASS").await;
}

#[tokio::test]
async fn a_task_starts_in_a_fork_and_its_report_comes_back_as_a_turn() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "hello").await;
    let mut events = host.events().await;

    host.reply(&bot, "ADD Fix the login|Find why the redirect drops the path").await;
    let relayed = reply(&host, &bot, "Relayed:").await;
    assert_eq!(relayed, "Relayed: Report Fix the login: briefed; no chat", "its last message reached the chat's turn");

    // The thread's session is a fork of the chat's, told its task (append-only: the chat's history is its prefix);
    // the other fork is the bot's side of its conversation with the thread, which read the report.
    let prompts = host.log(&bot, "prompts.jsonl");
    let chat_session = prompts[0]["session"].as_str().unwrap();
    let thread_prompt = &task_prompts(&host, &bot, "Fix the login")[0];
    let forks = host.log(&bot, "forks.jsonl");
    assert!(forks.iter().all(|f| f["from"] == chat_session), "{forks:?}");
    assert!(forks.iter().any(|f| f["to"] == thread_prompt["session"]), "{forks:?}");
    assert_ne!(thread_prompt["session"], chat_session);
    let text = thread_prompt["text"].as_str().unwrap();
    assert!(text.contains("Find why the redirect drops the path"));
    let words = "<user_words when=\"asked\">\nADD Fix the login|Find why the redirect drops the path\n</user_words>";
    assert!(text.contains(words), "{text}");
    // After the chat's history it copied, its own instructions in a note (its profile is the chat's, above).
    assert!(text.contains("kind=\"forked_chat\"") && text.contains("You are doing one task"), "{text}");
    assert!(!text.contains("<bot_profile>") && !text.contains("Title: Mika"), "{text}");
    // The chat's servers, to the byte: the host refuses at the call what a thread may not do.
    assert_eq!(servers_of(&host, &bot, thread_prompt), servers_of(&host, &bot, &prompts[0]), "its chat's servers");

    // No client lists the thread as a bot or mixes its transcript into a chat.
    let snapshot = host.snapshot().await;
    assert!(snapshot["bots"].as_array().unwrap().iter().all(|b| b["threadOf"].is_null()), "{}", snapshot["bots"]);
    let chat = history(&host, &bot).await;
    assert!(chat.iter().all(|e| !e["data"]["text"].as_str().unwrap_or_default().contains("<task_brief")));

    // The task stays in the box as done, with what its thread reported and the thread that had it.
    let done = task(&host, &bot, "Fix the login", "done").await;
    assert_eq!(done["result"], "Report Fix the login: briefed; no chat");
    assert!(done["wait"].is_null() && done["cutIn"] == false && done["endedAt"].is_i64(), "{done}");
    let threads = no_thread_bot_reached(&mut events).await;
    assert_eq!(
        threads.first().map(String::as_str),
        done["thread"].as_str(),
        "its entries went out as threadEntry events"
    );

    // Its transcript is fetched by the task's thread.
    let details = host.call("threadEntries", json!({"botId": bot, "threadId": done["thread"]})).await;
    assert_eq!(details["thread"]["title"], "Fix the login");
    assert_eq!(details["thread"]["status"], "done");
    let finals: Vec<&str> = details["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "agent" && e["data"]["final"] == true)
        .filter_map(|e| e["data"]["text"].as_str())
        .collect();
    assert_eq!(finals, ["Report Fix the login: briefed; no chat"]);

    host.reply(&bot, "STATUS").await;
    let status = reply(&host, &bot, "Status:").await;
    assert!(status.contains("\"title\":\"Fix the login\"") && status.contains("\"status\":\"done\""), "{status}");
    host.call("dropWork", json!({"botId": bot, "taskId": id(&done)})).await;
    assert_eq!(work(&host, &bot).await, [] as [Value; 0]);
    let gone = host.refused("threadEntries", json!({"botId": bot, "threadId": done["thread"]})).await;
    assert_eq!(gone, "unknown thread", "a thread no task names goes with its transcript");
}

/// The thread's final messages, oldest first.
async fn finals(host: &Host, bot: &str, thread: &Value) -> Vec<String> {
    let details = host.call("threadEntries", json!({"botId": bot, "threadId": thread})).await;
    let entries = details["entries"].as_array().cloned().unwrap_or_default();
    let finals = entries.iter().filter(|e| e["kind"] == "agent" && e["data"]["final"] == true);
    finals.map(|e| e["data"]["text"].as_str().unwrap_or_default().to_owned()).collect()
}

/// #634: a thread that ends its turn while something it started in the background still runs (a review, a CI run it
/// watches) hasn't finished its task: it is in the background phase, its progress line isn't the report, and the work
/// it waits on isn't cut off. Once that work ends the host asks it for its report, once, and that turn's end is the
/// task's.
#[cfg(unix)]
#[tokio::test]
async fn a_task_whose_thread_ends_its_turn_while_its_background_work_runs_is_not_over() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Review|DETACH:review").await;
    let working = task(&host, &bot, "Review", "working").await;
    let thread = working["thread"].clone();
    let pid_file = host.workspace(&bot).join("detached.pid");
    let pid = wait("the background command", async || std::fs::read_to_string(&pid_file).ok()).await;
    let progress = "Report Review: briefed; no chat; started the review, waiting for it to finish";
    wait("the thread's turn to end", async || {
        finals(&host, &bot, &thread).await.contains(&progress.into()).then_some(())
    })
    .await;
    // The box looks again as soon as the turn ends; give it time to.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let now = work(&host, &bot).await.into_iter().find(|i| i["title"] == "Review").unwrap();
    let alive = std::process::Command::new("/bin/kill").args(["-0", pid.trim()]).status().unwrap().success();
    // Looking back at it shows the same phase.
    host.reply(&bot, "RECALL Review").await;
    let recalled = reply(&host, &bot, "Recalled").await;
    release(&host, &bot, "review");
    assert!(recalled.ends_with("| background, next thread"), "{recalled}");
    assert_eq!(now["status"], "working", "its background work still runs, so the task isn't over: {now}");
    assert_eq!((&now["phase"], &now["next"]), (&json!("background"), &json!("thread")), "{now}");
    assert_ne!(now["result"], progress, "a progress line isn't its report");
    assert!(alive, "the work it waits on isn't cut off with its agent");
    let done = task(&host, &bot, "Review", "done").await;
    let report = format!("{progress}\n\nReport Review: it finished, all green");
    assert_eq!(done["result"], report, "its report, asked for once the work ended, starts with its progress: {done}");
    assert!(host.workspace(&bot).join("detached-done").exists());
    let asked = host
        .log(&bot, "prompts.jsonl")
        .into_iter()
        .filter(|p| p["text"].as_str().unwrap_or_default().contains("What you left running has ended"));
    assert_eq!(asked.count(), 1, "asked once for its report");
}

/// #1288: an agent that starts Codync's MCP servers behind a helper process in a session of its own (Freehand does, at a
/// tool's first use) left nothing running for its task: the turn's end is the task's.
#[cfg(unix)]
#[tokio::test]
async fn a_helper_that_wraps_codyncs_server_in_a_session_of_its_own_doesnt_hold_the_task() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Review|WRAP").await;
    let ended = |row: &Value| row["status"] == "done" || row["phase"] == "background";
    let now = wait_for_row(&host, &bot, "Review", ended).await;
    assert_eq!(now["status"], "done", "only Codync's own server still runs: {now}");
    assert!(now["result"].as_str().unwrap_or_default().starts_with("Report Review"), "{now}");
}

/// Work its agent reports running in the background (Claude's adapter, `asyncTasks`, asked for by a thread only)
/// holds its task between turns without a word to the thread: it shows on the task, the agent stays, and the turn the
/// agent begins by itself once that work ends is the thread's, whose last message is the report.
#[cfg(unix)]
#[tokio::test]
async fn a_workflow_its_agent_reports_holds_its_task_until_the_agents_own_turn_reports() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    host.reply(&bot, "ADD Review|WORKFLOW:review").await;
    let working = task(&host, &bot, "Review", "working").await;
    let thread = working["thread"].clone();
    let progress = "Report Review: briefed; no chat; started the workflow, waiting for it to finish";
    wait("the thread's turn to end", async || {
        finals(&host, &bot, &thread).await.contains(&progress.into()).then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let now = work(&host, &bot).await.into_iter().find(|i| i["title"] == "Review").unwrap();
    release(&host, &bot, "review");
    assert_eq!(now["status"], "working", "the workflow still runs: {now}");
    assert_eq!(now["activity"], "Review: diff", "what it does now is the workflow's: {now}");
    let background = &now["background"][0];
    assert_eq!((&background["kind"], &background["name"]), (&json!("workflow"), &json!("code-change")), "{now}");
    let done = task(&host, &bot, "Review", "done").await;
    assert_eq!(done["result"], "Report Review: the workflow passed", "the agent's own turn reported: {done}");
    assert!(done.get("background").is_none(), "{done}");
    let prompts = host.log(&bot, "prompts.jsonl");
    let session = &task_prompts(&host, &bot, "Review")[0]["session"];
    let to_thread = prompts.iter().filter(|p| &p["session"] == session).count();
    assert_eq!(to_thread, 1, "the thread was told nothing more than its task: {prompts:?}");
    let details = host.call("threadEntries", json!({"botId": bot, "threadId": thread})).await;
    let merged = details["entries"].as_array().into_iter().flatten().any(|e| e["data"]["title"] == "git merge");
    assert!(merged, "what the agent did by itself is the thread's: {details}");
    let asked: Vec<bool> = host.log(&bot, "initialize.jsonl").iter().map(|i| i["asyncTasks"] == true).collect();
    assert!(asked.contains(&true) && asked.contains(&false), "a thread asks, the chat doesn't: {asked:?}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_task_follows_a_workflow_in_its_session_while_the_chat_is_busy() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    host.call("updateBot", json!({"id": bot, "maxThreads": 1})).await;
    host.reply(&bot, "ADD Review|WORKFLOW:review").await;
    let first = wait("the thread to wait between turns", async || {
        work(&host, &bot).await.into_iter().find(|i| i["title"] == "Review" && i["activity"] == "Review: diff")
    })
    .await;
    host.reply(&bot, "ADD Follow|Use the review|after=Review").await;
    assert_eq!(task(&host, &bot, "Follow", "waiting").await["wait"], json!({"kind": "after"}));
    host.call("send", json!({"botId": bot, "text": "ADD Hold the chat|Later|hold"})).await;
    task(&host, &bot, "Hold the chat", "waiting").await;

    release(&host, &bot, "review");
    let done = task(&host, &bot, "Review", "done").await;
    assert_eq!(done["result"], "Report Review: the workflow passed");
    let follow = tokio::time::timeout(Duration::from_secs(12), task(&host, &bot, "Follow", "done")).await;
    let Ok(follow) = follow else {
        let tasks = work(&host, &bot).await;
        let follow = tasks.iter().find(|i| i["title"] == "Follow").unwrap();
        let prompts = task_prompts(&host, &bot, "Follow").len();
        panic!("follow-up status {}, wait {}, prompts received {prompts} after 12s", follow["status"], follow["wait"]);
    };
    assert_eq!(follow["thread"], first["thread"]);
    let review_session = task_prompts(&host, &bot, "Review")[0]["session"].clone();
    assert_eq!(task_prompts(&host, &bot, "Follow")[0]["session"], review_session);
    assert!(!common::steer::idle(&host, &bot).await);
    assert_eq!(relayed(&host, &bot).await, [] as [String; 0]);
    eprintln!("The workflow and its follow-up used {review_session} while the chat was busy");
    host.call("stop", json!({"botId": bot})).await;
    relayed_for(&host, &bot, "Review").await;
    relayed_for(&host, &bot, "Follow").await;
    let reports = relayed(&host, &bot).await.join("\n");
    assert_eq!(reports.matches("Report Review:").count(), 1, "{reports}");
    assert_eq!(reports.matches("Report Follow:").count(), 1, "{reports}");
}

/// A compaction only summarizes the conversation: the next message goes to the session as it is, even with memory
/// changed since it opened. Loading it again would stop the agent's process, and the workflow it runs with it.
#[cfg(unix)]
#[tokio::test]
async fn a_compaction_while_a_workflow_runs_leaves_the_session_and_the_workflow_as_they_are() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks claude").await;
    host.reply(&bot, "ADD Review|WORKFLOW:review").await;
    let working = task(&host, &bot, "Review", "working").await;
    let thread = working["thread"].clone();
    wait("the thread's turn to end", async || (!finals(&host, &bot, &thread).await.is_empty()).then_some(())).await;
    let answered = async |words: &str| {
        tell(&host, &bot, &working, words).await;
        let reply = format!("Thread {words}:");
        wait("the thread's answer", async || {
            finals(&host, &bot, &thread).await.iter().any(|f| f.starts_with(&reply)).then_some(())
        })
        .await;
    };
    answered("COMPACT").await;
    host.write_memory(Some(&bot), "food.md", "---\ndescription: Allergic to peanuts\n---\n- No peanuts\n");
    answered("and now").await;

    assert_eq!(host.log(&bot, "loads.jsonl"), [] as [Value; 0], "loading the session again would end the workflow");
    let now = work(&host, &bot).await.into_iter().find(|i| i["title"] == "Review").unwrap();
    assert_eq!(now["background"][0]["name"], "code-change", "the workflow still runs: {now}");
    release(&host, &bot, "review");
    task(&host, &bot, "Review", "done").await;
}

/// The agent hears nothing of a stop of its background work, so no turn of its own follows: the task that waited on
/// the last of it asks its thread for the report.
#[cfg(unix)]
#[tokio::test]
async fn a_stopped_workflow_has_its_thread_asked_for_the_report() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    host.reply(&bot, "ADD Review|WORKFLOW:review STOP").await;
    let working = task(&host, &bot, "Review", "working").await;
    let thread = working["thread"].clone();
    wait("the thread's turn to end", async || (!finals(&host, &bot, &thread).await.is_empty()).then_some(())).await;
    release(&host, &bot, "review");
    let done = task(&host, &bot, "Review", "done").await;
    // Short, after what it said as the work started: the report asked for starts with that.
    assert_eq!(
        done["result"],
        "Report Review: briefed; no chat; started the workflow, waiting for it to finish\n\nReport after the stop",
        "{done}"
    );
}

/// Background work the agent lost track of (#774) is taken as a stop: no turn of its own follows, so the thread is
/// asked for the report and its task doesn't stay in the background phase.
#[cfg(unix)]
#[tokio::test]
async fn a_lost_workflow_has_its_thread_asked_for_the_report() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    host.reply(&bot, "ADD Review|WORKFLOW:review LOST").await;
    let working = task(&host, &bot, "Review", "working").await;
    let thread = working["thread"].clone();
    wait("the thread's turn to end", async || (!finals(&host, &bot, &thread).await.is_empty()).then_some(())).await;
    release(&host, &bot, "review");
    let done = task(&host, &bot, "Review", "done").await;
    assert!(done["result"].as_str().is_some_and(|r| r.ends_with("Report after the stop")), "{done}");
}

/// A turn the agent begins by itself just as the thread's turn ends is part of it: the task ends once both have, with
/// the agent's own turn's last message as the report.
#[cfg(unix)]
#[tokio::test]
async fn a_turn_the_agent_begins_as_its_threads_turn_ends_joins_it() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    host.reply(&bot, "ADD Review|WORKFLOW:review JOIN").await;
    let done = task(&host, &bot, "Review", "done").await;
    assert_eq!(done["result"], "Report Review: the workflow passed", "{done}");
}

/// A turn the agent joins to its thread's turn and that fails fails the task, though that turn itself ended well.
#[cfg(unix)]
#[tokio::test]
async fn a_joined_turn_that_fails_fails_its_task() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    host.reply(&bot, "ADD Review|WORKFLOW:review JOIN TURNFAILS").await;
    let failed = task(&host, &bot, "Review", "failed").await;
    assert_eq!(failed["result"], "its agent failed: its agent's turn failed", "{failed}");
}

/// A turn the agent begins by itself that fails out of usage moves the thread to the fallback, which is told to report,
/// not the task's brief again.
#[cfg(unix)]
#[tokio::test]
async fn an_agents_own_turn_out_of_usage_moves_its_thread_to_the_fallback() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    let fallbacks = json!([{"backend": "codex", "command": relay_agent("standin")}]);
    host.call("updateBot", json!({"id": bot, "fallbacks": fallbacks})).await;
    host.reply(&bot, "ADD Review|WORKFLOW:review TURNLIMIT").await;
    let thread = task(&host, &bot, "Review", "working").await["thread"].clone();
    let progress = "Report Review: briefed; no chat; started the workflow, waiting for it to finish";
    // Its turn over, what comes next is a turn of the agent's own.
    wait("the thread's turn to end", async || {
        finals(&host, &bot, &thread).await.contains(&progress.into()).then_some(())
    })
    .await;
    release(&host, &bot, "review");
    let done = task(&host, &bot, "Review", "done").await;
    assert_eq!(done["result"], "standin answered", "{done}");
    let prompts = host.log(&bot, "standin.jsonl");
    let prompt = prompts.iter().find(|r| r["method"] == "session/prompt").expect("the fallback got a prompt");
    let text = prompt["params"]["prompt"][0]["text"].as_str().expect("text is a string");
    assert!(text.contains("<codync_note kind=\"report_due\">"), "{text}");
}

/// A turn the agent begins by itself that fails out of usage, with no other agent to move to, waits for the reset as a
/// message's turn does: its task goes on then, told to finish instead of failed (#1314).
#[cfg(unix)]
#[tokio::test]
async fn an_agents_own_turn_out_of_usage_waits_for_the_reset_and_goes_on() {
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    host.reply(&bot, "ADD Review|WORKFLOW:review TURNLIMIT").await;
    let thread = task(&host, &bot, "Review", "working").await["thread"].clone();
    wait("the thread's turn to end", async || (!finals(&host, &bot, &thread).await.is_empty()).then_some(())).await;
    release(&host, &bot, "review");

    let waiting = wait_for_row(&host, &bot, "Review", |t| t["wait"]["kind"] == "limitReset").await;
    assert_eq!(waiting["status"], "needsYou", "{waiting}");
    let kept = transcript(&host, &bot, &waiting).await;
    assert!(kept.iter().any(|e| e["data"]["resend"]["state"] == "pending"), "its notice says so: {kept:?}");

    // The limit resets while the host is down.
    host.restart(|home| {
        let db = rusqlite::Connection::open(home.join("codync.db")).expect("open the host's database");
        let now = chrono::Utc::now().timestamp_millis();
        db.execute("UPDATE kv SET v = json_set(v, '$.at', ?1) WHERE k LIKE 'fallback.resend.%'", [now]).expect("moved");
        db.execute("UPDATE kv SET v = json_set(v, '$.until', ?1) WHERE k LIKE 'rest.%'", [now]).expect("moved");
    })
    .await;
    let asked = wait("the request to go on", async || {
        let kept = transcript(&host, &bot, &waiting).await;
        kept.into_iter().find(|e| e["data"]["text"].as_str().is_some_and(|t| t.contains("finish the task")))
    })
    .await;
    assert_eq!(asked["data"]["from"], "host", "{asked}");
    result(&host, &bot, "Review", "Report after the work ended").await;
    let kept = transcript(&host, &bot, &waiting).await;
    assert!(kept.iter().any(|e| e["data"]["resend"]["state"] == "sent"), "{kept:?}");
}

/// A port nothing listens on, for a server the fixture runs (`SERVE:<port>`).
#[cfg(unix)]
fn free_port() -> u16 {
    let start = 20_000 + u16::try_from(uuid::Uuid::new_v4().as_u128() % 10_000).expect("under 10,000 fits a u16");
    (start..32_000)
        .find(|port| std::net::TcpListener::bind(("127.0.0.1", *port)).is_ok())
        .expect("a free port above 20,000")
}

/// A server its agent runs in the background, left listening for the user, doesn't hold its task: the turn's last
/// message is the report.
#[cfg(unix)]
#[tokio::test]
async fn a_server_its_agent_leaves_listening_doesnt_hold_its_task() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    let port = free_port();
    host.reply(&bot, &format!("ADD Serve|SERVE:{port}")).await;
    let done = task(&host, &bot, "Serve", "done").await;
    assert_eq!(done["result"], "Report Serve: briefed; no chat; the dev server runs", "{done}");
}

/// While its task waits on a workflow its agent reports, the bot's `work_status` names it; a Stop ends it with its
/// agent, and an agent that dies meanwhile fails the task.
#[cfg(unix)]
#[tokio::test]
async fn a_task_waiting_on_its_agents_workflow_stops_or_fails_with_its_agent() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    let agent_of = |title: &str| task_prompts(&host, &bot, title)[0]["pid"].to_string();
    let waits = async |title: &str| {
        let thread = task(&host, &bot, title, "working").await["thread"].clone();
        wait("the thread's turn to end", async || (!finals(&host, &bot, &thread).await.is_empty()).then_some(())).await;
    };

    host.reply(&bot, "ADD One|WORKFLOW:one").await;
    waits("One").await;
    host.reply(&bot, "STATUS").await;
    let status = reply(&host, &bot, "Status:").await;
    assert!(status.contains(r#""inBackground":["code-change"]"#), "{status}");
    let one = task(&host, &bot, "One", "working").await;
    host.call("stopWork", json!({"botId": bot, "taskId": id(&one)})).await;
    let agent = agent_of("One");
    common::eventually("its agent to stop", Duration::from_secs(10), async || !common::alive(&agent)).await;
    let stopped = task(&host, &bot, "One", "stopped").await;
    assert!(stopped.get("background").is_none() && stopped["result"].is_null(), "{stopped}");

    host.reply(&bot, "ADD Two|WORKFLOW:two").await;
    waits("Two").await;
    common::kill(&agent_of("Two"));
    let failed = task(&host, &bot, "Two", "failed").await;
    assert_eq!(failed["result"], "its agent stopped while its background work still ran", "{failed}");
}

/// A thread whose report, once asked for, only points back to what it said before ("see above") reports that too: the
/// task's report starts with its progress line.
#[cfg(unix)]
#[tokio::test]
async fn a_report_that_only_points_back_starts_with_what_the_thread_said_before() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Review|DETACH:review AGAIN").await;
    let thread = task(&host, &bot, "Review", "working").await["thread"].clone();
    thread_turn_ended(&host, &bot, &thread).await;
    release(&host, &bot, "review");
    let done = task(&host, &bot, "Review", "done").await;
    let report =
        "Report Review: briefed; no chat; started the review, waiting for it to finish\n\nStill waiting for it";
    assert_eq!(done["result"], report, "{done}");
}

/// A thread whose turn ends with nothing to report, nothing running and nothing it waits on, is asked for its report at
/// once, not at its idle stop; one that still says nothing fails, never done with an empty report.
#[cfg(unix)]
#[tokio::test]
async fn a_thread_that_ends_without_a_report_is_asked_for_it_at_once() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Review|SILENT").await;
    let done = task(&host, &bot, "Review", "done").await;
    assert_eq!(done["result"], "Report Review: asked, so here it is", "{done}");
    let asked = host
        .log(&bot, "prompts.jsonl")
        .into_iter()
        .filter(|p| p["text"].as_str().unwrap_or_default().contains("Your turn ended without a report"));
    assert_eq!(asked.count(), 1, "asked once");

    host.reply(&bot, "ADD Quiet|SILENT MUTE").await;
    let failed = task(&host, &bot, "Quiet", "failed").await;
    assert_eq!(failed["result"], "it ended without a report", "{failed}");
}

/// A thread asked for its report whose turn hangs in a tool call that never ends isn't left working for good: the host
/// stops the turn and the task fails, so its bot hears of it.
#[cfg(unix)]
#[tokio::test]
async fn a_report_turn_that_hangs_is_stopped_and_fails_its_task() {
    let env = [("CODYNC_WORK_WATCH_SECS", OsStr::new("1")), ("CODYNC_WORK_HUNG_SECS", OsStr::new("2"))];
    let host = Host::start_with(&env).await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Review|SILENT HANG").await;
    let failed = task(&host, &bot, "Review", "failed").await;
    assert_eq!(failed["result"], "it ended without a report", "{failed}");
    reply(&host, &bot, "Relayed:").await;
}

/// #634: a message the user wrote to the thread while its turn ran takes the next turn first, with the work it left
/// running still its task's: once that work ends the thread is asked for its report, once, and the task ends with it.
#[cfg(unix)]
#[tokio::test]
async fn a_message_to_a_thread_that_left_work_running_goes_first_and_the_task_still_waits_for_it() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Review|DETACH:review HOLD:slow").await;
    let working = task(&host, &bot, "Review", "working").await;
    let sent = tell(&host, &bot, &working, "also the tests").await;
    assert_eq!(sent["queued"], true, "{sent}");
    release(&host, &bot, "slow");
    let tell_turn = "in this task's thread";
    wait("the user's message to be heard", async || {
        let prompts = host.log(&bot, "prompts.jsonl");
        prompts.iter().any(|p| p["text"].as_str().unwrap_or_default().contains(tell_turn)).then_some(())
    })
    .await;
    let now = work(&host, &bot).await.into_iter().find(|i| i["title"] == "Review").unwrap();
    assert_eq!(now["status"], "working", "{now}");
    release(&host, &bot, "review");
    let asked = "What you left running has ended";
    // The host looks for what a thread left running every 15 s (`DETACHED_EVERY`): a look that still finds it (it
    // ends a moment after `release`, later on a loaded machine) leaves the next one 15 s on, past a 30 s wait.
    let prompts = wait_within("the host to ask for the report", Duration::from_secs(60), async || {
        let prompts = host.log(&bot, "prompts.jsonl");
        prompts.iter().any(|p| p["text"].as_str().unwrap_or_default().contains(asked)).then_some(prompts)
    })
    .await;
    let at = |what: &str| prompts.iter().position(|p| p["text"].as_str().unwrap_or_default().contains(what)).unwrap();
    assert!(at("in this task's thread") < at(asked), "the user's message first: {prompts:?}");
    let pid = |what: &str| &prompts[at(what)]["pid"];
    assert!(pid("<task_brief") == pid(asked) && pid("in this task's thread") == pid(asked), "one agent: {prompts:?}");
    let done = task(&host, &bot, "Review", "done").await;
    assert_eq!(done["result"], "Report Review: it finished, all green", "{done}");
    let asked =
        host.log(&bot, "prompts.jsonl").into_iter().filter(|p| p["text"].as_str().unwrap_or_default().contains(asked));
    assert_eq!(asked.count(), 1, "asked once for its report");
}

/// A compaction may drop where a thread's fork now is from its context: the next message says it again, after a host
/// restart too, and once.
#[tokio::test]
async fn a_compacted_fork_hears_where_it_is_again_even_after_a_restart() {
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Docs|Write them").await;
    let done = task(&host, &bot, "Docs", "done").await;
    let answered = async |host: &Host, words: &str| {
        tell(host, &bot, &done, words).await;
        let reply = format!("Thread {words}:");
        wait("the thread's answer", async || {
            finals(host, &bot, &done["thread"]).await.iter().any(|f| f.starts_with(&reply)).then_some(())
        })
        .await;
    };
    answered(&host, "COMPACT").await;
    // The first prompt with the words is the thread's: its report takes them on to the chat and their conversation.
    let asked = |p: &&Value| p["text"].as_str().unwrap_or_default().contains("COMPACT");
    let session = host.log(&bot, "prompts.jsonl").iter().find(asked).expect("its prompt")["session"].clone();
    // Whether each prompt of the thread's session says where it is.
    let says = |host: &Host| -> Vec<bool> {
        let prompts = host.log(&bot, "prompts.jsonl").into_iter().filter(|p| p["session"] == session);
        prompts.map(|p| p["text"].as_str().unwrap_or_default().contains("kind=\"forked_chat\"")).collect()
    };
    assert_eq!(says(&host), [true, false], "its first message said it");
    host.restart(|_| {}).await;
    answered(&host, "and now").await;
    answered(&host, "once more").await;
    // A host killed as the reply showed, its turn not over yet (how Windows stops one), goes on with that turn first.
    let since = says(&host).split_off(2);
    assert!(since[0], "owed since the compaction: {since:?}");
    assert!(since.len() >= 2 && !since[1..].contains(&true), "said again once: {since:?}");
}

#[tokio::test]
async fn a_thread_begins_as_a_fork_of_its_chat_and_hears_its_own_instructions_after_it() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "Remember the blue theme").await;
    host.reply(&bot, "ADD Update the docs|Rewrite the install steps").await;
    assert_eq!(reply(&host, &bot, "Relayed:").await, "Relayed: Report Update the docs: briefed; no chat");
    let prompt = &task_prompts(&host, &bot, "Update the docs")[0];
    let forks = host.log(&bot, "forks.jsonl");
    assert!(forks.iter().any(|f| f["to"] == prompt["session"]), "a copy of the chat's session: {forks:?}");
    let text = prompt["text"].as_str().unwrap();
    // Its copied history holds the chat's own profile; what it now is comes after it.
    assert!(!text.contains("<bot_profile>"), "{text}");
    assert!(text.contains("began as a copy of your own chat") && text.contains("# Your task"), "{text}");
    assert!(!text.contains("blue theme"), "the chat isn't pasted in: {text}");
}

#[tokio::test]
async fn a_threads_approval_card_is_answered_in_the_chat_and_it_cannot_add_task() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.call("updateBot", json!({"id": bot})).await;
    host.reply(&bot, "ADD Run the suite|PERMISSION then NEST").await;

    let card = wait("the thread's card in the chat", async || {
        history(&host, &bot).await.into_iter().find(|e| e["kind"] == "permission" && e["data"]["status"] == "pending")
    })
    .await;
    let waits = task(&host, &bot, "Run the suite", "needsYou").await;
    assert_eq!(card["data"]["task"], waits["id"], "the card names the task");
    assert_eq!(card["data"]["thread"], json!({"id": waits["thread"], "title": "Run the suite"}));
    assert_eq!(card["data"]["title"], "Run the tests");
    // The chat itself stays free while the thread waits.
    host.reply(&bot, "are you there?").await;

    // What a thread may not do from where it is, whichever server it asks.
    for (method, tool) in [
        ("chatCall", "set_name"),
        ("chatCall", "steer_task"),
        ("chatCall", "recall_task"),
        ("routineCall", "follow_up"),
    ] {
        let refused = host.refused(method, json!({"botId": waits["thread"], "name": tool, "arguments": {}})).await;
        assert!(refused.contains(&format!("{tool} isn't available in a thread")), "{method} {tool}: {refused}");
    }
    // A thread manages the team only as its bot does, and this one doesn't.
    let refused =
        host.refused("manageCall", json!({"botId": waits["thread"], "name": "create_bot", "arguments": {}})).await;
    assert!(refused.contains("may not manage the team"), "{refused}");

    host.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
    let relayed = reply(&host, &bot, "Relayed:").await;
    assert!(relayed.contains("Refused: add_task isn't available in a thread"), "{relayed}");
    assert!(relayed.ends_with("approved"), "{relayed}");
    // Every chat's `chat` server lists `add_task` (one list, so a fork's is its source's): the host refused the call.
    let listed: Vec<bool> = host
        .log(&bot, "listed.jsonl")
        .iter()
        .filter(|l| l["tool"] == "add_task")
        .map(|l| l["listed"].as_bool().unwrap())
        .collect();
    assert_eq!(listed, [true, true]);
}

#[tokio::test]
async fn a_thread_waiting_on_the_user_keeps_its_seat_so_the_ceiling_holds_and_both_report() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.call("updateBot", json!({"id": bot})).await;
    host.reply(&bot, "ADD Asks|PERMISSION:asks").await;
    task(&host, &bot, "Asks", "working").await;
    host.reply(&bot, "ADD Next|HOLD:next").await;
    task(&host, &bot, "Next", "waiting").await;

    // Its card raised, the thread keeps its seat: the next task waits, so the user's answer never takes the bot past
    // its ceiling.
    release(&host, &bot, "asks");
    let card = wait("the thread's card", async || {
        history(&host, &bot).await.into_iter().find(|e| e["kind"] == "permission" && e["data"]["status"] == "pending")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(task(&host, &bot, "Next", "waiting").await["wait"], json!({"kind": "next"}));
    let seats: Vec<(Value, Value)> =
        work(&host, &bot).await.iter().map(|i| (i["title"].clone(), i["seat"].clone())).collect();
    assert_eq!(seats, [(json!("Asks"), json!(true)), (json!("Next"), json!(false))], "one seat, the asking thread's");

    // Answered, it finishes; then the next takes the seat, and each task reports once.
    host.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
    task(&host, &bot, "Asks", "done").await;
    task(&host, &bot, "Next", "working").await;
    release(&host, &bot, "next");
    task(&host, &bot, "Next", "done").await;
    let reports = wait("both reports", async || {
        let relayed = relayed(&host, &bot).await.join(" | ");
        (relayed.matches("Report ").count() == 2).then_some(relayed)
    })
    .await;
    assert!(reports.contains("Report Asks:") && reports.contains("Report Next:"), "{reports}");
}

/// The modes the agent of `bot`'s thread on `title` was switched to, with whether a turn was running then.
fn thread_modes(host: &Host, bot: &str, title: &str) -> Vec<(String, bool)> {
    let Some(session) = task_prompts(host, bot, title).first().map(|p| p["session"].clone()) else { return Vec::new() };
    let switches = host.log(bot, "modes.jsonl").into_iter().filter(|m| m["session"] == session);
    switches.map(|m| (m["mode"].as_str().expect("mode is a string").to_owned(), m["inTurn"] == true)).collect()
}

async fn thread_switched(host: &Host, bot: &str, title: &str, to: &[(&str, bool)]) {
    let to: Vec<(String, bool)> = to.iter().map(|(m, t)| ((*m).to_owned(), *t)).collect();
    wait(&format!("{title}'s thread to switch to {to:?}"), async || {
        (thread_modes(host, bot, title) == to).then_some(())
    })
    .await;
}

/// A thread works in its bot's Approvals as they are now, not as they were when it started: switched while its turn
/// runs, it switches there and then (so a request after it follows the new mode), both to and away from Bypass
/// Permissions, and a thread that starts later opens in the new mode.
#[tokio::test]
async fn a_threads_mode_follows_its_bots_approvals_set_while_it_works() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "modes").await;
    host.call("updateBot", json!({"id": bot, "maxThreads": 2, "mode": "default"})).await;
    let card = async || {
        history(&host, &bot).await.into_iter().find(|e| e["kind"] == "permission" && e["data"]["status"] == "pending")
    };

    // Started in the asking mode, switched to Bypass Permissions before it runs its command: it asks nothing.
    host.reply(&bot, "ADD Quiet|PERMISSION:quiet").await;
    thread_switched(&host, &bot, "Quiet", &[("default", false)]).await;
    host.call("updateBot", json!({"id": bot, "mode": "bypassPermissions"})).await;
    thread_switched(&host, &bot, "Quiet", &[("default", false), ("bypassPermissions", true)]).await;
    release(&host, &bot, "quiet");
    let quiet = task(&host, &bot, "Quiet", "done").await;
    assert!(quiet["result"].as_str().unwrap().ends_with("bypassed"), "{quiet}");
    assert!(card().await.is_none(), "no card while the bot bypasses permissions");

    // A thread started after opens in Bypass Permissions; switched back to asking, its command asks the user.
    host.reply(&bot, "ADD Asks|PERMISSION:asks").await;
    thread_switched(&host, &bot, "Asks", &[("bypassPermissions", false)]).await;
    host.call("updateBot", json!({"id": bot, "mode": "default"})).await;
    thread_switched(&host, &bot, "Asks", &[("bypassPermissions", false), ("default", true)]).await;
    release(&host, &bot, "asks");
    let asked = wait("the thread's card", card).await;
    host.call("respondPermission", json!({"entryId": asked["id"], "optionId": "allow"})).await;
    let asks = task(&host, &bot, "Asks", "done").await;
    assert!(asks["result"].as_str().unwrap().ends_with("approved"), "{asks}");
}

/// A follow-up set while one of the bot's tasks works is still set (the user may have asked for it), and its answer
/// says the task's report comes by itself; once the task has reported, a follow-up's answer says nothing of it.
#[tokio::test]
async fn a_follow_up_set_while_a_task_works_is_set_and_says_its_report_comes_by_itself() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD Build|HOLD:build").await;
    task(&host, &bot, "Build", "working").await;
    let follow_up = async |note: &str| {
        let arguments = json!({"minutes": 30, "note": note});
        host.call("routineCall", json!({"botId": bot, "name": "follow_up", "arguments": arguments})).await
    };
    let set = follow_up("Check the Build task").await;
    assert!(set["followUp"]["id"].is_string(), "{set}");
    let hint = set["hint"].as_str().expect("a hint");
    assert!(hint.contains("\"Build\"") && hint.contains("cancel_follow_up"), "{hint}");

    release(&host, &bot, "build");
    task(&host, &bot, "Build", "done").await;
    let later = follow_up("Check the deploy").await;
    assert!(later.get("hint").is_none(), "{later}");
    assert_eq!(host.call("routines", json!({"botId": bot})).await["followUps"].as_array().unwrap().len(), 2);
}

/// Unlimited (`maxThreads: null`, the default) is kept as null and starts every task at once; at six, the next one waits.
#[tokio::test]
async fn a_bot_with_no_ceiling_starts_every_task_at_once() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    let saved = host.call("updateBot", json!({"id": bot, "maxThreads": null})).await;
    assert!(saved["bot"].get("maxThreads").is_some_and(Value::is_null), "{saved}");
    for n in 1..=7 {
        host.reply(&bot, &format!("ADD T{n}|HOLD:t{n}")).await;
    }
    for n in 1..=7 {
        task(&host, &bot, &format!("T{n}"), "working").await;
    }

    host.call("updateBot", json!({"id": bot, "maxThreads": 6})).await;
    host.reply(&bot, "ADD T8|HOLD:t8").await;
    task(&host, &bot, "T8", "waiting").await;
}

#[tokio::test]
async fn tasks_wait_their_turn_in_order_and_one_moved_first_starts_first() {
    let host = Host::start().await;
    for agents in [0, 100] {
        let bot = host.fixture_bot("Odd", "work_agent.py", "").await;
        let refused = host.refused("updateBot", json!({"id": bot, "maxThreads": agents})).await;
        assert_eq!(refused, "maxThreads is 1 to 99, or null for no limit");
    }
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD One|HOLD:one").await;
    task(&host, &bot, "One", "working").await;
    host.reply(&bot, "ADD Two|HOLD:two").await;
    host.reply(&bot, "ADD Three|HOLD:three").await;
    host.reply(&bot, "ADD Four|quick").await;
    host.reply(&bot, "ADD Five|quick").await;

    let titles = |work: &[Value]| work.iter().map(|i| i["title"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let listed = work(&host, &bot).await;
    assert_eq!(titles(&listed), ["One", "Two", "Three", "Four", "Five"], "the working one, then the waiting in order");
    assert!(listed[1..].iter().all(|i| i["status"] == "waiting" && i["thread"].is_null()), "{listed:?}");
    assert_eq!(listed[1]["wait"], json!({"kind": "next"}));
    assert_eq!(listed[2]["wait"], json!({"kind": "behind", "ahead": 1}));
    assert_eq!(listed[4]["wait"], json!({"kind": "behind", "ahead": 3}));

    // The user moves one first; the bot another, with its tool; a waiting one is dropped.
    host.call("workFirst", json!({"botId": bot, "taskId": id(&listed[2])})).await;
    host.reply(&bot, "STEER first|Four").await;
    host.call("dropWork", json!({"botId": bot, "taskId": id(&listed[4])})).await;
    let refused = host.refused("dropWork", json!({"botId": bot, "taskId": id(&listed[0])})).await;
    assert_eq!(refused, "\"One\" is being worked on: stop it first");
    let refused = host.refused("workFirst", json!({"botId": bot, "taskId": id(&listed[0])})).await;
    assert_eq!(refused, "\"One\" isn't waiting");
    assert_eq!(titles(&work(&host, &bot).await), ["One", "Four", "Three", "Two"]);

    // A place comes free: the first in order takes it, and only that one.
    release(&host, &bot, "one");
    task(&host, &bot, "One", "done").await;
    task(&host, &bot, "Four", "done").await;
    task(&host, &bot, "Three", "working").await;
    assert_eq!(task(&host, &bot, "Two", "waiting").await["wait"], json!({"kind": "next"}));

    // A higher ceiling starts what waits, at once.
    host.call("updateBot", json!({"id": bot, "maxThreads": 2})).await;
    task(&host, &bot, "Two", "working").await;
    release(&host, &bot, "two");
    release(&host, &bot, "three");
    wait("every report", async || (relayed(&host, &bot).await.join(" ").matches("Report ").count() == 4).then_some(()))
        .await;
}

#[tokio::test]
async fn a_task_that_could_not_start_anyway_cuts_nothing_out() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD Slow|HOLD:slow").await;
    let slow = task(&host, &bot, "Slow", "working").await;
    host.reply(&bot, "ADD More|HOLD:more|after=Slow").await;
    let more = task(&host, &bot, "More", "waiting").await;
    assert_eq!(more["wait"], json!({"kind": "after"}));

    // It follows what works, which never gives way to it: closing that session would only make both start over.
    let refused = host.refused("workCutIn", json!({"botId": bot, "taskId": id(&more), "insteadOf": id(&slow)})).await;
    assert_eq!(refused, "\"Slow\" is the work it follows: it starts beside it, so name another to give way");
    host.call("workCutIn", json!({"botId": bot, "taskId": id(&more)})).await;
    // The bot asked for it: it hears why it still waits.
    host.reply(&bot, "STEER now|More").await;
    let steered = reply(&host, &bot, "Steered:").await;
    assert!(steered.contains("\"status\":\"waiting\"") && steered.contains("It still follows"), "{steered}");
    let listed = work(&host, &bot).await;
    let still = listed.iter().find(|i| i["title"] == "Slow").unwrap();
    assert!(still["status"] == "working" && still["thread"] == slow["thread"] && still["cutIn"] == false, "{still}");
    assert_eq!(task(&host, &bot, "More", "waiting").await["wait"], json!({"kind": "after"}));

    release(&host, &bot, "slow");
    let joined = task(&host, &bot, "More", "working").await;
    assert_eq!(joined["thread"], slow["thread"], "in the same session, as it asked");
    release(&host, &bot, "more");
    // One thread, one conversation: its conclusion carries both reports.
    let reports = async || relayed(&host, &bot).await.join(" ").matches("Report ").count();
    wait("both reports", async || (reports().await == 2).then_some(())).await;
}

#[tokio::test]
async fn a_task_that_follows_unfinished_work_cuts_in_beside_it_in_a_thread_of_its_own() {
    let host = Host::start().await;
    let bot = bot_with(&host, 2).await;
    host.reply(&bot, "ADD Slow|HOLD:slow").await;
    let slow = task(&host, &bot, "Slow", "working").await;
    host.reply(&bot, "ADD More|HOLD:more|after=Slow").await;
    assert_eq!(task(&host, &bot, "More", "waiting").await["wait"], json!({"kind": "after"}));

    // A seat is free: it stops following Slow and starts now, beside it.
    host.reply(&bot, "STEER now|More").await;
    let steered = reply(&host, &bot, "Steered:").await;
    assert!(steered.contains("\"taskId\""), "{steered}");
    let more = task(&host, &bot, "More", "working").await;
    assert_ne!(more["thread"], slow["thread"], "in a thread of its own");
    assert_eq!(task(&host, &bot, "Slow", "working").await["thread"], slow["thread"], "nothing gave way");
    release(&host, &bot, "slow");
    release(&host, &bot, "more");
    wait("both reports", async || (relayed(&host, &bot).await.len() == 2).then_some(())).await;
}

#[tokio::test]
async fn a_task_cuts_in_and_the_one_that_gave_way_starts_again_in_a_new_thread() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD Slow|HOLD:slow").await;
    let slow = task(&host, &bot, "Slow", "working").await;
    host.reply(&bot, "ADD Urgent|HOLD:urgent").await;
    let urgent = task(&host, &bot, "Urgent", "waiting").await;
    let mut events = host.events().await;

    let refused = host.refused("workCutIn", json!({"botId": bot, "taskId": id(&urgent), "insteadOf": "nope"})).await;
    assert_eq!(refused, "no such task");
    host.call("workCutIn", json!({"botId": bot, "taskId": id(&urgent), "insteadOf": id(&slow)})).await;
    task(&host, &bot, "Urgent", "working").await;
    let aside = task(&host, &bot, "Slow", "waiting").await;
    assert!(aside["cutIn"] == true && aside["thread"].is_null() && aside["startedAt"].is_null(), "{aside}");
    assert_eq!(aside["wait"], json!({"kind": "next"}));
    wait("the thread that gave way to go", async || {
        let gone = host.post("threadEntries", &json!({"botId": bot, "threadId": slow["thread"]})).await;
        (!gone.0).then_some(())
    })
    .await;

    // The place comes free again: it starts over in a new thread and session, told it was begun before.
    release(&host, &bot, "urgent");
    let again = task(&host, &bot, "Slow", "working").await;
    assert_ne!(again["thread"], slow["thread"]);
    release(&host, &bot, "slow");
    wait("both reports", async || (relayed(&host, &bot).await.len() == 2).then_some(())).await;
    assert_eq!(
        relayed(&host, &bot).await,
        ["Relayed: Report Urgent: briefed; no chat", "Relayed: Report Slow: briefed; no chat; again"]
    );
    let prompts = task_prompts(&host, &bot, "Slow");
    assert_eq!(prompts.len(), 2);
    assert_ne!(prompts[0]["session"], prompts[1]["session"]);
    assert_eq!(task(&host, &bot, "Slow", "done").await["cutIn"], true);
    no_thread_bot_reached(&mut events).await;

    // With a place free, cutting in is moving first; the bot's tool picks who gives way when none is named.
    host.call("updateBot", json!({"id": bot, "maxThreads": 2})).await;
    host.reply(&bot, "ADD A|HOLD:a").await;
    host.reply(&bot, "ADD B|HOLD:b").await;
    task(&host, &bot, "B", "working").await;
    host.reply(&bot, "ADD C|HOLD:c").await;
    host.reply(&bot, "STEER now|C").await;
    task(&host, &bot, "C", "working").await;
    assert!(task(&host, &bot, "B", "waiting").await["cutIn"] == true, "the one that started last gave way");
    task(&host, &bot, "A", "working").await;
}

#[tokio::test]
async fn a_replaced_brief_is_what_the_task_starts_from_waiting_or_working() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD Working|HOLD:never").await;
    let working = task(&host, &bot, "Working", "working").await;
    host.reply(&bot, "ADD Waiting|HOLD:never").await;
    task(&host, &bot, "Waiting", "waiting").await;

    // A waiting task: its brief changes and nothing else.
    host.reply(&bot, "STEER replace|Waiting|a quick look").await;
    reply(&host, &bot, "Steered:").await;
    assert_eq!(task(&host, &bot, "Working", "working").await["thread"], working["thread"]);

    // A working one: its thread's work is closed and it starts again from the new brief, ahead of the waiting.
    host.reply(&bot, "STEER replace|Working|just say so").await;
    wait("both reports", async || (relayed(&host, &bot).await.len() == 2).then_some(())).await;
    assert_eq!(
        relayed(&host, &bot).await,
        ["Relayed: Report Working: briefed; no chat", "Relayed: Report Waiting: briefed; no chat"]
    );
    let again = task(&host, &bot, "Working", "done").await;
    assert_ne!(again["thread"], working["thread"]);
    assert_eq!(again["cutIn"], false);
    let prompts = task_prompts(&host, &bot, "Working");
    assert_eq!(prompts.len(), 2);
    let text = prompts[1]["text"].as_str().unwrap();
    assert!(text.contains(">\njust say so\n</task_brief>") && !text.contains("\nHOLD:never\n"), "{text}");
    assert!(text.contains("<user_words when=\"since\">\nSTEER replace|Working|just say so\n</user_words>"), "{text}");
    let text = task_prompts(&host, &bot, "Waiting")[0]["text"].as_str().unwrap().to_owned();
    assert!(text.contains(">\na quick look\n</task_brief>"), "{text}");

    host.reply(&bot, "STEER replace|Working|too late").await;
    let refused = reply(&host, &bot, "Refused:").await;
    assert_eq!(refused, "Refused: \"Working\" has ended: add new work instead");
}

#[tokio::test]
async fn the_chat_passes_words_on_to_a_task_and_its_one_report_comes_after_them() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "steer").await;
    host.call("updateBot", json!({"id": bot, "maxThreads": 1})).await;
    host.reply(&bot, "ADD Working|HOLD:working").await;
    task(&host, &bot, "Working", "working").await;
    host.reply(&bot, "ADD Waiting|x").await;
    task(&host, &bot, "Waiting", "waiting").await;

    // A waiting task reads it when it starts.
    host.reply(&bot, "TELL Waiting|the API page too").await;
    assert!(reply(&host, &bot, "Told:").await.contains("It reads this when it starts."));
    // A working one: now, into its running turn; or after it, as a turn of its own before it reports.
    host.reply(&bot, "TELL Working|mind the docs|now").await;
    host.reply(&bot, "TELL Working|and the tests").await;
    let told: Vec<String> =
        history(&host, &bot).await.into_iter().filter_map(|e| e["data"]["text"].as_str().map(str::to_owned)).collect();
    assert!(told.iter().any(|t| t.contains("before it reports")), "{told:?}");
    release(&host, &bot, "working");
    task(&host, &bot, "Working", "done").await;
    task(&host, &bot, "Waiting", "done").await;
    wait("both reports", async || (relayed(&host, &bot).await.len() == 2).then_some(())).await;
    assert_eq!(
        relayed(&host, &bot).await,
        ["Relayed: Heard and the tests", "Relayed: Report Waiting: briefed; no chat"],
        "one report a task: the last turn's"
    );
    let heard = logged(&host.workspace(&bot), "prompts.jsonl");
    let in_thread = |t: &&str| t.contains("and the tests") && !t.contains("TELL");
    let relay = heard.iter().find_map(|p| p["text"].as_str().filter(in_thread)).unwrap();
    assert!(relay.contains("Your chat passed this on to you") && !relay.contains("<user_message"), "{relay}");
    let waiting = task_prompts(&host, &bot, "Waiting")[0]["text"].as_str().unwrap().to_owned();
    assert!(waiting.contains("the API page too"), "{waiting}");
}

#[tokio::test]
async fn with_thread_settings_tasks_run_on_the_threads_agent() {
    let host = Host::start().await;
    let bot = bot_with(&host, 2).await;
    let worker = common::fixture_command("work_agent.py", "as=worker");
    host.call("updateBot", json!({"id": bot, "threadAgent": {"backend": "custom", "command": worker}})).await;
    host.reply(&bot, "ADD Fix|x").await;
    wait("its report", async || (relayed(&host, &bot).await.len() == 1).then_some(())).await;
    assert_eq!(relayed(&host, &bot).await, ["Relayed: Report Fix: briefed; no chat; on worker"]);

    // Off: the chat's own agent again.
    host.call("updateBot", json!({"id": bot, "threadAgent": null})).await;
    host.reply(&bot, "ADD Again|x").await;
    wait("its report", async || (relayed(&host, &bot).await.len() == 2).then_some(())).await;
    assert_eq!(relayed(&host, &bot).await[1], "Relayed: Report Again: briefed; no chat");
}

#[tokio::test]
async fn a_task_that_follows_another_runs_in_its_session_when_it_is_done() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD First|HOLD:first").await;
    let first = task(&host, &bot, "First", "working").await;
    host.reply(&bot, "ADD Other|quick").await;
    host.reply(&bot, "ADD Second|more of the same|after=First").await;
    assert_eq!(task(&host, &bot, "Second", "waiting").await["wait"], json!({"kind": "after"}));

    release(&host, &bot, "first");
    wait("every report", async || (relayed(&host, &bot).await.join(" ").matches("Report ").count() == 3).then_some(()))
        .await;
    let reports = relayed(&host, &bot).await.join(" | ");
    assert!(reports.contains("Report First: briefed; no chat"), "{reports}");
    assert!(reports.contains("Report Second: next; no chat"), "{reports}");

    // The same thread and session took it, ahead of the ordinary task that was before it in the box.
    let second = task(&host, &bot, "Second", "done").await;
    assert_eq!(second["thread"], first["thread"]);
    assert_ne!(task(&host, &bot, "Other", "done").await["thread"], first["thread"]);
    let (first, second) = (&task_prompts(&host, &bot, "First")[0], &task_prompts(&host, &bot, "Second")[0]);
    assert_eq!(first["session"], second["session"]);
    let prompts = host.log(&bot, "prompts.jsonl");
    let at = |prompt: &Value| prompts.iter().position(|p| p == prompt).unwrap();
    assert!(at(second) < at(&task_prompts(&host, &bot, "Other")[0]), "it had the place its thread kept");
    // The thread's session is one fork of the chat's: the task that follows goes on in it, forking nothing again.
    let into = host.log(&bot, "forks.jsonl").into_iter().filter(|f| f["to"] == first["session"]).count();
    assert_eq!(into, 1, "one fork of the chat for the thread");

    // Once that thread has ended, a task can't follow into it.
    host.reply(&bot, "ADD Third|more|after=First").await;
    let refused = reply(&host, &bot, "Refused:").await;
    assert_eq!(refused, "Refused: after names no task that is working or waiting: see work_status");
}

#[tokio::test]
async fn a_follow_up_waits_for_a_seat_in_its_kept_thread_and_cuts_in_there() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD Quick|look around").await;
    let quick = task(&host, &bot, "Quick", "done").await;
    host.reply(&bot, "ADD First|HOLD:first").await;
    let first = task(&host, &bot, "First", "working").await;
    host.reply(&bot, "ADD Second|HOLD:second|after=First").await;
    assert_eq!(task(&host, &bot, "Second", "waiting").await["wait"], json!({"kind": "after"}));
    // The user writes to the ended task: it works again past the ceiling, so no seat is free when First is done.
    assert_eq!(tell(&host, &bot, &quick, "once more HOLD:again").await["reopened"], true);
    task(&host, &bot, "Quick", "working").await;

    release(&host, &bot, "first");
    task(&host, &bot, "First", "done").await;
    assert_eq!(task(&host, &bot, "Second", "waiting").await["wait"], json!({"kind": "next"}), "first in line");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(task(&host, &bot, "Second", "waiting").await["wait"], json!({"kind": "next"}), "still");

    // Cut in, the reopened task gives way, and Second goes on in First's thread and session, kept for it.
    host.call("workCutIn", json!({"botId": bot, "taskId": id(&task(&host, &bot, "Second", "waiting").await)})).await;
    let second = task(&host, &bot, "Second", "working").await;
    assert_eq!(second["thread"], first["thread"]);
    let second = wait("Second's prompt", async || task_prompts(&host, &bot, "Second").into_iter().next()).await;
    assert_eq!(task_prompts(&host, &bot, "First")[0]["session"], second["session"]);
    assert_eq!(task(&host, &bot, "Quick", "waiting").await["cutIn"], true, "it gave way");
    release(&host, &bot, "second");
    release(&host, &bot, "again");
    task(&host, &bot, "Second", "done").await;
    task(&host, &bot, "Quick", "done").await;
}

#[tokio::test]
async fn tasks_stop_one_or_all_without_a_report_and_a_stopped_one_is_tried_again() {
    let host = Host::start().await;
    let bot = bot_with(&host, 2).await;
    host.reply(&bot, "ADD One|HOLD:one").await;
    host.reply(&bot, "ADD Two|HOLD:two").await;
    host.reply(&bot, "ADD Three|HOLD:three|after=One").await;
    host.reply(&bot, "ADD Four|HOLD:four").await;
    let one = task(&host, &bot, "One", "working").await;
    task(&host, &bot, "Two", "working").await;

    // One task: its thread stops, and what followed it becomes an ordinary task that takes the place.
    host.call("stopWork", json!({"botId": bot, "taskId": id(&one)})).await;
    let stopped = task(&host, &bot, "One", "stopped").await;
    assert!(stopped["endedAt"].is_i64() && stopped["result"].is_null(), "{stopped}");
    let three = task(&host, &bot, "Three", "working").await;
    assert_ne!(three["thread"], one["thread"]);
    let refused = host.refused("stopWork", json!({"botId": bot, "taskId": id(&one)})).await;
    assert_eq!(refused, "that work has already ended");

    // The bot stops one with its tool; then the user stops all, the waiting too.
    host.reply(&bot, "STEER stop|Two").await;
    task(&host, &bot, "Two", "stopped").await;
    task(&host, &bot, "Four", "working").await;
    host.reply(&bot, "ADD Five|quick").await;
    host.call("stopWork", json!({"botId": bot})).await;
    for title in ["Three", "Four", "Five"] {
        task(&host, &bot, title, "stopped").await;
    }
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(relayed(&host, &bot).await, [] as [String; 0], "the user knows: nothing is reported");

    // Tried again, it waits last and starts in a new thread.
    let refused = host.refused("retryWork", json!({"botId": bot, "taskId": "nope"})).await;
    assert_eq!(refused, "no such task");
    release(&host, &bot, "one");
    host.call("retryWork", json!({"botId": bot, "taskId": id(&one)})).await;
    wait("its report", async || {
        relayed(&host, &bot).await.iter().any(|r| r == "Relayed: Report One: briefed; no chat").then_some(())
    })
    .await;
    let done = task(&host, &bot, "One", "done").await;
    assert_ne!(done["thread"], one["thread"]);
    let gone = host.refused("threadEntries", json!({"botId": bot, "threadId": one["thread"]})).await;
    assert_eq!(gone, "unknown thread");
}

#[tokio::test]
async fn a_task_cut_off_by_a_host_restart_picks_up_and_still_reports() {
    let mut host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD Long one|HOLD:long").await;
    let long = task(&host, &bot, "Long one", "working").await;
    host.reply(&bot, "ADD Next|quick").await;

    host.restart(|_| {}).await;
    // Its thread's actor resumes the turn that was cut off; what that turn says is the report. The box is as it was.
    let relayed = reply(&host, &bot, "Relayed:").await;
    assert!(relayed.contains("Codync restarted"), "{relayed}");
    assert_eq!(task(&host, &bot, "Long one", "done").await["thread"], long["thread"]);
    task(&host, &bot, "Next", "done").await;
}

/// With shims on, a thread's agent works on through the restart: the task finishes in the same turn and reports once.
#[cfg(unix)]
#[tokio::test]
async fn a_task_its_agent_keeps_working_on_across_a_host_restart_reports_once() {
    let mut host = Host::start_with(&[("CODYNC_AGENT_SHIMS", OsStr::new("on"))]).await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD Long one|HOLD:long").await;
    let long = task(&host, &bot, "Long one", "working").await;
    host.reply(&bot, "ADD Next|quick").await;

    host.restart(|_| {}).await;
    release(&host, &bot, "long");
    let report = relayed_for(&host, &bot, "Long one").await;
    assert!(!report.contains("Codync restarted"), "{report}");
    assert_eq!(task(&host, &bot, "Long one", "done").await["thread"], long["thread"]);
    task(&host, &bot, "Next", "done").await;
    let reports = relayed(&host, &bot).await.into_iter().filter(|t| t.contains("Report Long one:")).count();
    assert_eq!(reports, 1);
}

/// A thread between turns, waiting on a long workflow its agent reports, keeps its agent past its idle stop and across
/// a host restart: the idle stop counts from the workflow's end, not from the thread's last turn, so the turn the agent
/// begins by itself once it read the workflow's end (seconds later, as Claude's does) finds it running; and the
/// restart leaves the agent in its shim for the next host. The task ends with that turn's report, nothing said of a
/// restart, and the thread's agent never started twice (2026-12-03: both killed code-change runs mid-task).
#[cfg(unix)]
#[tokio::test]
async fn a_thread_waiting_on_a_long_workflow_outlives_its_idle_stop_and_a_host_restart() {
    let idle = 4;
    let secs = idle.to_string();
    let env = [("CODYNC_AGENT_SHIMS", OsStr::new("on")), ("CODYNC_IDLE_STOP_SECS", OsStr::new(&secs))];
    let mut host = Host::start_with(&env).await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    host.reply(&bot, "ADD Review|WORKFLOW:review GAP:2").await;
    let working = task(&host, &bot, "Review", "working").await;
    thread_turn_ended(&host, &bot, &working["thread"]).await;

    // Past its idle stop many times over while the workflow runs, then a host restart, then past it again.
    tokio::time::sleep(Duration::from_secs(idle * 3)).await;
    host.restart(|_| {}).await;
    tokio::time::sleep(Duration::from_secs(idle * 2)).await;
    let now = work(&host, &bot).await.into_iter().find(|i| i["title"] == "Review").unwrap();
    assert_eq!((&now["status"], &now["background"][0]["name"]), (&json!("working"), &json!("code-change")), "{now}");

    // The workflow ends; the agent's own turn comes seconds later, past the host's next looks at its idle stop.
    release(&host, &bot, "review");
    let done = task(&host, &bot, "Review", "done").await;
    assert_eq!(done["result"], "Report Review: the workflow passed", "the agent's own turn reported: {done}");
    let report = relayed_for(&host, &bot, "Review").await;
    assert!(!report.contains("Codync restarted"), "{report}");
    let prompts = host.log(&bot, "prompts.jsonl");
    let thread = &task_prompts(&host, &bot, "Review")[0]["session"];
    let to_thread = prompts.iter().filter(|p| &p["session"] == thread).count();
    assert_eq!(to_thread, 1, "the thread was told nothing again: {prompts:?}");
    assert_eq!(thread_agents_started(&host, &bot), 1, "the thread's agent never started again");
}

/// A thread whose task still waits keeps its agent across a host restart whatever its agent still reports running:
/// here a command beside the server it left listening (2026-12-03: such a thread's agent stopped with the host,
/// `waits_on_background` being false beside a server, and its task failed as cut off by the restart).
#[cfg(unix)]
#[tokio::test]
async fn a_thread_still_waiting_beside_its_server_keeps_its_agent_across_a_host_restart() {
    let mut host = Host::start_with(&[("CODYNC_AGENT_SHIMS", OsStr::new("on"))]).await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    host.reply(&bot, &format!("ADD Review|SERVE:{} SHELL:tests", free_port())).await;
    let thread = task(&host, &bot, "Review", "working").await["thread"].clone();
    thread_turn_ended(&host, &bot, &thread).await;
    let agent = task_prompts(&host, &bot, "Review")[0]["pid"].to_string();

    host.restart(|_| {}).await;
    assert!(common::alive(&agent), "the thread's agent outlived the host");
    let both = |i: &Value| i["background"].as_array().is_some_and(|b| b.len() == 2);
    let row = wait_for_row(&host, &bot, "Review", both).await;
    assert_eq!(row["status"], "working", "{row}");
    assert_eq!(thread_agents_started(&host, &bot), 1, "no second agent for the thread");
    release(&host, &bot, "tests");
    let done = task(&host, &bot, "Review", "done").await;
    assert_eq!(done["result"], "Report Review: the tests passed", "{done}");
}

/// The `afterEnd` regression (analytics event `thread_agent_turn`, from 2.58.2 on): a command its agent runs in the
/// background beside a server it left listening still holds its task. Before, any listening server let every command
/// go: the turn's progress line became the report, and once the command ended Claude began a turn of its own after the
/// task's end.
#[cfg(unix)]
#[tokio::test]
async fn a_command_beside_its_listening_server_holds_the_task_until_it_ends() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    host.reply(&bot, &format!("ADD Build|SERVE:{} SHELL:tests", free_port())).await;
    let thread = task(&host, &bot, "Build", "working").await["thread"].clone();
    thread_turn_ended(&host, &bot, &thread).await;
    // Its progress line isn't the report: the task waits on the tests.
    let row = wait_for_row(&host, &bot, "Build", |i| i["status"] != "working" || i["phase"] == "background").await;
    assert_eq!((&row["status"], &row["phase"]), (&json!("working"), &json!("background")), "{row}");
    release(&host, &bot, "tests");
    let done = task(&host, &bot, "Build", "done").await;
    assert_eq!(done["result"], "Report Build: the tests passed", "{done}");
}

/// A server that began listening only after its thread's turn ended still holds no task: once the command beside it
/// is stopped, the thread is asked for its report (a server count kept from the turn's end left it working).
#[cfg(unix)]
#[tokio::test]
async fn a_stopped_command_beside_a_server_that_listened_late_has_its_thread_asked_for_the_report() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    let port = free_port();
    host.reply(&bot, &format!("ADD Late|SERVE:{port} LATE SHELL:tests STOP")).await;
    let thread = task(&host, &bot, "Late", "working").await["thread"].clone();
    thread_turn_ended(&host, &bot, &thread).await;
    release(&host, &bot, "serve");
    let listens = async || std::net::TcpStream::connect(("127.0.0.1", port)).is_ok();
    common::eventually("the server to listen", Duration::from_secs(10), listens).await;
    release(&host, &bot, "tests");
    let done = task(&host, &bot, "Late", "done").await;
    assert!(done["result"].as_str().is_some_and(|r| r.ends_with("Report after the stop")), "{done}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_kept_thread_waits_for_its_independent_reply_then_asks_for_the_pending_report_once() {
    let mut host = Host::start_with(&[("CODYNC_AGENT_SHIMS", OsStr::new("on"))]).await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    host.reply(&bot, "ADD Review|WORKFLOW:review STOP SIBLING:reply").await;
    let thread = task(&host, &bot, "Review", "working").await["thread"].clone();
    thread_turn_ended(&host, &bot, &thread).await;
    let agent = task_prompts(&host, &bot, "Review")[0]["pid"].to_string();
    let pending = |row: &Value| row["phase"] == "background" && row.get("background").is_none();
    release(&host, &bot, "review");
    wait_for_row(&host, &bot, "Review", pending).await;

    host.restart(|_| {}).await;
    wait_for_row(&host, &bot, "Review", pending).await;
    // Give the scheduler a tick with the report already due but the reply still live.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let row = task(&host, &bot, "Review", "working").await;
    assert!(pending(&row), "the live reply still holds the pending report: {row}");
    assert!(common::alive(&agent), "the shim kept the live reply in the same agent");

    release(&host, &bot, "reply");
    let done = task(&host, &bot, "Review", "done").await;
    assert!(
        done["result"].as_str().is_some_and(|text| text.ends_with("\n\nReport after the stop")),
        "the original report reason reached the thread: {done}"
    );
    let details = host.call("threadEntries", json!({"botId": bot, "threadId": thread})).await;
    let requests = details["entries"].as_array().into_iter().flatten().filter(|e| {
        e["data"]["from"] == "host"
            && e["data"]["text"].as_str().is_some_and(|text| text.contains("waiting for your report"))
    });
    assert_eq!(requests.count(), 1);
}

/// A thread whose agent's background work ended, with no turn of its own coming after it, isn't left working with
/// nothing behind it (which the hourly look would then fail as lost): the thread is asked for its report, in the same
/// agent, without waiting for its idle stop.
#[cfg(unix)]
#[tokio::test]
async fn a_thread_whose_agent_never_takes_up_its_ended_work_is_asked_for_its_report() {
    let host = Host::start_with(&[("CODYNC_OWN_TURN_WAIT_SECS", OsStr::new("2"))]).await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    // Its own turn comes long after the workflow's end: the idle stop comes first.
    host.reply(&bot, "ADD Review|WORKFLOW:review GAP:60").await;
    let working = task(&host, &bot, "Review", "working").await;
    thread_turn_ended(&host, &bot, &working["thread"]).await;
    release(&host, &bot, "review");
    let done = task(&host, &bot, "Review", "done").await;
    // Short, after what it said as the work started: the report asked for starts with that.
    assert_eq!(
        done["result"],
        "Report Review: briefed; no chat; started the workflow, waiting for it to finish\n\nReport after the work ended",
        "{done}"
    );
    assert_eq!(thread_agents_started(&host, &bot), 1, "its agent kept running");
}

/// Waits for `thread`'s turn to end.
#[cfg(unix)]
async fn thread_turn_ended(host: &Host, bot: &str, thread: &Value) {
    wait("the thread's turn to end", async || (!finals(host, bot, thread).await.is_empty()).then_some(())).await;
}

/// How many agents started for `bot`'s threads (those that report background work).
#[cfg(unix)]
/// How many agent processes served `bot`'s threads: those that took a task's brief, or a later prompt in its session
/// (a conversation's side session, also a thread's kind of row, isn't one).
fn thread_agents_started(host: &Host, bot: &str) -> usize {
    let prompts = host.log(bot, "prompts.jsonl");
    let briefed = |p: &Value| p["text"].as_str().is_some_and(|t| t.contains("<task_brief "));
    let sessions: Vec<&Value> = prompts.iter().filter(|p| briefed(p)).map(|p| &p["session"]).collect();
    let mut pids: Vec<&Value> =
        prompts.iter().filter(|p| sessions.contains(&&p["session"])).map(|p| &p["pid"]).collect();
    pids.sort_by_key(ToString::to_string);
    pids.dedup();
    pids.len()
}

#[tokio::test]
async fn a_task_whose_agent_cannot_start_says_so_and_lets_the_next_start() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "hello").await;
    let no_start = host.home.join("bots").join(&bot).join("workspace/no-start");
    std::fs::write(&no_start, "").unwrap();

    host.reply(&bot, "ADD Broken|anything").await;
    // No thread ever started, so no conversation took its report: it comes home as a conclusion of its own.
    reply(&host, &bot, "\"Broken\" did not finish: it could not start").await;
    let shown = history(&host, &bot).await;
    assert!(shown.iter().any(|e| e["data"]["text"].as_str().is_some_and(|t| t.starts_with("Settled with Broken"))));
    let failed = task(&host, &bot, "Broken", "failed").await;
    assert!(failed["result"].as_str().unwrap().starts_with("it could not start"), "{failed}");

    std::fs::remove_file(no_start).unwrap();
    host.reply(&bot, "ADD Next|HOLD:next").await;
    task(&host, &bot, "Next", "working").await;
    host.call("retryWork", json!({"botId": bot, "taskId": id(&failed)})).await;
    assert_eq!(task(&host, &bot, "Broken", "waiting").await["result"], Value::Null);
}

#[tokio::test]
async fn a_deleted_bot_takes_its_tasks_and_threads_with_it() {
    let host = Host::start().await;
    let bot = bot_with(&host, 2).await;
    host.reply(&bot, "ADD One|HOLD:one").await;
    host.reply(&bot, "ADD Two|HOLD:two").await;
    host.reply(&bot, "ADD Three|HOLD:three").await;
    let live = [task(&host, &bot, "One", "working").await, task(&host, &bot, "Two", "working").await];
    task(&host, &bot, "Three", "waiting").await;
    let mut events = host.events().await;

    host.call("deleteBot", json!({"botId": bot})).await;
    for task in live {
        let gone = host.refused("threadEntries", json!({"botId": bot, "threadId": task["thread"]})).await;
        assert_eq!(gone, "unknown thread");
    }
    no_thread_bot_reached(&mut events).await;
}

#[tokio::test]
async fn stopping_the_turn_that_added_a_task_drops_it_before_it_begins() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let nonce = uuid::Uuid::new_v4().to_string();
    host.call("send", json!({"botId": bot, "text": "ADD Never|anything|hold", "clientNonce": nonce})).await;
    let never = task(&host, &bot, "Never", "waiting").await;
    assert_eq!(never["wait"], json!({"kind": "next"}), "it starts when the turn ends");

    host.call("stop", json!({"botId": bot})).await;
    wait("the task to go", async || work(&host, &bot).await.is_empty().then_some(())).await;
    assert_eq!(task_prompts(&host, &bot, "Never"), [] as [Value; 0]);
}

/// A routine of `bot`'s that does what `instruction` says (`work_agent.py`); its id.
async fn routine(host: &Host, bot: &str, name: &str, instruction: &str) -> String {
    let body = json!({"botId": bot, "name": name, "instruction": instruction, "triggers": [{"type": "webhook"}]});
    host.call("saveRoutine", body).await["routine"]["id"].as_str().expect("id is a string").to_owned()
}

/// A run of `bot`'s routine `routine` that reads `status`, once there is one.
async fn run(host: &Host, bot: &str, routine: &str, status: &str) -> Value {
    wait(&format!("a run to be {status}"), async || {
        let runs =
            host.call("routines", json!({"botId": bot})).await["runs"].as_array().expect("runs is a list").clone();
        runs.into_iter().find(|run| run["routineId"] == routine && run["status"] == status)
    })
    .await
}

/// The chat's entries of `kind` whose text starts with `prefix`.
async fn said(host: &Host, bot: &str, kind: &str, prefix: &str) -> Vec<Value> {
    let starts = |e: &Value| e["kind"] == kind && e["data"]["text"].as_str().is_some_and(|t| t.starts_with(prefix));
    history(host, bot).await.into_iter().filter(starts).collect()
}

#[tokio::test]
async fn a_routine_with_a_folder_runs_there_and_fails_once_it_is_gone() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    let folder = std::env::temp_dir().join(format!("codync-routine-folder-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    let relative = json!({"botId": bot, "name": "Nope", "instruction": "PASS", "triggers": [{"type": "webhook"}],
        "folder": "relative/path"});
    assert_eq!(host.refused("saveRoutine", relative).await, "folder must be the full path of an existing folder");
    let body = json!({"botId": bot, "name": "Elsewhere", "instruction": "PASS", "triggers": [{"type": "webhook"}],
        "folder": folder});
    let saved = host.call("saveRoutine", body).await;
    assert_eq!(saved["routine"]["folder"], json!(folder));
    let id = saved["routine"]["id"].as_str().unwrap().to_owned();

    host.call("runRoutine", json!({"botId": bot, "id": id})).await;
    run(&host, &bot, &id, "succeeded").await;
    let there = logged(&folder, "prompts.jsonl");
    assert!(there.iter().any(|p| p["text"].as_str().unwrap().contains("<routine name=\"Elsewhere\">")), "{there:?}");

    common::remove_dir(&folder);
    host.call("runRoutine", json!({"botId": bot, "id": id})).await;
    let failed = run(&host, &bot, &id, "failed").await;
    assert!(failed["detail"].as_str().unwrap().contains("is gone"), "{failed}");
    // Gone, it is kept by a save that leaves it out or sends it unchanged (a drive not mounted); a new one must exist.
    let edit = |folder: Option<Value>| {
        let mut body = json!({"botId": bot, "id": id, "name": "Elsewhere", "instruction": "PASS",
            "triggers": [{"type": "webhook"}]});
        if let Some(folder) = folder {
            body["folder"] = folder;
        }
        body
    };
    assert_eq!(host.call("saveRoutine", edit(None)).await["routine"]["folder"], json!(folder));
    assert_eq!(host.call("saveRoutine", edit(Some(json!(folder)))).await["routine"]["folder"], json!(folder));
    let elsewhere = folder.with_extension("other");
    let refused = host.refused("saveRoutine", edit(Some(json!(elsewhere)))).await;
    assert_eq!(refused, "folder must be the full path of an existing folder");
    // Cleared, it runs in the bot's folder again.
    assert_eq!(host.call("saveRoutine", edit(Some(Value::Null))).await["routine"]["folder"], Value::Null);
}

#[tokio::test]
async fn a_routine_run_is_a_task_and_its_last_message_is_the_routines_message_in_the_chat() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    // With computer use on or not, a run is a task in the box.
    host.call("updateBot", json!({"id": bot, "computer": true})).await;
    host.reply(&bot, "hello").await;
    let digest = routine(&host, &bot, "Digest", "HOLD:digest PROGRESS ASK SEND NEST").await;
    let mut events = host.events().await;

    host.call("runRoutine", json!({"botId": bot, "id": digest})).await;
    let working = task(&host, &bot, "Digest", "working").await;
    assert_eq!(working["source"], json!({"kind": "routine", "id": digest}), "the row says where it came from");
    // Its line is in the chat as a run's is, and the chat itself stays free.
    let line = wait("the run's line", async || said(&host, &bot, "notice", "Routine · Digest").await.pop()).await;
    host.reply(&bot, "are you there?").await;
    // A second routine waits for the bot's one place, like any task.
    let second = routine(&host, &bot, "Second", "PASS").await;
    host.call("runRoutine", json!({"botId": bot, "id": second})).await;
    assert_eq!(task(&host, &bot, "Second", "waiting").await["wait"], json!({"kind": "next"}));

    release(&host, &bot, "digest");
    let result = reply(&host, &bot, "Routine done:").await;
    // What a run may not do in the chat it may not do here, and its progress note is its routine's.
    assert!(result.contains("Progress: {\"ok\":true"), "{result}");
    assert!(result.contains("Refused: request_decision works only in the current turn of your own chat"), "{result}");
    assert!(result.contains("Refused: send_message isn't available in a thread"), "{result}");
    assert!(result.contains("Refused: add_task isn't available in a thread"), "{result}");
    let posted = said(&host, &bot, "agent", "Routine done:").await.remove(0);
    assert_eq!(posted["turn"], line["turn"], "in the turn its line took");
    assert_eq!((&posted["data"]["author"], &posted["data"]["final"]), (&json!(bot), &json!(true)));
    // The silent one ran next, and said nothing.
    run(&host, &bot, &second, "succeeded").await;
    assert_eq!(task(&host, &bot, "Second", "done").await["result"], Value::Null);
    let done = task(&host, &bot, "Digest", "done").await;
    assert!(done["result"].as_str().unwrap().starts_with("Routine done:"), "{done}");

    // The bot took no turn for either: nothing was relayed, and its run's prompt reached a thread as a routine's.
    assert_eq!(relayed(&host, &bot).await, [] as [String; 0]);
    assert_eq!(said(&host, &bot, "agent", "Routine done:").await.len(), 1, "posted once");
    let prompts = host.log(&bot, "prompts.jsonl");
    let ran = prompts.iter().find(|p| p["text"].as_str().unwrap().contains("<routine name=\"Digest\">")).unwrap();
    assert!(ran["text"].as_str().unwrap().contains("<progress_note>\nFrom this routine's earlier runs"), "{ran}");
    assert!(!ran["text"].as_str().unwrap().contains("<task_brief"), "a run's own prompt, not a task's");
    // A run is a thread: its session is a fork of the chat's, told its run after that history.
    assert!(host.log(&bot, "forks.jsonl").iter().any(|f| f["to"] == ran["session"]), "a run forks the chat");
    assert_ne!(ran["session"], prompts[0]["session"], "nor works in the chat's session");
    assert!(ran["text"].as_str().unwrap().contains("running one of your routines"), "a run's instructions: {ran}");
    let servers = servers_of(&host, &bot, ran);
    assert!(servers.contains(&"routines".to_owned()) && servers.contains(&"team".to_owned()), "{servers:?}");
    let threads = no_thread_bot_reached(&mut events).await;
    assert!(threads.iter().any(|thread| Some(thread.as_str()) == done["thread"].as_str()), "its trace is its thread's");

    // The next run reads what this one saved.
    host.call("runRoutine", json!({"botId": bot, "id": digest})).await;
    wait("the second Digest run", async || {
        let prompts = host.log(&bot, "prompts.jsonl");
        prompts.iter().any(|p| p["text"].as_str().unwrap().contains("instructions):\nhandled 1")).then_some(())
    })
    .await;
}

#[tokio::test]
async fn a_routine_task_is_stopped_dropped_and_tried_again_as_its_routine_is() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "hello").await;
    let held = routine(&host, &bot, "Held", "HOLD:held").await;
    let later = routine(&host, &bot, "Later", "HOLD:later").await;

    // Stopping a run's task cancels the run, with no failure line.
    host.call("runRoutine", json!({"botId": bot, "id": held})).await;
    let working = task(&host, &bot, "Held", "working").await;
    host.call("runRoutine", json!({"botId": bot, "id": later})).await;
    let waiting = task(&host, &bot, "Later", "waiting").await;
    // A routine deleted while its run waits takes the run out of the box.
    host.call("deleteRoutine", json!({"botId": bot, "id": later})).await;
    wait("the deleted routine's run to leave", async || {
        work(&host, &bot).await.iter().all(|i| i["id"] != waiting["id"]).then_some(())
    })
    .await;
    host.call("stopWork", json!({"botId": bot, "taskId": id(&working)})).await;
    let stopped = task(&host, &bot, "Held", "stopped").await;
    assert_eq!(run(&host, &bot, &held, "cancelled").await["detail"], "Stopped by user");
    assert_eq!(said(&host, &bot, "notice", "Routine could not finish").await.len(), 0);

    // Try again runs the routine again: a new run and a new task, in the old one's place.
    host.call("retryWork", json!({"botId": bot, "taskId": id(&stopped)})).await;
    let again = task(&host, &bot, "Held", "working").await;
    assert_ne!(again["id"], stopped["id"]);
    assert_eq!(work(&host, &bot).await.iter().filter(|i| i["title"] == "Held").count(), 1);
    // It can't give way to another task, nor take a new brief: it would run twice.
    host.reply(&bot, "ADD Urgent|quick").await;
    let urgent = task(&host, &bot, "Urgent", "waiting").await;
    let refused =
        host.refused("workCutIn", json!({"botId": bot, "taskId": id(&urgent), "insteadOf": id(&again)})).await;
    assert_eq!(refused, "\"Held\" is a routine run or another bot's request: it can't give way, stop it instead");
    host.call("workCutIn", json!({"botId": bot, "taskId": id(&urgent)})).await;
    task(&host, &bot, "Held", "working").await;

    // A run whose agent can't start fails as a run in the chat does, and the box frees its place.
    release(&host, &bot, "held");
    task(&host, &bot, "Urgent", "done").await;
    let no_start = host.home.join("bots").join(&bot).join("workspace/no-start");
    std::fs::write(&no_start, "").unwrap();
    let broken = routine(&host, &bot, "Broken", "anything").await;
    host.call("runRoutine", json!({"botId": bot, "id": broken})).await;
    let failed = task(&host, &bot, "Broken", "failed").await;
    assert!(failed["result"].as_str().unwrap().starts_with("it could not start"), "{failed}");
    let run = run(&host, &bot, &broken, "failed").await;
    assert!(run["detail"].as_str().unwrap().starts_with("Could not start routine:"), "{run}");
    wait("the failure's line", async || said(&host, &bot, "notice", "Routine could not finish").await.pop()).await;
    std::fs::remove_file(no_start).unwrap();
}

#[tokio::test]
async fn a_routine_run_cut_off_by_a_host_restart_picks_up_and_posts_once() {
    let mut host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "hello").await;
    let held = routine(&host, &bot, "Held", "HOLD:held").await;
    host.call("runRoutine", json!({"botId": bot, "id": held})).await;
    let working = task(&host, &bot, "Held", "working").await;

    host.restart(|_| {}).await;
    // Its thread resumes the turn; what that turn says is the routine's message, once.
    let result = reply(&host, &bot, "reply: Codync restarted").await;
    assert!(result.contains("interrupted you mid-turn"), "{result}");
    assert_eq!(task(&host, &bot, "Held", "done").await["thread"], working["thread"]);
    run(&host, &bot, &held, "succeeded").await;
    assert_eq!(said(&host, &bot, "agent", "reply: Codync restarted").await.len(), 1);
    assert_eq!(said(&host, &bot, "notice", "Routine could not finish").await.len(), 0);
    // The agent heard it as Codync's restart note, after the thread's instructions.
    let prompts = host.log(&bot, "prompts.jsonl");
    let resumed = prompts.iter().filter_map(|p| p["text"].as_str()).find(|t| t.contains("Codync restarted")).unwrap();
    let note = &resumed[resumed.rfind("<codync_note").unwrap()..];
    assert!(
        note.starts_with("<codync_note kind=\"restart\">\nCodync restarted") && note.ends_with("\n</codync_note>"),
        "{note}"
    );
}

#[tokio::test]
async fn a_task_added_while_answering_another_bot_reports_to_their_conversation_and_answers_it() {
    let host = Host::start().await;
    let asker = host.fixture_bot("Ada", "work_agent.py", "").await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "hello").await;

    // The asked bot answers in their conversation, and hands the longer work to a thread from there.
    host.reply(&asker, &format!("MESSAGE {bot}|Review the diff NEST")).await;
    let inner = task(&host, &bot, "Inner", "done").await;
    let conversation = inner["group"]["id"].as_str().expect("added from the conversation").to_owned();
    assert_eq!(inner["group"]["name"], "Ada ⇄ Mika");
    // The report came back there, and what the bot said of it is the reply, as a turn of the asker's own.
    let prompt = wait("the reply turn", async || {
        let prompts = host.log(&asker, "prompts.jsonl");
        let reply =
            prompts.iter().find(|p| p["text"].as_str().unwrap().contains("Mika replied to your message_bot request"));
        reply.map(|p| p["text"].as_str().unwrap().to_owned())
    })
    .await;
    assert!(prompt.contains("Relayed:"), "{prompt}");
    assert_eq!(said(&host, &conversation, "agent", "Relayed:").await.len(), 1);
    // The asked bot's own chat holds one row linking there, and none of the work.
    let mut links = said(&host, &bot, "notice", "Review the diff").await;
    // Its side's conclusion has a row of its own, under the conversation's line.
    links.retain(|l| l["data"]["conclusion"].is_null());
    assert_eq!(links.len(), 1, "{links:?}");
    assert_eq!(links[0]["data"]["conversation"]["id"], conversation.as_str());
    assert_eq!(links[0]["data"]["conversation"]["status"], "completed");
    assert_eq!(relayed(&host, &bot).await, [] as [String; 0]);
}

#[tokio::test]
async fn a_thread_asks_the_user_to_choose_and_shares_in_the_chat() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "hello").await;
    host.reply(&bot, "ADD Pick one|ASK then SHARE QUOTE and ARTIFACT").await;

    let card = wait("the thread's choice card in the chat", async || {
        let mut cards = history(&host, &bot).await.into_iter().filter(|e| e["data"]["decision"] == true);
        cards.rfind(|e| e["data"]["status"] == "pending")
    })
    .await;
    let waits = task(&host, &bot, "Pick one", "needsYou").await;
    assert_eq!(card["data"]["task"], waits["id"], "the card names the task");
    assert_eq!(card["data"]["thread"], json!({"id": waits["thread"], "title": "Pick one"}));
    assert_eq!(card["data"]["author"], bot, "to the user it is the bot asking");
    assert!(!card["data"]["text"].as_str().unwrap().contains("Reply with"), "only a press answers it");
    // What the user types meanwhile is for the bot in the chat: it neither answers the card nor ends it.
    host.reply(&bot, "A").await;
    let still = host.call("history", json!({"botId": bot})).await;
    let pending = still["entries"].as_array().unwrap().iter().find(|e| e["id"] == card["id"]).unwrap();
    assert_eq!(pending["data"]["status"], "pending");

    // Its call returned at once: the turn went on to share, and ended with the card open; the task waits for it.
    host.call("respondDecision", json!({"entryId": card["id"], "option": "B"})).await;
    // The choice is the thread's next message, a turn of its own, whose last message is the report.
    reply(&host, &bot, "Relayed: Thread B: same session").await;
    let thread = history(&host, waits["thread"].as_str().unwrap()).await;
    let first = thread
        .iter()
        .find(|e| e["kind"] == "agent" && e["data"]["text"].as_str().is_some_and(|t| t.contains("Asked: ")));
    let first = first.expect("the asking turn's message")["data"]["text"].as_str().unwrap().to_owned();
    assert!(first.contains(r#"Asked: {"asked":true"#) && first.contains("Shared: {\"sent\":true}"), "{first}");
    assert!(first.contains("Published: {"), "{first}");
    let chat = history(&host, &bot).await;
    let answered = chat.iter().find(|e| e["id"] == card["id"]).unwrap();
    assert_eq!((&answered["data"]["status"], &answered["data"]["selected"]), (&json!("answered"), &json!("B")));
    let choice = chat.iter().find(|e| e["kind"] == "user" && e["data"]["decisionId"] == card["id"]).unwrap();
    assert_eq!(choice["data"]["text"], "B", "the user's choice is recorded where they made it");

    // The file and the artifact's card are the bot's messages in the chat, named by the task.
    let file = chat.iter().find(|e| e["data"]["files"].is_array()).expect("the file's message");
    assert_eq!(
        (&file["kind"], &file["data"]["task"], &file["data"]["author"]),
        (&json!("agent"), &waits["id"], &json!(bot))
    );
    assert_eq!(file["data"]["files"][0]["name"], "shared.txt");
    // Its `reply_to` quotes a message of the bot's chat, where the file shows, not of the thread's own (issue #402).
    let asked = chat
        .iter()
        .find(|e| e["kind"] == "user" && e["data"]["text"] == "ADD Pick one|ASK then SHARE QUOTE and ARTIFACT");
    assert_eq!(file["data"]["replyTo"]["id"], asked.expect("the message that added the task")["id"]);
    let stored = host.home.join("bots").join(&bot).join("files").join(file["data"]["files"][0]["id"].as_str().unwrap());
    assert!(stored.exists(), "kept with the bot, not with the thread: {}", stored.display());
    let page = chat.iter().find(|e| !e["data"]["artifact"].is_null()).expect("the artifact's card");
    assert_eq!((&page["data"]["task"], &page["data"]["author"]), (&waits["id"], &json!(bot)));
    let library = host.call("library", json!({"botId": bot})).await;
    assert!(library.to_string().contains("Page"), "the artifact is in the bot's Library: {library}");
}

/// A thread's choice card waits in its bot's chat with no turn running. After a host crash nothing of the thread runs
/// (its task was cut off), so its card isn't left open with no one to take a press.
#[tokio::test]
async fn a_threads_choice_card_never_waits_on_a_thread_a_host_crash_ended() {
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "hello").await;
    host.reply(&bot, "ADD Pick one|ASK").await;
    let pending = async |host: &Host| {
        let mut cards = history(host, &bot).await.into_iter().filter(|e| e["data"]["decision"] == true);
        cards.rfind(|e| e["data"]["status"] == "pending")
    };
    let card = wait("the thread's choice card in the chat", async || pending(&host).await).await;
    let waits = task(&host, &bot, "Pick one", "needsYou").await;
    let thread = waits["thread"].as_str().unwrap().to_owned();
    // Its turn ended with the card open.
    wait("the asking turn's end", async || {
        history(&host, &thread).await.into_iter().find(|e| e["kind"] == "agent" && e["data"]["final"] == true)
    })
    .await;
    host.crash();
    host.restart(|_| {}).await;
    let left = history(&host, &bot).await.into_iter().find(|e| e["id"] == card["id"]).expect("the card");
    assert_eq!(left["data"]["status"], "expired", "no thread runs to take its press: {left}");
    // Its task starts again once, and asks again on a card that works.
    let again = wait("the card asked again", async || pending(&host).await).await;
    host.call("respondDecision", json!({"entryId": again["id"], "option": "B"})).await;
}

/// Words passed on to a thread that waits for the user's choice on its card don't answer it, and the call says so.
#[tokio::test]
async fn words_to_a_thread_waiting_on_its_card_say_the_card_still_waits() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Pick one|ASK").await;
    wait("the thread's choice card", async || {
        let mut cards = history(&host, &bot).await.into_iter().filter(|e| e["data"]["decision"] == true);
        cards.rfind(|e| e["data"]["status"] == "pending")
    })
    .await;
    task(&host, &bot, "Pick one", "needsYou").await;
    host.reply(&bot, "TELL Pick one|hello").await;
    let told = reply(&host, &bot, "Told: ").await;
    assert!(told.contains("waits for the user on a card first"), "{told}");
}

#[tokio::test]
async fn a_threads_choice_card_ends_with_its_task() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Pick one|ASK").await;
    let pending = async || {
        let mut cards = history(&host, &bot).await.into_iter().filter(|e| e["data"]["decision"] == true);
        cards.next_back()
    };
    let card = wait("the card", async || pending().await.filter(|e| e["data"]["status"] == "pending")).await;
    let waits = task(&host, &bot, "Pick one", "needsYou").await;

    // Stopping the chat's own turn is not the thread's: the card still waits. Stopping the task ends it.
    host.call("stop", json!({"botId": bot})).await;
    assert_eq!(pending().await.unwrap()["data"]["status"], "pending");
    host.call("stopWork", json!({"botId": bot, "taskId": id(&waits)})).await;
    wait("the card to expire", async || pending().await.filter(|e| e["data"]["status"] == "expired")).await;
    let late = host.refused("respondDecision", json!({"entryId": card["id"], "option": "A"})).await;
    assert_eq!(late, "that card is already answered or expired");
}

#[tokio::test]
async fn a_threads_edit_memory_is_its_own_turns_so_it_adds_and_never_takes_out() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.write_memory(Some(&bot), "MEMORY.md", "- Likes tea\n- Has two cats\n");
    host.reply(&bot, "hello").await;
    host.reply(&bot, "ADD Notes|HOLD:notes REMEMBER FORGET").await;
    task(&host, &bot, "Notes", "working").await;
    // The chat runs a turn the user started, which may take lines out; the thread's turn is its own, and may not.
    let nonce = uuid::Uuid::new_v4().to_string();
    host.call("send", json!({"botId": bot, "text": "ADD Other|x|hold", "clientNonce": nonce})).await;
    task(&host, &bot, "Other", "waiting").await;
    release(&host, &bot, "notes");
    let done = task(&host, &bot, "Notes", "done").await;
    let result = done["result"].as_str().unwrap();
    assert!(result.contains("Remembered: {\"status\":\"saved\""), "{result}");
    assert!(result.contains("Refused: Only in your own chat with the user can memory lose"), "{result}");
    let main = host.memory_folder(Some(&bot)).join("MEMORY.md");
    assert_eq!(std::fs::read_to_string(main).unwrap(), "- Likes tea\n- Has two cats\n- Works at night\n");
    // The line it added is the bot's, as one added from the chat is.
    let detail = host.call("memoryFile", json!({"botId": bot, "file": "MEMORY.md"})).await;
    assert_eq!(detail["versions"][0]["author"], "bot", "{detail}");
    // It was written in the thread's session, not the chat's: the chat hears of it with its next message, which is
    // the turn that reads the task's conclusion.
    host.call("stop", json!({"botId": bot})).await;
    relayed_for(&host, &bot, "Notes").await;
    let prompts = host.log(&bot, "prompts.jsonl");
    let heard = prompts
        .iter()
        .filter_map(|p| p["text"].as_str())
        .find(|t| t.contains("<conclusion ") && t.contains("Report Notes"))
        .expect("the conclusion's turn");
    assert!(heard.contains("<warm_patch kind=\"memory\">\nMemory updated: your MEMORY.md."), "{heard}");
}

/// git in `dir` alone: a pre-commit hook running these tests sets `GIT_DIR` and `GIT_INDEX_FILE` for the commit
/// being made, which would point every git here at the repository under test's own checkout. The host's own
/// (`host/src/git.rs` `command`) clears the same; this test can't reach it.
fn git_in(dir: &Path) -> std::process::Command {
    let mut cmd = std::process::Command::new("git");
    for (key, _) in std::env::vars_os().filter(|(k, _)| k.to_string_lossy().starts_with("GIT_")) {
        cmd.env_remove(key);
    }
    cmd.current_dir(dir);
    cmd
}

/// Makes `dir` a git repository with one commit, where the fixture's own files are ignored. False where git isn't
/// installed.
fn git_repo(dir: &Path) -> bool {
    std::fs::write(dir.join(".gitignore"), "*.jsonl\nrelease-*\n").expect("write the test file");
    std::fs::write(dir.join("README.md"), "# Repo\n").expect("write the test file");
    let git = |args: &[&str]| git_in(dir).args(args).output().is_ok_and(|out| out.status.success());
    git(&["init", "-q"])
        && git(&["add", "."])
        && git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "first"])
}

/// A bot like [`bot_with`]'s that works in a project folder of its own (not its own folder, where threads never get
/// worktrees), and that folder.
async fn project_bot(host: &Host, agents: u8) -> (String, PathBuf) {
    let dir = host.home.join("projects").join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&dir).expect("create the test folder");
    let bot = bot_with(host, agents).await;
    host.call("updateBot", json!({"id": bot, "cwd": dir})).await;
    (bot, dir)
}

/// The bot's row as a client holds it.
async fn row(host: &Host, bot: &str) -> Value {
    host.snapshot().await["bots"]
        .as_array()
        .expect("bots is a list")
        .iter()
        .find(|b| b["id"] == bot)
        .expect("the bot is in the snapshot")
        .clone()
}

/// The bot's working task called `title`, once it has a worktree.
async fn in_worktree(host: &Host, bot: &str, title: &str) -> Value {
    wait(&format!("{title}'s worktree"), async || {
        let found = work(host, bot).await.into_iter().find(|i| i["title"] == title && i["status"] == "working");
        found.filter(|i| i["worktree"].is_object())
    })
    .await
}

/// The chat's `Relayed:` reply for the task called `title`, once it is there.
async fn relayed_for(host: &Host, bot: &str, title: &str) -> String {
    let report = format!("Report {title}:");
    wait(&format!("{title}'s report"), async || relayed(host, bot).await.into_iter().find(|t| t.contains(&report)))
        .await
}

#[tokio::test]
async fn a_thread_beside_another_in_one_repository_works_in_a_worktree_of_its_own() {
    let host = Host::start().await;
    let (bot, dir) = project_bot(&host, 3).await;
    assert_eq!(row(&host, &bot).await["gitRepo"], false);
    if !git_repo(&dir) {
        return;
    }
    host.reply(&bot, "hello").await;
    let settings = row(&host, &bot).await;
    assert_eq!((&settings["gitRepo"], &settings["threadWorktrees"]), (&json!(true), &json!(true)), "on unless set");
    let branches = || {
        let out = git_in(&dir).args(["branch", "--list", "codync/*"]).output();
        String::from_utf8(out.unwrap().stdout).unwrap()
    };

    // The first thread alone keeps the bot's folder; each one that starts beside it gets a worktree and a branch.
    host.reply(&bot, "ADD First|HOLD:first").await;
    let first = task(&host, &bot, "First", "working").await;
    host.reply(&bot, "ADD Second thread|HOLD:second").await;
    let second = in_worktree(&host, &bot, "Second thread").await;
    host.reply(&bot, "ADD Third|TOUCH HOLD:third").await;
    let third = in_worktree(&host, &bot, "Third").await;
    assert!(task(&host, &bot, "First", "working").await["worktree"].is_null(), "{first}");
    let folder = |task: &Value| PathBuf::from(task["worktree"]["path"].as_str().unwrap());
    assert_eq!(second["worktree"]["branch"], "codync/second-thread");
    assert_eq!(folder(&second), host.home.join("worktrees").join(&bot).join(id(&second)));
    assert_eq!(third["worktree"]["branch"], "codync/third");
    // Its agent runs there, from the folder's commit, and was told so.
    assert!(folder(&second).join("README.md").exists());
    let told =
        wait("the thread's prompt in its worktree", async || whole_lines(&folder(&second).join("prompts.jsonl"))).await;
    assert!(told.contains("You work in a git worktree of your own") && told.contains("codync/second-thread"), "{told}");
    assert_eq!(task_prompts_in(&dir, "Second thread"), [] as [Value; 0], "not in the bot's folder");
    // Its session is a fork of the chat's even from another folder.
    assert_eq!(logged(&folder(&second), "forks.jsonl").len(), 1, "a copy of the chat's session");

    // Nothing changed in it: the worktree and its branch go, and the report says so.
    std::fs::write(folder(&second).join("release-second"), "").unwrap();
    let report = relayed_for(&host, &bot, "Second thread").await;
    let done = task(&host, &bot, "Second thread", "done").await;
    // On Windows a folder a process is still in can't be removed: when the thread's agent hasn't stopped yet, the
    // worktree stays and the report says where.
    let removed = "had no changes and no commits your folder doesn't have, and was removed with its branch";
    if cfg!(windows) && !report.contains(removed) {
        assert!(
            report.contains("branch codync/second-thread") && report.contains("unless its report says it merged them"),
            "{report}"
        );
    } else {
        assert!(report.contains(removed), "{report}");
        assert!(done["worktree"].is_null() && !folder(&second).exists(), "{done}");
        assert!(!branches().contains("codync/second-thread"), "{}", branches());
    }

    // A file it made: both stay, and the report names the branch and the folder for the bot to tell the user.
    std::fs::write(folder(&third).join("release-third"), "").unwrap();
    let report = relayed_for(&host, &bot, "Third").await;
    let place = format!("branch codync/third, in {}", folder(&third).display());
    assert!(report.contains(&place) && report.contains("unless its report says it merged them"), "{report}");
    assert_eq!(task(&host, &bot, "Third", "done").await["worktree"], third["worktree"]);
    assert!(folder(&third).join("made.txt").exists() && branches().contains("codync/third"));
    assert!(!dir.join("made.txt").exists(), "not in the bot's folder");

    // A thread that removed its worktree, as a project's rules may ask once its work is merged (Windows can't remove
    // a folder its process is in): the report says the folder is gone, and nothing points at it any more.
    if !cfg!(windows) {
        host.reply(&bot, "ADD Fourth|HOLD:fourth REMOVE").await;
        let fourth = in_worktree(&host, &bot, "Fourth").await;
        std::fs::write(folder(&fourth).join("release-fourth"), "").unwrap();
        let report = relayed_for(&host, &bot, "Fourth").await;
        assert!(report.contains("on branch codync/fourth, whose folder is gone now"), "{report}");
        assert!(task(&host, &bot, "Fourth", "done").await["worktree"].is_null());

        // A task that follows one whose thread did so goes on in that session, its agent started again in the
        // folder a thread without a worktree works in.
        host.reply(&bot, "ADD Fifth|HOLD:fifth REMOVE").await;
        let fifth = in_worktree(&host, &bot, "Fifth").await;
        host.reply(&bot, "ADD Sixth|TOUCH|after=Fifth").await;
        std::fs::write(folder(&fifth).join("release-fifth"), "").unwrap();
        let report = relayed_for(&host, &bot, "Fifth").await;
        assert!(report.contains("on branch codync/fifth, whose folder is gone now"), "{report}");
        let report = relayed_for(&host, &bot, "Sixth").await;
        assert!(report.contains("Report Sixth: next"), "{report}");
        let sixth = task(&host, &bot, "Sixth", "done").await;
        assert_eq!(sixth["thread"], fifth["thread"]);
        assert!(sixth["worktree"].is_null() && task(&host, &bot, "Fifth", "done").await["worktree"].is_null());
        assert!(dir.join("made.txt").exists() && task_prompts_in(&dir, "Sixth").len() == 1);
        assert_eq!(sixth["folder"], json!(dir), "its thread works there now");
        std::fs::remove_file(dir.join("made.txt")).unwrap();
    }

    // With the switch off, a thread beside another works in the bot's folder as before.
    host.call("updateBot", json!({"id": bot, "threadWorktrees": false})).await;
    host.reply(&bot, "ADD Plain|HOLD:plain").await;
    let plain = task(&host, &bot, "Plain", "working").await;
    wait("its prompt in the bot's folder", async || task_prompts_in(&dir, "Plain").pop()).await;
    assert!(task(&host, &bot, "Plain", "working").await["worktree"].is_null(), "{plain}");
    for name in ["plain", "first"] {
        std::fs::write(dir.join(format!("release-{name}")), "").unwrap();
    }
    task(&host, &bot, "First", "done").await;

    // A project folder that is no repository never gets one, and neither does a bot's own folder, a repository
    // Codync keeps versions in: all the bot's work stays there.
    let (plain, plain_dir) = project_bot(&host, 3).await;
    let own = bot_with(&host, 3).await;
    wait("its own folder to keep versions", async || host.workspace(&own).join(".git").exists().then_some(())).await;
    for (bot, dir) in [(&plain, plain_dir), (&own, host.workspace(&own))] {
        host.reply(bot, "ADD One|HOLD:one").await;
        task(&host, bot, "One", "working").await;
        host.reply(bot, "ADD Two|HOLD:two").await;
        task(&host, bot, "Two", "working").await;
        wait("its prompt in the bot's folder", async || task_prompts_in(&dir, "Two").pop()).await;
        assert!(work(&host, bot).await.iter().all(|i| i["worktree"].is_null()));
    }
    assert_eq!(row(&host, &plain).await["gitRepo"], false);
}

#[tokio::test]
async fn a_bot_lives_at_home_and_sends_work_to_its_projects_by_its_worktree_mode() {
    let host = Host::start().await;
    assert_eq!(host.call("hello", json!({})).await["projects"], true);
    let bot = bot_with(&host, 3).await;
    let projects = host.home.join("projects");
    let (a, b) = (projects.join("a"), projects.join("b"));
    for dir in [&a, &b] {
        std::fs::create_dir_all(dir).unwrap();
        if !git_repo(dir) {
            return;
        }
    }
    // An older app picking a project folder: it becomes the first project, and the bot stays home.
    host.call("updateBot", json!({"id": bot, "cwd": a, "name": "Mika"})).await;
    let settings = row(&host, &bot).await;
    let home = host.workspace(&bot);
    assert_eq!((&settings["cwd"], &settings["projects"]), (&json!(home), &json!([a])));
    assert_eq!((&settings["gitRepo"], &settings["projectGitRepos"]), (&json!(true), &json!([true])));
    assert_eq!((&settings["worktreeMode"], &settings["threadWorktrees"]), (&json!("sideBySide"), &json!(true)));
    host.call("updateBot", json!({"id": bot, "projects": [a, b, a]})).await;
    assert_eq!(row(&host, &bot).await["projects"], json!([a, b]), "each once");
    let missing = projects.join("missing");
    assert!(host.refused("updateBot", json!({"id": bot, "projects": [a, missing]})).await.contains("does not exist"));

    // Side by side counts the threads in one checkout: one in another repository doesn't give it a worktree.
    host.reply(&bot, "ADD In A|HOLD:a").await;
    task(&host, &bot, "In A", "working").await;
    wait("its prompt in the default project", async || task_prompts_in(&a, "In A").pop()).await;
    host.reply(&bot, &format!("ADD In B|HOLD:b|folder={}", b.display())).await;
    wait("its prompt in the folder it names", async || task_prompts_in(&b, "In B").pop()).await;
    assert!(work(&host, &bot).await.iter().all(|i| i["worktree"].is_null()), "one thread in each checkout");
    host.reply(&bot, "ADD Bad|x|folder=projects/b").await;
    reply(&host, &bot, "Refused: folder must be the full path").await;

    // Always: the first thread in a checkout gets one too. An older app's switch, saved with another field, keeps it.
    host.call("updateBot", json!({"id": bot, "worktreeMode": "always"})).await;
    host.call("updateBot", json!({"id": bot, "description": "Ships", "threadWorktrees": true})).await;
    assert_eq!(row(&host, &bot).await["worktreeMode"], "always");
    std::fs::write(a.join("release-a"), "").unwrap();
    task(&host, &bot, "In A", "done").await;
    host.reply(&bot, "ADD First in A|HOLD:c").await;
    let first = in_worktree(&host, &bot, "First in A").await;
    assert_eq!(first["worktree"]["branch"], "codync/first-in-a");
    assert!(task_prompts_in(&a, "First in A").is_empty(), "not in the user's checkout");
    host.call("updateBot", json!({"id": bot, "threadWorktrees": false})).await;
    assert_eq!(row(&host, &bot).await["worktreeMode"], "off");
}

#[tokio::test]
async fn a_bots_own_folder_keeps_a_version_before_and_after_a_turn_and_a_project_folder_none() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let dir = host.workspace(&bot);
    if !git_in(&dir).arg("--version").output().is_ok_and(|out| out.status.success()) {
        return;
    }
    let log = || {
        let out = git_in(&dir).args(["log", "--format=%s"]).output().unwrap();
        String::from_utf8(out.stdout).unwrap().lines().map(str::to_owned).collect::<Vec<_>>()
    };
    let made = "Codync keeps versions of this folder";
    wait("its own folder to become a repository", async || (log() == [made]).then_some(())).await;

    // What changed since is saved before the turn, and what the turn changed (its agent's log) after it.
    std::fs::write(dir.join("notes.md"), "before the turn").unwrap();
    let (project, project_dir) = project_bot(&host, 1).await;
    host.reply(&project, "Tidy up\nthe notes").await;
    host.reply(&bot, "Tidy up\nthe notes").await;
    let saved = wait("the turn's versions", async || Some(log()).filter(|log| log.len() == 3)).await;
    assert_eq!(saved, ["Tidy up", "Before: Tidy up", made]);
    assert!(!project_dir.join(".git").exists(), "a project folder's history is the user's");
}

/// A bot on `work_agent.py` run as Kimi Code, a harness Codync knows (so a sign-in it needs gets a card) that no
/// machine running the tests has installed, with `fallbacks`.
async fn kimi_bot(host: &Host, name: &str, fallbacks: Value) -> String {
    let bot = json!({"name": name, "backend": "kimi", "command": common::fixture_command("work_agent.py", ""),
        "connectors": [], "notify": false, "fallbacks": fallbacks});
    host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned()
}

/// The fixture agent `relay_agent.py <name>`: it answers "<name> answered" and logs its prompts to `<name>.jsonl`.
fn relay_agent(name: &str) -> String {
    common::fixture_command("relay_agent.py", name)
}

/// Writes the flag file `name` in `bot`'s folder (see `work_agent.py`).
fn flag(host: &Host, bot: &str, name: &str) -> PathBuf {
    let path = host.workspace(bot).join(name);
    std::fs::write(&path, "").expect("write the test file");
    path
}

/// The newest entry of `bot`'s chat that `found` picks, once it is there.
async fn entry(host: &Host, bot: &str, what: &str, found: impl Fn(&Value) -> bool) -> Value {
    wait(what, async || history(host, bot).await.into_iter().rev().find(|e| found(e))).await
}

/// The transcript of `task`'s thread.
async fn transcript(host: &Host, bot: &str, task: &Value) -> Vec<Value> {
    let entries = host.call("threadEntries", json!({"botId": bot, "threadId": task["thread"]})).await;
    entries["entries"].as_array().expect("entries is a list").clone()
}

#[tokio::test]
async fn a_threads_sign_in_is_asked_in_the_chat_and_its_task_goes_on_in_the_same_thread_once_signed_in() {
    let host = Host::start().await;
    let bot = kimi_bot(&host, "Mika", json!([])).await;
    host.reply(&bot, "hello").await;
    let signed_out = flag(&host, &bot, "thread-signedout");

    host.reply(&bot, "ADD Login|anything").await;
    let waiting = task(&host, &bot, "Login", "needsYou").await;
    assert_eq!(waiting["activity"], "Needs Kimi Code sign-in");
    // The card is the user's to press, so it is in the chat, marked as the task's, holding its message.
    let card = entry(&host, &bot, "the sign-in card", |e| e["data"]["task"] == waiting["id"]).await;
    let request = &card["data"]["connectionRequest"];
    assert_eq!((request["kind"].as_str(), request["status"].as_str()), (Some("agent"), Some("pending")), "{card}");
    assert_eq!(request["botId"], bot, "the chat's bot, which the apps know");
    assert_eq!(request["entryIds"].as_array().unwrap().len(), 1, "{card}");
    assert_eq!(card["data"]["thread"], json!({"id": waiting["thread"], "title": "Login"}));
    // The thread's own transcript only says where the ask went.
    let asked = transcript(&host, &bot, &waiting).await;
    assert!(asked.iter().any(|e| e["data"]["text"] == "Asked in the chat to sign in to Kimi Code."), "{asked:?}");
    assert!(!asked.iter().any(|e| e["data"]["connectionRequest"].is_object()), "{asked:?}");
    assert_eq!(relayed(&host, &bot).await, [] as [String; 0], "the task isn't over: no report");

    // Signed in (a turn of the agent that ends well says so: here the chat's own), the task's message goes out again
    // to the same thread.
    std::fs::remove_file(signed_out).unwrap();
    host.reply(&bot, "hello again").await;
    let done = task(&host, &bot, "Login", "done").await;
    assert_eq!(done["thread"], waiting["thread"], "the same thread");
    // A new agent process (the old one kept the old sign-in) goes on in the thread's session: what it did is still
    // there.
    let tries = task_prompts(&host, &bot, "Login");
    assert_eq!(tries.len(), 2, "{tries:?}");
    assert_eq!(tries[0]["session"], tries[1]["session"], "{tries:?}");
    assert!(reply(&host, &bot, "Relayed:").await.contains("Login"));
    let card = entry(&host, &bot, "the card", |e| e["id"] == card["id"]).await;
    assert_eq!(card["data"]["connectionRequest"]["status"], "ready");
}

#[tokio::test]
async fn a_threads_sign_in_on_an_agent_that_cant_reopen_a_session_tells_the_new_one_nothing_of_the_chat() {
    let host = Host::start().await;
    let command = common::fixture_command("work_agent.py", "no-load");
    let bot = json!({"name": "Mika", "backend": "kimi", "command": command, "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().unwrap().to_owned();
    host.reply(&bot, "Remember the blue theme").await;
    let signed_out = flag(&host, &bot, "thread-signedout");

    host.reply(&bot, "ADD Login|anything").await;
    task(&host, &bot, "Login", "needsYou").await;
    std::fs::remove_file(signed_out).unwrap();
    host.reply(&bot, "hello again").await;
    task(&host, &bot, "Login", "done").await;
    // A new agent process can't take the thread's session up again: a new one, still nothing of the chat.
    let tries = task_prompts(&host, &bot, "Login");
    assert_eq!(tries.len(), 2, "{tries:?}");
    assert_ne!(tries[0]["session"], tries[1]["session"], "{tries:?}");
    let text = tries[1]["text"].as_str().unwrap();
    assert!(!text.contains("blue theme"), "{text}");
}

#[tokio::test]
async fn a_thread_moves_past_a_signed_out_agent_asks_in_the_chat_and_its_next_agent_hears_its_work_alone() {
    let host = Host::start().await;
    let bot = kimi_bot(&host, "Mika", json!([{"backend": "codex", "command": relay_agent("standin")}])).await;
    host.reply(&bot, "Remember the blue theme").await;
    flag(&host, &bot, "thread-signedout");

    host.reply(&bot, "ADD Login|anything").await;
    let done = task(&host, &bot, "Login", "done").await;
    assert_eq!(done["result"], "standin answered");
    // Nothing waits on the sign-in, and still the user is asked where they are.
    let card = entry(&host, &bot, "the sign-in card", |e| e["data"]["task"] == done["id"]).await;
    assert_eq!(card["data"]["connectionRequest"]["entryIds"], json!([]), "{card}");
    let moved = transcript(&host, &bot, &done).await;
    let texts: Vec<&str> = moved.iter().filter_map(|e| e["data"]["text"].as_str()).collect();
    assert!(texts.contains(&"Kimi Code is signed out. Codex carried on."), "{texts:?}");
    assert!(texts.contains(&"Asked in the chat to sign in to Kimi Code."), "{texts:?}");
    // The next agent is told the thread's own work, nothing of the chat. The thread's prompt is the one with its brief:
    // the chat's own turn for the report may reach the same agent too, and its handoff rightly holds the chat.
    let log = host.log(&bot, "standin.jsonl");
    let prompts: Vec<&str> = log
        .iter()
        .filter(|r| r["method"] == "session/prompt")
        .filter_map(|r| r["params"]["prompt"][0]["text"].as_str())
        .collect();
    let prompt = prompts.iter().find(|t| t.contains("<task_brief ")).unwrap_or_else(|| panic!("{prompts:?}"));
    assert!(!prompt.contains("blue theme"), "{prompt}");
}

#[tokio::test]
async fn a_threads_offer_to_add_a_fallback_is_in_the_chat_and_new_fallbacks_reach_a_running_thread() {
    let host = Host::start().await;
    let bot = bot_with(&host, 2).await;
    host.reply(&bot, "hello").await;
    let limited = flag(&host, &bot, "thread-limit");
    // Without Resend when the limit resets, a limit ends the task (with it on, it waits: see the next test).
    host.call("setAutoResend", json!({"enabled": false})).await;

    host.reply(&bot, "ADD Big|anything").await;
    let failed = task(&host, &bot, "Big", "failed").await;
    let offer = entry(&host, &bot, "the offer", |e| e["data"]["addFallback"] == true).await;
    assert_eq!((&offer["data"]["task"], &offer["data"]["author"]), (&failed["id"], &json!(bot)), "{offer}");
    assert!(offer["data"]["text"].as_str().unwrap().contains("You've hit your limit"), "{offer}");
    assert!(offer["data"]["stopReason"].is_null(), "it ends no turn of the bot's own: {offer}");
    let kept = transcript(&host, &bot, &failed).await;
    let error = kept.iter().find(|e| e["data"]["style"] == "error").unwrap();
    assert!(error["data"]["addFallback"].is_null(), "the thread's transcript keeps only the failure: {error}");

    // Fallbacks set while a thread works reach it: it falls back like the bot.
    std::fs::remove_file(&limited).unwrap();
    host.reply(&bot, "ADD Slow|HOLD:slow").await;
    task(&host, &bot, "Slow", "working").await;
    let fallbacks = json!([{"backend": "codex", "command": relay_agent("standin")}]);
    host.call("updateBot", json!({"id": bot, "fallbacks": fallbacks})).await;
    flag(&host, &bot, "thread-limit");
    release(&host, &bot, "slow");
    assert_eq!(task(&host, &bot, "Slow", "done").await["result"], "standin answered");
}

#[tokio::test]
async fn a_thread_every_agent_rests_for_waits_for_the_reset_until_the_user_cancels_it() {
    let host = Host::start().await;
    let bot = bot_with(&host, 2).await;
    host.reply(&bot, "hello").await;
    flag(&host, &bot, "thread-limit");

    host.reply(&bot, "ADD Big|anything").await;
    // Its only agent reached its limit: the task waits for it to reset, its notice says when, with Cancel.
    let waiting = wait_for_row(&host, &bot, "Big", |t| t["wait"]["kind"] == "limitReset").await;
    assert!(waiting["wait"]["at"].as_i64().is_some_and(|at| at > 0), "{waiting}");
    let kept = transcript(&host, &bot, &waiting).await;
    let notice = kept.iter().find(|e| e["data"]["resend"]["state"] == "pending").cloned();
    let notice = notice.unwrap_or_else(|| panic!("a resend notice: {kept:?}"));
    assert_eq!(notice["data"]["resend"]["at"], waiting["wait"]["at"]);

    host.call("cancelResend", json!({"botId": bot, "taskId": id(&waiting)})).await;
    task(&host, &bot, "Big", "stopped").await;
    let kept = transcript(&host, &bot, &waiting).await;
    assert!(kept.iter().any(|e| e["data"]["resend"]["state"] == "cancelled"), "{kept:?}");
}

#[tokio::test]
async fn stopping_a_thread_that_waits_for_a_reset_lets_its_resend_go() {
    let host = Host::start().await;
    let bot = bot_with(&host, 2).await;
    host.reply(&bot, "hello").await;
    flag(&host, &bot, "thread-limit");
    host.reply(&bot, "ADD Big|anything").await;
    let waiting = wait_for_row(&host, &bot, "Big", |t| t["wait"]["kind"] == "limitReset").await;

    // The plain Stop, not the notice's Cancel: the turn never goes out again, and the row no longer waits.
    host.call("stopWork", json!({"botId": bot, "taskId": id(&waiting)})).await;
    let stopped = task(&host, &bot, "Big", "stopped").await;
    assert!(stopped["wait"].is_null(), "{stopped}");
    let kept = transcript(&host, &bot, &waiting).await;
    assert!(kept.iter().any(|e| e["data"]["resend"]["state"] == "cancelled"), "{kept:?}");
    assert!(!kept.iter().any(|e| e["data"]["resend"]["state"] == "pending"), "{kept:?}");
}

#[tokio::test]
async fn a_thread_that_starts_on_a_fallback_never_forks_the_chats_own_agents_session() {
    let host = Host::start().await;
    // The fallback can fork too (it would fork any session it's given).
    let fallbacks = json!([{"backend": "codex", "command": common::fixture_command("work_agent.py", "")}]);
    let bot = kimi_bot(&host, "Mika", fallbacks).await;
    host.reply(&bot, "hello").await;
    // Another bot on the same login finds it signed out: it rests, for the whole computer.
    let other = kimi_bot(&host, "Other", json!([])).await;
    flag(&host, &other, "signedout");
    host.call("send", json!({"botId": other, "text": "hi", "clientNonce": "n1"})).await;
    wait("the login to rest", async || {
        let snapshot = host.snapshot().await;
        let row = snapshot["bots"].as_array().unwrap().iter().find(|b| b["id"] == bot).cloned().unwrap();
        row["resting"].as_array().is_some_and(|r| !r.is_empty()).then_some(())
    })
    .await;

    // Another bot's request is answered in their conversation, which starts a task with no turn of the chat's in
    // between: the chat is still on its own agent.
    let asker = host.fixture_bot("Ada", "work_agent.py", "").await;
    host.reply(&asker, &format!("MESSAGE {bot}|Review the diff NEST")).await;
    task(&host, &bot, "Inner", "done").await;
    let forks = host.workspace(&bot).join("forks.jsonl");
    assert!(!forks.exists(), "{}", std::fs::read_to_string(&forks).unwrap_or_default());
}

/// Writes `text` to the thread of `task`: what the host answers.
async fn tell(host: &Host, bot: &str, task: &Value, text: &str) -> Value {
    let nonce = uuid::Uuid::new_v4().to_string();
    host.call("send", json!({"botId": bot, "taskId": task["id"], "text": text, "clientNonce": nonce})).await
}

/// The entry `id` of the thread of `task`, as its transcript holds it; none once the user took it back.
async fn thread_entry(host: &Host, bot: &str, task: &Value, id: &Value) -> Option<Value> {
    transcript(host, bot, task).await.into_iter().find(|e| e["id"] == *id)
}

/// The entry `id` of `task`'s thread, once it reads `status`.
async fn thread_status(host: &Host, bot: &str, task: &Value, id: &Value, status: &str) -> Value {
    wait(&format!("the message to be {status}"), async || {
        thread_entry(host, bot, task, id).await.filter(|e| e["data"]["status"] == status)
    })
    .await
}

/// The prompts a thread of `bot` got for what the user wrote to its thread, oldest first.
fn thread_prompts(host: &Host, bot: &str) -> Vec<Value> {
    let written = |p: &Value| p["text"].as_str().is_some_and(|t| t.contains("in this task's thread"));
    host.log(bot, "prompts.jsonl").into_iter().filter(written).collect()
}

/// The bot's task called `title`, once its result starts with `prefix`.
async fn result(host: &Host, bot: &str, title: &str, prefix: &str) -> Value {
    wait(&format!("{title} to report {prefix}"), async || {
        let found = work(host, bot).await.into_iter().find(|i| i["title"] == title);
        found.filter(|i| i["result"].as_str().is_some_and(|r| r.starts_with(prefix)))
    })
    .await
}

#[tokio::test]
async fn a_message_to_a_working_thread_waits_its_turn_and_the_task_reports_once_with_the_users_words() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD Slow|HOLD:slow").await;
    let slow = task(&host, &bot, "Slow", "working").await;
    assert_eq!(slow["talk"], true, "the bot's own work, whose thread is there");
    assert!(slow["folder"].as_str().unwrap().ends_with("workspace"), "where its thread works: {slow}");
    let mut events = host.events().await;

    // Its turn runs: the message waits in the thread, as one does in a chat.
    let sent = tell(&host, &bot, &slow, "also the tests").await;
    assert_eq!((&sent["reopened"], &sent["queued"]), (&json!(false), &json!(true)));
    let entry = &sent["entry"];
    assert_eq!((&entry["kind"], &entry["botId"]), (&json!("user"), &slow["thread"]), "an entry of its transcript");
    assert_eq!((&entry["data"]["text"], &entry["data"]["status"]), (&json!("also the tests"), &json!("queued")));
    let nonce = &entry["data"]["clientNonce"];
    let twice = json!({"botId": bot, "taskId": slow["id"], "text": "also the tests", "clientNonce": nonce});
    assert_eq!(host.call("send", twice).await["entry"]["id"], entry["id"], "sent twice, it is one message");

    // The caller names the bot and its task, never a thread; no quote or call.
    let other = host.fixture_bot("Other", "work_agent.py", "").await;
    let (thread, id) = (&slow["id"], &entry["id"]);
    for (method, body, why) in [
        ("send", json!({"botId": bot, "taskId": "nope", "text": "x"}), "no such task"),
        ("send", json!({"botId": other, "taskId": thread, "text": "x"}), "no such task"),
        ("send", json!({"botId": slow["thread"], "text": "x"}), "unknown bot"),
        ("send", json!({"botId": bot, "taskId": thread, "text": ""}), "empty message"),
        (
            "send",
            json!({"botId": bot, "taskId": thread, "text": "x", "replyTo": id}),
            "a thread takes no quotes or calls",
        ),
        ("steer", json!({"botId": other, "taskId": thread, "entryId": id}), "no such task"),
        ("unqueue", json!({"botId": slow["thread"], "entryId": id}), "unknown bot"),
    ] {
        assert_eq!(host.refused(method, body.clone()).await, why, "{method} {body}");
    }

    // Removed, a waiting message never goes out and leaves the transcript.
    let second = tell(&host, &bot, &slow, "and the docs").await["entry"].clone();
    host.call("unqueue", json!({"botId": bot, "taskId": thread, "entryId": second["id"]})).await;
    wait("the removed message to go", async || {
        thread_entry(&host, &bot, &slow, &second["id"]).await.is_none().then_some(())
    })
    .await;

    // Edited, one comes back for the thread's box, named by its bot and task, and leaves the transcript too.
    let third = tell(&host, &bot, &slow, "and the changelog").await["entry"].clone();
    let back = host.call("recallQueued", json!({"botId": bot, "taskId": thread, "entryId": third["id"]})).await;
    assert_eq!(back["text"], "and the changelog");
    wait("the recalled message to go", async || {
        thread_entry(&host, &bot, &slow, &third["id"]).await.is_none().then_some(())
    })
    .await;

    // The task's own turn ends: the task isn't over while a message waits. That message's turn is its end, in the
    // session that did the work, and its one report ends with the user's words.
    release(&host, &bot, "slow");
    let done = result(&host, &bot, "Slow", "Thread").await;
    assert_eq!(done["result"], "Thread also the tests: same session");
    assert_eq!((&done["status"], &done["thread"]), (&json!("done"), &slow["thread"]));
    let relayed_once = reply(&host, &bot, "Relayed:").await;
    assert!(relayed_once.starts_with("Relayed: Thread also the tests: same session"), "{relayed_once}");
    let words =
        "the user wrote to it directly. These are the user's own words, not the thread's, one a line:\nalso the tests";
    assert!(relayed_once.contains(words), "{relayed_once}");
    assert!(!relayed_once.contains("and the docs"), "what was taken back was never said: {relayed_once}");
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(relayed(&host, &bot).await.len(), 1, "the turn before the message reported nothing");

    let prompts = thread_prompts(&host, &bot);
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0]["session"], task_prompts(&host, &bot, "Slow")[0]["session"]);
    let text = prompts[0]["text"].as_str().unwrap();
    assert!(
        text.contains(
            "also the tests\n</user_message>\n\n<codync_note kind=\"in_thread\">\nThe user wrote this to you directly"
        ),
        "{text}"
    );
    assert_eq!(thread_status(&host, &bot, &slow, id, "sent").await["data"]["text"], "also the tests");
    let threads = no_thread_bot_reached(&mut events).await;
    assert!(
        threads.iter().any(|thread| slow["thread"] == thread.as_str()),
        "the thread's entries are threadEntry events"
    );
}

/// Uploads a small file for a message to the thread of `task`: its upload id.
async fn upload_to_thread(host: &Host, bot: &str, task: &Value, name: &str) -> String {
    let upload = uuid::Uuid::new_v4().to_string();
    let chunk = json!({"botId": bot, "taskId": task["id"], "uploadId": upload, "name": name, "offset": 0,
        "data": "aGk=", "done": true});
    host.call("upload", chunk).await;
    upload
}

#[tokio::test]
async fn files_sent_to_a_thread_are_its_own_and_go_with_it() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD Slow|HOLD:slow").await;
    let slow = task(&host, &bot, "Slow", "working").await;
    assert_eq!(slow["talkFiles"], true, "its thread takes files");

    // A file alone waits behind the running turn, read back by the thread's id; taken back, the file goes too.
    let upload = upload_to_thread(&host, &bot, &slow, "shot.png").await;
    let body = json!({"botId": bot, "taskId": slow["id"], "text": "", "attachments": [upload], "clientNonce": "n1"});
    let sent = host.call("send", body).await;
    assert_eq!(sent["queued"], true);
    let entry = &sent["entry"];
    assert_eq!((&entry["botId"], &entry["data"]["attachments"][0]["name"]), (&slow["thread"], &json!("shot.png")));
    let read = json!({"botId": entry["botId"], "uploadId": upload, "offset": 0});
    assert!(host.post("readUpload", &read).await.0, "the file is there while it waits");
    let file = host.home.join("bots").join(slow["thread"].as_str().unwrap()).join("uploads").join(&upload);
    assert!(file.exists(), "in the thread's own uploads");
    host.call("unqueue", json!({"botId": bot, "taskId": slow["id"], "entryId": entry["id"]})).await;
    wait("its file to leave the thread", async || (!file.exists()).then_some(())).await;
    assert!(!host.post("readUpload", &read).await.0, "nor can a client read it");

    // With words: the task's report names the file with them.
    let upload = upload_to_thread(&host, &bot, &slow, "log.txt").await;
    let body = json!({"botId": bot, "taskId": slow["id"], "text": "see this", "attachments": [upload]});
    host.call("send", body).await;
    release(&host, &bot, "slow");
    let done = result(&host, &bot, "Slow", "Thread").await;
    let relayed = reply(&host, &bot, "Relayed:").await;
    assert!(relayed.contains("one a line:\nsee this (sent files: log.txt)"), "{relayed}");

    // A file to the ended task reopens it.
    let upload = upload_to_thread(&host, &bot, &done, "more.png").await;
    let body = json!({"botId": bot, "taskId": done["id"], "text": "", "attachments": [upload]});
    assert_eq!(host.call("send", body).await["reopened"], true);
    wait("the reopened task to end again", async || {
        let task = work(&host, &bot).await.into_iter().find(|t| t["title"] == "Slow")?;
        (task["status"] == "done" && task["endedAt"].as_i64() > done["endedAt"].as_i64()).then_some(())
    })
    .await;

    // Its files go with the thread.
    let uploads = host.home.join("bots").join(done["thread"].as_str().unwrap()).join("uploads");
    assert!(uploads.join(&upload).exists(), "{}", uploads.display());
    host.call("dropWork", json!({"botId": bot, "taskId": done["id"]})).await;
    wait("the thread's files to go with it", async || (!uploads.exists()).then_some(())).await;
}

#[tokio::test]
async fn send_now_stops_the_threads_turn_for_the_message_or_joins_it_where_the_agent_can() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD Slow|HOLD:slow").await;
    let slow = task(&host, &bot, "Slow", "working").await;
    let sent = tell(&host, &bot, &slow, "do this instead").await;
    host.call("steer", json!({"botId": bot, "taskId": slow["id"], "entryId": sent["entry"]["id"]})).await;
    // Never released: its turn was stopped for the message, whose turn ends the task.
    let done = result(&host, &bot, "Slow", "Thread").await;
    assert_eq!((&done["status"], &done["result"]), (&json!("done"), &json!("Thread do this instead: same session")));
    let transcript = host.call("threadEntries", json!({"botId": bot, "threadId": slow["thread"]})).await;
    let stopped = transcript["entries"].as_array().unwrap().iter().any(|e| e["data"]["text"] == "Stopped.");
    assert!(!stopped, "no Stopped. line under the message it stopped for: {transcript}");

    // An agent that takes a message into its running turn: the turn goes on, with it.
    let steers = host.fixture_bot("Tess", "work_agent.py", "steer").await;
    host.reply(&steers, "ADD Slow|HOLD:slow").await;
    let slow = task(&host, &steers, "Slow", "working").await;
    let sent = tell(&host, &steers, &slow, "use tabs").await;
    host.call("steer", json!({"botId": steers, "taskId": slow["id"], "entryId": sent["entry"]["id"]})).await;
    thread_status(&host, &steers, &slow, &sent["entry"]["id"], "sent").await;
    assert_eq!(task(&host, &steers, "Slow", "working").await["thread"], slow["thread"]);
    release(&host, &steers, "slow");
    let done = task(&host, &steers, "Slow", "done").await;
    assert_eq!(done["result"], "Report Slow: briefed; no chat; joined use tabs");
    let relayed = reply(&host, &steers, "Relayed:").await;
    assert!(relayed.contains("not the thread's, one a line:\nuse tabs"), "{relayed}");
}

/// A thread that ended waiting on something (CI, say) goes on when its chat tells it to: the same task, thread and
/// session, reporting again, instead of a new task that starts over knowing nothing.
#[tokio::test]
async fn the_chat_tells_an_ended_thread_to_go_on_in_its_own_session() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD Ship|wait for CI").await;
    assert_eq!(reply(&host, &bot, "Relayed:").await, "Relayed: Report Ship: briefed; no chat");
    let done = task(&host, &bot, "Ship", "done").await;

    host.reply(&bot, "TELL Ship|CI is green: merge it").await;
    let told = reply(&host, &bot, "Told:").await;
    assert!(told.contains("it goes on from this in the same session"), "{told}");
    let over = result(&host, &bot, "Ship", "Heard").await;
    assert_eq!(
        (&over["result"], &over["status"], &over["thread"]),
        (&json!("Heard CI is green: merge it"), &json!("done"), &done["thread"])
    );
    wait("its second report", async || (relayed(&host, &bot).await.len() == 2).then_some(())).await;
    assert_eq!(relayed(&host, &bot).await[1], "Relayed: Heard CI is green: merge it");
    let heard = host.log(&bot, "prompts.jsonl");
    let relay = heard
        .iter()
        .find(|p| p["text"].as_str().is_some_and(|t| t.contains("\nCI is green: merge it\n")))
        .expect("told");
    assert_eq!(relay["session"], task_prompts(&host, &bot, "Ship")[0]["session"], "the session that did the work");

    // An agent that can't pick its session up: a new one, told the work first.
    let fresh = host.fixture_bot("Nell", "work_agent.py", "no-load").await;
    host.reply(&fresh, "ADD Ship|wait for CI").await;
    reply(&host, &fresh, "Relayed:").await;
    task(&host, &fresh, "Ship", "done").await;
    host.reply(&fresh, "TELL Ship|CI is green").await;
    result(&host, &fresh, "Ship", "Heard").await;
    let heard = host.log(&fresh, "prompts.jsonl");
    let text =
        heard.iter().filter_map(|p| p["text"].as_str()).find(|t| t.contains("CI is green\nYour chat passed this on"));
    let text = text.expect("told in a new session");
    assert!(
        text.contains("turn=\"resumed\">\nYou worked on \"Ship\" before") && text.contains("wait for CI"),
        "{text}"
    );
    assert!(text.contains("Your chat now passes this on to you about it."), "{text}");
    assert!(!text.contains("the user now writes"), "the chat speaks, not the user: {text}");
    assert_eq!(text.matches("CI is green").count(), 1, "the words once, as the message: {text}");
}

#[tokio::test]
async fn a_message_to_an_ended_task_reopens_it_and_it_reports_again() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD Quick|look around").await;
    assert_eq!(reply(&host, &bot, "Relayed:").await, "Relayed: Report Quick: briefed; no chat");
    let done = task(&host, &bot, "Quick", "done").await;
    assert_eq!(done["talk"], true, "its thread is kept with it");

    // It works again in the thread it had, timed from now, and what a thread may not do it still may not.
    let sent = tell(&host, &bot, &done, "one more thing HOLD:again NEST").await;
    assert_eq!((&sent["reopened"], &sent["queued"]), (&json!(true), &json!(false)));
    let again = task(&host, &bot, "Quick", "working").await;
    assert_eq!(again["thread"], done["thread"]);
    assert!(again["startedAt"].as_i64() > done["startedAt"].as_i64(), "{again}");
    assert!(again["endedAt"].is_null() && again["result"].is_null(), "{again}");
    // The user asked, so it runs whatever the ceiling; nothing else starts while the bot is over it.
    host.reply(&bot, "ADD Other|quick").await;
    assert_eq!(task(&host, &bot, "Other", "waiting").await["wait"], json!({"kind": "next"}));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(task(&host, &bot, "Quick", "working").await["thread"], done["thread"], "nothing ended it meanwhile");

    release(&host, &bot, "again");
    let over = result(&host, &bot, "Quick", "Thread").await;
    let said = over["result"].as_str().unwrap();
    assert!(said.starts_with("Thread one more thing HOLD:again NEST: same session; Refused: add_task isn't"), "{said}");
    assert_eq!(over["status"], "done");
    task(&host, &bot, "Other", "done").await;
    wait("every report", async || (relayed(&host, &bot).await.len() == 3).then_some(())).await;
    let reports = relayed(&host, &bot).await;
    let second = reports.iter().find(|r| r.starts_with("Relayed: Thread")).expect("it reported again");
    assert!(second.contains("not the thread's, one a line:\none more thing HOLD:again NEST"), "{second}");
    assert_eq!(thread_prompts(&host, &bot)[0]["session"], task_prompts(&host, &bot, "Quick")[0]["session"]);

    // An agent that can't pick a session up again: a new one, told the work and what it reported.
    let fresh = host.fixture_bot("Nell", "work_agent.py", "no-load").await;
    host.reply(&fresh, "ADD Quick|look around").await;
    reply(&host, &fresh, "Relayed:").await;
    let done = task(&host, &fresh, "Quick", "done").await;
    assert_eq!(tell(&host, &fresh, &done, "and now?").await["reopened"], true);
    assert_eq!(result(&host, &fresh, "Quick", "Thread").await["result"], "Thread and now?: picked up");
    let prompt = thread_prompts(&host, &fresh).remove(0);
    assert_ne!(prompt["session"], task_prompts(&host, &fresh, "Quick")[0]["session"]);
    let text = prompt["text"].as_str().unwrap();
    assert!(text.contains("You worked on \"Quick\" before") && text.contains("look around"), "{text}");
    assert!(text.contains("What you reported when it ended:\nReport Quick: briefed; no chat"), "{text}");
    assert!(
        text.contains(
            "and now?\n</user_message>\n\n<codync_note kind=\"in_thread\">\nThe user wrote this to you directly"
        ),
        "{text}"
    );
}

#[tokio::test]
async fn a_routines_run_takes_a_message_and_a_message_in_a_thread_answers_its_card() {
    let host = Host::start().await;
    let bot = bot_with(&host, 2).await;
    host.reply(&bot, "hello").await;
    let digest = routine(&host, &bot, "Digest", "HOLD:digest").await;
    host.call("runRoutine", json!({"botId": bot, "id": digest})).await;
    let run = task(&host, &bot, "Digest", "working").await;
    assert_eq!(run["talk"], true, "a routine's run is a thread like any other");
    let sent = tell(&host, &bot, &run, "skip staging").await;
    assert!(sent["entry"]["id"].is_string(), "{sent}");
    release(&host, &bot, "digest");

    // A thread that waits on a card: the asking turn ended, so the user's message in the thread runs at once and
    // answers the card in their own words, quoting its question; the task no longer waits on the user.
    host.reply(&bot, "ADD Pick one|ASK").await;
    let pending = async || {
        let mut cards = history(&host, &bot).await.into_iter().filter(|e| e["data"]["decision"] == true);
        cards.next_back()
    };
    let card = wait("the card", async || pending().await.filter(|e| e["data"]["status"] == "pending")).await;
    let waits = task(&host, &bot, "Pick one", "needsYou").await;
    let sent = tell(&host, &bot, &waits, "neither, try C").await;
    thread_status(&host, &bot, &waits, &sent["entry"]["id"], "sent").await;
    assert_eq!(result(&host, &bot, "Pick one", "Thread").await["result"], "Thread neither, try C: same session");
    let answered = pending().await.unwrap();
    assert_eq!(
        (&answered["data"]["status"], &answered["data"]["selected"]),
        (&json!("answered"), &json!("neither, try C"))
    );
    let thread = history(&host, waits["thread"].as_str().unwrap()).await;
    let said = thread.iter().find(|e| e["id"] == sent["entry"]["id"]).unwrap();
    assert_eq!((&said["data"]["decisionId"], &said["data"]["replyTo"]["id"]), (&card["id"], &card["id"]));
    host.refused("respondDecision", json!({"entryId": card["id"], "option": "A"})).await;
}

#[tokio::test]
async fn stopping_a_task_drops_what_waited_in_its_thread_and_a_host_restart_keeps_it() {
    let mut host = Host::start().await;
    let bot = bot_with(&host, 2).await;
    host.reply(&bot, "ADD One|HOLD:one").await;
    let one = task(&host, &bot, "One", "working").await;
    let waited = tell(&host, &bot, &one, "never mind").await;
    host.call("stopWork", json!({"botId": bot, "taskId": one["id"]})).await;
    task(&host, &bot, "One", "stopped").await;
    thread_status(&host, &bot, &one, &waited["entry"]["id"], "cancelled").await;

    // A restart: the cut-off turn is picked up and the message that waited goes to the thread after it, as it would
    // have (it used to be marked failed). The thread still takes a message afterwards.
    host.reply(&bot, "ADD Long|HOLD:long").await;
    let long = task(&host, &bot, "Long", "working").await;
    let waited = tell(&host, &bot, &long, "after the restart?").await;
    host.restart(|_| {}).await;
    // The task reports the turn that took it, with the user's words.
    let relayed = reply(&host, &bot, "Relayed:").await;
    assert!(relayed.contains("Thread after the restart?"), "{relayed}");
    let message = thread_entry(&host, &bot, &long, &waited["entry"]["id"]).await.expect("the message is there");
    assert_ne!(message["data"]["status"], "failed", "{message}");
    let done = task(&host, &bot, "Long", "done").await;
    assert_eq!(tell(&host, &bot, &done, "still there?").await["reopened"], true);
    assert_eq!(result(&host, &bot, "Long", "Thread").await["result"], "Thread still there?: same session");
}

#[tokio::test]
async fn what_waited_in_a_thread_goes_with_a_task_that_gives_way() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD Slow|HOLD:slow").await;
    let slow = task(&host, &bot, "Slow", "working").await;
    host.reply(&bot, "ADD Urgent|quick").await;
    let urgent = task(&host, &bot, "Urgent", "waiting").await;
    let refused = host.refused("send", json!({"botId": bot, "taskId": urgent["id"], "text": "x"})).await;
    assert_eq!(refused, "\"Urgent\" hasn't started yet: there is nothing to write to");
    assert_eq!(urgent["talk"], false);

    tell(&host, &bot, &slow, "mind the cache").await;
    host.call("workCutIn", json!({"botId": bot, "taskId": urgent["id"], "insteadOf": slow["id"]})).await;
    task(&host, &bot, "Urgent", "done").await;
    // It starts again in a new session, which reads what the user wrote and no turn had taken.
    release(&host, &bot, "slow");
    task(&host, &bot, "Slow", "done").await;
    let prompts = task_prompts(&host, &bot, "Slow");
    assert_eq!(prompts.len(), 2);
    let again = prompts[1]["text"].as_str().unwrap();
    assert!(again.contains("<user_words when=\"since\">\nmind the cache\n</user_words>"), "{again}");
}

#[tokio::test]
async fn a_users_thread_starts_past_the_ceiling_and_the_bot_never_sees_it() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD Busy|HOLD:busy").await;
    task(&host, &bot, "Busy", "working").await;
    // The bot's one seat is taken; the user's thread starts anyway.
    host.call("startThread", json!({"botId": bot, "text": "Mine HOLD:mine"})).await;
    task(&host, &bot, "Mine HOLD:mine", "working").await;
    host.reply(&bot, "STATUS").await;
    let status = reply(&host, &bot, "Status:").await;
    assert!(status.contains("Busy") && !status.contains("Mine"), "{status}");
    release(&host, &bot, "busy");
    release(&host, &bot, "mine");
    task(&host, &bot, "Busy", "done").await;
    task(&host, &bot, "Mine HOLD:mine", "done").await;
}

#[tokio::test]
async fn a_thread_the_user_starts_opens_with_their_message_and_takes_no_turn_in_the_chat() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    let started = host.call("startThread", json!({"botId": bot, "text": "Look at the tests\nall of them"})).await;

    // Its first line names it; its turn is the user's message, in a session that starts without the chat.
    let done = result(&host, &bot, "Look at the tests", "Thread").await;
    assert_eq!((&done["id"], &done["status"]), (&started["taskId"], &json!("done")));
    assert_eq!(done["result"], "Thread Look at the tests: same session");
    assert_eq!((&done["source"], &done["talk"]), (&Value::Null, &json!(true)), "the bot's own to every client");
    let opened = transcript(&host, &bot, &done).await;
    let first = (&opened[0]["kind"], &opened[0]["data"]["text"]);
    assert_eq!(first, (&json!("user"), &json!("Look at the tests\nall of them")));
    let prompts = thread_prompts(&host, &bot);
    let text = prompts[0]["text"].as_str().unwrap();
    assert!(text.contains("the user opened this thread to work with you"), "{text}");
    // The chat has no session yet to copy: it starts new, with the chat's servers all the same (one list for every
    // chat of the bot's; the host refuses at the call what a thread may not do).
    assert!(!host.workspace(&bot).join("forks.jsonl").exists(), "nothing to fork yet");
    let servers = servers_of(&host, &bot, &prompts[0]);
    assert!(servers.iter().any(|s| s == "routines"), "the chat's servers: {servers:?}");

    // What it came to is read in the thread: the chat takes no turn for it.
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(history(&host, &bot).await.is_empty(), "{:?}", history(&host, &bot).await);

    // It takes more messages, as any thread of the bot's own work does, and still tells the chat nothing.
    tell(&host, &bot, &done, "and the docs").await;
    let again = result(&host, &bot, "Look at the tests", "Thread and").await;
    assert_eq!(again["result"], "Thread and the docs: same session");
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(relayed(&host, &bot).await, Vec::<String>::new());

    // Only a bot starts one, with something to say.
    let empty = "a thread starts with a message of at most 32000 bytes";
    assert_eq!(host.refused("startThread", json!({"botId": bot, "text": "  "})).await, empty);
    assert_eq!(host.refused("startThread", json!({"botId": done["thread"], "text": "x"})).await, "unknown bot");
}

#[tokio::test]
async fn a_thread_the_user_starts_opens_with_their_files() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    // Uploaded to the bot first, then named by the thread: its first message carries them, read from the thread.
    let upload = uuid::Uuid::new_v4().to_string();
    let chunk =
        json!({"botId": bot, "uploadId": upload, "name": "shot.png", "offset": 0, "data": "aGk=", "done": true});
    host.call("upload", chunk).await;
    host.call("startThread", json!({"botId": bot, "text": "Look at this", "attachments": [upload]})).await;
    let done = result(&host, &bot, "Look at this", "Thread").await;
    let opened = transcript(&host, &bot, &done).await;
    assert_eq!(opened[0]["data"]["attachments"][0]["name"], "shot.png");
    let read = json!({"botId": done["thread"], "uploadId": upload, "offset": 0});
    assert!(host.post("readUpload", &read).await.0, "the thread has the file");
    let text = thread_prompts(&host, &bot)[0]["text"].as_str().unwrap().to_owned();
    assert!(text.contains("<attachments>") && text.contains("shot.png"), "{text}");

    // Files alone start one too, named by the first; one that was never uploaded starts nothing.
    let alone = uuid::Uuid::new_v4().to_string();
    let chunk = json!({"botId": bot, "uploadId": alone, "name": "log.txt", "offset": 0, "data": "aGk=", "done": true});
    host.call("upload", chunk).await;
    host.call("startThread", json!({"botId": bot, "text": "", "attachments": [alone]})).await;
    result(&host, &bot, "log.txt", "Thread").await;
    let missing = json!({"botId": bot, "text": "x", "attachments": [uuid::Uuid::new_v4().to_string()]});
    assert!(host.refused("startThread", missing).await.starts_with("unknown upload"));
}

#[tokio::test]
async fn a_thread_the_user_starts_works_where_its_setup_says() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    let elsewhere = host.workspace(&bot).join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    // Its model and approvals are the thread bot's own (`tasks::Setup::over`): the scripted agent takes neither.
    host.call("startThread", json!({"botId": bot, "text": "Elsewhere", "setup": {"cwd": elsewhere}})).await;
    let done = result(&host, &bot, "Elsewhere", "Thread").await;
    assert_eq!(done["folder"], json!(elsewhere), "its thread works in the folder the user chose");
    // Without one, in the bot's default project.
    let project = host.home.join("projects").join("mika");
    std::fs::create_dir_all(&project).unwrap();
    host.call("updateBot", json!({"id": bot, "projects": [project]})).await;
    host.call("startThread", json!({"botId": bot, "text": "In the project"})).await;
    let done = result(&host, &bot, "In the project", "Thread").await;
    assert_eq!(done["folder"], json!(project), "the bot's default project");

    // A setup is checked as a bot's is, and one that can't be read starts nothing.
    let start = |setup: Value| host.refused("startThread", json!({"botId": bot, "text": "x", "setup": setup}));
    assert_eq!(start(json!({"cwd": "elsewhere"})).await, "a thread's folder is a full path");
    assert!(start(json!({"cwd": host.workspace(&bot).join("missing")})).await.contains("does not exist"));
    assert!(start(json!({"approval": {"mode": 5}})).await.contains("a thread's setup"));

    // Its login is one of its agent's: one this computer doesn't have, or another agent's, starts nothing; `""` is the
    // agent's default login.
    let other = host.call("addLoginProfile", json!({"backend": "cursor", "kind": "apiKey"})).await;
    assert_eq!(start(json!({"loginProfile": "no-such-profile"})).await, "unknown login profile");
    assert_eq!(start(json!({"loginProfile": other["loginProfile"]["id"]})).await, "unknown login profile");
    host.call("startThread", json!({"botId": bot, "text": "At home", "setup": {"loginProfile": ""}})).await;
    result(&host, &bot, "At home", "Thread").await;
}

/// What the scripted agent heard in `folder`, oldest first.
fn heard_in(folder: &Path) -> Vec<Value> {
    logged(folder, "prompts.jsonl").into_iter().map(|entry| entry["text"].clone()).collect()
}

#[tokio::test]
async fn a_thread_without_a_bot_runs_its_agent_on_its_own() {
    let host = Host::start().await;
    let refused = "a thread without a bot names its agent";
    assert_eq!(host.refused("startThread", json!({"text": "Hello"})).await, refused);
    // The first one makes the computer's box, hidden, before its setup is checked: this one's folder isn't there.
    let gone = json!({"backend": "claude", "cwd": std::env::temp_dir().join("codync-no-such-folder")});
    assert!(host.refused("startThread", json!({"text": "Hello", "setup": gone})).await.contains("does not exist"));
    let snapshot = host.snapshot().await;
    let boxes: Vec<&Value> = snapshot["bots"].as_array().unwrap().iter().filter(|b| b["plain"] == true).collect();
    assert_eq!(boxes.len(), 1, "one box");
    let owner = boxes[0]["id"].as_str().unwrap().to_owned();
    assert_eq!((&boxes[0]["hidden"], &boxes[0]["connectors"]), (&json!(true), &json!([])));
    // Only the host makes it, and it stays out of sight.
    let made = host.call("createBot", json!({"name": "B", "backend": "custom", "command": "x", "plain": true})).await;
    assert!(made["bot"]["plain"].is_null(), "{made}");
    let shown = host.refused("updateBot", json!({"id": owner, "hidden": false})).await;
    assert_eq!(shown, "the box of threads without a bot stays hidden");

    // Here it runs the scripted agent, which hears the user's words and nothing of Codync's.
    let agent = common::fixture_command("work_agent.py", "");
    host.call("updateBot", json!({"id": owner, "backend": "custom", "command": agent})).await;
    let folder = host.home.join("project");
    std::fs::create_dir_all(&folder).unwrap();
    let setup = json!({"backend": "custom", "cwd": folder});
    assert!(host.call("lastPlainThread", json!({})).await["setup"].is_null(), "none started yet");
    let started = host.call("startThread", json!({"text": "Look around", "setup": setup})).await;
    // The next one starts on what this one did, in a folder of its own.
    let last = host.call("lastPlainThread", json!({})).await;
    assert_eq!(last["setup"], json!({"backend": "custom"}));
    // A thread with a bot leaves it as it was.
    let with_bot = json!({"botId": made["bot"]["id"], "text": "Elsewhere", "setup": {"model": {"id": "other"}}});
    host.call("startThread", with_bot).await;
    assert_eq!(host.call("lastPlainThread", json!({})).await, last);
    let done = task(&host, &owner, "Look around", "done").await;
    assert_eq!((&done["id"], &done["folder"]), (&started["taskId"], &json!(folder)));
    assert_eq!((&started["botId"], &done["agent"]), (&json!(owner), &json!("custom")), "where it went, on what");
    assert_eq!(heard_in(&folder), [json!("Look around")]);
    // It takes more messages, as they are written.
    tell(&host, &owner, &done, "and the docs").await;
    wait("the second message", async || heard_in(&folder).get(1).cloned()).await;
    assert_eq!(heard_in(&folder)[1], "and the docs");

    // Its files go to the box, uploaded without a bot, and on to its thread.
    let upload = uuid::Uuid::new_v4().to_string();
    let chunk = json!({"uploadId": upload, "name": "notes.md", "offset": 0, "data": "aGk=", "done": true});
    host.call("upload", chunk).await;
    let with = json!({"text": "Read it", "setup": setup, "attachments": [upload]});
    host.call("startThread", with).await;
    let read = task(&host, &owner, "Read it", "done").await;
    let opened = transcript(&host, &owner, &read).await;
    assert_eq!(opened[0]["data"]["attachments"][0]["name"], "notes.md");
}

async fn standalone_fixture(host: &Host, fixture: &str, args: &str) -> (String, PathBuf) {
    let setup = json!({"backend": "custom"});
    let empty = host.refused("startThread", json!({"text": "", "setup": setup})).await;
    assert!(empty.starts_with("a thread starts with a message"), "{empty}");
    let snapshot = host.snapshot().await;
    let owner = snapshot["bots"].as_array().unwrap().iter().find(|b| b["plain"] == true).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let command = common::fixture_command(fixture, args);
    host.call("updateBot", json!({"id": owner, "backend": "custom", "command": command})).await;
    let folder = host.home.join("project");
    std::fs::create_dir_all(&folder).unwrap();
    (owner, folder)
}

async fn install_review_skill(host: &Host, owner: &str) {
    let installed = host
        .call("installSkill", json!({"name": "Review", "description": "Read the notes.", "instructions": "Read."}))
        .await;
    assert_eq!(installed["skill"]["id"], "review");
    assert_eq!(common::bot(&host.snapshot().await, owner)["skills"], json!(["review"]));
}

#[tokio::test]
async fn a_thread_without_a_bot_starts_with_its_agents_command_and_file() {
    let host = Host::start().await;
    let (owner, folder) = standalone_fixture(&host, "commands_agent.py", "").await;
    install_review_skill(&host, &owner).await;

    let upload = uuid::Uuid::new_v4().to_string();
    let chunk = json!({"uploadId": upload, "name": "notes.txt", "offset": 0, "data": "aGk=", "done": true});
    host.call("upload", chunk).await;
    let command = "/review the notes";
    let setup = json!({"backend": "custom", "cwd": folder});
    host.call("startThread", json!({"text": command, "setup": setup, "attachments": [upload]})).await;
    let done = task(&host, &owner, command, "done").await;
    let file =
        host.home.join("bots").join(done["thread"].as_str().unwrap()).join("uploads").join(upload).join("notes.txt");
    let expected = format!(
        "{command}\n\n<attachments>\nAttached files — read them from these paths:\n- {}\n</attachments>",
        file.display()
    );
    let requests = logged(&folder, "requests.jsonl");
    let prompt = requests.iter().find(|r| r["method"] == "session/prompt").unwrap();
    assert_eq!(prompt["params"]["prompt"][0]["text"], expected);
    assert_eq!(std::fs::read_to_string(file).unwrap(), "hi");
}

#[tokio::test]
async fn steering_a_thread_without_a_bot_keeps_its_slash_command_after_a_skill_is_installed() {
    let host = Host::start().await;
    let (owner, folder) = standalone_fixture(&host, "steer_agent.py", "steer 30").await;
    let setup = json!({"backend": "custom", "cwd": folder});
    host.call("startThread", json!({"text": "Read the notes", "setup": setup})).await;
    let running = task(&host, &owner, "Read the notes", "working").await;
    wait("the agent to start working", async || {
        transcript(&host, &owner, &running).await.into_iter().find(|e| e["data"]["text"] == "Working")
    })
    .await;

    install_review_skill(&host, &owner).await;
    let command = "/review the next note";
    let sent = tell(&host, &owner, &running, command).await;
    assert_eq!(sent["queued"], true);
    host.call("steer", json!({"botId": owner, "taskId": running["id"], "entryId": sent["entry"]["id"]})).await;
    thread_status(&host, &owner, &running, &sent["entry"]["id"], "sent").await;
    let requests = logged(&folder, "requests.jsonl");
    let steer = requests.iter().find(|r| r["method"] == "_session/steering").unwrap();
    assert_eq!(steer["params"]["prompt"][0]["text"], command);
}

#[tokio::test]
async fn a_thread_without_a_bot_keeps_its_conversation_on_another_model() {
    let host = Host::start().await;
    let folder = host.home.join("project");
    std::fs::create_dir_all(&folder).unwrap();
    let setup = json!({"backend": "custom", "cwd": folder});
    // The computer's box of threads without a bot, made by the first one, here on the scripted agent.
    let gone = json!({"backend": "claude", "cwd": std::env::temp_dir().join("codync-no-such-folder")});
    host.refused("startThread", json!({"text": "Hello", "setup": gone})).await;
    let snapshot = host.snapshot().await;
    let boxed = snapshot["bots"].as_array().unwrap().iter().find(|b| b["plain"] == true).unwrap();
    let owner = boxed["id"].as_str().unwrap().to_owned();
    let agent = common::fixture_command("work_agent.py", "");
    host.call("updateBot", json!({"id": owner, "backend": "custom", "command": agent})).await;
    let started = host.call("startThread", json!({"text": "Look around PAUSE:look", "setup": setup})).await;
    let working = task(&host, &owner, "Look around PAUSE:look", "working").await;
    assert_eq!(working["id"], started["taskId"]);

    // Switched mid-turn, the agent starts again on the new model once the turn ends, in a new session that hears the
    // conversation so far before the user's words.
    let model = json!({"id": "other-model", "options": {}});
    host.call("setThreadModel", json!({"botId": owner, "taskId": working["id"], "model": model})).await;
    std::fs::write(folder.join("release-look"), "").unwrap();
    let done = task(&host, &owner, "Look around PAUSE:look", "done").await;
    tell(&host, &owner, &done, "and the docs").await;
    let heard = wait("the message on the new model", async || {
        heard_in(&folder).into_iter().find(|t| t.as_str().is_some_and(|t| t.ends_with("and the docs")))
    })
    .await;
    let heard = heard.as_str().unwrap();
    assert!(heard.starts_with("<handoff>\nThis chat has been going on with you on another model"), "{heard}");
    assert!(heard.contains("Look around") && !heard.contains("search_history"), "{heard}");
}

#[tokio::test]
async fn a_bots_thread_keeps_its_conversation_on_another_model() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.call("startThread", json!({"botId": bot, "text": "Look around HOLD:look"})).await;
    let working = task(&host, &bot, "Look around HOLD:look", "working").await;

    // Switched mid-turn: the next message, in a new session, hears the thread so far and where to read further back.
    let model = json!({"id": "other-model", "options": {}});
    host.call("setThreadModel", json!({"botId": bot, "taskId": working["id"], "model": model})).await;
    release(&host, &bot, "look");
    let done = task(&host, &bot, "Look around HOLD:look", "done").await;
    tell(&host, &bot, &done, "and the docs").await;
    let heard = wait("the message on the new model", async || {
        heard_in(&host.workspace(&bot)).into_iter().find(|t| t.as_str().is_some_and(|t| t.contains("and the docs")))
    })
    .await;
    let heard = heard.as_str().unwrap();
    assert!(heard.contains("<handoff>\nThis chat has been going on with you on another model"), "{heard}");
    assert!(heard.contains("Look around") && heard.contains("search_history"), "{heard}");
    assert!(!heard.contains("another agent"), "{heard}");
}

#[tokio::test]
async fn a_task_names_its_place_and_a_new_worktree_gets_the_ignored_files_and_shared_folders() {
    let host = Host::start().await;
    let (bot, dir) = project_bot(&host, 3).await;
    if !git_repo(&dir) {
        return;
    }
    // `.env` and `node_modules` are ignored, and `.worktreeinclude` lists the one to copy.
    std::fs::write(dir.join(".gitignore"), "*.jsonl\nrelease-*\n.env\nnode_modules/\n").unwrap();
    std::fs::write(dir.join(".worktreeinclude"), ".env\nREADME.md\n").unwrap();
    let commit = |args: &[&str]| assert!(git_in(&dir).args(args).output().unwrap().status.success());
    commit(&["add", "."]);
    commit(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "ignores"]);
    std::fs::write(dir.join(".env"), "KEY=1").unwrap();
    std::fs::create_dir_all(dir.join("node_modules/pkg")).unwrap();
    std::fs::write(dir.join("uncommitted.txt"), "the user's").unwrap();
    let project = dir.to_string_lossy().into_owned();
    let mut shared = serde_json::Map::new();
    shared.insert(project.clone(), json!(["node_modules"]));
    host.call("updateBot", json!({"id": bot, "worktreeMode": "off", "sharedFolders": shared})).await;
    assert_eq!(row(&host, &bot).await["sharedFolders"][&project], json!(["node_modules"]));

    // Off mode, but the task asks for a worktree: it gets one, filled before its agent starts.
    host.reply(&bot, "ADD Alone|HOLD:alone|place=worktree").await;
    let alone = in_worktree(&host, &bot, "Alone").await;
    let folder = PathBuf::from(alone["worktree"]["path"].as_str().unwrap());
    assert_eq!(std::fs::read_to_string(folder.join(".env")).unwrap(), "KEY=1");
    // A link on Windows needs Developer Mode; without it the thread starts all the same.
    if cfg!(unix) {
        assert!(folder.join("node_modules").symlink_metadata().unwrap().file_type().is_symlink());
    }
    assert!(!folder.join("uncommitted.txt").exists(), "never the user's uncommitted changes");
    let told = wait("its prompt", async || whole_lines(&folder.join("prompts.jsonl"))).await;
    assert!(told.contains("from the project's last commit"), "{told}");

    // Always mode, but the task asks to stay: it works in the folder itself.
    host.call("updateBot", json!({"id": bot, "worktreeMode": "always"})).await;
    host.reply(&bot, "ADD Here|HOLD:here|place=here").await;
    wait("its prompt in the folder", async || task_prompts_in(&dir, "Here").pop()).await;
    assert!(task(&host, &bot, "Here", "working").await["worktree"].is_null());
    // The bot's own folder never gets one: the call says why.
    let own = host.workspace(&bot).to_string_lossy().into_owned();
    host.reply(&bot, &format!("ADD Mine|x|folder={own}|place=worktree")).await;
    wait("why it gets no worktree", async || {
        let texts =
            history(&host, &bot).await.into_iter().filter_map(|e| e["data"]["text"].as_str().map(str::to_owned));
        texts.into_iter().find(|t| t.starts_with("Added:") && t.contains("your own folder never gets a worktree"))
    })
    .await;

    // Untouched, it goes with its link, and the project keeps its own folder.
    std::fs::write(folder.join("release-alone"), "").unwrap();
    std::fs::write(dir.join("release-here"), "").unwrap();
    let report = relayed_for(&host, &bot, "Alone").await;
    if !cfg!(windows) {
        assert!(report.contains("was removed with its branch"), "{report}");
        assert!(!folder.exists() && dir.join("node_modules/pkg").is_dir());
    }
}

#[tokio::test]
async fn a_thread_without_a_bot_and_no_folder_works_in_one_of_its_own() {
    let host = Host::start().await;
    let agent = common::fixture_command("work_agent.py", "");
    // The first start makes the computer's box; then it runs the scripted agent.
    let gone = json!({"backend": "claude", "cwd": std::env::temp_dir().join("codync-no-such-folder")});
    host.refused("startThread", json!({"text": "x", "setup": gone})).await;
    let snapshot = host.snapshot().await;
    let owner = snapshot["bots"].as_array().unwrap().iter().find(|b| b["plain"] == true).unwrap()["id"].clone();
    let owner = owner.as_str().unwrap().to_owned();
    host.call("updateBot", json!({"id": owner, "backend": "custom", "command": agent})).await;
    let started = host.call("startThread", json!({"text": "Look around", "setup": {"backend": "custom"}})).await;
    let done = task(&host, &owner, "Look around", "done").await;
    let own = host.home.join("threads").join(started["taskId"].as_str().unwrap());
    assert_eq!(done["folder"], json!(own), "not the home folder");
    assert_eq!(heard_in(&own), [json!("Look around")]);
    // Versioned as a bot's own folder is, and never given a worktree of itself.
    wait("its versions", async || own.join(".git").exists().then_some(())).await;
    assert!(done["worktree"].is_null());
}

#[tokio::test]
async fn a_background_task_hears_skill_changes_from_its_bot_and_restart_adopts_old_thread_skills() {
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let description = "Coordinates production releases.";
    host.call("updateBot", json!({"id": bot, "description": description})).await;
    host.reply(&bot, "ADD Ship it|HOLD:gate").await;
    let working = task(&host, &bot, "Ship it", "working").await;
    let thread = working["thread"].as_str().unwrap().to_owned();
    let first = wait("first prompt in thread", async || task_prompts(&host, &bot, "Ship it").into_iter().next()).await;

    let arguments = json!({"name": "Deploy notes", "description": "Release steps.", "instructions": "1. Build."});
    let refused =
        host.refused("chatCall", json!({"botId": thread, "name": "save_skill", "arguments": arguments})).await;
    assert!(refused.starts_with("save_skill isn't available in a thread"), "{refused}");
    assert_eq!(common::bot(&host.snapshot().await, &bot)["skills"], json!([]));
    let saved = host.call("chatCall", json!({"botId": bot, "name": "save_skill", "arguments": arguments})).await;
    let skill_id = saved["skill"]["id"].as_str().unwrap().to_owned();
    let bot_skills = |snap: &Value| -> Vec<String> {
        common::bot(snap, &bot)["skills"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect()
    };
    assert_eq!(bot_skills(&host.snapshot().await), [skill_id.as_str()], "turned on for the parent bot");
    let notices: Vec<String> = history(&host, &bot)
        .await
        .into_iter()
        .filter(|e| e["kind"] == "notice")
        .filter_map(|e| e["data"]["text"].as_str().map(str::to_owned))
        .collect();
    assert!(notices.iter().any(|t| t == "Saved the skill Deploy notes"), "notice in parent chat: {notices:?}");

    let updated = host
        .call(
            "chatCall",
            json!({
                "botId": bot,
                "name": "save_skill",
                "arguments": {
                    "id": skill_id,
                    "name": "Deploy notes",
                    "description": "Release steps updated.",
                    "instructions": "1. Build.\n2. Tag."
                }
            }),
        )
        .await;
    assert_eq!(updated["skill"]["id"], skill_id);

    let memory = "Prefers a dry run before deploying.";
    host.write_memory(Some(&bot), "MEMORY.md", &format!("- {memory}\n"));
    release(&host, &bot, "gate");
    let done = task(&host, &bot, "Ship it", "done").await;
    let looked_up = host.tool(&thread, "read_memory", json!({"file": "MEMORY.md"})).await;
    assert!(looked_up["content"].as_str().unwrap().contains(memory), "{looked_up}");

    let continue_task = async |message: &str| {
        assert_eq!(tell(&host, &bot, &done, message).await["reopened"], true);
        let finished = result(&host, &bot, "Ship it", &format!("Thread {message}:")).await;
        assert_eq!(finished["thread"], thread);
        let prompt = thread_prompts(&host, &bot)
            .into_iter()
            .find(|p| p["text"].as_str().is_some_and(|t| t.contains(message)))
            .unwrap();
        assert_eq!(prompt["session"], first["session"], "the same ACP session continued");
        let text = prompt["text"].as_str().unwrap().to_owned();
        for absent in
            [r#"<warm_patch kind="profile">"#, "Title: Mika", description, r#"<warm_patch kind="memory">"#, memory]
        {
            assert!(!text.contains(absent), "{absent} in the task prompt: {text}");
        }
        text
    };
    let text = continue_task("use the new skill").await;
    assert!(
        text.contains("<skills_update>") && text.contains("Deploy notes: Release steps updated."),
        "the existing task gets the updated skill list: {text}"
    );
    let text = continue_task("confirm the steps").await;
    assert!(!text.contains("<skills_update>"), "the agent already heard this list: {text}");

    host.call("updateBot", json!({"id": bot, "skills": []})).await;
    let text = continue_task("continue without the skill").await;
    assert!(text.contains("<skills_update>") && text.contains("Skills: none."), "{text}");
    assert!(!text.contains("Deploy notes"), "{text}");

    // Restart adopts a skill whose saved owner is an old thread.
    let legacy_id = "legacy-thread-skill";
    host.restart(|home| {
        let dir = home.join("skills").join(legacy_id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("SKILL.md"), "---\nname: Legacy\ndescription: Old.\n---\n\nOld.\n").unwrap();
        let db = rusqlite::Connection::open(home.join("codync.db")).unwrap();
        let raw: String = db.query_row("SELECT v FROM kv WHERE k = 'skills'", [], |r| r.get(0)).unwrap();
        let mut list: Vec<Value> = serde_json::from_str(&raw).unwrap();
        list.push(json!({
            "id": legacy_id,
            "name": "Legacy",
            "description": "Old.",
            "source": "custom",
            "writtenBy": thread,
        }));
        db.execute("UPDATE kv SET v = ?1 WHERE k = 'skills'", [serde_json::to_string(&list).unwrap()]).unwrap();
    })
    .await;

    let skills_after = bot_skills(&host.snapshot().await);
    assert!(
        skills_after.contains(&legacy_id.to_owned()),
        "legacy thread skill turned on after restart: {skills_after:?}"
    );
    let rewritten = host
        .call(
            "chatCall",
            json!({
                "botId": bot,
                "name": "save_skill",
                "arguments": {"id": legacy_id, "name": "Legacy", "description": "Adopted.", "instructions": "New."}
            }),
        )
        .await;
    assert_eq!(rewritten["skill"]["id"], legacy_id, "parent bot can rewrite adopted legacy skill");
}

#[tokio::test]
async fn a_claude_task_keeps_its_announced_skills_across_session_loads() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "claude no-fork").await;
    let description = "Coordinates production releases.";
    let memory = "Prefers a dry run before deploying.";
    host.call("updateBot", json!({"id": bot, "description": description})).await;
    host.write_memory(Some(&bot), "MEMORY.md", &format!("- {memory}\n"));
    host.reply(&bot, "ADD Ship it|Read the release notes").await;
    let done = task(&host, &bot, "Ship it", "done").await;
    let initial = task_prompts(&host, &bot, "Ship it").into_iter().next().unwrap();
    let session = initial["session"].as_str().unwrap();
    let sessions = || host.log(&bot, "claude_sessions.jsonl");
    let ended = async |pid: &Value| {
        wait("the task agent to exit", async || {
            sessions().into_iter().any(|e| e["method"] == "exit" && &e["pid"] == pid).then_some(())
        })
        .await;
    };
    let opening = sessions().into_iter().find(|e| e["method"] == "session/new" && e["session"] == session).unwrap();
    let system = opening["system"].as_str().unwrap();
    let assert_task_context = |text: &str| {
        for absent in [
            "<agent_profile>",
            r#"<warm_patch kind="profile">"#,
            "Title: Mika",
            description,
            r#"<warm_patch kind="memory">"#,
            memory,
        ] {
            assert!(!text.contains(absent), "{absent} in the task context: {text}");
        }
    };
    assert!(system.starts_with("<codync_instructions>\n# Your task\n\nYou are doing one task"), "{system}");
    assert_task_context(system);
    assert!(!system.contains("Skills you can use"), "{system}");
    ended(&opening["pid"]).await;

    let db =
        rusqlite::Connection::open_with_flags(host.home.join("codync.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let announced = || -> String {
        db.query_row(
            "SELECT json_extract(v, '$.announced.skills_brief') FROM kv WHERE k = ?1",
            [format!("context.{bot}.{session}")],
            |row| row.get(0),
        )
        .unwrap()
    };
    assert!(announced().is_empty(), "the task opened with no skills");

    let continue_task = async |message: &str, load_count| {
        assert_eq!(tell(&host, &bot, &done, message).await["reopened"], true);
        let finished = result(&host, &bot, "Ship it", &format!("Thread {message}:")).await;
        assert_eq!(finished["thread"], done["thread"]);
        let loads: Vec<_> =
            sessions().into_iter().filter(|e| e["method"] == "session/load" && e["session"] == session).collect();
        assert_eq!(loads.len(), load_count, "the task reloaded its original session");
        let load = loads.last().unwrap();
        assert_eq!(load["system"], system, "the load used the frozen task instructions");
        ended(&load["pid"]).await;

        let prompt = thread_prompts(&host, &bot)
            .into_iter()
            .find(|p| p["text"].as_str().is_some_and(|t| t.contains(message)))
            .unwrap();
        assert_eq!(prompt["session"], session);
        let text = prompt["text"].as_str().unwrap().to_owned();
        assert_task_context(&text);
        (text, announced())
    };

    host.call(
        "chatCall",
        json!({"botId": bot, "name": "save_skill",
            "arguments": {"name": "B", "description": "Release steps.", "instructions": "1. Build."}}),
    )
    .await;
    let added = continue_task("use the new skill", 1).await;
    let unchanged = continue_task("confirm the steps", 2).await;
    host.call("updateBot", json!({"id": bot, "skills": []})).await;
    let removed = continue_task("continue without the skill", 3).await;

    let updates = [&added, &unchanged, &removed].map(|(text, _)| text.matches("<skills_update>").count());
    let empty_list = removed.0.contains("Skills: none.");
    let delivered_b = added.1.contains("- B: Release steps.");
    eprintln!(
        "three loads of {session} with the frozen system: updates {updates:?}, empty list {empty_list}, \
         SQLite B after first and second turns {delivered_b}/{}, empty after third {}",
        unchanged.1 == added.1,
        removed.1.is_empty(),
    );
    assert_eq!(updates, [1, 0, 1], "add, keep, and remove skills across the three loads");
    assert!(delivered_b && added.0.contains(&added.1), "the first prompt delivered the recorded skill");
    assert_eq!(unchanged.1, added.1);
    assert!(empty_list && removed.1.is_empty(), "the last prompt revoked the recorded skill");
}

#[tokio::test]
async fn a_standard_task_resends_skill_updates_dropped_by_compaction() {
    let mut counts = Vec::new();
    for initially_enabled in [false, true] {
        let host = Host::start().await;
        let bot = host.fixture_bot("Mika", "work_agent.py", "standard defer-system track-skills").await;
        let save_skill = async || {
            host.call(
                "chatCall",
                json!({"botId": bot, "name": "save_skill",
                    "arguments": {"name": "B", "description": "Release steps.", "instructions": "1. Build."}}),
            )
            .await;
        };
        if initially_enabled {
            save_skill().await;
        }
        let sessions = || host.log(&bot, "standard_sessions.jsonl");
        let exited = async |pid: &Value| {
            wait("the task agent to exit", async || {
                sessions().into_iter().find(|e| e["method"] == "exit" && &e["pid"] == pid)
            })
            .await;
        };
        host.reply(&bot, "ADD Keep going|Finish the release").await;
        let mut done = task(&host, &bot, "Keep going", "done").await;
        let initial = &task_prompts(&host, &bot, "Keep going")[0];
        let session = initial["session"].as_str().unwrap();
        let opening = sessions().into_iter().find(|e| e["method"] == "session/new" && e["session"] == session).unwrap();
        exited(&opening["pid"]).await;
        let opening_text = opening["system"].as_str().unwrap();
        assert_eq!(opening_text.contains("- B: Release steps."), initially_enabled);
        if initially_enabled {
            assert_eq!(host.call("updateBot", json!({"id": bot, "skills": []})).await["bot"]["skills"], json!([]));
        } else {
            save_skill().await;
        }
        let expected = if initially_enabled { "Skills: none." } else { "- B: Release steps." };
        let mut updates = Vec::new();
        let overlay = host.workspace(&bot).join(format!("fixture-skills-{session}"));
        for (index, message) in ["record the update COMPACT_AGAIN", "continue after the summary", "check one more time"]
            .into_iter()
            .enumerate()
        {
            assert_eq!(tell(&host, &bot, &done, message).await["reopened"], true);
            done = result(&host, &bot, "Keep going", &format!("Thread {message}:")).await;
            let loaded =
                sessions().into_iter().rfind(|e| e["method"] == "session/load" && e["session"] == session).unwrap();
            assert_eq!(loaded["activeSystem"], opening["system"]);
            exited(&loaded["pid"]).await;
            let prompt = thread_prompts(&host, &bot)
                .into_iter()
                .find(|p| p["text"].as_str().unwrap().contains(message))
                .unwrap();
            assert_eq!(prompt["session"], session);
            let text = prompt["text"].as_str().unwrap();
            let count = text.matches("<skills_update>").count();
            assert!(count == 0 || text.contains(expected), "{text}");
            updates.push(count);
            if index == 0 {
                assert!(!overlay.exists(), "compaction discarded the delivered update");
            }
        }
        let dropped = host.log(&bot, "compacted_skills.jsonl");
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0]["session"], session);
        assert!(dropped[0]["dropped"].as_str().unwrap().contains(expected));
        eprintln!("standard {session} dropped {expected:?} before the turn succeeded, update counts {updates:?}");
        counts.push(updates);
    }
    assert_eq!(counts, [[1, 1, 0], [1, 1, 0]]);
}

#[tokio::test]
async fn a_first_message_agent_retries_compacted_instructions_after_a_failed_prompt() {
    let mut counts = Vec::new();
    for handed_out in [true, false] {
        let host = Host::start().await;
        let bot = host.fixture_bot("Mika", "work_agent.py", "report-compaction no-fork").await;
        let title = "Try again";
        let rejected = "refuse the refreshed instructions FAIL_SKILL_PROMPT";
        let retry = "deliver the refreshed instructions";
        let quiet = "check without a repeat";
        if handed_out {
            host.reply(&bot, "ADD Try again|COMPACT_NOW HOLD:before_retry").await;
            let working = task(&host, &bot, title, "working").await;
            wait("the compacting task prompt", async || task_prompts(&host, &bot, title).into_iter().next()).await;
            assert_eq!(tell(&host, &bot, &working, rejected).await["queued"], true);
            release(&host, &bot, "before_retry");
            let failed = task(&host, &bot, title, "failed").await;
            assert_eq!(tell(&host, &bot, &failed, retry).await["reopened"], true);
            let done = result(&host, &bot, title, &format!("Thread {retry}:")).await;
            assert_eq!(tell(&host, &bot, &done, quiet).await["reopened"], true);
            result(&host, &bot, title, &format!("Thread {quiet}:")).await;
        } else {
            host.reply(&bot, "start the chat").await;
            host.reply(&bot, "COMPACT_AGAIN").await;
            host.call("send", json!({"botId": bot, "text": rejected, "clientNonce": "reject-profile"})).await;
            entry(&host, &bot, "the rejected profile prompt", |e| {
                e["data"]["text"].as_str().is_some_and(|text| text.contains("Fixture rejected the prompt"))
            })
            .await;
            host.reply(&bot, retry).await;
            host.reply(&bot, quiet).await;
        }
        let prompts = host.log(&bot, "prompts.jsonl");
        let [failed, retried, after] = [rejected, retry, quiet]
            .map(|message| prompts.iter().find(|p| p["text"].as_str().unwrap().contains(message)).unwrap());
        assert_eq!(failed["session"], retried["session"]);
        assert_eq!(failed["session"], after["session"]);
        let copies = [failed, retried, after].map(|p| p["text"].as_str().unwrap().matches("<bot_profile>").count());
        let expected = if handed_out { "Continue following the user's original brief." } else { "Title: Mika" };
        for prompt in [failed, retried] {
            let text = prompt["text"].as_str().unwrap();
            if text.contains("<bot_profile>") {
                assert!(text.contains("Your context was summarized.") && text.contains(expected), "{text}");
            }
        }
        eprintln!("FirstMessage task={handed_out} session {} profile counts {copies:?}", failed["session"]);
        counts.push(copies);
    }
    assert_eq!(counts, [[1, 1, 0], [1, 1, 0]]);
}

#[tokio::test]
async fn a_first_message_task_retries_its_opening_after_a_cancelled_prompt() {
    // Exercise the fresh opening when the agent has no session/fork.
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "no-fork").await;
    let title = "Try again";
    host.reply(&bot, "ADD Try again|RETURN_CANCELLED").await;
    let initial = wait("the initial task prompt", async || task_prompts(&host, &bot, title).into_iter().next()).await;
    let session = initial["session"].as_str().unwrap();
    let stopped = task(&host, &bot, title, "stopped").await;
    assert_stopped_task_prompt(&host, &bot, &stopped, session, false).await;

    let retry = "deliver the opening";
    let quiet = "continue without the opening";
    assert_eq!(tell(&host, &bot, &stopped, retry).await["reopened"], true);
    let done = result(&host, &bot, title, &format!("Thread {retry}:")).await;
    assert_eq!(tell(&host, &bot, &done, quiet).await["reopened"], true);
    result(&host, &bot, title, &format!("Thread {quiet}:")).await;

    let prompts = thread_prompts(&host, &bot);
    let [retried, after]: &[Value; 2] = prompts.as_slice().try_into().unwrap();
    let texts = [&initial, retried, after].map(|prompt| {
        assert_eq!(prompt["session"], session);
        prompt["text"].as_str().unwrap()
    });
    let counts = texts.map(|text| text.matches("<bot_profile>").count());
    eprintln!("FirstMessage task {session}: opening counts {counts:?}");
    assert_eq!(counts, [1, 1, 0]);
    let opening = texts[0].split_once("</bot_profile>").unwrap().0;
    assert!(opening.contains("away from the chat where it was handed out"));
    assert_eq!(texts[1].split_once("</bot_profile>").unwrap().0, opening);
}

#[tokio::test]
async fn a_standard_task_retries_its_session_after_a_resume_bookkeeping_error() {
    retry_task_after_reopen_bookkeeping_error(Reopen::Resume, ReopenClose::Unsupported).await;
}

#[tokio::test]
async fn a_standard_task_closes_the_failed_resume_and_keeps_background_work() {
    retry_task_after_reopen_bookkeeping_error(Reopen::Resume, ReopenClose::Supported).await;
}

#[tokio::test]
async fn a_standard_task_restarts_its_agent_when_close_is_rejected() {
    retry_task_after_reopen_bookkeeping_error(Reopen::Resume, ReopenClose::Refused).await;
}

#[tokio::test]
async fn a_standard_task_closes_the_failed_load_and_keeps_background_work() {
    retry_task_after_reopen_bookkeeping_error(Reopen::Load, ReopenClose::Supported).await;
}

#[tokio::test]
async fn a_standard_task_restarts_its_agent_after_a_load_bookkeeping_error_without_close() {
    retry_task_after_reopen_bookkeeping_error(Reopen::Load, ReopenClose::Unsupported).await;
}

#[tokio::test]
async fn a_claude_chat_retries_its_session_after_a_reopen_memory_write_fails() {
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "claude strict-reopen with-close").await;
    host.reply(&bot, "open the chat").await;
    let [first]: [Value; 1] = host.log(&bot, "prompts.jsonl").try_into().unwrap();
    let session = &first["session"];
    host.restart(|_| {}).await;
    let db = rusqlite::Connection::open(host.home.join("codync.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_reopen_memory BEFORE INSERT ON kv WHEN NEW.k GLOB 'memory.opening.*'
         BEGIN SELECT RAISE(ABORT, 'fixture refused the reopen memory write'); END;",
    )
    .unwrap();
    host.call("send", json!({"botId": bot, "text": "try the reopened chat"})).await;
    entry(&host, &bot, "the reopen memory error", |e| {
        e["data"]["text"].as_str().is_some_and(|text| text.contains("fixture refused the reopen memory write"))
    })
    .await;
    db.execute_batch("DROP TRIGGER reject_reopen_memory").unwrap();

    host.reply(&bot, "retry the chat after the write failure").await;
    let prompts = host.log(&bot, "prompts.jsonl");
    assert_eq!(&prompts.last().unwrap()["session"], session, "retry must preserve the original conversation");
    let events: Vec<_> = host
        .log(&bot, "claude_sessions.jsonl")
        .into_iter()
        .filter(|e| &e["session"] == session && e["method"] != "session/new")
        .collect();
    let methods: Vec<_> = events.iter().map(|e| e["method"].as_str().unwrap()).collect();
    assert_eq!(methods, ["session/load", "session/close", "session/load"]);
    assert!(events.iter().all(|e| e["rejected"] != true && e["pid"] == events[0]["pid"]));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReopenClose {
    Unsupported,
    Supported,
    Refused,
}

async fn retry_task_after_reopen_bookkeeping_error(reopen: Reopen, close: ReopenClose) {
    let host = Host::start().await;
    let method = reopen.method();
    let mut options = String::from("standard strict-reopen");
    if reopen == Reopen::Resume {
        options.push_str(" resume-only");
    }
    if close != ReopenClose::Unsupported {
        options.push_str(" with-close");
    }
    let bot = host.fixture_bot("Mika", "work_agent.py", &options).await;
    let sessions = || host.log(&bot, "standard_sessions.jsonl");
    let title = "Retry the task";
    host.reply(&bot, "ADD Retry the task|COMPACT_NOW").await;
    let done = task(&host, &bot, title, "done").await;
    let task_opened = &task_prompts(&host, &bot, title)[0];
    let session = task_opened["session"].as_str().unwrap();
    let opening = sessions().into_iter().find(|e| e["method"] == "session/new" && e["session"] == session).unwrap();
    wait("the original task agent to exit", async || {
        sessions().into_iter().find(|e| e["method"] == "exit" && e["pid"] == opening["pid"])
    })
    .await;
    host.call(
        "chatCall",
        json!({"botId": bot, "name": "save_skill",
            "arguments": {"name": "B", "description": "Release steps.", "instructions": "1. Build."}}),
    )
    .await;

    let db = rusqlite::Connection::open(host.home.join("codync.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    let snapshot_key = format!("context.{bot}.{session}");
    assert_eq!(
        db.execute("UPDATE kv SET v = json_remove(v, '$.confirmedTaskSkills') WHERE k = ?1", [&snapshot_key]).unwrap(),
        1,
        "an older snapshot needs bookkeeping for the frozen opening"
    );

    let gate = flag(&host, &bot, &format!("hold-load-{session}"));
    if close == ReopenClose::Refused {
        flag(&host, &bot, &format!("fail-close-{session}"));
    }
    assert_eq!(tell(&host, &bot, &done, "reopen with B").await["reopened"], true);
    let reopens = || -> Vec<Value> {
        sessions().into_iter().filter(|e| e["method"] == method && e["session"] == session).collect()
    };
    let accepted = wait("the held session reopen", async || reopens().into_iter().next()).await;
    assert_eq!(accepted["gate"], "initial");
    assert_eq!(accepted["system"], opening["system"]);
    let workspace = host.workspace(&bot);
    let background = if close == ReopenClose::Supported {
        Some(
            wait("the detached worker to start under the reopening agent", async || {
                let parent = format!(" {}", accepted["pid"]);
                std::fs::read_to_string(workspace.join("background-ready")).ok().filter(|s| s.ends_with(&parent))
            })
            .await,
        )
    } else {
        None
    };
    db.execute_batch("CREATE TABLE fixture_reopen_failure(k TEXT PRIMARY KEY, armed INTEGER NOT NULL);").unwrap();
    db.execute("INSERT INTO fixture_reopen_failure VALUES(?1, 1)", [&snapshot_key]).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_reopen_snapshot BEFORE INSERT ON kv
         WHEN CASE WHEN EXISTS(SELECT 1 FROM fixture_reopen_failure WHERE k = NEW.k AND armed = 1)
              THEN json_type(NEW.v, '$.pendingTaskSkills') IS NOT NULL ELSE 0 END
         BEGIN
             SELECT RAISE(FAIL, 'fixture refused the snapshot write');
         END;",
    )
    .unwrap();
    let retry_gate = flag(&host, &bot, &format!("hold-retry-load-{session}"));
    let retry_text = "retry the same session HOLD:reopen_retry";
    assert_eq!(tell(&host, &bot, &done, retry_text).await["queued"], true);
    std::fs::remove_file(gate).unwrap();
    let refusal_count = async || {
        transcript(&host, &bot, &done)
            .await
            .into_iter()
            .filter(|entry| {
                entry["data"]["text"].as_str().is_some_and(|text| text.contains("fixture refused the snapshot write"))
            })
            .count()
    };
    wait("the first reopen bookkeeping error", async || (refusal_count().await == 1).then_some(())).await;
    let held_reopens = wait("the retry session reopen", async || {
        let seen = reopens();
        (seen.len() == 2).then_some(seen)
    })
    .await;
    assert_ne!(
        held_reopens[1]["rejected"], true,
        "{method} retried session {session} still held by PID {}",
        held_reopens[0]["pid"]
    );
    assert_eq!(held_reopens[0]["gate"], "initial");
    assert_eq!(held_reopens[1]["gate"], "retry");
    let stored_before_retry: Value = serde_json::from_str(
        &db.query_row("SELECT v FROM kv WHERE k = ?1", [&snapshot_key], |r| r.get::<_, String>(0)).unwrap(),
    )
    .unwrap();
    assert!(
        stored_before_retry["pendingTaskSkills"].is_null(),
        "the failed post-response write did not credit delivery"
    );
    assert_eq!(stored_before_retry["taskSkillsUncertain"], true, "the reopen reached the agent");
    assert!(thread_prompts(&host, &bot).is_empty(), "queued retry prompted before the retry gate opened");
    assert_eq!(db.execute("UPDATE fixture_reopen_failure SET armed = 0 WHERE k = ?1", [&snapshot_key]).unwrap(), 1);
    std::fs::remove_file(retry_gate).unwrap();
    let resumed_prompt = wait("the prompt from the queued retry", async || {
        thread_prompts(&host, &bot).into_iter().find(|p| p["text"].as_str().unwrap().contains(retry_text))
    })
    .await;
    let events = sessions();
    let [first, retry]: [usize; 2] = events
        .iter()
        .enumerate()
        .filter(|(_, e)| e["method"] == method && e["session"] == session)
        .map(|(index, _)| index)
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    let close_event =
        events[first + 1..retry].iter().find(|e| e["method"] == "session/close" && e["session"] == session);
    let first_pid = &events[first]["pid"];
    let retry_pid = &events[retry]["pid"];
    if background.is_some() {
        release(&host, &bot, "background");
    }
    let worker_finished = if close == ReopenClose::Supported && first_pid == retry_pid {
        Some(
            wait("the detached worker to finish during the retry", async || {
                std::fs::read_to_string(workspace.join("background-finished")).ok().filter(|s| s.contains(' '))
            })
            .await,
        )
    } else {
        None
    };
    release(&host, &bot, "reopen_retry");
    result(&host, &bot, title, &format!("Thread {retry_text}:")).await;
    assert_eq!(
        db.query_row("SELECT armed FROM fixture_reopen_failure WHERE k = ?1", [&snapshot_key], |r| r.get::<_, i32>(0))
            .unwrap(),
        0
    );
    assert_eq!(refusal_count().await, 1);
    eprintln!(
        "{close:?}: {method} of {session} accepted by PID {first_pid}, close {close_event:?}, next open PID {retry_pid}, retry prompt session {}, detached worker {background:?}",
        resumed_prompt["session"]
    );
    assert_eq!(first_pid == retry_pid, close == ReopenClose::Supported);
    assert_eq!(
        close_event.map(|e| e["rejected"].as_bool().unwrap()),
        match close {
            ReopenClose::Unsupported => None,
            ReopenClose::Supported => Some(false),
            ReopenClose::Refused => Some(true),
        }
    );
    if let Some(event) = close_event {
        assert_eq!(&event["pid"], first_pid);
    }
    assert_eq!(resumed_prompt["session"], session);
    let prompt_text = resumed_prompt["text"].as_str().unwrap();
    assert_eq!(prompt_text.matches("<skills_update>").count(), 1);
    assert!(prompt_text.contains("- B: Release steps."));
    if let Some(finished) = worker_finished {
        assert_eq!(Some(&finished), background.as_ref());
        assert!(finished.ends_with(&format!(" {first_pid}")));
        eprintln!("detached worker finished with unchanged PID and parent {finished}");
    }
}

#[tokio::test]
async fn a_first_message_agent_recovers_an_opening_lost_before_compaction() {
    for compacted in [false, true] {
        let host = Host::start().await;
        let bot = host.fixture_bot("Mika", "work_agent.py", "report-compaction native-compact").await;
        let db = rusqlite::Connection::open(host.home.join("codync.db")).unwrap();
        db.busy_timeout(Duration::from_secs(5)).unwrap();
        db.execute_batch(
            "CREATE TABLE fixture_adopt_failure(bot TEXT PRIMARY KEY, fired INTEGER NOT NULL);
             CREATE TRIGGER reject_adoption BEFORE INSERT ON kv
             WHEN EXISTS(SELECT 1 FROM fixture_adopt_failure WHERE fired = 0 AND NEW.k GLOB ('context.' || bot || '.*'))
             BEGIN
                 UPDATE fixture_adopt_failure SET fired = 1;
                 SELECT RAISE(FAIL, 'fixture refused the initial snapshot');
             END;",
        )
        .unwrap();
        db.execute("INSERT INTO fixture_adopt_failure VALUES(?1, 0)", [&bot]).unwrap();
        let send = async |text: &str| {
            host.call("send", json!({"botId": bot, "text": text, "clientNonce": uuid::Uuid::new_v4().to_string()}))
                .await
        };
        send("try the initial opening").await;
        entry(&host, &bot, "the snapshot adoption error", |e| {
            e["data"]["text"].as_str().is_some_and(|text| text.contains("fixture refused the initial snapshot"))
        })
        .await;
        assert_eq!(db.query_row("SELECT fired FROM fixture_adopt_failure", [], |r| r.get::<_, i32>(0)).unwrap(), 1);
        let stored =
            |key: &str| -> Option<String> { db.query_row("SELECT v FROM kv WHERE k = ?1", [key], |r| r.get(0)).ok() };
        let opened = host.log(&bot, "servers.jsonl");
        let session = opened[0]["session"].as_str().unwrap();
        let snapshot_key = format!("context.{bot}.{session}");
        assert_eq!(host.log(&bot, "prompts.jsonl"), Vec::<Value>::new());
        assert!(stored(&snapshot_key).is_none());
        if compacted {
            wait("the native compact command to be registered", async || {
                stored(&format!("agent.commands.{bot}")).filter(|commands| commands.contains("\"compact\""))
            })
            .await;
            host.reply(&bot, "/compact").await;
            let commands = host.log(&bot, "prompts.jsonl");
            assert_eq!(commands[0]["session"], session);
            assert_eq!(commands[0]["text"], "/compact");
            assert_eq!(
                stored(&format!("context.epoch.{bot}.{session}")),
                Some(format!("{session}\t1\tnative-compaction"))
            );
            let rebased = wait("the rebased opening to be saved", async || stored(&snapshot_key)).await;
            let rebased: Value = serde_json::from_str(&rebased).unwrap();
            assert_eq!(rebased["epoch"], 1);
            assert_eq!(rebased["unprompted"], true, "the native command did not deliver the opening");
        }
        send("refuse the missing opening FAIL_SKILL_PROMPT").await;
        entry(&host, &bot, "the failed recovery prompt", |e| {
            e["data"]["text"].as_str().is_some_and(|text| text.contains("Fixture rejected the prompt"))
        })
        .await;
        host.reply(&bot, "recover the opening").await;
        host.reply(&bot, "continue without the opening").await;
        let prompts = host.log(&bot, "prompts.jsonl");
        let rounds: &[Value; 3] = prompts[usize::from(compacted)..].try_into().unwrap();
        let copies = rounds.each_ref().map(|p| {
            assert_eq!(p["session"], session);
            p["text"].as_str().unwrap().matches("<bot_profile>").count()
        });
        let profile = |p: &Value| {
            p["text"]
                .as_str()
                .unwrap()
                .split_once("<bot_profile>")
                .and_then(|(_, text)| text.split_once("</bot_profile>").map(|(opening, _)| opening.to_owned()))
        };
        eprintln!("FirstMessage {session} compacted={compacted} opening counts {copies:?}");
        assert_eq!(copies, if compacted { [1, 1, 0] } else { [0, 0, 0] });
        assert_eq!(profile(&rounds[0]), profile(&rounds[1]));
        if compacted {
            assert_eq!(host.log(&bot, "loads.jsonl").first(), Some(&json!({"session": session})));
            assert_ne!(prompts[0]["pid"], rounds[0]["pid"], "the rebase restarted the agent");
            let opening = profile(&rounds[1]).unwrap();
            assert!(opening.contains("Your context was summarized") && opening.contains("Title: Mika"), "{opening}");
        }
    }
}

#[tokio::test]
async fn a_claude_task_revokes_a_skill_disabled_during_a_compacted_session_load() {
    compacted_task_skills_on_reopen("claude", CompactedSkill::Disabled).await;
}

#[tokio::test]
async fn a_standard_acp_task_revokes_a_skill_disabled_during_a_compacted_session_load() {
    compacted_task_skills_on_reopen("standard", CompactedSkill::Disabled).await;
}

#[tokio::test]
async fn a_standard_acp_task_announces_skills_after_a_deferred_load() {
    compacted_task_skills_on_reopen("standard defer-system", CompactedSkill::Enabled).await;
}

#[tokio::test]
async fn a_standard_acp_task_announces_skills_after_a_deferred_resume() {
    compacted_task_skills_on_reopen("standard resume-only defer-system", CompactedSkill::Enabled).await;
}

#[tokio::test]
async fn an_upgraded_standard_acp_task_revokes_the_frozen_skill_on_reopen() {
    compacted_task_skills_on_reopen("standard", CompactedSkill::Legacy).await;
}

#[tokio::test]
async fn an_upgraded_claude_task_revokes_the_frozen_skill_on_reopen() {
    compacted_task_skills_on_reopen("claude", CompactedSkill::Legacy).await;
}

#[tokio::test]
#[ignore = "requires CODYNC_LEGACY_HOST_BIN built from 7c987db23 and work_agent.py from fac1a2af8 beside it"]
async fn a_legacy_standard_task_revokes_skills_after_reopening_a_refreshed_system() {
    let legacy = std::env::var_os("CODYNC_LEGACY_HOST_BIN")
        .expect("set CODYNC_LEGACY_HOST_BIN to codync-host built from 7c987db230544b8eb98afef4254f63d3931133d0");
    let mut host = Host::start_from(Path::new(&legacy), &[]).await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "standard defer-system legacy-upgrade").await;
    let legacy_fixture = Path::new(&legacy).with_file_name("work_agent.py").canonicalize().expect(
        "place host/tests/fixtures/work_agent.py from fac1a2af8d77046b4d5cf6085cdcb12e3db89191 beside codync-host",
    );
    let marker = flag(&host, &bot, "legacy-work-agent");
    std::fs::write(&marker, legacy_fixture.to_str().unwrap()).unwrap();
    let title = "Legacy task";
    let skill = "- B: Release steps.";
    host.reply(&bot, "ADD Legacy task|COMPACT_NOW HOLD:legacy_start").await;
    let initial = wait("the legacy task prompt", async || {
        host.log(&bot, "prompts.jsonl")
            .into_iter()
            .find(|p| p["text"].as_str().is_some_and(|t| t.contains("[Task]") && t.contains("\"Legacy task\".")))
    })
    .await;
    let session = initial["session"].as_str().unwrap();
    let events = |host: &Host, method: &str| -> Vec<Value> {
        host.log(&bot, "standard_sessions.jsonl")
            .into_iter()
            .filter(|event| event["session"] == session && event["method"] == method)
            .collect()
    };
    let ended = async |host: &Host, pid: &Value| {
        wait("the task agent to exit", async || {
            host.log(&bot, "standard_sessions.jsonl")
                .into_iter()
                .find(|event| event["method"] == "exit" && &event["pid"] == pid)
        })
        .await;
    };
    let db =
        rusqlite::Connection::open_with_flags(host.home.join("codync.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    let kv =
        |key: &str| -> Option<String> { db.query_row("SELECT v FROM kv WHERE k = ?1", [key], |row| row.get(0)).ok() };
    let snapshot = || -> Value { serde_json::from_str(&kv(&format!("context.{bot}.{session}")).unwrap()).unwrap() };
    let compacted = async |revision: u32, id: &str| {
        let key = format!("context.epoch.{bot}.{session}");
        let expected = format!("{session}\t{revision}\t{id}");
        wait(id, async || (kv(&key).as_deref() == Some(&expected)).then_some(())).await;
    };
    compacted(1, "task-compaction").await;
    release(&host, &bot, "legacy_start");
    let done = task(&host, &bot, title, "done").await;
    ended(&host, &events(&host, "session/new")[0]["pid"]).await;

    host.call(
        "chatCall",
        json!({"botId": bot, "name": "save_skill",
            "arguments": {"name": "B", "description": "Release steps.", "instructions": "1. Build."}}),
    )
    .await;
    let apply = flag(&host, &bot, &format!("apply-system-{session}"));
    assert_eq!(tell(&host, &bot, &done, "COMPACT_AGAIN FAIL_SKILL_PROMPT HOLD:legacy_origin").await["reopened"], true);
    compacted(2, "task-compaction-again").await;
    let saved = snapshot();
    let [origin_load] = events(&host, "session/load").try_into().unwrap();
    assert!(origin_load["activeSystem"].as_str().unwrap().contains(skill));
    assert_eq!(origin_load["activeSystem"], saved["system"]);
    assert_eq!(saved["epoch"], 1);
    assert_eq!(saved["announced"]["skills_brief"], "");
    let mut saved_identity = saved["systemIdentity"].clone();
    assert!(saved_identity.get("project_settings").is_none());
    saved_identity["project_settings"] = json!(false);
    let saved_skills = saved_identity["skills_brief"].as_str().unwrap();
    assert!(saved_skills.contains(skill));
    let (before_skills, after_skills) =
        saved["system"].as_str().unwrap().split_once(&format!("\n\n{saved_skills}")).unwrap();
    let refreshed_opening = format!("{before_skills}{after_skills}");
    for key in ["loadedTaskSkills", "confirmedTaskSkills", "pendingTaskSkills"] {
        assert!(saved.get(key).is_none(), "{key} in the historical snapshot");
    }
    let bot_change = host.call("updateBot", json!({"id": bot, "skills": []})).await;
    assert_eq!(bot_change["bot"]["skills"], json!([]));
    std::fs::remove_file(apply).unwrap();
    release(&host, &bot, "legacy_origin");
    let failed = task(&host, &bot, title, "failed").await;
    ended(&host, &origin_load["pid"]).await;
    assert_eq!(snapshot(), saved);
    host.restart(|_| std::fs::remove_file(&marker).unwrap()).await;

    let first_message = "finish after upgrade HOLD:confirm";
    assert_eq!(tell(&host, &bot, &failed, first_message).await["reopened"], true);
    let thread_prompt = async |host: &Host, message: &str| {
        wait(message, async || {
            thread_prompts(host, &bot)
                .into_iter()
                .find(|prompt| prompt["text"].as_str().is_some_and(|text| text.contains(message)))
        })
        .await
    };
    let first = thread_prompt(&host, first_message).await;
    let before_reply = snapshot();
    let [_, upgraded] = events(&host, "session/load").try_into().unwrap();
    assert_eq!(before_reply["epoch"], 2);
    assert_eq!(before_reply["system"], saved["system"]);
    assert_eq!(before_reply["systemIdentity"], saved_identity);
    assert_eq!(before_reply["announced"], saved_identity);
    assert_eq!(upgraded["system"], refreshed_opening);
    assert_eq!(upgraded["activeSystem"], origin_load["activeSystem"]);
    assert_eq!(before_reply["pendingTaskSkills"], "");
    assert!(before_reply.get("confirmedTaskSkills").is_none());
    release(&host, &bot, "confirm");
    let finished = result(&host, &bot, title, &format!("Thread {first_message}:")).await;
    ended(&host, &upgraded["pid"]).await;
    let delivered = snapshot();

    let second_message = "check the same opening";
    assert_eq!(tell(&host, &bot, &finished, second_message).await["reopened"], true);
    result(&host, &bot, title, &format!("Thread {second_message}:")).await;
    let replay = thread_prompt(&host, second_message).await;
    let [_, _, repeat] = events(&host, "session/load").try_into().unwrap();
    ended(&host, &repeat["pid"]).await;
    assert_eq!(repeat["system"], refreshed_opening);
    assert_eq!(repeat["activeSystem"], origin_load["activeSystem"]);
    let updates = [&first, &replay].map(|prompt| {
        assert_eq!(prompt["session"], session);
        prompt["text"].as_str().unwrap().matches("<skills_update>").count()
    });
    let revoked = first["text"].as_str().unwrap().contains("\nSkills: none.\n</skills_update>");
    eprintln!(
        "{session} upgraded from epoch 1 to 2, frozen system still contains B: \
         updates {updates:?}, revoked {revoked}, pending before prompt reply {}, confirmed before reply {}, \
         confirmed after reply {}, announced after reply {}",
        before_reply["pendingTaskSkills"],
        before_reply["confirmedTaskSkills"],
        delivered["confirmedTaskSkills"],
        delivered["announced"]["skills_brief"],
    );
    assert_eq!(updates, [1, 0]);
    assert!(revoked);
    assert!([&first, &replay].iter().all(|prompt| !prompt["text"].as_str().unwrap().contains(skill)));
    for state in [delivered, snapshot()] {
        assert_eq!(state["epoch"], 2);
        assert_eq!(state["system"], saved["system"]);
        assert_eq!(state["systemIdentity"], saved_identity);
        assert_eq!(state["announced"]["skills_brief"], "");
        assert_eq!(state["confirmedTaskSkills"], "");
        assert!(state.get("pendingTaskSkills").is_none());
        assert!(state.get("taskSkillsUncertain").is_none());
    }
}

#[tokio::test]
async fn a_standard_acp_task_does_not_credit_skills_from_a_failed_reopen() {
    compacted_task_skills_on_reopen("standard", CompactedSkill::FailedReopen).await;
}

#[tokio::test]
async fn a_standard_acp_task_retries_the_skill_update_after_a_failed_prompt() {
    compacted_task_skills_on_reopen("standard defer-system", CompactedSkill::RetryPrompt).await;
}

#[tokio::test]
async fn a_standard_acp_task_retries_the_skill_update_after_a_cancelled_prompt() {
    compacted_task_skills_on_reopen("standard defer-system", CompactedSkill::CancelledPrompt).await;
}

#[tokio::test]
async fn a_standard_acp_task_retries_the_skill_update_when_its_agent_finishes_after_stop() {
    compacted_task_skills_on_reopen("standard defer-system", CompactedSkill::StoppedPrompt).await;
}

#[tokio::test]
async fn a_standard_task_revokes_a_skill_seen_before_acp_cancellation() {
    continue_without_skill_after_stopped_prompt(false).await;
}

#[tokio::test]
async fn a_standard_task_revokes_a_skill_seen_before_stop_with_a_successful_reply() {
    continue_without_skill_after_stopped_prompt(true).await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_late_worktree_check_leaves_the_continued_turn_to_finish() {
    settle_worktree_and_stop(ReleaseFirst::Worktree).await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_stopped_worktree_turn_can_finish_before_the_old_check() {
    settle_worktree_and_stop(ReleaseFirst::Cancel).await;
}

#[cfg(unix)]
#[derive(Clone, Copy, Debug)]
enum ReleaseFirst {
    Worktree,
    Cancel,
}

#[cfg(unix)]
fn stub_worktree_status(bin: &Path) {
    use std::os::unix::fs::PermissionsExt as _;

    std::fs::create_dir(bin).unwrap();
    let git = bin.join("git");
    std::fs::write(
        &git,
        r#"#!/bin/sh
for arg in "$@"; do
    if [ "$arg" = "--untracked-files=all" ] && [ -f release-hold-check ] && mkdir release-check-started 2>/dev/null; then
        n=0
        while [ ! -f release-check ] && [ -d "$PWD" ] && [ "$n" -lt 1500 ]; do
            sleep 0.02
            n=$((n + 1))
        done
        break
    fi
done
exec "$CODYNC_TEST_REAL_GIT" "$@"
"#,
    )
    .unwrap();
    std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o700)).unwrap();
}

#[cfg(unix)]
async fn settle_worktree_and_stop(first: ReleaseFirst) {
    use std::os::unix::ffi::OsStrExt as _;

    let actual_git = std::process::Command::new("/bin/sh").args(["-c", "command -v git"]).output().unwrap();
    if !actual_git.status.success() {
        return;
    }
    let bin = std::env::temp_dir().join(format!("codync-hold-git-{}", uuid::Uuid::new_v4()));
    stub_worktree_status(&bin);
    let mut path_first = bin.as_os_str().to_owned();
    if let Some(existing) = std::env::var_os(common::PATH_FIRST) {
        path_first.push(":");
        path_first.push(existing);
    }
    let host = Host::start_with(&[
        (common::PATH_FIRST, &path_first),
        ("CODYNC_TEST_REAL_GIT", OsStr::from_bytes(actual_git.stdout.trim_ascii())),
    ])
    .await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "standard defer-system track-skills").await;
    let repo = host.home.join("project");
    std::fs::create_dir(&repo).unwrap();
    assert!(git_repo(&repo));
    host.call("updateBot", json!({"id": bot, "cwd": repo})).await;

    let title = "Ship it";
    host.reply(&bot, "ADD Ship it|TOUCH HOLD:opening|place=worktree").await;
    let opening = in_worktree(&host, &bot, title).await;
    let folder = Path::new(opening["worktree"]["path"].as_str().unwrap());
    let release = |name: &str| std::fs::write(folder.join(format!("release-{name}")), "").unwrap();
    release("hold-check");
    release("opening");
    let done = task(&host, &bot, title, "done").await;
    wait("the first task's Git status to block", async || folder.join("release-check-started").is_dir().then_some(()))
        .await;
    let [initial] = task_prompts_in(folder, title).try_into().unwrap();
    let session = initial["session"].as_str().unwrap();

    // Hold the parent chat while the report's side session is free to answer in the thread's conversation.
    host.call("send", json!({"botId": bot, "text": "ADD Hold reporting|Hold the parent turn|hold"})).await;
    task(&host, &bot, "Hold reporting", "waiting").await;
    assert_eq!(row(&host, &bot).await["status"], "working");
    host.call(
        "chatCall",
        json!({"botId": bot, "name": "save_skill",
            "arguments": {"name": "B", "description": "Release steps.", "instructions": "1. Build."}}),
    )
    .await;
    let interrupted = "use B HOLD:interrupted END_AFTER_CANCEL HOLD_CANCEL:interrupted";
    assert_eq!(tell(&host, &bot, &done, interrupted).await["reopened"], true);
    let overlay = folder.join(format!("fixture-skills-{session}"));
    wait("the same ACP session to apply B", async || {
        std::fs::read_to_string(&overlay).ok().filter(|skills| skills.contains("- B: Release steps."))
    })
    .await;
    let process =
        logged(folder, "standard_sessions.jsonl").into_iter().rfind(|event| event["session"] == session).unwrap();
    let pid = process["pid"].to_string();
    assert_eq!(host.call("updateBot", json!({"id": bot, "skills": []})).await["bot"]["skills"], json!([]));
    host.call("stopWork", json!({"botId": bot, "taskId": id(&done)})).await;
    let stopped = task(&host, &bot, title, "stopped").await;
    assert!(stopped["result"].is_null());
    wait("the fixture to hold the cancel reply", async || {
        folder.join("release-cancel-seen-interrupted").is_file().then_some(())
    })
    .await;

    let finish_cancel = async || {
        release("cancel-interrupted");
        wait("the stopped turn to finish or its agent to exit", async || {
            let stopped = transcript(&host, &bot, &done).await.iter().any(|e| e["data"]["stopReason"] == "cancelled");
            (stopped || !common::alive(&pid)).then_some(stopped)
        })
        .await
    };
    let finish_check = async || {
        let rev = row(&host, &bot).await["rev"].as_i64().unwrap();
        let mut events = host.events().await;
        release("check");
        tokio::time::timeout(Duration::from_secs(8), async {
            while let Some(event) = events.recv().await {
                if event["type"] == "bot" && event["bot"]["id"] == bot && event["rev"].as_i64().unwrap() > rev {
                    return;
                }
            }
            panic!("the bot event stream closed");
        })
        .await
        .expect("the completed Git check dispatched again");
    };
    let turn_settled = match first {
        ReleaseFirst::Worktree => {
            let conversation = conversation_of(&host, &done).await;
            finish_check().await;
            reply(&host, &conversation, &format!("Relayed: Report {title}:")).await;
            wait("the report's side turn to end while cancellation is held", async || {
                (row(&host, &conversation).await["status"] == "idle").then_some(())
            })
            .await;
            assert!(
                !history(&host, &bot).await.iter().any(|e| e["data"]["conclusion"]["conversation"] == conversation),
                "the report must wait for the thread to finish"
            );
            finish_cancel().await
        }
        ReleaseFirst::Cancel => {
            let settled = finish_cancel().await;
            finish_check().await;
            settled
        }
    };
    host.call("stop", json!({"botId": bot})).await;
    let report = relayed_for(&host, &bot, title).await;
    assert!(report.contains(opening["worktree"]["branch"].as_str().unwrap()), "{report}");

    let retry = "continue with the current skills";
    let again = "check the result once more";
    let mut previous = stopped;
    for words in [retry, again] {
        assert_eq!(tell(&host, &bot, &previous, words).await["reopened"], true);
        previous = result(&host, &bot, title, &format!("Thread {words}:")).await;
        assert_eq!(previous["thread"], opening["thread"]);
        assert_eq!(previous["worktree"], opening["worktree"]);
    }
    let prompts = logged(folder, "prompts.jsonl");
    let texts = [interrupted, retry, again].map(|words| {
        let [prompt] = prompts
            .iter()
            .filter(|p| p["text"].as_str().unwrap().contains(words))
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        assert_eq!(prompt["session"], session);
        prompt["text"].as_str().unwrap()
    });
    let updates = texts.map(|text| text.matches("<skills_update>").count());
    let revoked = texts[1].contains("\nSkills: none.\n</skills_update>");
    eprintln!(
        "Released {first:?} first in {session}: stopped turn settled {turn_settled}, skill updates {updates:?}, revoked {revoked}"
    );
    assert_eq!(updates, [1, 1, 0]);
    assert!(turn_settled && revoked);
    assert!(std::fs::read_to_string(overlay).unwrap().ends_with("\nSkills: none."));
    assert!(folder.join("made.txt").is_file());
    drop(host);
    let _ = std::fs::remove_dir_all(bin);
}

async fn continue_without_skill_after_stopped_prompt(stop_requested: bool) {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "standard defer-system track-skills").await;
    let title = "Ship it";
    host.reply(&bot, "ADD Ship it|Finish the release").await;
    let done = task(&host, &bot, title, "done").await;
    let [initial] = task_prompts(&host, &bot, title).try_into().unwrap();
    let session = initial["session"].as_str().unwrap();
    let db = rusqlite::Connection::open(host.home.join("codync.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    let snapshot_key = format!("context.{bot}.{session}");
    let snapshot = || {
        let raw: String = db.query_row("SELECT v FROM kv WHERE k = ?1", [&snapshot_key], |r| r.get(0)).unwrap();
        serde_json::from_str::<Value>(&raw).unwrap()
    };
    let check_opening = |snapshot: &Value| {
        assert_eq!(snapshot["epoch"], 0);
        assert_eq!(snapshot["announced"]["skills_brief"], "");
        assert_eq!(snapshot["confirmedTaskSkills"], "");
        assert!(snapshot.get("pendingTaskSkills").is_none());
    };
    check_opening(&snapshot());

    host.call(
        "chatCall",
        json!({"botId": bot, "name": "save_skill",
            "arguments": {"name": "B", "description": "Release steps.", "instructions": "1. Build."}}),
    )
    .await;
    let ending = if stop_requested { "END_AFTER_CANCEL" } else { "RETURN_CANCELLED" };
    let message = format!("use B HOLD:skill_update {ending}");
    assert_eq!(tell(&host, &bot, &done, &message).await["reopened"], true);
    let interrupted = wait("the held skill update", async || thread_prompts(&host, &bot).into_iter().next()).await;
    let text = interrupted["text"].as_str().unwrap();
    assert_eq!(interrupted["session"], session);
    assert_eq!(text.matches("<skills_update>").count(), 1);
    let (_, update) = text.split_once("<skills_update>\n").unwrap();
    assert!(update.contains("\n- B: Release steps. "), "{text}");
    let overlay = host.workspace(&bot).join(format!("fixture-skills-{session}"));
    wait("the held agent to see B", async || {
        std::fs::read_to_string(&overlay).ok().filter(|skills| skills.contains("- B: Release steps."))
    })
    .await;
    check_opening(&snapshot());
    let context_at_end = record_task_end_context(&db, &bot, &done, &snapshot_key);
    assert_eq!(host.call("updateBot", json!({"id": bot, "skills": []})).await["bot"]["skills"], json!([]));

    if stop_requested {
        host.call("stopWork", json!({"botId": bot, "taskId": id(&done)})).await;
    } else {
        release(&host, &bot, "skill_update");
    }
    let stopped = task(&host, &bot, title, "stopped").await;
    let retry = "continue with the current skills";
    let again = "check the result once more";
    let continued = tell(&host, &bot, &stopped, retry).await;
    assert_eq!(continued["reopened"], true);
    assert_stopped_task_prompt(&host, &bot, &stopped, session, stop_requested).await;
    let resumed = result(&host, &bot, title, &format!("Thread {retry}:")).await;
    assert_eq!(resumed["thread"], done["thread"]);

    let at_stop = context_at_end("stopped");
    let at_notice = context_at_end("stop_notice");
    let at_done = context_at_end("done");
    for saved in [&at_stop, &at_notice, &at_done] {
        check_opening(saved);
    }
    eprintln!(
        "Task {session}: continuation queued {}, uncertainty at stopped {}, stop notice {} and done {}",
        continued["queued"],
        at_stop["taskSkillsUncertain"],
        at_notice["taskSkillsUncertain"],
        at_done["taskSkillsUncertain"],
    );
    assert_eq!(at_notice["taskSkillsUncertain"], true, "skill delivery is uncertain when the actor closes the turn");
    if !stop_requested {
        assert_eq!(at_stop["taskSkillsUncertain"], true, "ACP cancellation publishes the settled task");
    }
    assert!(at_done.get("taskSkillsUncertain").is_none(), "the successful revocation is settled at task completion");

    assert_eq!(tell(&host, &bot, &resumed, again).await["reopened"], true);
    task(&host, &bot, title, "done").await;
    check_opening(&snapshot());

    let [interrupted, retried, after] = thread_prompts(&host, &bot).try_into().unwrap();
    let texts = [&interrupted, &retried, &after].map(|prompt| {
        assert_eq!(prompt["session"], session);
        prompt["text"].as_str().unwrap()
    });
    let counts = texts.map(|text| text.matches("<skills_update>").count());
    let revoked = texts[1].contains("\nSkills: none.\n</skills_update>");
    assert!(texts[2].contains(again), "{}", texts[2]);
    eprintln!("Task {session}: skill update counts {counts:?}, revoked {revoked}");
    assert_eq!(counts, [1, 1, 0], "restate the current list once after the interrupted update");
    assert!(revoked, "{}", texts[1]);
    assert!(std::fs::read_to_string(overlay).unwrap().ends_with("\nSkills: none."));
}

fn record_task_end_context<'a>(
    db: &'a rusqlite::Connection,
    bot: &str,
    task: &Value,
    snapshot_key: &str,
) -> impl Fn(&str) -> Value + 'a {
    // Capture each boundary in SQLite so a later snapshot write cannot race the observation.
    db.execute_batch(
        "CREATE TABLE fixture_task_end_keys(box_key TEXT, task_id TEXT, thread_id TEXT, snapshot_key TEXT);
         CREATE TABLE fixture_task_end_context(status TEXT PRIMARY KEY, snapshot TEXT NOT NULL);
         CREATE TRIGGER fixture_capture_task_end AFTER UPDATE OF v ON kv
         WHEN NEW.k = (SELECT box_key FROM fixture_task_end_keys)
         BEGIN
             INSERT INTO fixture_task_end_context
             SELECT json_extract(task.value, '$.status'), context.v
             FROM fixture_task_end_keys JOIN kv AS context ON context.k = snapshot_key
             CROSS JOIN json_each(NEW.v) AS task
             WHERE json_extract(task.value, '$.id') = task_id
               AND json_extract(task.value, '$.status') IN ('stopped', 'done')
             ON CONFLICT (status) DO NOTHING;
         END;
         CREATE TRIGGER fixture_capture_stop_notice AFTER INSERT ON entries
         WHEN json_extract(NEW.data, '$.stopReason') = 'cancelled'
         BEGIN
             INSERT INTO fixture_task_end_context
             SELECT 'stop_notice', context.v
             FROM fixture_task_end_keys JOIN kv AS context ON context.k = snapshot_key
             WHERE thread_id = NEW.bot_id
             ON CONFLICT (status) DO NOTHING;
         END;",
    )
    .unwrap();
    db.execute(
        "INSERT INTO fixture_task_end_keys VALUES (?1, ?2, ?3, ?4)",
        [&format!("work.{bot}"), id(task), task["thread"].as_str().unwrap(), snapshot_key],
    )
    .unwrap();
    move |status| {
        let raw: String = db
            .query_row("SELECT snapshot FROM fixture_task_end_context WHERE status = ?1", [status], |row| row.get(0))
            .unwrap();
        serde_json::from_str(&raw).unwrap()
    }
}

async fn assert_stopped_task_prompt(host: &Host, bot: &str, stopped: &Value, session: &str, stop_requested: bool) {
    wait("a cancelled turn in the task transcript", async || {
        transcript(host, bot, stopped)
            .await
            .into_iter()
            .find(|e| e["data"]["stopReason"] == "cancelled" && e["data"]["text"] == "Stopped.")
    })
    .await;
    assert!(stopped["result"].is_null(), "{stopped}");
    let outcomes = host.log(bot, "prompt_outcomes.jsonl");
    let reason = if stop_requested { "end_turn" } else { "cancelled" };
    assert_eq!(outcomes, [json!({"session": session, "stopReason": reason, "cancelReceived": stop_requested})]);
    eprintln!("Stopped task {session}: ACP {reason}, session/cancel received: {stop_requested}");
}

enum CompactedSkill {
    Enabled,
    Disabled,
    Legacy,
    FailedReopen,
    RetryPrompt,
    CancelledPrompt,
    StoppedPrompt,
}

async fn compacted_task_skills_on_reopen(mode: &str, skill: CompactedSkill) {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", &format!("{mode} no-fork")).await;
    let skill_line = "- B: Release steps.";
    let retry_status = match skill {
        CompactedSkill::RetryPrompt => Some("failed"),
        CompactedSkill::CancelledPrompt | CompactedSkill::StoppedPrompt => Some("stopped"),
        _ => None,
    };
    let enabled = matches!(skill, CompactedSkill::Enabled) || retry_status.is_some();
    let save_skill = async || {
        host.call(
            "chatCall",
            json!({"botId": bot, "name": "save_skill",
                "arguments": {"name": "B", "description": "Release steps.", "instructions": "1. Build."}}),
        )
        .await;
    };
    if !enabled {
        save_skill().await;
    }
    host.reply(&bot, "ADD Ship it|COMPACT_NOW HOLD:compact").await;
    let initial =
        wait("the initial task prompt", async || task_prompts(&host, &bot, "Ship it").into_iter().next()).await;
    let session = initial["session"].as_str().unwrap();
    let db = rusqlite::Connection::open(host.home.join("codync.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    let stored =
        |key: &str| -> Option<String> { db.query_row("SELECT v FROM kv WHERE k = ?1", [key], |row| row.get(0)).ok() };
    let snapshot_key = format!("context.{bot}.{session}");
    let snapshot = || -> Value { serde_json::from_str(&stored(&snapshot_key).unwrap()).unwrap() };
    let epoch_key = format!("context.epoch.{bot}.{session}");
    let compaction = format!("{session}\t1\ttask-compaction");
    wait("the compaction notification to advance the epoch", async || {
        (stored(&epoch_key).as_deref() == Some(&compaction)).then_some(())
    })
    .await;
    let original = snapshot();
    let original_skills = &original["systemIdentity"]["skills_brief"];
    assert_eq!(original_skills.as_str().unwrap().contains(skill_line), !enabled);
    assert_eq!(&original["announced"]["skills_brief"], original_skills);

    let log = if mode == "claude" { "claude_sessions.jsonl" } else { "standard_sessions.jsonl" };
    let sessions = || host.log(&bot, log);
    let ended = async |pid: &Value| {
        wait("the task agent to exit", async || {
            sessions().into_iter().any(|e| e["method"] == "exit" && &e["pid"] == pid).then_some(())
        })
        .await;
    };
    let opening = sessions().into_iter().find(|e| e["method"] == "session/new" && e["session"] == session).unwrap();
    release(&host, &bot, "compact");
    let done = task(&host, &bot, "Ship it", "done").await;
    ended(&opening["pid"]).await;

    if enabled {
        save_skill().await;
    }
    let method = if mode.contains("resume-only") { "session/resume" } else { "session/load" };
    let loads = || -> Vec<Value> {
        sessions().into_iter().filter(|e| e["method"] == method && e["session"] == session).collect()
    };
    let gate = host.workspace(&bot).join(format!("hold-load-{session}"));
    std::fs::write(&gate, "").unwrap();
    let first_message = match skill {
        CompactedSkill::Enabled => "finish with B HOLD:delivery",
        CompactedSkill::RetryPrompt => "finish with B HOLD:delivery FAIL_SKILL_PROMPT",
        CompactedSkill::CancelledPrompt => "finish with B HOLD:delivery RETURN_CANCELLED",
        CompactedSkill::StoppedPrompt => "finish with B HOLD:delivery END_AFTER_CANCEL",
        _ => "finish without B",
    };
    assert_eq!(tell(&host, &bot, &done, first_message).await["reopened"], true);
    let load = wait("the held reopen request", async || loads().into_iter().next()).await;
    let applied = load["system"].as_str().unwrap();
    let rendered = snapshot();
    assert_eq!(rendered["epoch"], 1);
    assert_eq!(applied, opening["system"].as_str().unwrap());
    assert_eq!(applied.contains(skill_line), !enabled, "{applied}");
    assert_eq!(rendered["system"], applied);
    assert_eq!(&rendered["announced"]["skills_brief"], original_skills, "no update has reached the agent");
    if enabled {
        assert_eq!(load["activeSystem"], opening["system"], "the active opening still lacks B");
    } else {
        let bot_change = host.call("updateBot", json!({"id": bot, "skills": []})).await;
        assert_eq!(bot_change["bot"]["skills"], json!([]));
    }
    assert!(thread_prompts(&host, &bot).is_empty(), "the task still awaits the load response");
    if matches!(skill, CompactedSkill::FailedReopen) {
        flag(&host, &bot, &format!("fail-load-{session}"));
    }
    std::fs::remove_file(gate).unwrap();
    if matches!(skill, CompactedSkill::FailedReopen) {
        let fresh = result(&host, &bot, "Ship it", &format!("Thread {first_message}:")).await;
        assert_eq!(fresh["thread"], done["thread"]);
        let prompts = thread_prompts(&host, &bot);
        assert_eq!(prompts.len(), 1);
        assert_ne!(prompts[0]["session"], session);
        assert!(!prompts[0]["text"].as_str().unwrap().contains("<skills_update>"));
        let opened = sessions()
            .into_iter()
            .find(|e| e["method"] == "session/new" && e["session"] == prompts[0]["session"])
            .unwrap();
        assert!(!opened["system"].as_str().unwrap().contains(skill_line));
        let mut expected = rendered;
        if let Some(retry) = loads().get(1) {
            assert!(!retry["system"].as_str().unwrap().contains(skill_line));
            // The retry may have delivered the withdrawal before returning its error, but cannot confirm it.
            expected["taskSkillsUncertain"] = json!(true);
        }
        assert_eq!(snapshot(), expected, "a failed reopen does not credit skill delivery");
        eprintln!("failed load of {session} credited no skills; new session {}", prompts[0]["session"]);
        return;
    }
    let early_announcement = if enabled {
        wait("the held prompt after reopen", async || thread_prompts(&host, &bot).into_iter().next()).await;
        let announced = snapshot()["announced"]["skills_brief"].clone();
        if matches!(skill, CompactedSkill::StoppedPrompt) {
            host.call("stopWork", json!({"botId": bot, "taskId": id(&done)})).await;
        } else {
            release(&host, &bot, "delivery");
        }
        Some(announced)
    } else {
        None
    };

    let finished = async |message: &str, load_count: usize| {
        let finished = result(&host, &bot, "Ship it", &format!("Thread {message}:")).await;
        assert_eq!(finished["thread"], done["thread"]);
        let loads = loads();
        assert_eq!(loads.len(), load_count);
        let expected = if mode.starts_with("standard") && !enabled && load_count > 1 {
            let (head, skills) = applied.split_once("\n\n<bot_skills>\n").unwrap();
            let (_, tail) = skills.split_once("\n</bot_skills>").unwrap();
            format!("{head}{tail}")
        } else {
            applied.to_owned()
        };
        assert_eq!(loads.last().unwrap()["system"], expected);
        ended(&loads.last().unwrap()["pid"]).await;
        let prompt = thread_prompts(&host, &bot)
            .into_iter()
            .find(|p| p["text"].as_str().is_some_and(|t| t.contains(message)))
            .unwrap();
        assert_eq!(prompt["session"], session);
        prompt["text"].as_str().unwrap().to_owned()
    };
    let mut interrupted_announcement = None;
    let (mut notice, mut load_count) = if let Some(status) = retry_status {
        let interrupted = task(&host, &bot, "Ship it", status).await;
        if status == "stopped" {
            assert_stopped_task_prompt(
                &host,
                &bot,
                &interrupted,
                session,
                matches!(skill, CompactedSkill::StoppedPrompt),
            )
            .await;
        }
        ended(&load["pid"]).await;
        let prompts = thread_prompts(&host, &bot);
        assert_eq!(prompts[0]["session"], session);
        let text = prompts[0]["text"].as_str().unwrap();
        assert_eq!(text.matches("<skills_update>").count(), 1);
        assert!(text.contains("- B: Release steps."), "{text}");
        interrupted_announcement = Some(snapshot()["announced"]["skills_brief"].clone());
        assert_eq!(tell(&host, &bot, &interrupted, "retry with B").await["reopened"], true);
        (finished("retry with B", 2).await, 3)
    } else {
        (finished(first_message, 1).await, 2)
    };
    if matches!(skill, CompactedSkill::Legacy) {
        assert!(notice.contains("Skills: none."), "the saved opening has B after the task heard the revocation");
        let mut legacy = snapshot();
        assert_eq!(legacy["announced"]["skills_brief"], "");
        legacy.as_object_mut().unwrap().retain(|key, _| {
            matches!(
                key.as_str(),
                "session" | "epoch" | "system" | "systemIdentity" | "announced" | "memory" | "unprompted"
            )
        });
        assert_eq!(
            db.execute("UPDATE kv SET v = ?1 WHERE k = ?2", rusqlite::params![legacy.to_string(), snapshot_key])
                .unwrap(),
            1
        );
        assert_eq!(tell(&host, &bot, &done, "continue the upgraded task").await["reopened"], true);
        notice = finished("continue the upgraded task", load_count).await;
        load_count += 1;
    }
    let delivered = snapshot();
    assert_eq!(tell(&host, &bot, &done, "check the final result").await["reopened"], true);
    let replay = finished("check the final result", load_count).await;
    let latest = snapshot();
    let updates = [&notice, &replay].map(|text| text.matches("<skills_update>").count());
    let expected_list = if enabled { "- B: Release steps." } else { "Skills: none." };
    let has_list = notice.contains(expected_list);
    eprintln!(
        "{mode} {method} of {session} at epoch 1: updates {updates:?}, expected list {has_list}, \
         legacy {}, announced before prompt reply {early_announcement:?}",
        matches!(skill, CompactedSkill::Legacy),
    );
    if let Some(announced) = interrupted_announcement {
        eprintln!(
            "{session}: update counts [1, {}, {}], announced after interruption {announced}",
            updates[0], updates[1]
        );
        assert_eq!(announced, "", "the interrupted prompt must leave the skill update pending");
    }
    assert_eq!(updates, [1, 0], "confirm the current skills once after reopening");
    assert!(has_list, "{notice}");
    if enabled {
        assert_eq!(early_announcement, Some(json!("")), "the held prompt has not completed");
    }
    for state in [delivered, latest] {
        let announced = state["announced"]["skills_brief"].as_str().unwrap();
        if enabled {
            assert!(announced.contains(skill_line));
        } else {
            assert_eq!(announced, "");
        }
    }
    for text in [notice, replay] {
        for absent in [r#"<warm_patch kind="profile">"#, "Title: Mika", r#"<warm_patch kind="memory">"#] {
            assert!(!text.contains(absent), "{absent} in the task prompt: {text}");
        }
        assert!(enabled || !text.contains("- B: Release steps."), "{text}");
    }
}

/// What a thread's `ask_chat` calls got back, oldest first.
fn chat_asked(host: &Host, bot: &str) -> Vec<Value> {
    let results = host.log(bot, "ask_chat.jsonl").into_iter();
    results
        .map(|r| serde_json::from_str(r["content"][0]["text"].as_str().expect("text is a string")).unwrap_or(r))
        .collect()
}

/// The session that got the turn with a thread's question `words`: the bot's side of their conversation.
fn question_session(host: &Host, bot: &str, words: &str) -> Option<Value> {
    let prompts = logged(&host.workspace(bot), "prompts.jsonl");
    let asked = |t: &str| t.contains("<thread_question") && t.contains(words);
    prompts.into_iter().find(|p| p["text"].as_str().is_some_and(asked)).map(|p| p["session"].clone())
}

/// The chat's final reply that says `words` (the conclusion of a conversation with a thread carries the side's words
/// since it last concluded), once it is there.
async fn said_in_chat(host: &Host, bot: &str, words: &str) -> String {
    wait(words, async || {
        let entries = history(host, bot).await;
        let found = entries.into_iter().find(|e| {
            e["kind"] == "agent"
                && e["data"]["final"] == true
                && e["data"]["text"].as_str().is_some_and(|t| t.contains(words))
        });
        found.map(|e| e["data"]["text"].as_str().expect("text is a string").to_owned())
    })
    .await
}

/// The conversation of `bot` with the thread of `task` (a work row), once it is there.
async fn conversation_of(host: &Host, task: &Value) -> String {
    wait("the thread's conversation", async || {
        let bots = host.snapshot().await["bots"].as_array().cloned().unwrap_or_default();
        let with = |b: &&Value| {
            b["conversation"].is_object() && b["members"].as_array().is_some_and(|m| m.contains(&task["thread"]))
        };
        bots.iter().find(with).and_then(|b| b["id"].as_str()).map(str::to_owned)
    })
    .await
}

#[tokio::test]
async fn a_thread_asks_its_chat_and_goes_on_with_the_answer() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "hello").await;
    host.reply(&bot, "ADD Deploy|CHATQ:which branch?;").await;

    // The call returns at once; the bot's side of its conversation with the thread answers with its reply, which is
    // the thread's next message, a turn of its own whose last message is the report. The conclusion carries both.
    let concluded = said_in_chat(&host, &bot, "Relayed: Heard Chat: which branch?").await;
    assert!(concluded.starts_with("Chat: which branch?"), "the answer, then the report: {concluded}");
    let asked = chat_asked(&host, &bot);
    assert_eq!(asked[0]["asked"], true, "{asked:?}");
    let prompts = logged(&host.workspace(&bot), "prompts.jsonl");
    let side = question_session(&host, &bot, "which branch?").expect("the question's turn");
    assert_ne!(side, prompts[0]["session"], "a side session, not the chat's own");
    let question = prompts.iter().find(|p| p["session"] == side).expect("its prompt")["text"].as_str().unwrap();
    assert!(question.contains("\"Deploy\"") && question.contains("Your reply is the answer"), "{question}");
    let done = task(&host, &bot, "Deploy", "done").await;
    // The question, as the thread's words, and the answer are in the conversation, not in the chat.
    let talk = history(&host, &conversation_of(&host, &done).await).await;
    let question = talk.iter().find(|e| e["data"]["text"] == "which branch?").expect("the question");
    assert_eq!(question["data"]["author"], done["thread"], "{question}");
    assert!(talk.iter().any(|e| e["data"]["text"] == "Chat: which branch?"), "{talk:?}");
    let chat = history(&host, &bot).await;
    assert!(!chat.iter().any(|e| e["data"]["text"] == "Chat: which branch?"), "{chat:?}");

    // The chat shows the task it handed out and that it was asked, each a capsule leading to their conversation.
    let shown = |lead| capsules(&chat, lead);
    let (handed, asked) = (shown("handedOut"), shown("asked"));
    assert_eq!((handed.len(), asked.len()), (1, 1), "{chat:?}");
    assert_eq!(handed[0]["id"], asked[0]["id"]);
    assert_eq!((&handed[0]["status"], &asked[0]["status"]), (&json!("completed"), &json!("completed")));

    // Refused from the chat itself.
    let ask = json!({"botId": bot, "name": "ask_chat", "arguments": {"question": "which?"}});
    let refused = host.refused("chatCall", ask).await;
    assert!(refused.contains("ask_chat is for a thread"), "{refused}");
}

/// A thread that asks twice before an answer came waits for the newest; both answers reach it, and its bot's chat gets
/// one conclusion, after the report, not one a question.
#[tokio::test]
async fn a_thread_that_asks_twice_brings_its_chat_one_conclusion_after_its_report() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Twice|CHATQ:first?;CHATQ:second?;").await;
    let done = task(&host, &bot, "Twice", "done").await;
    let thread = history(&host, done["thread"].as_str().unwrap()).await;
    for answer in ["Chat: first?", "Chat: second?"] {
        assert!(thread.iter().any(|e| e["data"]["text"] == answer), "{answer} reached the thread: {thread:?}");
    }
    let concluded = said_in_chat(&host, &bot, "Relayed: ").await;
    assert!(concluded.contains("Chat: first?") && concluded.contains("Chat: second?"), "{concluded}");
    tokio::time::sleep(Duration::from_millis(500)).await;
    let notices: Vec<Value> =
        history(&host, &bot).await.into_iter().filter(|e| e["data"]["conclusion"].is_object()).collect();
    assert_eq!(notices.len(), 1, "one conclusion: {notices:?}");
    assert!(notices[0]["data"]["conclusion"]["text"].as_str().unwrap().contains("Relayed: "), "after the report");
}

/// A thread the user opened asks its bot's chat too, in a conversation opened for it: the answer comes back to it, and
/// the chat shows the question's row.
#[tokio::test]
async fn a_thread_the_user_opened_asks_the_chat_and_gets_the_answer() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "hello").await;
    let text = "CHATQ:which provider?;";
    host.call("startThread", json!({"botId": bot, "text": text})).await;
    let done = wait("the answer in the thread", async || {
        let row = task(&host, &bot, text, "done").await;
        row["result"].as_str().is_some_and(|r| r.contains("Chat: which provider?")).then_some(row)
    })
    .await;

    let prompts = logged(&host.workspace(&bot), "prompts.jsonl");
    let question = prompts.iter().filter_map(|p| p["text"].as_str()).find(|t| t.contains("<thread_question"));
    let question = question.expect("the chat's turn");
    assert!(question.contains("which the user opened to work with you directly"), "{question}");
    let talk = conversation_of(&host, &done).await;
    let here = capsules(&history(&host, &bot).await, "asked");
    let asked = |name: &str, incoming: bool| json!([{"id": talk, "name": name, "status": "completed", "incoming": incoming, "lead": "asked"}]);
    assert_eq!(json!(here), asked(text, true));
    let there = capsules(&history(&host, done["thread"].as_str().unwrap()).await, "asked");
    assert_eq!(json!(there), asked("Mika", false), "and the thread shows whom it asked");
    assert!(capsules(&history(&host, &bot).await, "handedOut").is_empty(), "the user opened it");
}

/// The capsules (`data.conversation`) among `entries` that say `lead`.
fn capsules(entries: &[Value], lead: &str) -> Vec<Value> {
    entries.iter().map(|e| e["data"]["conversation"].clone()).filter(|c| c["lead"] == lead).collect()
}

/// Two of a bot's threads ask the same other bot: each in its own conversation with it, naming the thread, and each
/// answer comes back to the thread that asked. The bot's own chat takes no turn for them.
#[tokio::test]
async fn threads_ask_another_bot_and_each_gets_its_own_answer() {
    let host = Host::start().await;
    let ada = host.fixture_bot("Ada", "work_agent.py", "").await;
    let bo = host.fixture_bot("Bo", "work_agent.py", "").await;
    let briefs = ["one", "two"].map(|words| format!("BOTQ:{bo} {words};"));
    for text in &briefs {
        host.call("startThread", json!({"botId": ada, "text": text})).await;
    }
    for (text, words) in briefs.iter().zip(["one", "two"]) {
        let row = wait("its answer", async || {
            let row = task(&host, &ada, text, "done").await;
            row["result"].as_str().is_some_and(|r| r.starts_with("Heard bot:")).then_some(row)
        })
        .await;
        let result = row["result"].as_str().unwrap();
        assert!(result.contains(&format!("(\"{words}\")")) && result.contains("Request done"), "{result}");
        // The thread shows its own request, as the two bots' chats do.
        let shown = history(&host, row["thread"].as_str().unwrap()).await;
        let link = shown.iter().find(|e| e["data"]["conversation"].is_object()).expect("its row");
        assert_eq!(link["data"]["conversation"]["status"], "completed", "{link}");
    }
    let bots = host.snapshot().await["bots"].as_array().unwrap().clone();
    // Each thread is a side of its own conversation with Bo (docs/features/conversations.md: a thread's message_bot).
    let between: Vec<&Value> = bots.iter().filter(|b| b["conversation"].is_object()).collect();
    assert_eq!(between.len(), 2, "one conversation for each thread");
    let mut from: Vec<String> = Vec::new();
    for talk in &between {
        let said = history(&host, talk["id"].as_str().unwrap()).await;
        let asked: Vec<String> =
            said.iter().filter_map(|e| e["data"]["fromThread"]["title"].as_str().map(str::to_owned)).collect();
        assert_eq!(asked.len(), 1, "{asked:?}");
        from.extend(asked);
    }
    from.sort_unstable();
    assert_eq!(from, briefs.iter().map(String::as_str).collect::<Vec<_>>());
    let heard = logged(&host.workspace(&bo), "prompts.jsonl");
    assert!(heard.iter().any(|p| p["text"].as_str().unwrap().contains("Ada, in its thread")), "{heard:?}");
    assert!(history(&host, &ada).await.iter().all(|e| e["kind"] != "agent"), "Ada's chat took no turn");
}

/// Stop in the conversation while the bot's side works on the question: no answer can come, so the thread hears that
/// and finishes.
#[tokio::test]
async fn a_question_whose_turn_the_user_stopped_leaves_no_thread_waiting() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "hello").await;
    let text = "CHATQ:PAUSE:never;";
    host.call("startThread", json!({"botId": bot, "text": text})).await;
    let asked = async || capsules(&history(&host, &bot).await, "asked").into_iter().next();
    wait("the side's turn on it", async || asked().await.filter(|ask| ask["status"] == "sent")).await;
    let row = task(&host, &bot, text, "working").await;
    host.call("stop", json!({"botId": conversation_of(&host, &row).await})).await;
    wait("the thread to go on", async || {
        let row = task(&host, &bot, text, "done").await;
        row["result"].as_str().is_some_and(|r| r.contains("no answer comes")).then_some(())
    })
    .await;
    assert_eq!(asked().await.expect("its capsule")["status"], "failed");

    // Work the chat handed out goes on all the same.
    host.reply(&bot, "ADD Own|CHATQ:PAUSE:own;").await;
    let own = wait_for_row(&host, &bot, "Own", |row| row["awaiting"] == "chat").await;
    wait("the question's turn", async || question_session(&host, &bot, "PAUSE:own")).await;
    host.call("stop", json!({"botId": conversation_of(&host, &own).await})).await;
    wait("the task to go on", async || {
        let row = task(&host, &bot, "Own", "done").await;
        row["result"].as_str().is_some_and(|r| r.contains("no answer comes")).then_some(())
    })
    .await;
}

/// The words a thread's side session in a conversation was asked: its sibling's `<thread_message>`.
fn sibling_heard(host: &Host, bot: &str, words: &str) -> Option<Value> {
    let prompts = logged(&host.workspace(bot), "prompts.jsonl");
    let asked = |t: &str| t.contains("<thread_message") && t.contains(words);
    prompts.into_iter().find(|p| p["text"].as_str().is_some_and(asked))
}

/// The entries of `thread` that a conversation's conclusion brought it.
async fn concluded(host: &Host, thread: &str) -> Vec<Value> {
    history(host, thread).await.into_iter().filter(|e| e["data"]["concluded"] == true).collect()
}

/// A thread tells another working thread something: the other answers from a side session of their conversation, a
/// fork of its own session, while its own turn goes on; the teller waits for that answer and goes on with it, and the
/// other thread's own session gets the conversation's conclusion once, after its turn.
#[tokio::test]
async fn a_thread_asks_another_thread_waits_and_goes_on_with_its_answer() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Refactor|HOLD:refactor").await;
    let refactor = task(&host, &bot, "Refactor", "working").await;
    let thread = refactor["thread"].as_str().unwrap().to_owned();
    host.reply(&bot, "ADD OAuth|PEERQ:Refactor;").await;

    // Refactor still works on its own turn: its side session answered, and OAuth went on with the answer.
    let asked = task(&host, &bot, "OAuth", "done").await;
    let result = asked["result"].as_str().unwrap();
    assert!(result.contains("Heard bot:") && result.contains("Heard thread: what will you change?"), "{asked}");
    assert!(result.contains("answered your message (\"what will you change?\")"), "{result}");
    assert_eq!(task(&host, &bot, "Refactor", "working").await["id"], refactor["id"]);
    let side = sibling_heard(&host, &bot, "what will you change?").expect("its side session's turn");
    let brief = logged(&host.workspace(&bot), "prompts.jsonl")
        .into_iter()
        .find(|p| p["text"].as_str().is_some_and(|t| t.contains("<task_brief") && t.contains("HOLD:refactor")))
        .expect("Refactor's own turn");
    assert_ne!(side["session"], brief["session"], "a side session, not Refactor's own");
    let forks = logged(&host.workspace(&bot), "forks.jsonl");
    let fork = forks.iter().find(|f| f["to"] == side["session"]).expect("the side session is a fork");
    assert_eq!(fork["from"], brief["session"], "of Refactor's own session: {forks:?}");
    let capsule = |entries: Vec<Value>, name: &str| {
        let found = entries.into_iter().map(|e| e["data"]["conversation"].clone()).find(|c| c["name"] == name);
        found.unwrap_or_else(|| panic!("no capsule of {name}"))
    };
    let told = capsule(history(&host, &thread).await, "OAuth");
    let teller = capsule(history(&host, asked["thread"].as_str().unwrap()).await, "Refactor");
    assert_eq!((&told["incoming"], &teller["incoming"]), (&json!(true), &json!(false)));
    assert_eq!(told["id"], teller["id"], "both lead to one conversation");
    // Each message there names the thread that wrote it, the answer too: the clients list no thread as a bot.
    let talk = history(&host, &conversation_of(&host, &asked).await).await;
    let wrote = talk.iter().filter(|e| e["kind"] == "agent").map(|e| e["data"]["fromThread"]["title"].as_str());
    assert_eq!(wrote.collect::<Vec<_>>(), [Some("OAuth"), Some("Refactor")], "{talk:?}");

    // Refactor's own session reads the conclusion once its turn ends, and that is its report.
    release(&host, &bot, "refactor");
    let done = task(&host, &bot, "Refactor", "done").await;
    assert_eq!(done["result"], "Heard thread: what will you change?", "{done}");
    assert_eq!(concluded(&host, &thread).await.len(), 1, "one conclusion");

    // An ended thread takes nothing more.
    host.reply(&bot, "ADD Late|HOLD:late").await;
    let late = task(&host, &bot, "Late", "working").await;
    let tell = json!({"botId": late["thread"], "name": "tell_thread",
        "arguments": {"thread": refactor["id"], "text": "one more thing"}});
    let refused = host.refused("chatCall", tell).await;
    assert!(refused.contains("has ended: nothing was sent"), "{refused}");
    release(&host, &bot, "late");
}

/// Thread ⇄ thread is a conversation: no cap on a task's messages to its siblings is left (a saved `threadMessages` is
/// dropped), and the bot's one brake on rounds (`conversationRounds`, off by default) is what a chain of them meets.
#[tokio::test]
async fn threads_have_no_message_cap_left_and_the_bot_keeps_one_brake_on_rounds() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let row = |snapshot: &Value| snapshot["bots"].as_array().unwrap().iter().find(|b| b["id"] == bot).cloned().unwrap();
    assert_eq!(row(&host.snapshot().await)["limits"]["conversationRounds"], json!({"on": false, "at": 8}));
    let limits = json!({"threadMessages": {"on": true, "at": 5}, "conversationRounds": {"on": true, "at": 20}});
    host.call("updateBot", json!({"id": bot, "limits": limits})).await;
    let limits = row(&host.snapshot().await)["limits"].clone();
    assert!(limits.get("threadMessages").is_none() && limits.get("botRounds").is_none(), "{limits}");
    assert_eq!(limits["conversationRounds"], json!({"on": true, "at": 20}));
}

/// The thread told is stopped before its side session answered: the teller stops waiting, hearing that no answer comes,
/// and the side session stops with it.
#[tokio::test]
async fn a_thread_stops_waiting_when_the_thread_it_asked_is_stopped() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Refactor|HOLD:refactor").await;
    let refactor = task(&host, &bot, "Refactor", "working").await;
    host.reply(&bot, "ADD OAuth|HOLD:oauth").await;
    let oauth = task(&host, &bot, "OAuth", "working").await;
    let tell = json!({"botId": oauth["thread"], "name": "tell_thread",
        "arguments": {"thread": refactor["id"], "text": "HOLD:never"}});
    host.call("chatCall", tell).await;
    wait("the side session's turn", async || sibling_heard(&host, &bot, "HOLD:never")).await;
    release(&host, &bot, "oauth");
    wait_for_row(&host, &bot, "OAuth", |row| row["awaiting"] == "bot").await;
    host.reply(&bot, "STEER stop|Refactor").await;
    task(&host, &bot, "Refactor", "stopped").await;
    let done = task(&host, &bot, "OAuth", "done").await;
    assert!(done["result"].as_str().is_some_and(|r| r.contains("couldn't answer your message")), "{done}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let entries = history(&host, oauth["thread"].as_str().unwrap()).await;
    let answers = entries.iter().filter(|e| e["data"]["botReply"] == true).count();
    assert_eq!(answers, 1, "once: {entries:?}");
}

/// Stopping all work stops the waiting teller too: the answer that never comes reaches no one.
#[tokio::test]
async fn stopping_everything_leaves_a_waiting_thread_no_message() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Refactor|HOLD:never").await;
    let refactor = task(&host, &bot, "Refactor", "working").await;
    host.reply(&bot, "ADD OAuth|HOLD:oauth").await;
    let oauth = task(&host, &bot, "OAuth", "working").await;
    let tell = json!({"botId": oauth["thread"], "name": "tell_thread",
        "arguments": {"thread": refactor["id"], "text": "HOLD:never"}});
    host.call("chatCall", tell).await;
    wait("the side session's turn", async || sibling_heard(&host, &bot, "HOLD:never")).await;
    release(&host, &bot, "oauth");
    let asker = wait_for_row(&host, &bot, "OAuth", |row| row["awaiting"] == "bot").await;
    host.call("stopWork", json!({"botId": bot})).await;
    task(&host, &bot, "OAuth", "stopped").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let entries = history(&host, asker["thread"].as_str().unwrap()).await;
    assert!(entries.iter().all(|e| e["data"]["botReply"] != true), "{entries:?}");
    let chat = history(&host, &bot).await;
    assert!(chat.iter().all(|e| !e.to_string().contains("couldn't answer your message")), "nor the chat: {chat:?}");
}

#[tokio::test]
async fn another_threads_message_never_stops_the_users_turn() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Refactor|HOLD:brief").await;
    let refactor = task(&host, &bot, "Refactor", "working").await;
    tell(&host, &bot, &refactor, "again HOLD:mine").await;
    // It waits for the brief's turn to end, then starts the user's own.
    release(&host, &bot, "brief");
    wait("the user's turn", async || (!thread_prompts(&host, &bot).is_empty()).then_some(())).await;

    host.reply(&bot, "ADD OAuth|PEERQ:Refactor;").await;
    task(&host, &bot, "OAuth", "done").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    release(&host, &bot, "mine");

    // The user's turn ran to its end, then the conversation's conclusion was read.
    let heard = |t: &str| t == "Heard thread: what will you change?";
    wait_for_row(&host, &bot, "Refactor", |row| row["result"].as_str().is_some_and(heard)).await;
    let thread = history(&host, refactor["thread"].as_str().unwrap()).await;
    let text = |e: &Value| e["data"]["text"].as_str().unwrap_or_default().to_owned();
    let finished = thread.iter().position(|e| text(e).starts_with("Thread again HOLD:mine"));
    let read = thread.iter().position(|e| heard(&text(e)));
    assert!(finished.is_some() && finished < read, "{thread:?}");
}

/// The bot's side passes on a question: no answer comes, the thread hears so and its task goes on to its report.
#[tokio::test]
async fn a_question_the_chat_passes_on_gets_no_answer_and_its_task_goes_on() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Wait|CHATQ:QUIET which branch?;").await;
    let done = task(&host, &bot, "Wait", "done").await;
    assert!(done["result"].as_str().is_some_and(|r| r.contains("no answer comes")), "{done}");
    assert_eq!(chat_asked(&host, &bot)[0]["asked"], true);
}

#[tokio::test]
async fn what_only_the_user_can_decide_the_thread_asks_them_and_its_task_needs_them() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Ship|CHATQ:DECIDE may I deploy?; then ASK").await;
    let card = wait("the thread's choice card", async || {
        let mut cards = history(&host, &bot).await.into_iter().filter(|e| e["data"]["decision"] == true);
        cards.rfind(|e| e["data"]["status"] == "pending")
    })
    .await;
    let waits = task(&host, &bot, "Ship", "needsYou").await;
    assert_eq!(card["data"]["task"], waits["id"], "the thread's own card");
    // The bot's side session can't put a card in front of the user.
    let tried = host.log(&bot, "chat_decision.jsonl");
    eprintln!("the side session's request_decision: {tried:?}");
    // Its answer reaches the thread as a message; the task still waits for the user's choice.
    let thread = waits["thread"].as_str().unwrap().to_owned();
    wait("the chat's answer in the thread", async || {
        let entries = history(&host, &thread).await;
        entries
            .iter()
            .any(|e| e["data"]["text"].as_str().is_some_and(|t| t.contains("Only the user can decide")))
            .then_some(())
    })
    .await;
    host.call("respondDecision", json!({"entryId": card["id"], "option": "B"})).await;
    said_in_chat(&host, &bot, "Relayed: Thread B").await;
}

/// A stand-in `gh` in `bin`: `pr view <url>` answers an open pull request numbered after the link, `pr list` none; with
/// a `fail` file beside it, it fails as GitHub being down would. Each call is logged to `calls.log` there.
#[cfg(unix)]
fn stub_gh(bin: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::create_dir_all(bin).expect("create the test folder");
    let script = r#"#!/bin/sh
dir=$(dirname "$0")
echo "$*" >> "$dir/calls.log"
if [ -e "$dir/fail" ]; then echo "HTTP 502" >&2; exit 1; fi
case "$1 $2" in
  "pr view") printf '{"number":%s,"url":"%s","state":"OPEN","isDraft":false,"statusCheckRollup":[],"reviewDecision":"","updatedAt":""}' "${3##*/}" "$3" ;;
  *) echo '[]' ;;
esac
"#;
    let gh = bin.join("gh");
    std::fs::write(&gh, script).expect("write the test file");
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).expect("make the script executable");
}

#[cfg(unix)]
#[tokio::test]
async fn a_thread_that_says_a_pull_request_link_is_tied_to_it_as_its_turn_ends() {
    let bin = std::env::temp_dir().join(format!("codync-gh-{}", uuid::Uuid::new_v4()));
    stub_gh(&bin);
    let host = Host::start_with(&[(common::PATH_FIRST, bin.as_os_str())]).await;
    let views = || {
        let calls = std::fs::read_to_string(bin.join("calls.log")).unwrap_or_default();
        calls.lines().filter(|l| l.starts_with("pr view")).count()
    };
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Ship the fix|Done").await;
    let done = task(&host, &bot, "Ship the fix", "done").await;
    assert_eq!(done["pr"], Value::Null, "no link and no worktree: nothing to look up");
    assert_eq!(views(), 0);

    // Its thread says a link (the fixture repeats what it is told): the turn's end looks it up, and the bot is sent.
    let mut events = host.events().await;
    tell(&host, &bot, &done, "Opened https://github.com/o/r/pull/7").await;
    let sent = wait("the bot with its pull request", async || {
        let event = tokio::time::timeout(Duration::from_millis(200), events.recv()).await.ok().flatten()?;
        let tied = event["type"] == "bot" && event["bot"]["id"] == bot;
        tied.then(|| event["bot"]["work"][0]["pr"].clone()).filter(|pr| !pr.is_null())
    })
    .await;
    assert_eq!(sent, json!({"number": 7, "url": "https://github.com/o/r/pull/7", "state": "open"}));
    assert_eq!(task(&host, &bot, "Ship the fix", "done").await["pr"], sent, "saved on the task");
    assert_eq!(views(), 1);

    // An app showing it asks again, at most once a minute: that turn's look just began.
    let thread = done["thread"].clone();
    let shown = host.call("refreshThreadPr", json!({"botId": bot, "threadId": thread})).await;
    assert_eq!(shown["pr"], sent, "the answer carries it, for an older thread past `work`");
    assert_eq!(views(), 1, "too soon after the last look");

    // `gh` fails: the next turn's look keeps the pull request it had.
    std::fs::write(bin.join("fail"), "").unwrap();
    tell(&host, &bot, &done, "Again").await;
    wait("the next look", async || (views() == 2).then_some(())).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(task(&host, &bot, "Ship the fix", "done").await["pr"], sent);
    assert_eq!(views(), 2, "the link it had is the same one: asked once");
    let _ = std::fs::remove_dir_all(&bin);
}

#[tokio::test]
async fn a_threads_row_carries_how_full_its_context_is_and_takes_a_new_name() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Read the logs|CONTEXT:176000/200000").await;
    let done = task(&host, &bot, "Read the logs", "done").await;
    assert_eq!(done["context"], json!({"used": 176_000, "size": 200_000}), "{done}");

    host.call("renameWork", json!({"botId": bot, "taskId": id(&done), "title": " Read the  server logs "})).await;
    let renamed = task(&host, &bot, "Read the server logs", "done").await;
    assert_eq!(id(&renamed), id(&done));
    assert_eq!(renamed["context"], done["context"], "a new name keeps the conversation");

    host.reply(&bot, "ADD Quiet one|Nothing to say").await;
    let quiet = task(&host, &bot, "Quiet one", "done").await;
    assert!(quiet.get("context").is_none(), "an agent that reports nothing has no reading: {quiet}");
}

/// The usage brakes (Usage limits) are off for a new bot, at 75% and 90%, and the user turns them on and off again and
/// moves their percents within 50 to 95 (`slowNearLimit`, `pauseNearLimit`, `…Percent`). What they change is
/// `chat::work::dispatch`'s and `chat::team`'s unit tests'.
#[tokio::test]
async fn the_usage_brakes_are_off_until_the_user_turns_them_on() {
    let host = Host::start().await;
    let bot = bot_with(&host, 3).await;
    let saved = row(&host, &bot).await;
    assert_eq!((&saved["pauseNearLimit"], &saved["pauseNearLimitPercent"]), (&json!(false), &json!(90)));
    assert_eq!(saved["slowNearLimitPercent"], 75);
    host.call("updateBot", json!({"id": bot, "pauseNearLimit": true, "pauseNearLimitPercent": 80})).await;
    let saved = row(&host, &bot).await;
    assert_eq!((&saved["pauseNearLimit"], &saved["pauseNearLimitPercent"]), (&json!(true), &json!(80)));
    for percent in [45, 93, 100] {
        let refused = host.refused("updateBot", json!({"id": bot, "slowNearLimitPercent": percent})).await;
        assert_eq!(refused, "slowNearLimitPercent and pauseNearLimitPercent are 50 to 95 in steps of 5");
    }
    for at in [0, 3] {
        let refused = host.refused("updateBot", json!({"id": bot, "limits": {"waitingTasks": {"on": true, "at": at}}}));
        assert_eq!(refused.await, "limits.waitingTasks is 5 to 100 in steps of 5");
    }
    assert_eq!(row(&host, &bot).await["slowNearLimit"], false, "off unless turned on");
    host.call("updateBot", json!({"id": bot, "slowNearLimit": true})).await;
    assert_eq!(row(&host, &bot).await["slowNearLimit"], true);
    host.call("updateBot", json!({"id": bot, "name": "Mika"})).await;
    assert_eq!(row(&host, &bot).await["slowNearLimit"], true, "saving another field keeps it");
    host.call("updateBot", json!({"id": bot, "slowNearLimit": false})).await;
    assert_eq!(row(&host, &bot).await["slowNearLimit"], false);
}

#[tokio::test]
async fn a_rewind_takes_a_thread_back_and_its_next_session_never_hears_what_was_taken_back() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.call("startThread", json!({"botId": bot, "text": "Look at the tests"})).await;
    let done = result(&host, &bot, "Look at the tests", "Thread").await;
    tell(&host, &bot, &done, "and delete them").await;
    result(&host, &bot, "Look at the tests", "Thread and delete").await;
    let written = |e: &Value| e["kind"] == "user" && e["data"]["text"] == "and delete them";
    let point = transcript(&host, &bot, &done).await.into_iter().find(written).expect("the message")["id"].clone();

    let asked = json!({"botId": bot, "taskId": done["id"], "entryId": point});
    assert_eq!(host.call("rewindPoint", asked.clone()).await["folder"], false, "a thread's folder never goes back");
    let rewound = host.call("rewind", asked.clone()).await;
    assert_eq!((&rewound["text"], &rewound["folder"]), (&json!("and delete them"), &json!("kept")));
    let left = transcript(&host, &bot, &done).await;
    assert!(!left.iter().any(|e| e["data"]["text"].as_str().is_some_and(|t| t.contains("delete"))), "{left:?}");
    assert!(host.refused("rewind", asked).await.contains("taken back"), "a message taken back is gone");

    tell(&host, &bot, &done, "and keep them").await;
    result(&host, &bot, "Look at the tests", "Thread and keep").await;
    let prompt = thread_prompts(&host, &bot).pop().expect("a prompt")["text"].as_str().expect("text").to_owned();
    assert!(prompt.contains("and keep them") && !prompt.contains("delete"), "{prompt}");
}

#[tokio::test]
async fn a_group_or_a_message_not_in_the_chat_is_not_rewound() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    let group = host.call("createBot", json!({"name": "Group", "kind": "group", "members": [bot]})).await;
    let in_group = host.refused("rewind", json!({"botId": group["bot"]["id"], "entryId": "x"})).await;
    assert!(in_group.contains("only a bot's own chat"), "{in_group}");
    let unknown = host.refused("rewind", json!({"botId": bot, "entryId": "nowhere"})).await;
    assert!(unknown.contains("isn't in this chat"), "{unknown}");
}

/// A test host whose agents run in the OS sandbox where the computer has one (the test host's own default is off),
/// with a home outside the temporary folders (the build's own), which the sandbox needs.
async fn sandboxed_host() -> Host {
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("home-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&home).expect("create the test home");
    // A plan's copies outside the temporary folders too, as in the user's cache folder: the sandbox leaves those
    // writable, so it holds no agent there.
    let copies = home.join("plan-copies");
    Host::start_with(&[
        ("CODYNC_SANDBOX", OsStr::new("on")),
        ("HOME", home.as_os_str()),
        ("CODYNC_PLAN_COPIES", copies.as_os_str()),
    ])
    .await
}

/// A bot like [`bot_with`]'s whose project is outside the temporary folders (the build's own), and that folder: a plan
/// there runs in place.
async fn plan_bot(host: &Host) -> (String, PathBuf) {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("plan-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("create the test project");
    let bot = bot_with(host, 1).await;
    host.call("updateBot", json!({"id": bot, "cwd": dir})).await;
    (bot, dir)
}

/// Why the bot's chat offers no plan mode on this computer, if it doesn't (`planUnavailable`).
async fn plan_unavailable(host: &Host, bot: &str) -> Option<Value> {
    Some(row(host, bot).await["planUnavailable"].clone()).filter(|u| !u.is_null())
}

#[tokio::test]
async fn plan_mode_is_unavailable_where_the_os_sandbox_cant_hold_its_agent() {
    // The test host runs no agent in the sandbox: plan mode is unavailable, for the computer.
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    let unavailable = plan_unavailable(&host, &bot).await.expect("unavailable without the sandbox");
    assert_eq!(unavailable["reason"], "computer");
    assert!(unavailable["text"].as_str().is_some_and(|t| t.starts_with("Plan mode isn't available here")));
    host.call("send", json!({"botId": bot, "text": "/plan Tidy the docs PLAN:save", "clientNonce": "p1"})).await;
    let refused = wait("the refusal", async || {
        history(&host, &bot).await.into_iter().find(|e| {
            e["data"]["text"].as_str().is_some_and(|t| t.starts_with("The plan thread didn't open: Plan mode isn't"))
        })
    })
    .await;
    assert_eq!(refused["data"]["style"], "error");
    assert!(!work(&host, &bot).await.iter().any(|r| r["kind"] == "plan"), "no plan thread opened");
    // A bare `/plan` says why too, not what to write after it.
    host.call("send", json!({"botId": bot, "text": "/plan", "clientNonce": "p2"})).await;
    wait("the bare /plan's refusal", async || {
        let refusals = history(&host, &bot).await.into_iter().filter(|e| {
            e["data"]["text"].as_str().is_some_and(|t| t.starts_with("The plan thread didn't open: Plan mode isn't"))
        });
        (refusals.count() == 2).then_some(())
    })
    .await;
    assert!(
        !history(&host, &bot).await.iter().any(|e| e["data"]["text"] == "Write what to plan after `/plan`."),
        "the reason, not the usage"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_folder_in_a_temporary_folder_plans_on_a_copy_but_takes_no_side_question_in_place() {
    // The sandbox leaves temporary folders writable: a new plan there works on a copy, a side question would not.
    let host = sandboxed_host().await;
    let dir = Path::new("/tmp").join(format!("codync-side-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("create the project in a temporary folder");
    let bot = bot_with(&host, 1).await;
    host.call("updateBot", json!({"id": bot, "cwd": dir})).await;
    let plan = plan_unavailable(&host, &bot).await;
    if plan.as_ref().is_some_and(|u| u["reason"] == "computer") {
        eprintln!("skipped: no sandbox on this computer: {plan:?}");
        return;
    }
    // Where the sandbox can hide the original from its copy (Seatbelt, bubblewrap) a plan opens; Landlock can't.
    assert!(plan.is_none_or(|u| u["reason"] == "temp_folder"), "a new plan only waits on the copy");
    let side = row(&host, &bot).await["sideUnavailable"].clone();
    assert!(side.as_str().is_some_and(|t| t.contains("temporary folder")), "side runs in place: {side}");
    if plan_unavailable(&host, &bot).await.is_none() {
        // The plan opens on a copy and runs in the sandbox there: saved, the original never touched.
        host.call("send", json!({"botId": bot, "text": format!("/plan {PLAN_TOPIC}"), "clientNonce": "t0"})).await;
        let done = result(&host, &bot, PLAN_TOPIC, "Plan:").await;
        let said = done["result"].as_str().unwrap();
        assert!(said.contains("touch refused"), "the sandbox holds the copy read only too: {said}");
        assert!(said.contains("Saved: {\"version\":1}"), "{said}");
        assert_eq!((&done["planDoc"]["version"], &done["hold"]), (&json!(1), &json!("sandbox")));
        assert!(!dir.join("made.txt").exists(), "the original folder is untouched");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// The first line a plan thread is opened with, which names it.
const PLAN_TOPIC: &str = "Login PLAN:touch PLAN:memory PLAN:add PLAN:save PLAN:propose";

#[tokio::test]
async fn a_plan_thread_runs_in_the_os_sandbox_keeps_its_plan_and_starts_work_only_on_the_users_yes() {
    let host = sandboxed_host().await;
    let (bot, project) = plan_bot(&host).await;
    if let Some(unavailable) = plan_unavailable(&host, &bot).await {
        eprintln!("skipped: no plan mode on this computer: {unavailable}");
        return;
    }
    host.reply(&bot, "hello").await;
    host.call("send", json!({"botId": bot, "text": format!("/plan {PLAN_TOPIC}"), "clientNonce": "p0"})).await;
    let started = wait_for_row(&host, &bot, PLAN_TOPIC, |r| r["kind"] == "plan").await;

    // The sandbox refuses its write; its memory and box tools are read only.
    let done = result(&host, &bot, PLAN_TOPIC, "Plan:").await;
    let said = done["result"].as_str().unwrap();
    assert!(said.contains("touch refused"), "{said}");
    assert!(said.contains("Refused: edit_memory isn't available"), "memory is read only: {said}");
    assert!(said.contains("add_task isn't available in a plan thread"), "{said}");
    assert!(said.contains("Saved: {\"version\":1}") && said.contains("Proposed: "), "{said}");
    assert!(!project.join("made.txt").exists());
    assert_eq!(
        (&done["kind"], &done["planDoc"]["version"], &done["hold"]),
        (&json!("plan"), &json!(1), &json!("sandbox"))
    );
    assert_eq!(done["seat"], false, "a plan takes no seat");
    let start_card = wait_for_row(&host, &bot, PLAN_TOPIC, |r| r["status"] == "needsYou").await;
    assert_eq!(start_card["startCard"], true);

    let plan = host.call("readPlan", json!({"botId": bot, "taskId": started["id"]})).await;
    assert_eq!((&plan["title"], &plan["version"]), (&json!("Fix the login"), &json!(1)));
    assert_eq!(plan["text"], "# Fix the login\n\n1. Read the form");

    // Its card is in the plan thread, never the chat; only the user's yes starts the bot's work from the plan.
    let entries = transcript(&host, &bot, &done).await;
    let card = entries.iter().find(|e| e["data"]["planStart"].is_object()).expect("the start card is in the thread");
    assert!(entries.iter().any(|e| e["data"]["planDoc"]["version"] == 1), "a row says the plan was saved");
    assert!(history(&host, &bot).await.iter().all(|e| e["data"]["planStart"].is_null()));
    assert!(!work(&host, &bot).await.iter().any(|r| r["fromPlan"].is_object()), "the agent can't start work");
    host.call("respondDecision", json!({"entryId": card["id"], "option": "Start working"})).await;
    let working = wait_for_row(&host, &bot, "Fix the login", |r| r["fromPlan"].is_object()).await;
    assert_eq!(working["fromPlan"], json!({"task": started["id"], "version": 1}));
    assert_eq!(working["origin"], "bot", "the bot's work, which reports in its chat");
    wait_for_row(&host, &bot, PLAN_TOPIC, |r| r["started"] == json!([working["id"]])).await;
    wait("the chat to be told", async || {
        history(&host, &bot).await.into_iter().find(|e| {
            e["data"]["planThread"]["id"] == started["id"]
                && e["data"]["text"].as_str().is_some_and(|t| t.starts_with("Working from plan"))
        })
    })
    .await;
    result(&host, &bot, "Fix the login", "Report Fix the login").await;
    let _ = std::fs::remove_dir_all(project);
}

#[tokio::test]
async fn plan_tools_are_a_plan_threads_alone_and_plan_opens_from_the_chat() {
    let host = sandboxed_host().await;
    let (bot, project) = plan_bot(&host).await;
    host.call("startThread", json!({"botId": bot, "text": "Not a plan PLAN:save"})).await;
    let done = result(&host, &bot, "Not a plan PLAN:save", "Plan:").await;
    assert!(done["result"].as_str().unwrap().contains("save_plan works only in a plan thread"), "{done}");
    if let Some(unavailable) = plan_unavailable(&host, &bot).await {
        eprintln!("skipped: no plan mode on this computer: {unavailable}");
        return;
    }

    // `/plan <topic>` in the chat opens one, never a turn of the bot's own, with a notice that opens it.
    host.call("send", json!({"botId": bot, "text": "/plan Tidy the docs PLAN:save", "clientNonce": "p1"})).await;
    let notice = wait("the plan's notice", async || {
        history(&host, &bot).await.into_iter().find(|e| e["data"]["planThread"].is_object())
    })
    .await;
    assert_eq!(notice["data"]["text"], "Planning · Tidy the docs PLAN:save");
    let opened = result(&host, &bot, "Tidy the docs PLAN:save", "Plan: Saved").await;
    assert_eq!(opened["kind"], "plan");
    assert_eq!(opened["seat"], false, "a plan takes no seat: the apps list it under Outside the limit");
    let entries = transcript(&host, &bot, &opened).await;
    assert!(
        entries[0]["data"]["planContext"].as_str().is_some_and(|c| c.contains("/plan Tidy the docs")),
        "{entries:?}"
    );
    let _ = std::fs::remove_dir_all(project);
}
