//! A bot's box against a real host and its `chat` MCP server, with a scripted ACP agent: the bot adds tasks, threads
//! take them up to `maxThreads` (each from its brief, in a session of its own), raise their approval cards in the
//! chat and report back as turns there; the user and the bot move, cut in, replace, stop and retry tasks.

use common::git::{git_in, git_repo};
use common::host::Host;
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

/// What the chat relayed of its threads, a report each, oldest first. One message can hold several: reports that wait
/// together are one turn of the chat (`Relayed: A | B`), and one can follow another in it (`Relayed: A`, then
/// `Relayed: B`). Count these, never the messages.
async fn reports(host: &Host, bot: &str) -> Vec<String> {
    let said = relayed(host, bot).await;
    let each = said.iter().flat_map(|t| t.split("Relayed: ")).flat_map(|t| t.split(" | ")).map(str::trim);
    each.filter(|report| !report.is_empty()).map(str::to_owned).collect()
}

/// [`reports`] once there are `count` of them.
async fn all_reports(host: &Host, bot: &str, count: usize) -> Vec<String> {
    wait(&format!("{count} reports"), async || Some(reports(host, bot).await).filter(|all| all.len() == count)).await
}

/// The prompts the bot's threads got for `title`, oldest first.
fn task_prompts(host: &Host, bot: &str, title: &str) -> Vec<Value> {
    task_prompts_in(&host.workspace(bot), title)
}

/// Waits until the agent of the thread that does `title` has its brief. A turn whose agent hadn't heard its message yet
/// starts again as it was after a restart, instead of being told that it was cut off.
async fn briefed(host: &Host, bot: &str, title: &str) {
    wait("the thread's brief", async || task_prompts(host, bot, title).pop()).await;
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
    common::json_lines(&dir.join(file))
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

/// A tool call that never ends doesn't hide its thread from the watchdog: the bot's copy that looks is told which one.
#[tokio::test]
async fn a_thread_whose_tool_call_never_ends_gets_its_bot_a_watchdog_turn() {
    let env = [("CODYNC_WORK_WATCH_SECS", OsStr::new("1")), ("CODYNC_WORK_QUIET_SECS", OsStr::new("1"))];
    let host = Host::start_with(&env).await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Wait for it|COMMAND HOLD:build").await;
    let looked = reply(&host, &bot, "Watchdog:").await;
    assert!(looked.starts_with("Watchdog: its tool call \"agentctl wait"), "{looked}");
    let task = task(&host, &bot, "Wait for it", "working").await;
    assert!(task["result"].is_null(), "it goes on: {task}");
    release(&host, &bot, "build");
    reply(&host, &bot, "Relayed: Report Wait for it").await;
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
async fn a_task_starts_from_its_brief_alone_and_its_report_comes_back_as_a_turn() {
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
    // In its conversation the report is the thread's, by name, though its work was over before it was handed on.
    let talk = history(&host, &conversation_of(&host, &done).await).await;
    let report = talk.iter().find(|e| e["data"]["exchange"] == "report").expect("the report");
    assert_names_thread(report, &bot, &done);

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
    // There for a moment before its number is in it.
    let written = async || std::fs::read_to_string(&pid_file).ok().filter(|pid| !pid.is_empty());
    let pid = wait("the background command", written).await;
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

/// The chat's turn for a thread's report moves to the bot's next agent at a usage limit, with the report.
#[cfg(unix)]
#[tokio::test]
async fn a_report_the_chats_agent_is_out_of_usage_for_reaches_the_fallback() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let fallbacks = json!([{"backend": "codex", "command": relay_agent("standin")}]);
    host.call("updateBot", json!({"id": bot, "fallbacks": fallbacks})).await;
    host.reply(&bot, "ADD Slow|HOLD:slow").await;
    task(&host, &bot, "Slow", "working").await;
    flag(&host, &bot, "chat-limit");
    release(&host, &bot, "slow");
    entry(&host, &bot, "the fallback's reply", |e| e["data"]["text"] == "standin answered").await;
    let log = host.log(&bot, "standin.jsonl");
    let prompt = log.iter().rfind(|r| r["method"] == "session/prompt").expect("the fallback got a prompt");
    let text = prompt["params"]["prompt"][0]["text"].as_str().expect("text is a string");
    assert!(text.contains("Report Slow: briefed"), "{text}");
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
    task(&host, &bot, "Review", "done").await;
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

/// What the user writes to a thread whose report turn hangs waits behind that turn. The host stops the turn all the same:
/// the bot hears that no report came, and the message is answered.
#[cfg(unix)]
#[tokio::test]
async fn a_message_behind_a_report_turn_that_hangs_is_answered_once_the_host_stopped_it() {
    let env = [("CODYNC_WORK_WATCH_SECS", OsStr::new("1")), ("CODYNC_WORK_HUNG_SECS", OsStr::new("8"))];
    let host = Host::start_with(&env).await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Review|SILENT HANG").await;
    let working = task(&host, &bot, "Review", "working").await;
    wait("its report turn to hang", async || {
        let steps = transcript(&host, &bot, &working).await;
        steps.iter().any(|e| e["data"]["title"] == "Wait for ever").then_some(())
    })
    .await;
    let sent = tell(&host, &bot, &working, "still there?").await;
    assert_eq!(sent["queued"], true, "{sent}");
    wait("the thread's answer to the user", async || {
        let said = finals(&host, &bot, &working["thread"]).await;
        said.iter().any(|text| text.starts_with("Thread still there?:")).then_some(())
    })
    .await;
    let heard = reply(&host, &bot, "Relayed:").await;
    assert!(heard.contains("it ended without a report"), "{heard}");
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
    // That message's turn is over too: had the work ended during it, its task would have nothing left to wait for.
    wait("the thread's answer to the user", async || {
        let said = finals(&host, &bot, &working["thread"]).await;
        said.iter().any(|text| text.starts_with("Thread also the tests:")).then_some(())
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
    for (method, tool) in [("chatCall", "steer_task"), ("chatCall", "recall_task"), ("routineCall", "follow_up")] {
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
    let reports = all_reports(&host, &bot, 2).await.join(" | ");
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
    // As Claude Code: an agent whose running turn takes another mode.
    let command = common::fixture_command("work_agent.py", "modes");
    let fields = json!({"id": bot, "backend": "claude", "command": command, "maxThreads": 2, "mode": "default"});
    host.call("updateBot", fields).await;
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

/// Where the thread's agent takes no other mode mid-turn, its row says the mode the turn still works in and that the
/// one picked waits, for its bot or (`own`) for the thread alone; *Stop and apply now* has the thread go on in it, its
/// task still its own.
async fn thread_goes_on_in_a_picked_mode(own: bool) {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "modes keeps-mode").await;
    host.call("updateBot", json!({"id": bot, "mode": "default"})).await;
    host.reply(&bot, "ADD Kept|COMMAND HOLD:kept").await;
    let row = task(&host, &bot, "Kept", "working").await;
    thread_switched(&host, &bot, "Kept", &[("default", false)]).await;
    let permissions = async |expected: Value| {
        wait(&format!("the row to say {expected}"), async || {
            (task(&host, &bot, "Kept", "working").await["permissions"] == expected).then_some(())
        })
        .await;
    };
    permissions(json!({"mode": "default"})).await;
    let mut waiting = json!({"mode": "default", "waits": {"name": "Default", "next": "bypassPermissions"}});
    if own {
        let picked = json!({"botId": bot, "taskId": id(&row), "mode": "bypassPermissions"});
        host.call("setThreadOptions", picked).await;
        waiting["own"] = true.into();
    } else {
        host.call("updateBot", json!({"id": bot, "mode": "bypassPermissions"})).await;
    }
    permissions(waiting).await;

    host.call("applyModeNow", json!({"botId": bot, "taskId": id(&row)})).await;
    let kept = task(&host, &bot, "Kept", "done").await;
    assert_eq!(kept["result"], "Went on in bypassPermissions", "{kept}");
    let switched = [("default", false), ("bypassPermissions", false)];
    thread_switched(&host, &bot, "Kept", &switched).await;
    assert_eq!(all_reports(&host, &bot, 1).await.len(), 1, "one report");
}

#[tokio::test]
async fn a_thread_goes_on_in_its_bots_mode_its_turn_couldnt_take() {
    thread_goes_on_in_a_picked_mode(false).await;
}

#[tokio::test]
async fn a_thread_goes_on_in_a_mode_of_its_own_its_turn_couldnt_take() {
    thread_goes_on_in_a_picked_mode(true).await;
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
    all_reports(&host, &bot, 4).await;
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
    host.reply(&bot, "STEER start|More").await;
    let steered = reply(&host, &bot, "Steered:").await;
    assert!(steered.contains("\"status\":\"waiting\"") && steered.contains("It still follows"), "{steered}");
    let listed = work(&host, &bot).await;
    let still = listed.iter().find(|i| i["title"] == "Slow").unwrap();
    assert!(still["status"] == "working" && still["thread"] == slow["thread"] && still["cutIn"] == false, "{still}");
    assert_eq!(task(&host, &bot, "More", "waiting").await["wait"], json!({"kind": "after"}));

    release(&host, &bot, "slow");
    let joined = task(&host, &bot, "More", "working").await;
    assert_eq!(joined["thread"], slow["thread"], "in the same session, as it asked");
    // One thread, one conversation: each report comes home as it is told, the first while the thread works on.
    all_reports(&host, &bot, 1).await;
    release(&host, &bot, "more");
    all_reports(&host, &bot, 2).await;
    let named: Vec<Value> = shown(&host, &bot).await.iter().map(|c| c["name"].clone()).collect();
    assert_eq!(named, ["Slow", "More"], "each under its own task's title");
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
    host.reply(&bot, "STEER start|More").await;
    let steered = reply(&host, &bot, "Steered:").await;
    assert!(steered.contains("\"taskId\""), "{steered}");
    let more = task(&host, &bot, "More", "working").await;
    assert_ne!(more["thread"], slow["thread"], "in a thread of its own");
    assert_eq!(task(&host, &bot, "Slow", "working").await["thread"], slow["thread"], "nothing gave way");
    release(&host, &bot, "slow");
    release(&host, &bot, "more");
    all_reports(&host, &bot, 2).await;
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
    assert_eq!(
        all_reports(&host, &bot, 2).await,
        ["Report Urgent: briefed; no chat", "Report Slow: briefed; no chat; again"]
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
    host.reply(&bot, "STEER start|C").await;
    task(&host, &bot, "C", "working").await;
    assert!(task(&host, &bot, "B", "waiting").await["cutIn"] == true, "the one that started last gave way");
    task(&host, &bot, "A", "working").await;
}

/// `update_task` in every state: a waiting task has the words as part of its brief, a working one's thread reads them in
/// the turn it is in, and one that ended is taken up again in the session it had. One title, wherever it shows.
#[tokio::test]
async fn new_words_reach_a_task_as_it_stands_and_its_thread_stays_the_same() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "steer").await;
    host.call("updateBot", json!({"id": bot, "maxThreads": 1})).await;
    host.reply(&bot, "ADD Working|HOLD:working").await;
    let working = task(&host, &bot, "Working", "working").await;
    host.reply(&bot, "ADD Waiting|x").await;
    task(&host, &bot, "Waiting", "waiting").await;

    host.reply(&bot, "UPDATE Waiting|the API page too|Docs").await;
    assert!(reply(&host, &bot, "Updated:").await.contains("It is part of its brief now"));
    task(&host, &bot, "Docs", "waiting").await;
    let given =
        host.call("taskWords", json!({"botId": bot, "taskId": id(&task(&host, &bot, "Docs", "waiting").await)})).await;
    assert_eq!((&given["by"], &given["brief"]), (&json!("bot"), &json!("x")), "{given}");
    assert_eq!(
        (&given["later"][0]["by"], &given["later"][0]["text"]),
        (&json!("bot"), &json!("the API page too")),
        "before it starts too: {given}"
    );
    host.reply(&bot, "UPDATE Working|mind the docs").await;
    wait("the thread reads it in its turn", async || {
        let said = history(&host, &bot).await;
        said.iter()
            .any(|e| e["data"]["text"].as_str().is_some_and(|t| t.contains("reads this at its next step")))
            .then_some(())
    })
    .await;
    release(&host, &bot, "working");
    task(&host, &bot, "Working", "done").await;
    task(&host, &bot, "Docs", "done").await;
    assert_eq!(
        all_reports(&host, &bot, 2).await,
        ["Report Working: briefed; no chat; joined mind the docs", "Report Docs: briefed; no chat"],
        "one report a task, after what it was given"
    );
    let waiting = task_prompts(&host, &bot, "Docs")[0]["text"].as_str().unwrap().to_owned();
    assert!(waiting.contains("<passed_on>\nthe API page too"), "{waiting}");

    host.reply(&bot, "UPDATE Working|and the tests|Tests").await;
    let over = result(&host, &bot, "Tests", "Heard").await;
    let mut names: Vec<Value> = shown(&host, &bot).await.iter().map(|c| c["name"].clone()).collect();
    names.sort_by_key(ToString::to_string);
    assert_eq!(names, ["Docs", "Tests"], "their conversations go by the same names");
    assert_eq!((&over["result"], &over["thread"]), (&json!("Heard and the tests"), &working["thread"]));
    let heard = logged(&host.workspace(&bot), "prompts.jsonl");
    let in_thread = |t: &&str| t.contains("and the tests") && !t.contains("UPDATE");
    let relay = heard.iter().find_map(|p| p["text"].as_str().filter(in_thread)).unwrap();
    assert!(relay.contains("Your chat passed this on to you") && !relay.contains("<user_message"), "{relay}");
}

/// What the user stopped is theirs: the bot's new words don't start it again. What the bot stopped, they do.
#[tokio::test]
async fn work_the_user_stopped_starts_again_only_for_them() {
    let host = Host::start().await;
    let bot = bot_with(&host, 2).await;
    for title in ["Mine", "Theirs"] {
        host.reply(&bot, &format!("ADD {title}|HOLD:never")).await;
        task(&host, &bot, title, "working").await;
    }
    let theirs = task(&host, &bot, "Theirs", "working").await;
    host.call("stopWork", json!({"botId": bot, "taskId": id(&theirs)})).await;
    host.reply(&bot, "STEER stop|Mine").await;
    for title in ["Mine", "Theirs"] {
        task(&host, &bot, title, "stopped").await;
    }
    host.reply(&bot, "UPDATE Theirs|go on").await;
    let refused = reply(&host, &bot, "Refused:").await;
    assert!(refused.contains("the user stopped \"Theirs\", so only they start it again"), "{refused}");
    host.reply(&bot, "UPDATE Mine|go on").await;
    let over = result(&host, &bot, "Mine", "Heard").await;
    assert_eq!(over["result"], "Heard go on");
    assert_eq!(task(&host, &bot, "Theirs", "stopped").await["thread"], theirs["thread"]);
}

#[tokio::test]
async fn with_thread_settings_tasks_run_on_the_threads_agent() {
    let host = Host::start().await;
    let bot = bot_with(&host, 2).await;
    let worker = common::fixture_command("work_agent.py", "as=worker");
    host.call("updateBot", json!({"id": bot, "threadAgent": {"backend": "custom", "command": worker}})).await;
    host.reply(&bot, "ADD Fix|x").await;
    assert_eq!(all_reports(&host, &bot, 1).await, ["Report Fix: briefed; no chat; on worker"]);

    // Off: the chat's own agent again.
    host.call("updateBot", json!({"id": bot, "threadAgent": null})).await;
    host.reply(&bot, "ADD Again|x").await;
    assert_eq!(all_reports(&host, &bot, 2).await[1], "Report Again: briefed; no chat");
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
    let reports = all_reports(&host, &bot, 3).await.join(" | ");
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
    briefed(&host, &bot, "Long one").await;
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
    let reports = reports(&host, &bot).await.into_iter().filter(|t| t.starts_with("Report Long one:")).count();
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

/// `title`'s thread, whose agent works in a turn it began by itself about the command it had left running, until
/// `release-woken` is there: that agent's process.
async fn in_its_agents_own_turn(host: &Host, bot: &str, title: &str) -> String {
    host.reply(bot, &format!("ADD {title}|SHELL:tests WOKEN:woken")).await;
    let thread = task(host, bot, title, "working").await["thread"].clone();
    thread_turn_ended(host, bot, &thread).await;
    release(host, bot, "tests");
    wait_for_row(host, bot, title, |i| i["phase"] == "turn").await;
    task_prompts(host, bot, title)[0]["pid"].to_string()
}

/// A restart, or a crash, in the middle of a turn its agent began by itself (Claude Code works on in one after each piece
/// of background work): the agent works on, and the next host takes that turn over, whose end is the task's report
/// (2026-12-31: the agent stopped with the host, and the task ended as cut off).
#[cfg(unix)]
#[tokio::test]
async fn a_thread_in_a_turn_its_agent_began_by_itself_works_on_across_a_host_restart() {
    for crash in [false, true] {
        let mut host = Host::start_with(&[("CODYNC_AGENT_SHIMS", OsStr::new("on"))]).await;
        let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
        let agent = in_its_agents_own_turn(&host, &bot, "Review").await;
        if crash {
            host.crash();
        }
        host.restart(|_| {}).await;
        assert!(common::alive(&agent), "crash {crash}: the agent outlived the host");
        let row = wait_for_row(&host, &bot, "Review", |i| i["phase"] == "turn").await;
        assert_eq!(row["status"], "working", "crash {crash}: {row}");
        // An update has nothing to wait for: the next host would take the turn over too.
        common::eventually("a restart would cut nothing off", Duration::from_secs(20), async || {
            let health = reqwest::get(format!("{}/health", host.base)).await.expect("the host answers");
            health.json::<Value>().await.expect("the host answers in JSON")["busy"] == false
        })
        .await;
        release(&host, &bot, "woken");
        let done = task(&host, &bot, "Review", "done").await;
        assert_eq!(done["result"], "Report Review: the tests passed", "crash {crash}: {done}");
        let report = relayed_for(&host, &bot, "Review").await;
        assert!(!report.contains("Codync restarted"), "crash {crash}: {report}");
        let prompts = host.log(&bot, "prompts.jsonl");
        let thread = &task_prompts(&host, &bot, "Review")[0]["session"];
        let to_thread = prompts.iter().filter(|p| &p["session"] == thread).count();
        assert_eq!(to_thread, 1, "crash {crash}: the thread was told nothing again: {prompts:?}");
    }
}

/// Without a shim the agent stops with the host, so the turn it began by itself is resumed in its session, as one a prompt
/// began is: the task neither starts again from its brief nor ends as cut off.
#[tokio::test]
async fn a_turn_a_threads_agent_began_by_itself_is_resumed_after_a_host_restart() {
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    in_its_agents_own_turn(&host, &bot, "Review").await;

    host.restart(|_| {}).await;
    let done = task(&host, &bot, "Review", "done").await;
    let result = done["result"].as_str().expect("a result");
    assert!(result.starts_with("reply: Codync restarted"), "{done}");
    let briefed = task_prompts(&host, &bot, "Review");
    assert_eq!(briefed.len(), 1, "it didn't start again from its brief: {briefed:?}");
    let prompts = host.log(&bot, "prompts.jsonl");
    let resumed = prompts.iter().find(|p| p["text"].as_str().is_some_and(|t| t.contains("kind=\"restart\"")));
    assert_eq!(resumed.expect("it was resumed")["session"], briefed[0]["session"], "in its own session");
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

/// A server that began listening only after its thread's turn ended holds no task by itself either: at its agent's idle
/// stop the thread is asked for its report, where its task worked on for good (nothing looked at what listens again). A
/// command still at work holds its task past that.
#[cfg(unix)]
#[tokio::test]
async fn a_server_that_listens_late_doesnt_hold_its_task() {
    let host = Host::start_with(&[("CODYNC_IDLE_STOP_SECS", OsStr::new("2"))]).await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    host.reply(&bot, "ADD Build|SHELL:tests").await;
    let build = task(&host, &bot, "Build", "working").await["thread"].clone();
    thread_turn_ended(&host, &bot, &build).await;
    let port = free_port();
    host.reply(&bot, &format!("ADD Late|SERVE:{port} LATE")).await;
    let thread = task(&host, &bot, "Late", "working").await["thread"].clone();
    thread_turn_ended(&host, &bot, &thread).await;
    let row = wait_for_row(&host, &bot, "Late", |i| i["phase"] == "background").await;
    assert_eq!(row["status"], "working", "nothing listens yet: {row}");
    release(&host, &bot, "serve");
    let done = task(&host, &bot, "Late", "done").await;
    assert!(done["result"].as_str().is_some_and(|r| r.ends_with("Report beside its server")), "{done}");
    let build = wait_for_row(&host, &bot, "Build", |_| true).await;
    release(&host, &bot, "tests");
    assert_eq!((&build["status"], &build["phase"]), (&json!("working"), &json!("background")), "{build}");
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
    // No thread ever started, so no conversation took its report: it comes home as it is.
    reply(&host, &bot, "\"Broken\" did not finish: it could not start").await;
    let capsules = shown(&host, &bot).await;
    assert_eq!((capsules.len(), &capsules[0]["name"], &capsules[0]["state"]), (1, &json!("Broken"), &json!("failed")));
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
    assert_eq!(host.refused("saveRoutine", relative).await, "Enter the full path of a folder.");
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
    assert_eq!(refused, format!("There's no folder {} on this computer.", elsewhere.display()));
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
    assert!(result.contains("Refused: use the task's final answer"), "{result}");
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
    // One its agent hadn't heard yet would start again as it was.
    let heard = |p: &Value| p["text"].as_str().is_some_and(|t| t.contains("HOLD:held"));
    wait("the run's prompt", async || host.log(&bot, "prompts.jsonl").into_iter().find(heard)).await;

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
    // The report came back there, and what the bot said of it is the reply, which the asker's side reads.
    let prompt = wait("the reply turn", async || {
        let prompts = host.log(&asker, "prompts.jsonl");
        let reply =
            prompts.iter().find(|p| p["text"].as_str().unwrap().contains("Mika replied to your send_message request"));
        reply.map(|p| p["text"].as_str().unwrap().to_owned())
    })
    .await;
    assert!(prompt.contains("Relayed:"), "{prompt}");
    assert_eq!(said(&host, &conversation, "agent", "Relayed:").await.len(), 1);
    // The asked bot's own chat holds one row linking there, and none of the work: Ada asked, so Ada has its outcome.
    let links = shown(&host, &bot).await;
    assert_eq!(links.len(), 1, "{links:?}");
    assert_eq!((&links[0]["id"], &links[0]["state"]), (&json!(conversation), &json!("answered")));
    assert_eq!((&links[0]["brought"], relayed(&host, &bot).await.len()), (&Value::Null, 0));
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

/// The thread's choice card in its bot's chat, once it waits for a press.
async fn pending_card(host: &Host, bot: &str) -> Value {
    wait("the thread's choice card in the chat", async || {
        let mut cards = history(host, bot).await.into_iter().filter(|e| e["data"]["decision"] == true);
        cards.rfind(|e| e["data"]["status"] == "pending")
    })
    .await
}

/// A task whose thread asks "Which?" and works on until `release-pick`: the task, its card, and the choice "B" pressed
/// on it, as the thread's transcript holds it.
async fn choice_pressed_mid_turn(host: &Host, bot: &str) -> (Value, Value, Value) {
    host.reply(bot, "ADD Pick one|ASK HOLD:pick").await;
    let card = pending_card(host, bot).await;
    let task = wait_for_row(host, bot, "Pick one", |i| i["thread"] == card["data"]["thread"]["id"]).await;
    host.call("respondDecision", json!({"entryId": card["id"], "option": "B"})).await;
    let choice = wait("the choice in the thread", async || choice_on(host, &task["thread"], &card).await).await;
    (task, card, choice)
}

/// The user's choice on `card` in `chat`, if it is there.
async fn choice_on(host: &Host, chat: &Value, card: &Value) -> Option<Value> {
    let entries = history(host, chat.as_str().expect("a chat's id")).await;
    entries.into_iter().find(|e| e["kind"] == "user" && e["data"]["decisionId"] == card["id"])
}

/// `card`, once it is answered and says whether the answer still waits for the thread's turn (`waits`).
async fn answered(host: &Host, bot: &str, card: &Value, waits: bool) -> Value {
    wait(&format!("the card to be answered, its answer waiting: {waits}"), async || {
        let mut cards = history(host, bot).await.into_iter().filter(|e| e["id"] == card["id"]);
        cards.find(|e| e["data"]["status"] == "answered" && e["data"]["answerWaits"].is_string() == waits)
    })
    .await
}

/// A choice pressed in the bot's chat while its thread still works reaches the agent at its next step, where that takes
/// messages mid-turn: the turn that asked may go on for hours.
#[tokio::test]
async fn a_choice_pressed_while_its_thread_works_joins_the_running_turn() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "steer").await;
    let (task_row, card, choice) = choice_pressed_mid_turn(&host, &bot).await;
    let joined = thread_status(&host, &bot, &task_row, &choice["id"], "sent").await;
    let transcript = history(&host, task_row["thread"].as_str().unwrap()).await;
    let asked = transcript.iter().find(|e| e["kind"] == "user").expect("the task's message");
    assert_eq!(joined["turn"], asked["turn"], "the running turn's: {joined}");
    answered(&host, &bot, &card, false).await;

    release(&host, &bot, "pick");
    let done = task(&host, &bot, "Pick one", "done").await;
    assert!(done["result"].as_str().unwrap().ends_with("; joined B"), "{done}");
}

/// An agent that takes nothing mid-turn is never stopped for the choice: the card says the answer waits, and it is the
/// thread's next turn.
#[tokio::test]
async fn a_choice_pressed_while_its_thread_works_never_stops_the_turn() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let (task_row, card, choice) = choice_pressed_mid_turn(&host, &bot).await;
    answered(&host, &bot, &card, true).await;
    assert_eq!(choice_on(&host, &json!(bot), &card).await.expect("under its card")["data"]["text"], "B");

    release(&host, &bot, "pick");
    reply(&host, &bot, "Relayed: Thread B: same session").await;
    thread_status(&host, &bot, &task_row, &choice["id"], "sent").await;
    answered(&host, &bot, &card, false).await;
    // A turn stopped for it would have ended without a word.
    let said = said(&host, task_row["thread"].as_str().unwrap(), "agent", "Report Pick one: ").await;
    assert_eq!(said.len(), 1, "the asking turn ended by itself: {said:?}");
}

/// *Send now* on the answered card, in the bot's chat where the thread's queue doesn't show.
#[tokio::test]
async fn send_now_on_a_threads_answered_card_stops_its_turn_for_the_choice() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let (_, card, _) = choice_pressed_mid_turn(&host, &bot).await;
    answered(&host, &bot, &card, true).await;
    host.call("steer", json!({"botId": bot, "entryId": card["id"]})).await;
    // Never released: its turn stopped for the choice, whose turn ends the task.
    assert_eq!(result(&host, &bot, "Pick one", "Thread").await["result"], "Thread B: same session");
    answered(&host, &bot, &card, false).await;
}

/// Taken back in the thread (an app that still lists the choice as a queued message), its card asks again.
#[tokio::test]
async fn taking_back_a_choice_its_thread_hasnt_read_asks_again() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let (task_row, card, choice) = choice_pressed_mid_turn(&host, &bot).await;
    answered(&host, &bot, &card, true).await;
    host.call("unqueue", json!({"botId": bot, "taskId": task_row["id"], "entryId": choice["id"]})).await;
    assert_eq!(pending_card(&host, &bot).await["id"], card["id"]);
    assert_eq!(choice_on(&host, &json!(bot), &card).await, None, "no choice under a card that asks");

    host.call("respondDecision", json!({"entryId": card["id"], "option": "A"})).await;
    answered(&host, &bot, &card, true).await;
    release(&host, &bot, "pick");
    reply(&host, &bot, "Relayed: Thread A: same session").await;
}

/// A task that gives way before its thread read the choice starts again knowing it, and what it answered.
#[tokio::test]
async fn a_choice_that_waited_goes_with_a_task_that_gives_way() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    let (slow, card, _) = choice_pressed_mid_turn(&host, &bot).await;
    answered(&host, &bot, &card, true).await;
    host.reply(&bot, "ADD Urgent|quick").await;
    let urgent = task(&host, &bot, "Urgent", "waiting").await;
    host.call("workCutIn", json!({"botId": bot, "taskId": urgent["id"], "insteadOf": slow["id"]})).await;
    task(&host, &bot, "Urgent", "done").await;
    answered(&host, &bot, &card, false).await;
    let again = wait("the task to start again", async || task_prompts(&host, &bot, "Pick one").get(1).cloned()).await;
    let again = again["text"].as_str().unwrap();
    assert!(again.contains("<user_words when=\"since\">\nB (answers your card: Which?)\n</user_words>"), "{again}");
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
    host.reply(&bot, "UPDATE Pick one|hello").await;
    let told = reply(&host, &bot, "Updated: ").await;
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
        .find(|t| common::wakes(t) && t.contains("Report Notes"))
        .expect("the conclusion's turn");
    assert!(heard.contains("<warm_patch kind=\"memory\">\nMemory updated: your MEMORY.md."), "{heard}");
}

/// The id of the final message in `task`'s thread that starts with `prefix`.
async fn final_id(host: &Host, bot: &str, task: &Value, prefix: &str) -> String {
    let entries = transcript(host, bot, task).await;
    let found = entries.iter().find(|e| {
        e["kind"] == "agent"
            && e["data"]["final"] == true
            && e["data"]["text"].as_str().is_some_and(|t| t.starts_with(prefix))
    });
    found.and_then(|e| e["id"].as_str()).expect("the thread's final message").to_owned()
}

#[tokio::test]
async fn a_thread_searches_and_pages_its_own_messages_but_never_a_siblings() {
    let host = Host::start().await;
    let bot = bot_with(&host, 2).await;
    host.reply(&bot, "ADD Alpha|alpha work").await;
    host.reply(&bot, "ADD Beta|beta work").await;
    let alpha = task(&host, &bot, "Alpha", "done").await;
    let beta = task(&host, &bot, "Beta", "done").await;
    let own = final_id(&host, &bot, &alpha, "Report Alpha:").await;
    let sibling = final_id(&host, &bot, &beta, "Report Beta:").await;

    tell(&host, &bot, &alpha, &format!("HISTORY:{own},{sibling}")).await;
    result(&host, &bot, "Alpha", "Thread HISTORY:").await;
    let calls = host.log(&bot, "search_history.jsonl");
    assert_eq!(calls.len(), 3, "{calls:?}");
    let found = |call: &Value| -> Vec<String> {
        let text = call["result"]["content"][0]["text"].as_str().expect("a text result");
        let results = serde_json::from_str::<Value>(text).expect("JSON results")["results"].clone();
        results.as_array().expect("a list").iter().map(|r| r["id"].as_str().expect("an id").to_owned()).collect()
    };
    // Its own report is in its history, beside its bot's chat; its sibling's isn't.
    let searched = found(&calls[0]);
    assert!(searched.contains(&own), "{calls:?}");
    assert!(!searched.contains(&sibling), "{calls:?}");
    // Its own message pages back; a sibling's is refused as not in its chat.
    assert_ne!(calls[1]["result"]["isError"], true, "{calls:?}");
    assert_eq!(found(&calls[1]).first(), Some(&own), "{calls:?}");
    assert_eq!(calls[2]["result"]["isError"], true, "{calls:?}");
    let refused = calls[2]["result"]["content"][0]["text"].as_str().unwrap();
    assert_eq!(refused, format!("no message {sibling} there"));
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
        // Asked something since, its copy answers from the folder a thread without a worktree works in.
        host.reply(&bot, "TELL Second thread|status please").await;
        reply(&host, &bot, "Fork answered once").await;
        assert!(json!(logged(&dir, "prompts.jsonl")).to_string().contains("status please"));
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

/// A thread's agent makes a git worktree of its own inside the thread's, in a folder git ignores, as a project's rules
/// may ask and Claude Code does. The thread's is untouched, but its folder stays while the one inside has work that isn't
/// committed (2026-12-31: that went with it), and the report names it. Saved, the next look takes both.
#[tokio::test]
async fn a_threads_worktree_stays_for_work_in_one_inside_it_and_goes_once_that_is_committed() {
    let mut host = Host::start().await;
    let (bot, dir) = project_bot(&host, 1).await;
    if !git_repo(&dir) {
        return;
    }
    std::fs::write(dir.join(".git/info/exclude"), ".claude/worktrees/\n").unwrap();
    host.reply(&bot, "ADD Fix it|HOLD:fix|place=worktree").await;
    let fix = in_worktree(&host, &bot, "Fix it").await;
    let outer = PathBuf::from(fix["worktree"]["path"].as_str().unwrap());
    let inner = outer.join(".claude").join("worktrees").join("inner");
    let git = |dir: &Path, args: &[&str]| {
        let out = git_in(dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    git(&outer, &["worktree", "add", "-q", "-b", "inner", ".claude/worktrees/inner"]);
    std::fs::write(inner.join("new_test.rs"), "not committed").unwrap();

    std::fs::write(outer.join("release-fix"), "").unwrap();
    let report = relayed_for(&host, &bot, "Fix it").await;
    assert!(report.contains("the folder stays for another git worktree inside it"), "{report}");
    assert!(report.contains("has changes that aren't committed"), "{report}");
    assert_eq!(task(&host, &bot, "Fix it", "done").await["worktree"], fix["worktree"]);
    assert_eq!(std::fs::read_to_string(inner.join("new_test.rs")).unwrap(), "not committed");

    // The next look here is that of a host that starts.
    git(&inner, &["add", "."]);
    git(&inner, &["commit", "-q", "-m", "test: keep it"]);
    host.restart(|_| {}).await;
    wait_for_row(&host, &bot, "Fix it", |row| row["worktree"].is_null() && !outer.exists()).await;
    assert_eq!(git(&dir, &["show", "inner:new_test.rs"]), "not committed", "its branch keeps its commit");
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
    assert!(
        host.refused("updateBot", json!({"id": bot, "projects": [a, missing]})).await.contains("There's no folder")
    );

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
    host.reply(&bot, "ADD First in A|HOLD:c|worktreeName=feat/browser-manager").await;
    let first = in_worktree(&host, &bot, "First in A").await;
    assert_eq!(first["worktree"]["branch"], "feat/browser-manager");
    assert!(
        PathBuf::from(first["worktree"]["path"].as_str().unwrap())
            .ends_with(format!("feat-browser-manager--{}", id(&first)))
    );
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

/// Saving the folder before a turn had a time limit, reading the version that made had none: the message stood still for
/// as long as git did. The saves after it don't wait for that either.
#[cfg(unix)]
#[tokio::test]
async fn a_message_is_answered_though_git_doesnt_say_which_version_its_folder_is_at() {
    let git = Held::new("git", "*' rev-parse -q --verify HEAD'");
    let host = Host::start_with(&[(common::PATH_FIRST, git.0.as_os_str())]).await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "hello").await;
    // With that turn saved nothing is left to save, so the next one waits for the version alone.
    let dir = host.workspace(&bot);
    let newest = || git_in(&dir).args(["log", "-1", "--format=%s"]).output().expect("run git").stdout;
    wait("the turn's version", async || (newest() == b"hello\n").then_some(())).await;

    git.hold_next();
    host.reply(&bot, "hello again").await;
    wait("the next turn's version", async || (newest() == b"hello again\n").then_some(())).await;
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

/// A stand-in for the program `name`, in a folder of its own to put first on a host's PATH. A call whose arguments match
/// `held`, a shell pattern, gets no answer while a file named `hold` sits beside it, and one call alone takes a file named
/// `next` away and gets none. The folder goes with it, which lets go of every call still waiting.
#[cfg(unix)]
struct Held(PathBuf);

#[cfg(unix)]
impl Held {
    fn new(name: &str, held: &str) -> Self {
        use std::os::unix::fs::PermissionsExt as _;
        let path = std::env::var_os("PATH").expect("a PATH");
        let real = std::env::split_paths(&path).map(|dir| dir.join(name)).find(|file| file.is_file());
        let real = real.unwrap_or_else(|| panic!("no {name} on the PATH"));
        let folder = std::env::temp_dir().join(format!("codync-held-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).expect("create the test folder");
        let here = folder.display();
        let asked = format!("[ -e '{here}/hold' ] || mv '{here}/next' '{here}/taken' 2>/dev/null");
        let wait = format!("if {asked}; then while [ -d '{here}' ]; do sleep 0.1; done; fi");
        let answer = format!("exec '{}' \"$@\"", real.display());
        let script = format!("#!/bin/sh\ncase \"$*\" in {held}) {wait} ;; esac\n{answer}\n");
        let stand_in = folder.join(name);
        std::fs::write(&stand_in, script).expect("write the test file");
        std::fs::set_permissions(&stand_in, std::fs::Permissions::from_mode(0o755))
            .expect("make the script executable");
        Self(folder)
    }

    /// Every call from now on.
    fn hold(&self) {
        std::fs::write(self.0.join("hold"), "").expect("write the test file");
    }

    /// The next call alone.
    fn hold_next(&self) {
        std::fs::write(self.0.join("next"), "").expect("write the test file");
    }
}

#[cfg(unix)]
impl Drop for Held {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// On a busy Mac `ps` took up to 36 s to list what runs, and a thread waited for it as its turn began and again as it
/// ended: signed in, its task stood still, and nothing said why.
#[cfg(unix)]
#[tokio::test]
async fn a_task_goes_on_after_its_sign_in_and_is_reported_while_ps_doesnt_answer() {
    let ps = Held::new("ps", "*");
    let host = Host::start_with(&[(common::PATH_FIRST, ps.0.as_os_str())]).await;
    let bot = kimi_bot(&host, "Mika", json!([])).await;
    let signed_out = flag(&host, &bot, "thread-signedout");
    host.reply(&bot, "ADD Login|anything").await;
    task(&host, &bot, "Login", "needsYou").await;

    ps.hold();
    std::fs::remove_file(signed_out).unwrap();
    host.reply(&bot, "hello again").await;
    task(&host, &bot, "Login", "done").await;
    assert!(reply(&host, &bot, "Relayed:").await.contains("Login"));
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
async fn a_thread_moves_past_a_signed_out_agent_asks_in_the_chat_and_its_next_agent_knows_the_chat() {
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
    // The next agent can't copy the chat's session, so it is told the chat before the task. The thread's prompt is the
    // one with its brief: the chat's own turn for the report may reach the same agent too, with a handoff of its own.
    let log = host.log(&bot, "standin.jsonl");
    let prompts: Vec<&str> = log
        .iter()
        .filter(|r| r["method"] == "session/prompt")
        .filter_map(|r| r["params"]["prompt"][0]["text"].as_str())
        .collect();
    let prompt = prompts.iter().find(|t| t.contains("<task_brief ")).unwrap_or_else(|| panic!("{prompts:?}"));
    let told = prompt.find("blue theme").unwrap_or_else(|| panic!("{prompt}"));
    assert!(told < prompt.find("<task_brief ").unwrap(), "the chat is its background, the task comes after: {prompt}");
}

/// The user signs in while the thread's next agent works, when no message waits for that yet: once this agent stops
/// too, the task goes on with the one they signed in to.
#[tokio::test]
async fn a_task_goes_back_to_the_agent_signed_in_while_its_next_one_worked() {
    let host = Host::start().await;
    let bot = kimi_bot(&host, "Mika", json!([{"backend": "codex", "command": relay_agent("standin")}])).await;
    host.reply(&bot, "hello").await;
    let signed_out = flag(&host, &bot, "thread-signedout");
    flag(&host, &bot, "standin.limit");
    let held = flag(&host, &bot, "standin.held");
    host.reply(&bot, "ADD Login|anything").await;
    let works = async || host.log(&bot, "standin.jsonl").into_iter().find(|r| r["method"] == "session/prompt");
    wait("the next agent to work on it", works).await;

    // A turn of the agent that ends well says it's signed in: here another bot's.
    std::fs::remove_file(signed_out).expect("remove the test file");
    let other = kimi_bot(&host, "Other", json!([])).await;
    host.reply(&other, "hello").await;
    std::fs::remove_file(held).expect("remove the test file");
    let done = task(&host, &bot, "Login", "done").await;
    let kept = transcript(&host, &bot, &done).await;
    assert!(kept.iter().any(|e| e["data"]["text"] == "Back on Kimi Code."), "{kept:?}");
    assert!(!kept.iter().any(|e| e["data"]["resend"].is_object()), "nothing waits for a limit: {kept:?}");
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
    // It is told what the chat holds instead, as the chat's own next agent would be.
    let prompt = task_prompts(&host, &bot, "Inner").remove(0);
    let text = prompt["text"].as_str().unwrap();
    assert!(text.contains("<handoff>\nThis is your own chat so far") && text.contains("): \"hello\""), "{text}");
}

/// A thread whose agent can't copy its session still answers another thread knowing its own work: its side session is
/// told the task, what it did and what it is doing now.
#[tokio::test]
async fn a_thread_that_cant_fork_answers_another_thread_knowing_its_own_work() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "no-fork").await;
    host.reply(&bot, "ADD Refactor|Split the parser HOLD:refactor").await;
    task(&host, &bot, "Refactor", "working").await;
    host.reply(&bot, "ADD OAuth|PEERQ:Refactor;").await;
    task(&host, &bot, "OAuth", "done").await;

    let side = sibling_heard(&host, &bot, "what will you change?").expect("its side session's turn");
    let text = side["text"].as_str().unwrap();
    assert!(text.contains("This is your own chat so far") && text.contains("Split the parser"), "{text}");
    assert!(!text.contains("search_history with from"), "it can't read that thread's chat with it: {text}");
    assert!(!text.contains("what you know of your own work"), "{text}");
    release(&host, &bot, "refactor");
    task(&host, &bot, "Refactor", "done").await;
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
async fn a_queued_user_turn_stays_local_and_only_the_delegation_reports() {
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

    // The delegated result is separate from the waiting user's local turn.
    release(&host, &bot, "slow");
    let done = result(&host, &bot, "Slow", "Thread").await;
    assert_eq!(done["result"], "Thread also the tests: same session");
    assert_eq!((&done["status"], &done["thread"]), (&json!("done"), &slow["thread"]));
    let relayed_once = reply(&host, &bot, "Relayed:").await;
    assert_eq!(relayed_once, "Relayed: Report Slow: briefed; no chat");
    assert_eq!(reports(&host, &bot).await.len(), 1);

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

    // A separate user turn keeps its attachment and words local.
    let upload = upload_to_thread(&host, &bot, &slow, "log.txt").await;
    let body = json!({"botId": bot, "taskId": slow["id"], "text": "see this", "attachments": [upload]});
    host.call("send", body).await;
    release(&host, &bot, "slow");
    let done = result(&host, &bot, "Slow", "Thread").await;
    let relayed = reply(&host, &bot, "Relayed:").await;
    assert_eq!(relayed, "Relayed: Report Slow: briefed; no chat");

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

/// A thread that ended waiting on something (CI, say) goes on with its chat's new words: the same task, thread and
/// session, reporting again, instead of a new task that starts over knowing nothing.
#[tokio::test]
async fn new_words_have_an_ended_thread_go_on_in_its_own_session() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD Ship|wait for CI").await;
    assert_eq!(reply(&host, &bot, "Relayed:").await, "Relayed: Report Ship: briefed; no chat");
    let done = task(&host, &bot, "Ship", "done").await;

    host.reply(&bot, "UPDATE Ship|CI is green: merge it").await;
    let told = reply(&host, &bot, "Updated:").await;
    assert!(told.contains("takes the work up again") && told.contains("in the same session"), "{told}");
    let over = result(&host, &bot, "Ship", "Heard").await;
    assert_eq!(
        (&over["result"], &over["status"], &over["thread"]),
        (&json!("Heard CI is green: merge it"), &json!("done"), &done["thread"])
    );
    assert_eq!(all_reports(&host, &bot, 2).await[1], "Heard CI is green: merge it");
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
    host.reply(&fresh, "UPDATE Ship|CI is green").await;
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
async fn a_user_reopens_a_task_without_waking_the_chat_until_the_bot_delegates_again() {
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
    // Other's report and a subsequent bot-directed round give the chat time to consume both reports.
    wait("the other report", async || {
        relayed(&host, &bot).await.iter().any(|r| r.contains("Report Other")).then_some(())
    })
    .await;
    host.reply(&bot, "UPDATE Quick|check once more").await;
    reply(&host, &bot, "Updated:").await;
    wait("the delegated follow-up", async || {
        relayed(&host, &bot).await.iter().any(|r| r.contains("Heard check once more")).then_some(())
    })
    .await;
    let reports = reports(&host, &bot).await;
    assert_eq!(reports.len(), 3, "{reports:?}");
    assert!(reports.iter().all(|r| !r.contains("one more thing")), "{reports:?}");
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
    briefed(&host, &bot, "Long").await;
    let waited = tell(&host, &bot, &long, "after the restart?").await;
    host.restart(|_| {}).await;
    // Only the interrupted delegation reports. The queued question gets a local answer.
    let relayed = reply(&host, &bot, "Relayed:").await;
    assert!(!relayed.contains("after the restart?"), "{relayed}");
    result(&host, &bot, "Long", "Thread after the restart?").await;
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
    assert!(start(json!({"cwd": host.workspace(&bot).join("missing")})).await.contains("There's no folder"));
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
    let log = std::fs::read_to_string(folder.join("prompts.jsonl")).unwrap_or_default();
    log.lines().map(|l| serde_json::from_str::<Value>(l).expect("valid JSON")["text"].clone()).collect()
}

#[tokio::test]
async fn a_thread_without_a_bot_runs_its_agent_on_its_own() {
    let host = Host::start().await;
    let refused = "a thread without a bot names its agent";
    assert_eq!(host.refused("startThread", json!({"text": "Hello"})).await, refused);
    // The first one makes the computer's box, hidden, before its setup is checked: this one's folder isn't there.
    let gone = json!({"backend": "claude", "cwd": std::env::temp_dir().join("codync-no-such-folder")});
    assert!(host.refused("startThread", json!({"text": "Hello", "setup": gone})).await.contains("There's no folder"));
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
    // `.worktreeinclude` lists the ignored ones to copy: a file, a folder and a link.
    std::fs::write(dir.join(".gitignore"), "*.jsonl\nrelease-*\n.env*\n.editor/\nnode_modules/\n").unwrap();
    std::fs::write(dir.join(".worktreeinclude"), ".env\n.editor\n.env.local\nREADME.md\n").unwrap();
    let commit = |args: &[&str]| assert!(git_in(&dir).args(args).output().unwrap().status.success());
    commit(&["add", "."]);
    commit(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "ignores"]);
    std::fs::write(dir.join(".env"), "KEY=1").unwrap();
    std::fs::create_dir_all(dir.join(".editor/themes")).unwrap();
    std::fs::write(dir.join(".editor/themes/dark.json"), "{}").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(".env", dir.join(".env.local")).unwrap();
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
    assert_eq!(std::fs::read_to_string(folder.join(".editor/themes/dark.json")).unwrap(), "{}");
    // A link on Windows needs Developer Mode; without it the thread starts all the same.
    if cfg!(unix) {
        assert!(folder.join(".env.local").symlink_metadata().unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read_to_string(folder.join(".env.local")).unwrap(), "KEY=1");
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

/// What a thread's questions to its own bot got back, oldest first.
fn chat_asked(host: &Host, bot: &str) -> Vec<Value> {
    let results = host.log(bot, "own_bot.jsonl").into_iter();
    results
        .map(|r| serde_json::from_str(r["content"][0]["text"].as_str().expect("text is a string")).unwrap_or(r))
        .collect()
}

/// Whether `entry`, of a thread, is what came back of a question it asked.
fn is_answer(entry: &Value) -> bool {
    entry["data"]["relay"] == true && entry["data"]["concluded"] == true
}

fn says(entry: &Value, words: &str) -> bool {
    entry["data"]["text"].as_str().is_some_and(|text| text.contains(words))
}

/// The session that got the turn with a thread's question `words`: the bot's side of their conversation.
fn question_session(host: &Host, bot: &str, words: &str) -> Option<Value> {
    let prompts = logged(&host.workspace(bot), "prompts.jsonl");
    let asked = |t: &str| t.contains("<thread_question") && t.contains(words);
    prompts.into_iter().find(|p| p["text"].as_str().is_some_and(asked)).map(|p| p["session"].clone())
}

/// The chat's final reply that says `words`, once it is there: it repeats what its side of a conversation handed it.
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

/// `message`, in a conversation, says it is from the thread of `bot`'s `task` (a work row), which no client lists.
fn assert_names_thread(message: &Value, bot: &str, task: &Value) {
    assert_eq!(message["data"]["author"], task["thread"], "{message}");
    let named = json!({"taskId": task["id"], "title": task["title"], "botId": bot});
    assert_eq!(message["data"]["fromThread"], named, "{message}");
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
    // the thread's next message, a turn of its own whose last message is the report. That alone reaches the chat.
    let concluded = said_in_chat(&host, &bot, "Chat: which branch?").await;
    assert!(concluded.starts_with("Relayed: "), "the answer went to the thread that asked: {concluded}");
    let asked = chat_asked(&host, &bot);
    assert_eq!(asked[0]["state"], "waiting", "{asked:?}");
    let prompts = logged(&host.workspace(&bot), "prompts.jsonl");
    let side = question_session(&host, &bot, "which branch?").expect("the question's turn");
    assert_ne!(side, prompts[0]["session"], "a side session, not the chat's own");
    let question = prompts.iter().find(|p| p["session"] == side).expect("its prompt")["text"].as_str().unwrap();
    assert!(question.contains("\"Deploy\"") && question.contains("Your reply is the answer"), "{question}");
    let done = task(&host, &bot, "Deploy", "done").await;
    // The question, as the thread's words, and the answer, once, are in the conversation, not in the chat.
    let id = conversation_of(&host, &done).await;
    let talk = history(&host, &id).await;
    let question = talk.iter().find(|e| e["data"]["text"] == "which branch?").expect("the question");
    assert_eq!(question["data"]["author"], done["thread"], "{question}");
    assert_eq!(talk.iter().filter(|e| e["data"]["text"] == "Chat: which branch?").count(), 1, "{talk:?}");
    let thread = history(&host, done["thread"].as_str().unwrap()).await;
    let answer = thread.iter().find(|e| is_answer(e) && says(e, "Chat: which branch?")).expect("the answer");
    assert_leads_to(&host, answer, &id, "Mika", question).await;
    let chat = history(&host, &bot).await;
    assert!(!chat.iter().any(|e| e["data"]["text"] == "Chat: which branch?"), "{chat:?}");

    // The chat shows the task it handed out, one capsule leading to their conversation.
    let shown = shown(&host, &bot).await;
    let handed: Vec<&Value> = shown.iter().filter(|c| c["work"] == true).collect();
    assert_eq!(handed.len(), 1, "{shown:?}");
    assert_eq!((&handed[0]["id"], &handed[0]["state"]), (&json!(id), &json!("done")));

    // Refused from the chat itself.
    let ask =
        json!({"botId": bot, "name": "send_message", "arguments": {"to": format!("bot:{bot}"), "text": "which?"}});
    let refused = host.refused("chatCall", ask).await;
    assert!(refused.contains("cannot message itself"), "{refused}");
}

/// How a thread's prompt with what came of its questions ends.
const WOKEN: &str = "Carry on with your task with this in mind.";

/// What `bot`'s chat was told of its talks and work, oldest first, as the turns that read it had it.
fn conclusions(host: &Host, bot: &str) -> Vec<String> {
    let prompts = host.log(bot, "prompts.jsonl");
    // Its threads, whose prompts the log has too, are told to carry on with what they asked for.
    let texts = prompts.iter().filter_map(|p| p["text"].as_str()).filter(|t| !t.trim_end().ends_with(WOKEN));
    let records = texts.flat_map(|t| t.split("<record with=").skip(1));
    let body = |r: &str| Some(r.split_once(">\n")?.1.split_once("\n</record")?.0.to_owned());
    records.map(|r| body(r).expect("a record's words")).collect()
}

/// The capsules `chat` shows, oldest first: one a round, where it stands now.
async fn shown(host: &Host, chat: &str) -> Vec<Value> {
    let entries = history(host, chat).await.into_iter().filter(|e| e["data"]["removed"] != true);
    entries.map(|e| e["data"]["conversation"].clone()).filter(Value::is_object).collect()
}

/// Once `answer` reached the thread of `task`.
async fn thread_answered(host: &Host, task: &Value, answer: &str) {
    wait(answer, async || {
        let thread = history(host, task["thread"].as_str()?).await;
        thread.iter().any(|e| is_answer(e) && says(e, answer)).then_some(())
    })
    .await;
}

/// What a bot's fork hands on where a question says `REPORTS:1`.
const HANDED_ON: &str = "Report line 1: nothing blocks the release.";

/// A thread that asks twice before an answer came waits for the newest; both answers reach it, and its bot's chat gets
/// one conclusion, its report's, not one a question.
#[tokio::test]
async fn a_thread_that_asks_twice_brings_its_chat_one_conclusion_after_its_report() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Twice|CHATQ:first?;CHATQ:second?;").await;
    let done = task(&host, &bot, "Twice", "done").await;
    for answer in ["Chat: first?", "Chat: second?"] {
        thread_answered(&host, &done, answer).await;
    }
    said_in_chat(&host, &bot, "Relayed: ").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let came = conclusions(&host, &bot);
    assert!(came.len() == 1 && came[0].starts_with("Relayed: "), "{came:?}");
}

/// What a bot's fork hands on as it answers its thread's question reaches the chat, which takes a turn on it, while the
/// thread still works; the report that follows doesn't bring it again, nor does the thread hear it.
#[tokio::test]
async fn what_a_side_hands_on_reaches_its_chat_while_the_thread_works_on_and_once() {
    let host = Host::start().await;
    // Its thread takes the answer into its running turn, and works on.
    let bot = host.fixture_bot("Mika", "work_agent.py", "steer").await;
    host.reply(&bot, "ADD Ships|CHATQ:which branch? REPORTS:1;HOLD:ships").await;
    let working = task(&host, &bot, "Ships", "working").await;
    said_in_chat(&host, &bot, HANDED_ON).await;
    assert_eq!(task(&host, &bot, "Ships", "working").await["id"], working["id"], "the thread still works");
    assert_eq!(conclusions(&host, &bot), [HANDED_ON]);
    // The side is told what reaches the user, and the thread how to wait: neither hears the other's.
    let prompts = host.log(&bot, "prompts.jsonl");
    let told = |tag: &str| {
        let found = prompts.iter().filter_map(|p| p["text"].as_str()).find(|t| t.contains(tag));
        found.expect("a prompt with it").to_owned()
    };
    let (side, thread) = (told("<thread_question"), told("<task_brief"));
    let (home, wait) = ("won't see what you post on this page", "won't start you again");
    assert!(side.contains(home) && !side.contains(wait), "{side}");
    assert!(thread.contains(wait) && !thread.contains(home), "{thread}");

    // Its running turn has the answer: one that came after it would be what the task ends on.
    thread_answered(&host, &working, "Chat: which branch?").await;
    release(&host, &bot, "ships");
    said_in_chat(&host, &bot, "Relayed: Report Ships").await;
    let came = conclusions(&host, &bot);
    assert_eq!(came.len(), 2, "{came:?}");
    assert!(came[1].contains("Report Ships") && !came[1].contains(HANDED_ON), "the report's own: {came:?}");
    let heard = concluded(&host, working["thread"].as_str().unwrap()).await;
    assert!(heard.len() == 1 && says(&heard[0], "Chat: which branch?") && !says(&heard[0], HANDED_ON), "{heard:?}");
}

/// A thread's next question while it works opens a round of its own, whose fork of the chat reads what the last one came
/// to.
#[tokio::test]
async fn a_threads_next_question_is_read_with_what_the_last_one_came_to() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "steer").await;
    host.reply(&bot, "ADD Ships|CHATQ:which branch? REPORTS:1;HOLD:ships").await;
    let working = task(&host, &bot, "Ships", "working").await;
    said_in_chat(&host, &bot, HANDED_ON).await;
    // Its round ends once the thread's fork read the answer.
    thread_answered(&host, &working, "Chat: which branch?").await;

    let sent = tell(&host, &bot, &working, "CHATQ:which tag?;").await;
    host.call("steer", json!({"botId": bot, "taskId": working["id"], "entryId": sent["entry"]["id"]})).await;
    thread_status(&host, &bot, &working, &sent["entry"]["id"], "sent").await;
    release(&host, &bot, "ships");
    said_in_chat(&host, &bot, "Chat: which tag?").await;
    let session = |words| question_session(&host, &bot, words).expect("the question's turn");
    assert_ne!(session("which tag?"), session("which branch?"), "a new fork");
    let prompts = host.log(&bot, "prompts.jsonl");
    let asked = |t: &&str| t.contains("<thread_question") && t.contains("which tag?");
    let next = prompts.iter().filter_map(|p| p["text"].as_str()).find(asked).expect("its turn");
    assert!(next.contains("Chat: which branch? REPORTS:1") && next.contains(HANDED_ON), "{next}");
}

/// A side that hands on nothing doesn't wake its chat: what it said there goes nowhere, and the thread's report comes
/// alone.
#[tokio::test]
async fn a_side_that_hands_on_nothing_leaves_its_chat_alone_until_the_report() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "steer").await;
    host.reply(&bot, "ADD Quiet|CHATQ:which branch?;HOLD:quiet").await;
    let working = task(&host, &bot, "Quiet", "working").await;
    thread_answered(&host, &working, "Chat: which branch?").await;
    // Any turn of the bot's looks again at what waits.
    host.reply(&bot, "hello").await;
    assert_eq!(conclusions(&host, &bot), Vec::<String>::new());

    release(&host, &bot, "quiet");
    said_in_chat(&host, &bot, "Relayed: Report Quiet").await;
    let came = conclusions(&host, &bot);
    assert_eq!(came.len(), 1, "{came:?}");
}

/// What a side hands on goes home at once, though another of the thread's questions still waits for its answer there.
#[tokio::test]
async fn what_a_side_hands_on_goes_home_while_another_question_is_open() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "steer").await;
    host.reply(&bot, "ADD Twice|CHATQ:PAUSE:one first? REPORTS:1;CHATQ:PAUSE:two second?;HOLD:twice").await;
    let working = task(&host, &bot, "Twice", "working").await;
    wait("the first question's turn", async || question_session(&host, &bot, "first?")).await;
    release(&host, &bot, "one");
    said_in_chat(&host, &bot, HANDED_ON).await;
    assert_eq!(conclusions(&host, &bot), [HANDED_ON], "one question is still open");

    release(&host, &bot, "two");
    thread_answered(&host, &working, "Chat: PAUSE:two second?").await;
    release(&host, &bot, "twice");
    said_in_chat(&host, &bot, "Relayed: Report Twice").await;
    let came = conclusions(&host, &bot);
    assert!(came.len() == 2 && !came[1].contains(HANDED_ON), "{came:?}");
}

/// A thread is stopped after its bot's side handed something on as it answered its question: the chat has it already, and
/// doesn't get it again.
#[tokio::test]
async fn what_a_bot_told_a_thread_that_is_stopped_comes_home_once() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "steer").await;
    host.reply(&bot, "ADD Stops|CHATQ:which branch? REPORTS:1;HOLD:stops").await;
    let working = task(&host, &bot, "Stops", "working").await;
    said_in_chat(&host, &bot, HANDED_ON).await;
    host.call("stopWork", json!({"botId": bot, "taskId": id(&working)})).await;
    task(&host, &bot, "Stops", "stopped").await;
    host.reply(&bot, "hello").await;
    assert_eq!(conclusions(&host, &bot), [HANDED_ON]);
}

#[tokio::test]
async fn a_thread_the_user_opened_answers_them_there_and_asks_its_bot_nothing() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "hello").await;
    let text = "CHATQ:which provider?;";
    host.call("startThread", json!({"botId":bot,"text":text})).await;
    let done = task(&host, &bot, text, "done").await;
    assert!(done["result"].as_str().unwrap().contains("answer the user here"), "{done}");
    tell(&host, &bot, &done, "LOCAL_BUBBLE").await;
    result(&host, &bot, text, "Only here").await;
    let thread = history(&host, done["thread"].as_str().unwrap()).await;
    assert_eq!(thread.iter().filter(|e| e["data"]["text"] == "Only here" && e["data"]["final"] == true).count(), 1);
    let chat = history(&host, &bot).await;
    assert!(shown(&host, &bot).await.iter().all(|c| c["name"] == text), "it was asked nothing: {chat:?}");
    assert!(!json!(chat).to_string().contains("Only here"));
}

/// `answer`, an entry of a thread, is the capsule of its conversation `talk` with `name`, and opens where the round of
/// the question `asked` begins there.
async fn assert_leads_to(host: &Host, answer: &Value, talk: &str, name: &str, asked: &Value) {
    let link = &answer["data"]["conversation"];
    let as_shown = (&link["id"], &link["name"], &link["state"], &link["brought"]);
    assert_eq!(as_shown, (&json!(talk), &json!(name), &json!("answered"), &json!(true)), "{answer}");
    let page = history(host, talk).await;
    let before = page.iter().take_while(|e| e["id"] != asked["id"]);
    let round = before.filter(|e| e["data"]["round"].is_object()).last().expect("the round's divider");
    assert_eq!(answer["data"]["conversationAnchor"], round["id"], "{answer}");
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
        let links = shown(&host, row["thread"].as_str().unwrap()).await;
        let talk = links.iter().find(|c| c["name"] == "Bo").expect("its capsule")["id"].as_str().unwrap();
        // The answer is that conversation's, opening at the request.
        let said = history(&host, talk).await;
        let asked = said.iter().find(|e| e["data"]["request"].is_object()).expect("the request");
        let thread = history(&host, row["thread"].as_str().unwrap()).await;
        let answer = thread.iter().find(|e| is_answer(e)).expect("the answer");
        assert_leads_to(&host, answer, talk, "Bo", asked).await;
    }
    let bots = host.snapshot().await["bots"].as_array().unwrap().clone();
    // Each thread is a side of its own conversation with Bo (docs/features/conversations.md: a thread's send_message).
    let between: Vec<&Value> = bots.iter().filter(|b| b["conversation"].is_object()).collect();
    assert_eq!(between.len(), 2, "one conversation for each thread");
    let asker = |e: &Value| e["data"]["fromThread"]["title"].as_str().map(str::to_owned);
    let mut from: Vec<String> = Vec::new();
    for talk in &between {
        let said = history(&host, talk["id"].as_str().unwrap()).await;
        let asked: Vec<String> = said.iter().filter(|e| e["data"]["request"].is_object()).filter_map(asker).collect();
        assert_eq!(asked.len(), 1, "{said:?}");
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
    host.reply(&bot, "ADD Own|CHATQ:PAUSE:own;").await;
    let own = wait_for_row(&host, &bot, "Own", |row| row["awaiting"] == "chat").await;
    wait("the question's turn", async || question_session(&host, &bot, "PAUSE:own")).await;
    host.call("stop", json!({"botId": conversation_of(&host, &own).await})).await;
    wait("the task to go on", async || {
        let row = task(&host, &bot, "Own", "done").await;
        row["result"].as_str().is_some_and(|r| r.contains("couldn't answer your message")).then_some(())
    })
    .await;
}

/// A thread that waited for its background work goes on by itself once that ended: what it then tells another thread is
/// sent like in any other turn, and answered.
#[cfg(unix)]
#[tokio::test]
async fn a_thread_woken_by_its_own_background_work_messages_another_thread() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    host.reply(&bot, "ADD Build|HOLD:build").await;
    let build = task(&host, &bot, "Build", "working").await;
    host.reply(&bot, "ADD Measure|SHELL:tests WOKEN:woken").await;
    let measure = task(&host, &bot, "Measure", "working").await["thread"].clone();
    thread_turn_ended(&host, &bot, &measure).await;
    release(&host, &bot, "tests");
    wait_for_row(&host, &bot, "Measure", |i| i["phase"] == "turn").await;

    let to = format!("thread:{}", id(&build));
    let tell = json!({"botId": measure, "name": "send_message", "arguments": {"to": to, "text": "go now"}});
    host.call("chatCall", tell).await;
    wait("the other thread's answer", async || sibling_heard(&host, &bot, "go now")).await;
    let measure = measure.as_str().expect("the thread has an id");
    wait("the answer to reach the thread that asked", async || {
        history(&host, measure).await.into_iter().find(is_answer)
    })
    .await;
    release(&host, &bot, "woken");
    release(&host, &bot, "build");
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
/// other thread's own session reads what its fork handed it once, after its turn.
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
    assert_eq!(told["id"], teller["id"], "both lead to one conversation");
    // Each message there names the thread that wrote it, the answer too: the clients list no thread as a bot.
    let id = conversation_of(&host, &asked).await;
    let talk = history(&host, &id).await;
    let wrote = talk.iter().filter(|e| e["data"]["final"] == true).map(|e| e["data"]["fromThread"]["title"].as_str());
    assert_eq!(wrote.collect::<Vec<_>>(), [Some("OAuth"), Some("Refactor")], "{talk:?}");
    // The teller's thread shows the answer as that conversation too, not as another bot's words.
    let question = talk.iter().find(|e| e["data"]["request"].is_object()).expect("the question");
    let teller = history(&host, asked["thread"].as_str().unwrap()).await;
    let answer = teller.iter().find(|e| is_answer(e)).expect("the answer");
    assert_leads_to(&host, answer, &id, "Refactor", question).await;

    // Refactor's own session reads what its fork handed it once its turn ends, and that is its report.
    release(&host, &bot, "refactor");
    let done = task(&host, &bot, "Refactor", "done").await;
    assert_eq!(done["result"], "Heard thread: what will you change?", "{done}");
    assert_eq!(concluded(&host, &thread).await.len(), 1, "once");

    // An ended thread takes nothing more.
    host.reply(&bot, "ADD Late|HOLD:late").await;
    let late = task(&host, &bot, "Late", "working").await;
    let tell = json!({"botId": late["thread"], "name": "send_message",
        "arguments": {"to": format!("thread:{}", refactor["id"].as_str().unwrap()), "text": "one more thing"}});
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
    let tell = json!({"botId": oauth["thread"], "name": "send_message",
        "arguments": {"to": format!("thread:{}", refactor["id"].as_str().unwrap()), "text": "HOLD:never"}});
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
    let answers: Vec<&Value> = entries.iter().filter(|e| is_answer(e)).collect();
    assert_eq!(answers.len(), 1, "once: {entries:?}");
    let link = &answers[0]["data"]["conversation"];
    assert_eq!((&link["name"], &link["state"]), (&json!("Refactor"), &json!("failed")), "how it ended: {link}");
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
    let tell = json!({"botId": oauth["thread"], "name": "send_message",
        "arguments": {"to": format!("thread:{}", refactor["id"].as_str().unwrap()), "text": "HOLD:never"}});
    host.call("chatCall", tell).await;
    wait("the side session's turn", async || sibling_heard(&host, &bot, "HOLD:never")).await;
    release(&host, &bot, "oauth");
    let asker = wait_for_row(&host, &bot, "OAuth", |row| row["awaiting"] == "bot").await;
    host.call("stopWork", json!({"botId": bot})).await;
    task(&host, &bot, "OAuth", "stopped").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let entries = history(&host, asker["thread"].as_str().unwrap()).await;
    assert!(entries.iter().all(|e| !is_answer(e)), "{entries:?}");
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

    // The user's turn ran to its end, then what its fork handed it was read.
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
    assert!(done["result"].as_str().is_some_and(|r| r.contains("had nothing to add")), "{done}");
    assert_eq!(chat_asked(&host, &bot)[0]["state"], "waiting");
}

#[tokio::test]
async fn what_only_the_user_can_decide_the_thread_asks_them_and_its_task_needs_them() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Ship|CHATQ:may I deploy?; then ASK").await;
    let card = wait("the thread's choice card", async || {
        let mut cards = history(&host, &bot).await.into_iter().filter(|e| e["data"]["decision"] == true);
        cards.rfind(|e| e["data"]["status"] == "pending")
    })
    .await;
    let waits = task(&host, &bot, "Ship", "needsYou").await;
    assert_eq!(card["data"]["task"], waits["id"], "the thread's own card");
    // Its bot's answer reaches the thread; the task still waits for the user's choice.
    thread_answered(&host, &waits, "Chat: may I deploy?").await;
    task(&host, &bot, "Ship", "needsYou").await;
    host.call("respondDecision", json!({"entryId": card["id"], "option": "B"})).await;
    said_in_chat(&host, &bot, "Relayed: Thread B").await;
}

/// The card that waits for the user in `chat`.
async fn waiting_card(host: &Host, chat: &str) -> Value {
    wait("a card that waits", async || {
        let cards = history(host, chat).await.into_iter().filter(|e| e["data"]["decision"] == true);
        cards.rev().find(|e| e["data"]["status"] == "pending")
    })
    .await
}

/// A bot's fork puts a choice to the user for what its thread asked: the card is on their page and in the bot's chat,
/// waits through a host restart without a limit, and what the user picks in either is the thread's answer, once.
#[tokio::test]
async fn a_card_for_a_threads_question_shows_in_the_chat_and_its_choice_is_the_answer() {
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.reply(&bot, "ADD Ship|CHATQ:DECIDE may I deploy?;").await;
    let copy = waiting_card(&host, &bot).await;
    let page = copy["data"]["page"]["id"].as_str().expect("the page it is on").to_owned();
    assert_eq!((&copy["data"]["page"]["name"], &copy["data"]["question"]), (&json!("Ship"), &json!("Deploy?")));
    assert_eq!(copy["data"]["page"]["card"], waiting_card(&host, &page).await["id"]);

    host.restart(|_| {}).await;
    let row = wait_for_row(&host, &bot, "Ship", |row| row["awaiting"] == "chat").await;
    host.call("respondDecision", json!({"entryId": copy["id"], "option": "Yes"})).await;
    let done = task(&host, &bot, "Ship", "done").await;
    assert!(done["result"].as_str().is_some_and(|r| r.contains("The user chose Yes")), "{done}");
    assert_eq!(concluded(&host, row["thread"].as_str().unwrap()).await.len(), 1, "one answer");
    for chat in [&bot, &page] {
        let cards = history(&host, chat).await.into_iter().filter(|e| e["data"]["decision"] == true);
        let stand: Vec<Value> = cards.map(|e| e["data"]["status"].clone()).collect();
        assert_eq!(stand, [json!("answered")], "in {chat}");
    }
}

/// With room for one thread only, a thread asks its bot something that takes other work: it gives up its place while it
/// waits, the other work runs, and it goes on with what came of that. So too when the host restarts meanwhile.
#[tokio::test]
async fn with_one_place_a_thread_and_the_work_its_answer_needs_both_finish() {
    for restarts in [false, true] {
        let mut host = Host::start().await;
        let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
        host.call("updateBot", json!({"id": bot, "maxThreads": 1})).await;
        host.reply(&bot, "ADD Ship|CHATQ:HANDOUT:Look which cache?;").await;
        task(&host, &bot, "Look", "working").await;
        let ship = task(&host, &bot, "Ship", "working").await;
        assert_eq!((&ship["awaiting"], &ship["seat"]), (&json!("chat"), &json!(false)), "{ship}");
        if restarts {
            host.restart(|_| {}).await;
        }
        release(&host, &bot, "Look");
        let done = task(&host, &bot, "Ship", "done").await;
        assert!(done["result"].as_str().is_some_and(|r| r.contains("Relayed: ")), "{done}");
        task(&host, &bot, "Look", "done").await;
        assert_eq!(concluded(&host, ship["thread"].as_str().unwrap()).await.len(), 1, "one answer");
    }
}

/// A routine's run asks another bot and gives up its place meanwhile. The answer comes while other work has that: the run
/// waits for it, goes on, and its result is its routine's, also when the host restarts while it waits.
#[tokio::test]
async fn a_routine_run_that_gave_up_its_place_goes_on_and_ends_as_its_routines() {
    for restarts in [false, true] {
        let mut host = Host::start().await;
        let (bot, bo) = (bot_with(&host, 1).await, host.fixture_bot("Bo", "work_agent.py", "").await);
        let digest = routine(&host, &bot, "Digest", &format!("BOTQ:{bo} HOLD:bo which cache?;")).await;
        // Its instruction holds the run too, not only Bo.
        release(&host, &bot, "bo");
        host.call("runRoutine", json!({"botId": bot, "id": digest})).await;
        wait_for_row(&host, &bot, "Digest", |row| row["seat"] == false).await;
        host.reply(&bot, "ADD Other|HOLD:other").await;
        task(&host, &bot, "Other", "working").await;
        release(&host, &bo, "bo");
        let waiting = task(&host, &bot, "Digest", "waiting").await;
        assert_eq!(waiting["wait"], json!({"kind": "next"}), "{waiting}");
        if restarts {
            host.restart(|_| {}).await;
        }
        release(&host, &bot, "other");
        run(&host, &bot, &digest, "succeeded").await;
        let done = task(&host, &bot, "Digest", "done").await;
        assert_eq!(done["thread"], waiting["thread"], "in the thread it had");
        let result = done["result"].as_str().expect("what the answer made of it");
        assert!(result.contains("which cache?"), "{done}");
        assert_eq!(said(&host, &bot, "agent", result).await.len(), 1, "in the chat, once");
    }
}

/// The answer to a thread's question is a change to that very task: the change is what the thread goes on with, nothing
/// waits for the thread that waits, and it reports once.
#[tokio::test]
async fn a_question_answered_by_a_change_to_its_own_task_ends_once() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    host.call("updateBot", json!({"id": bot, "maxThreads": 1})).await;
    host.reply(&bot, "ADD Ship|CHATQ:CHANGE which cache?;").await;
    let done = task(&host, &bot, "Ship", "done").await;
    assert_eq!(done["result"], "Heard use the other cache", "{done}");
    said_in_chat(&host, &bot, "Heard use the other cache").await;
    let came = conclusions(&host, &bot);
    assert_eq!(came.len(), 1, "{came:?}");
    let thread = history(&host, done["thread"].as_str().unwrap()).await;
    let told = thread.iter().filter(|e| e["data"]["relay"] == true).count();
    assert_eq!(told, 1, "the change alone: {thread:?}");
    let page = history(&host, &conversation_of(&host, &done).await).await;
    assert!(page.iter().all(|e| e["data"]["round"]["open"] != true), "nobody waits any more: {page:?}");
}

/// The report of a task that others follow in the same thread reaches the chat, and once, whether the next one starts at
/// once or the host restarts in between, and also where the task asked its bot something first.
#[tokio::test]
async fn a_task_that_another_follows_reports_to_its_chat_once() {
    for (asks, restarts) in [("", false), ("", true), ("CHATQ:which cache?;", false)] {
        let mut host = Host::start().await;
        let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
        host.reply(&bot, &format!("ADD First|{asks}HOLD:first")).await;
        let first = task(&host, &bot, "First", "working").await;
        host.reply(&bot, "ADD Second|HOLD:second|after=First").await;
        release(&host, &bot, "first");
        let second = task(&host, &bot, "Second", "working").await;
        assert_eq!(second["thread"], first["thread"]);
        if restarts {
            host.restart(|_| {}).await;
        }
        // Its report comes while the next one works (which this agent ends at once when a restart cut it off).
        let words = if asks.is_empty() { "Report First" } else { "Chat: which cache?" };
        said_in_chat(&host, &bot, words).await;
        if !restarts {
            assert_eq!(task(&host, &bot, "Second", "working").await["id"], second["id"]);
        }
        release(&host, &bot, "second");
        task(&host, &bot, "Second", "done").await;
        wait("both reports", async || (conclusions(&host, &bot).len() >= 2).then_some(())).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let came = conclusions(&host, &bot);
        assert_eq!(came.len(), 2, "one each: {came:?}");
        assert_eq!(came.iter().filter(|came| came.contains(words)).count(), 1, "{came:?}");
    }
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
    assert_eq!(card["data"]["ours"], true, "every app shows the computer's own words in its language");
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

/// A plan whose turn ended on a question rests until the user answers: it reads as needing them, and a press on an
/// option reaches it as its next message (it was refused with "unknown bot", and the plan read as an idle one).
#[tokio::test]
async fn a_plan_at_rest_on_its_question_needs_the_user_and_takes_a_press() {
    let host = sandboxed_host().await;
    let (bot, project) = plan_bot(&host).await;
    if let Some(unavailable) = plan_unavailable(&host, &bot).await {
        eprintln!("skipped: no plan mode on this computer: {unavailable}");
        return;
    }
    let topic = "Tidy the docs PLAN:save PLAN:ask";
    host.call("send", json!({"botId": bot, "text": format!("/plan {topic}"), "clientNonce": "p1"})).await;
    let rests = wait_for_row(&host, &bot, topic, |r| !r["endedAt"].is_null()).await;
    // Its actor stops once its turn is over; the plan still waits on the user then.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let waits = wait_for_row(&host, &bot, topic, |r| r["planDoc"].is_object()).await;
    assert_eq!((&waits["status"], &waits["planOpen"]), (&json!("needsYou"), &Value::Null), "{waits}");

    let question = async || {
        let entries = transcript(&host, &bot, &rests).await;
        entries.into_iter().find(|e| e["data"]["decision"] == true).expect("its card is in the plan thread")
    };
    let card = question().await;
    let unknown = host.refused("respondDecision", json!({"entryId": card["id"], "option": "C"})).await;
    assert_eq!(unknown, "no such option on that card");
    assert_eq!(wait_for_row(&host, &bot, topic, |_| true).await["status"], "needsYou", "still at rest");
    host.call("respondDecision", json!({"entryId": card["id"], "option": "A"})).await;
    let answered = question().await;
    assert_eq!((&answered["data"]["status"], &answered["data"]["selected"]), (&json!("answered"), &json!("A")));
    let went_on = wait_for_row(&host, &bot, topic, |r| {
        r["status"] == "done" && r["planOpen"] == true && r["endedAt"].as_i64() > rests["endedAt"].as_i64()
    })
    .await;
    let entries = transcript(&host, &bot, &went_on).await;
    let choice = entries.iter().position(|e| e["data"]["decisionId"] == card["id"]).expect("the choice is a message");
    assert_eq!((&entries[choice]["kind"], &entries[choice]["data"]["text"]), (&json!("user"), &json!("A")));
    assert!(entries[choice..].iter().any(|e| e["kind"] == "agent"), "the plan's agent answered it: {entries:?}");
    let _ = std::fs::remove_dir_all(project);
}

#[tokio::test]
async fn a_finished_thread_answers_from_a_fork_even_when_all_seats_are_taken() {
    let host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD Ship|wait for CI").await;
    reply(&host, &bot, "Relayed:").await;
    let done = task(&host, &bot, "Ship", "done").await;
    host.reply(&bot, "ADD Occupied|HOLD:occupied").await;
    task(&host, &bot, "Occupied", "working").await;
    host.reply(&bot, "TELL Ship|status please").await;
    let receipt = reply(&host, &bot, "Told:").await;
    assert!(receipt.contains("Its copy answers"), "{receipt}");
    wait("fork question", async || sibling_heard(&host, &bot, "status please")).await;
    reply(&host, &bot, "Fork answered once").await;
    let after = task(&host, &bot, "Ship", "done").await;
    assert_eq!(after["result"], done["result"]);
    assert_eq!(concluded(&host, done["thread"].as_str().unwrap()).await.len(), 0);
    let talk = history(&host, &conversation_of(&host, &done).await).await;
    let answer = talk.iter().find(|e| e["data"]["text"] == "Heard thread: status please").expect("its answer");
    assert_names_thread(answer, &bot, &done);
    release(&host, &bot, "occupied");
    task(&host, &bot, "Occupied", "done").await;
}

/// A thread's work ends while its side session still answers its bot: the worktree both work in stays until it has, though
/// nothing was changed there, and whatever another thread does meanwhile.
#[tokio::test]
async fn a_thread_that_ended_answers_its_bot_from_its_worktree_before_that_goes() {
    let host = Host::start().await;
    let (bot, dir) = project_bot(&host, 2).await;
    if !git_repo(&dir) {
        return;
    }
    host.reply(&bot, "ADD Dig|HOLD:dig|place=worktree").await;
    let dig = in_worktree(&host, &bot, "Dig").await;
    let folder = PathBuf::from(dig["worktree"]["path"].as_str().expect("a path"));
    let heard = |words: &str| {
        let prompts = logged(&folder, "prompts.jsonl");
        prompts.into_iter().find(|p| p["text"].as_str().is_some_and(|text| text.contains(words)))
    };
    let release = |name: &str| std::fs::write(folder.join(format!("release-{name}")), "").expect("released");
    host.reply(&bot, "TELL Dig|status please HOLD:own").await;
    wait("its side session's prompt", async || heard("status please HOLD:own")).await;

    release("dig");
    let done = task(&host, &bot, "Dig", "done").await;
    host.reply(&bot, "ADD Elsewhere|x").await;
    task(&host, &bot, "Elsewhere", "done").await;
    assert!(folder.exists(), "its side session still answers there");
    release("own");
    let talk = conversation_of(&host, &done).await;
    let answer = |e: &Value| e["data"]["text"] == "Heard thread: status please HOLD:own";
    wait("its answer", async || history(&host, &talk).await.into_iter().find(answer)).await;
    // Windows can't remove a folder a process is still in.
    if !cfg!(windows) {
        wait("its worktree is removed", async || (!folder.exists()).then_some(())).await;
    }
    assert!(relayed_for(&host, &bot, "Dig").await.contains("It worked in a git worktree of its own"));
}

#[tokio::test]
async fn a_fork_answer_never_joins_a_reopened_thread_or_replays_after_restart() {
    let mut host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD Ship|wait for CI").await;
    reply(&host, &bot, "Relayed:").await;
    let done = task(&host, &bot, "Ship", "done").await;
    host.reply(&bot, "TELL Ship|status please HOLD:query").await;
    wait("fork running", async || sibling_heard(&host, &bot, "status please HOLD:query")).await;
    tell(&host, &bot, &done, "HOLD:direct").await;
    task(&host, &bot, "Ship", "working").await;
    release(&host, &bot, "query");
    reply(&host, &bot, "Fork answered once").await;
    release(&host, &bot, "direct");
    task(&host, &bot, "Ship", "done").await;
    host.restart(|_| {}).await;
    host.reply(&bot, "UPDATE Ship|check again").await;
    result(&host, &bot, "Ship", "Heard check again").await;
    all_reports(&host, &bot, 2).await;
    let thread = done["thread"].as_str().unwrap();
    assert_eq!(concluded(&host, thread).await.len(), 0);
    assert!(!json!(history(&host, thread).await).to_string().contains("status please"));
    let chat = history(&host, &bot).await;
    let talk = shown(&host, &bot).await.remove(0);
    let transcript = history(&host, talk["id"].as_str().unwrap()).await;
    let cards: Vec<_> = transcript.iter().map(|entry| &entry["data"]["conclusion"]).filter(|c| c.is_object()).collect();
    assert_eq!(
        cards.iter().filter(|card| card["home"] == thread && card["text"] == "Query history B").count(),
        1,
        "{cards:?}"
    );
    assert_eq!(
        cards.iter().filter(|card| card["home"] == bot && card["text"] == "Fork answered once").count(),
        1,
        "{cards:?}"
    );
    assert!(transcript.iter().any(|e| e["data"]["text"] == "status please HOLD:query"));
    assert!(transcript.iter().any(|e| e["data"]["text"] == "Heard thread: status please HOLD:query"));
    assert!(!json!(history(&host, thread).await).to_string().contains("Query history B"));
    assert!(!json!(chat).to_string().contains("Query history B"));
    assert_eq!(
        chat.iter()
            .filter(|e| e["kind"] == "agent" && e["data"]["final"] == true && e["data"]["text"] == "Fork answered once")
            .count(),
        1
    );
}

#[tokio::test]
async fn a_queued_question_survives_restart_without_restarting_work() {
    let mut host = Host::start().await;
    let bot = bot_with(&host, 1).await;
    host.reply(&bot, "ADD Ship|wait for CI").await;
    reply(&host, &bot, "Relayed:").await;
    let done = task(&host, &bot, "Ship", "done").await;
    host.reply(&bot, "TELL Ship|HOLD:firstquery").await;
    wait("first fork busy", async || sibling_heard(&host, &bot, "HOLD:firstquery")).await;
    host.reply(&bot, "TELL Ship|status please queued").await;
    assert!(sibling_heard(&host, &bot, "status please queued").is_none());
    host.restart(|_| {}).await;
    release(&host, &bot, "firstquery");
    wait("queued fork heard", async || sibling_heard(&host, &bot, "status please queued")).await;
    reply(&host, &bot, "Fork answered once").await;
    let after = task(&host, &bot, "Ship", "done").await;
    assert_eq!(after["result"], done["result"]);
    let thread = done["thread"].as_str().unwrap();
    assert_eq!(concluded(&host, thread).await.len(), 0);
    assert!(!json!(history(&host, thread).await).to_string().contains("status please queued"));
}

#[tokio::test]
async fn workflow_steps_keep_changed_worktrees_and_remove_clean_ones() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let starter = host.fixture_bot("Isolated", "instructions_agent.py", "standard").await;
    for dirty in [false, true] {
        let repo = host.home.join(format!("project-{dirty}"));
        std::fs::create_dir_all(&repo).unwrap();
        if !git_repo(&repo) {
            return;
        }
        if dirty {
            std::fs::write(repo.join(".gitignore"), "").unwrap();
            assert!(
                git_in(&repo)
                    .args(["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qam", "keep changes"])
                    .status()
                    .unwrap()
                    .success()
            );
        }
        host.call("updateBot", json!({"id":starter,"projects":[repo]})).await;
        let script = "export const meta = {name:'Separate'}\nreturn await agent('check', { isolation:'worktree',required:true });";
        let created = host.call("createWorkflow", json!({"title":"Separate","script":script})).await;
        let id = &created["workflow"]["id"];
        host.call(
            "setWorkflowStarter",
            json!({"id":id,"starter":starter,"baseRevision":created["workflow"]["revision"]}),
        )
        .await;
        let made = host.call("startWorkflowRun", json!({"id":id,"requestId":format!("isolate-{dirty}")})).await;
        let run = &made["run"]["id"];
        let done = wait("settled workflow checkout", async || {
            let current = host.call("workflowRun", json!({"runId":run})).await;
            let data = &current["run"];
            assert_ne!(data["status"], "failed", "{current}");
            (data["status"] == "done"
                && data["worktrees"].as_array().unwrap().iter().all(|tree| tree["status"] == "kept"))
            .then_some(current)
        })
        .await;
        let step = done["run"]["steps"][0]["id"].as_str().unwrap();
        let path = host.home.join("worktrees").join(run.as_str().unwrap()).join(step);
        assert_eq!(path.exists(), dirty, "{done}");
        assert!(!repo.join("requests.jsonl").exists());
        assert_eq!(done["run"]["worktrees"].as_array().unwrap().len(), usize::from(dirty));
        let shown = done["run"]["steps"][0]["output"].as_str().unwrap();
        assert_eq!(shown.contains(path.to_str().unwrap()), dirty);
        assert!(!done["run"]["output"].to_string().contains(path.to_str().unwrap()));
        if dirty {
            assert!(shown.starts_with(done["run"]["worktrees"][0]["branch"].as_str().unwrap()));
            assert!(path.join("requests.jsonl").exists());
            assert_eq!(done["run"]["worktrees"][0]["path"], path.to_string_lossy().as_ref());
        }
    }
}
