//! A real host driving scripted ACP agents: Stop on an agent that ignores it, room turns
//! that a newer group message replaced, a reaction as the whole reply, Fast mode across session resumes, and the
//! agent mode a bot works in.

use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::Child;
use std::time::{Duration, Instant};

struct Host {
    child: Child,
    base: String,
    token: String,
    home: PathBuf,
}

impl Drop for Host {
    fn drop(&mut self) {
        common::stop(&mut self.child);
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

impl Host {
    async fn start() -> Self {
        let home = std::env::temp_dir().join(format!("codync-turns-e2e-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&home).expect("create the test folder");
        let (child, base) = common::serve(&home).await;
        let token = std::fs::read_to_string(home.join("token")).expect("read the file").trim().to_owned();
        Self { child, base, token, home }
    }

    /// Stops the host, lets `between` change its files, and starts it again on the same data.
    async fn restart(&mut self, between: impl FnOnce()) {
        common::stop(&mut self.child);
        between();
        (self.child, self.base) = common::serve(&self.home).await;
    }

    async fn call(&self, method: &str, body: Value) -> Value {
        let res = reqwest::Client::new()
            .post(format!("{}/api/{method}", self.base))
            .bearer_auth(&self.token)
            .json(&body)
            .send()
            .await
            .expect("the request reaches the server");
        let status = res.status();
        let v: Value = res.json().await.expect("the response is JSON");
        assert!(status.is_success(), "{method} failed: {v}");
        v
    }

    /// A bot running `fixture` in its own folder (`common::folder`).
    async fn bot(&self, name: &str, fixture: &str) -> String {
        let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(fixture);
        let bot = json!({
            "name": name, "backend": "custom", "command": common::python_agent(&agent),
            "notify": false,
        });
        self.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned()
    }

    /// `bot` (`busy_after_stop_agent.py`) answers `first`, then has a turn stopped that it goes on counting as running.
    async fn stopped_and_busy(&self, bot: &str, first: &str) {
        self.call("send", json!({"botId": bot, "text": first})).await;
        self.wait_for(bot, Duration::from_mins(1), |e| e["kind"] == "agent" && e["data"]["text"] == "pong").await;
        self.wait_idle().await;
        self.call("send", json!({"botId": bot, "text": "LOSE"})).await;
        self.wait_for(bot, Duration::from_secs(30), |e| e["kind"] == "user" && e["data"]["text"] == "LOSE").await;
        self.call("stop", json!({"botId": bot})).await;
        self.wait_for(bot, Duration::from_secs(30), |e| e["data"]["stopReason"] == "cancelled").await;
        self.wait_idle().await;
    }

    /// How many lines the agent of the bot named `name` wrote to `file` in its folder.
    fn lines(&self, name: &str, file: &str) -> usize {
        let path = common::folder(&self.home, name).join(file);
        std::fs::read_to_string(path).expect("read the agent's notes").lines().count()
    }

    async fn entries(&self, chat: &str) -> Vec<Value> {
        self.call("history", json!({"botId": chat})).await["entries"].as_array().expect("entries is a list").clone()
    }

    /// Polls `chat`'s history until `pred` matches an entry.
    async fn wait_for(&self, chat: &str, within: Duration, pred: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + within;
        loop {
            if let Some(e) = self.entries(chat).await.into_iter().rev().find(|e| pred(e)) {
                return e;
            }
            assert!(Instant::now() < deadline, "timed out; history: {:?}", self.entries(chat).await);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// Polls until every bot is idle.
    async fn wait_idle(&self) {
        let deadline = Instant::now() + Duration::from_mins(1);
        while common::snapshot(&self.base, &self.token).await["bots"]
            .as_array()
            .expect("bots is a list")
            .iter()
            .any(|b| b["status"] != "idle")
        {
            assert!(Instant::now() < deadline, "a turn didn't finish");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

/// Sends `go` to `bot`, whose agent then works forever and ignores the cancel, and stops it: after the grace period its
/// process is stopped and the turn ends.
async fn assert_stop_ends_the_turn(host: &Host, bot: &str) {
    host.call("send", json!({"botId": bot, "text": "go"})).await;
    host.wait_for(bot, Duration::from_mins(1), |e| e["data"]["text"] == "Working on it").await;
    host.call("stop", json!({"botId": bot})).await;
    host.wait_for(bot, Duration::from_secs(40), |e| e["kind"] == "notice" && e["data"]["text"] == "Stopped.").await;
    let sync = common::snapshot(&host.base, &host.token).await;
    assert_eq!(common::bot(&sync, bot)["status"], "idle");
}

#[tokio::test]
async fn stop_ends_a_turn_whose_agent_ignores_the_cancel() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.bot("Stuck", "tests/fixtures/stubborn_agent.py").await;
    assert_stop_ends_the_turn(&host, &bot).await;
}

/// Ends the process the escaped-child agent left (its pid in `escaped.pid`), when the test is done with it.
#[cfg(unix)]
struct Escaped(PathBuf);

#[cfg(unix)]
impl Drop for Escaped {
    fn drop(&mut self) {
        if let Ok(pid) = std::fs::read_to_string(&self.0) {
            common::kill(pid.trim());
        }
    }
}

/// #466: a Stop the agent ignores ends the turn even when something the agent started still holds its stdout open.
#[cfg(unix)]
#[tokio::test]
async fn stop_ends_a_turn_whose_agent_left_a_process_holding_its_output() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.bot("Escaped", "tests/fixtures/escaped_child_agent.py").await;
    let _escaped = Escaped(common::folder(&host.home, "Escaped").join("escaped.pid"));
    assert_stop_ends_the_turn(&host, &bot).await;
}

/// #466: an agent that exits mid-turn fails its turn even when something it started still holds its stdout open.
#[cfg(unix)]
#[tokio::test]
async fn a_turn_ends_when_its_agent_exits_leaving_a_process_holding_its_output() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.bot("Escaped", "tests/fixtures/escaped_child_agent.py").await;
    let _escaped = Escaped(common::folder(&host.home, "Escaped").join("escaped.pid"));
    host.call("send", json!({"botId": bot, "text": "leave"})).await;
    host.wait_for(&bot, Duration::from_secs(20), |e| {
        e["data"]["text"].as_str().is_some_and(|t| t.starts_with("The agent failed"))
    })
    .await;
    let sync = common::snapshot(&host.base, &host.token).await;
    assert_eq!(common::bot(&sync, &bot)["status"], "failed");
}

#[tokio::test]
async fn a_member_busy_in_its_own_chat_answers_the_room_from_its_reply_thread() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let member = host.bot("Member", "tests/fixtures/team_agent.py").await;
    let folder = common::folder(&host.home, "Member");
    let group =
        host.call("createBot", json!({"name": "Room", "kind": "group", "members": [member]})).await["bot"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
    // Busy in its own chat until `release` exists.
    let busy = format!("{} BLOCK", "long work ".repeat(40));
    host.call("send", json!({"botId": member, "text": busy})).await;
    let started = Instant::now();
    while !std::fs::read_to_string(folder.join("prompts.jsonl")).is_ok_and(|p| p.contains("BLOCK")) {
        assert!(started.elapsed() < Duration::from_mins(1), "the member never started");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    host.call("send", json!({"botId": group, "text": "first"})).await;
    let reply =
        host.wait_for(&group, Duration::from_secs(30), |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(reply["data"]["text"], "reply: group");
    // Its own chat's turn still runs: the room didn't wait for it.
    let own = host.entries(&member).await;
    assert!(!own.iter().any(|e| e["kind"] == "agent" && e["data"]["final"] == true), "{own:?}");
    let prompts = std::fs::read_to_string(folder.join("prompts.jsonl")).unwrap();
    let room = prompts.lines().find(|p| p.contains("<group_chat ")).unwrap();
    let first = r#"from=\"user\">\nfirst\n</room_message>"#;
    // Its agent can't copy the chat's session, so it is told what its own chat is busy with.
    assert!(room.contains(first) && room.contains("This is your own chat so far"), "{room}");
    assert!(room.contains("long work"), "{room}");
    std::fs::write(folder.join("release"), "").unwrap();
}

/// A member that can't copy its chat's session is told what its chat last said only while the turn that said it runs.
#[tokio::test]
async fn a_room_hears_what_a_members_chat_is_doing_now_never_what_an_ended_turn_was() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let member = host.bot("Member", "tests/fixtures/team_agent.py").await;
    let folder = common::folder(&host.home, "Member");
    // The member's prompt that holds `words`, once it has it.
    let prompted = async |words: &str| {
        let started = Instant::now();
        loop {
            let prompts = std::fs::read_to_string(folder.join("prompts.jsonl")).unwrap_or_default();
            if let Some(prompt) = prompts.lines().find(|p| p.contains(words)) {
                return prompt.to_owned();
            }
            assert!(started.elapsed() < Duration::from_mins(1), "the member never heard {words:?}: {prompts}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    let asked_in = async |name: &str, members: &[&str]| {
        let group = host.call("createBot", json!({"name": name, "kind": "group", "members": members})).await;
        host.call("send", json!({"botId": group["bot"]["id"], "text": format!("asked in {name}")})).await;
        prompted(&format!("asked in {name}")).await
    };
    // It answers through `send_message`, so what it wrote stays in the trace.
    host.call("send", json!({"botId": member, "text": "REPORT"})).await;
    host.wait_for(&member, Duration::from_secs(30), |e| e["data"]["text"] == "Private completion trace").await;

    // The next turn runs and has written nothing yet.
    host.call("send", json!({"botId": member, "text": "BLOCK"})).await;
    prompted("BLOCK").await;
    let told = asked_in("Quiet", &[&member]).await;
    assert!(told.contains("This is your own chat so far"), "{told}");
    assert!(!told.contains("Private completion trace") && !told.contains("still goes on"), "{told}");
    std::fs::write(folder.join("release"), "").unwrap();
    host.wait_for(&member, Duration::from_secs(30), |e| e["data"]["text"] == "reply: BLOCK").await;
    std::fs::remove_file(folder.join("release")).unwrap();

    // A turn that has said something and goes on.
    host.call("send", json!({"botId": member, "text": "ASK_HOLD Which one?|This|That"})).await;
    let asked = |e: &Value| e["data"]["text"].as_str().is_some_and(|t| t.starts_with("Asked: "));
    host.wait_for(&member, Duration::from_secs(30), asked).await;
    // Another member makes it another group: the same ones would share the first.
    let guest = host.bot("Guest", "tests/fixtures/team_agent.py").await;
    let told = asked_in("Busy", &[&member, &guest]).await;
    assert!(told.contains("(that turn still goes on):\\nAsked: "), "{told}");
    std::fs::write(folder.join("release"), "").unwrap();
}

#[tokio::test]
async fn a_room_turn_stops_at_the_groups_round_limit_and_says_so() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let (group, _) = room_of_two(&host).await;
    let limits = json!({"groupRounds": {"on": true, "at": 2}});
    host.call("updateBot", json!({"id": group, "limits": limits})).await;
    host.call("send", json!({"botId": group, "text": "BOUNCE"})).await;
    let notice = host
        .wait_for(&group, Duration::from_secs(60), |e| {
            e["kind"] == "notice" && e["data"]["text"].as_str().is_some_and(|t| t.starts_with("The room stopped"))
        })
        .await;
    assert_eq!(notice["data"]["text"], "The room stopped after 2 rounds, its limit in the group's settings.");
    let replies = host.entries(&group).await.into_iter().filter(|e| e["kind"] == "agent" && e["data"]["final"] == true);
    assert_eq!(replies.count(), 3, "both in round one, then only Alpha, whom Beta asked after it spoke");
}

#[tokio::test]
async fn a_room_turn_stops_at_the_groups_reply_limit_and_says_so() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let (group, _) = room_of_two(&host).await;
    let limits = json!({"groupReplies": {"on": true, "at": 2}});
    host.call("updateBot", json!({"id": group, "limits": limits})).await;
    host.call("send", json!({"botId": group, "text": "BOUNCE"})).await;
    let notice = host
        .wait_for(&group, Duration::from_secs(60), |e| {
            e["kind"] == "notice" && e["data"]["text"].as_str().is_some_and(|t| t.starts_with("The room stopped"))
        })
        .await;
    assert_eq!(notice["data"]["text"], "The room stopped after 2 replies, its limit in the group's settings.");
    let replies = host.entries(&group).await.into_iter().filter(|e| e["kind"] == "agent" && e["data"]["final"] == true);
    assert_eq!(replies.count(), 2);
}

/// A group of `Alpha` and `Beta`: its id, and Alpha's folder.
async fn room_of_two(host: &Host) -> (String, PathBuf) {
    let alpha = host.bot("Alpha", "tests/fixtures/team_agent.py").await;
    let beta = host.bot("Beta", "tests/fixtures/team_agent.py").await;
    let group = host.call("createBot", json!({"name": "Room", "kind": "group", "members": [alpha, beta]})).await;
    (group["bot"]["id"].as_str().expect("id is a string").to_owned(), common::folder(&host.home, "Alpha"))
}

/// The ACP calls named `method` Alpha's agent got (the fixture names every session alike).
fn session_calls(folder: &std::path::Path, method: &str) -> usize {
    let log = std::fs::read_to_string(folder.join("sessions.jsonl")).unwrap_or_default();
    log.lines().filter(|l| serde_json::from_str::<Value>(l).expect("valid JSON")["method"] == method).count()
}

#[tokio::test]
async fn a_group_chat_keeps_its_row_and_session_across_a_host_restart() {
    if common::python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let (group, alpha) = room_of_two(&host).await;
    let answers =
        |entries: Vec<Value>| entries.iter().filter(|e| e["kind"] == "agent" && e["data"]["final"] == true).count();
    host.call("send", json!({"botId": group, "text": "@Alpha first"})).await;
    host.wait_for(&group, Duration::from_secs(30), |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    host.wait_idle().await;
    host.restart(|| {}).await;

    host.call("send", json!({"botId": group, "text": "@Alpha second"})).await;
    let deadline = Instant::now() + Duration::from_secs(30);
    while answers(host.entries(&group).await) < 2 {
        assert!(Instant::now() < deadline, "no second answer: {:?}", host.entries(&group).await);
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // The same session, loaded again, which knows the room up to its last answer.
    assert_eq!(session_calls(&alpha, "session/new"), 1);
    assert_eq!(session_calls(&alpha, "session/load"), 1);
    let prompts = std::fs::read_to_string(alpha.join("prompts.jsonl")).unwrap();
    let last = prompts.lines().last().unwrap();
    assert!(last.contains(r#"from=\"user\">\n@Alpha second"#) && !last.contains("@Alpha first"), "{last}");
    let db = rusqlite::Connection::open(host.home.join("codync.db")).unwrap();
    let rooms: i64 = db
        .query_row("SELECT count(*) FROM bots WHERE id GLOB 'groupchat-*' AND deleted = 0", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rooms, 1, "one group chat, Alpha's");
}

#[tokio::test]
async fn a_host_restart_mid_room_turn_posts_no_stale_answer() {
    if common::python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let (group, alpha) = room_of_two(&host).await;
    host.call("send", json!({"botId": group, "text": "@Alpha BLOCK hold the room"})).await;
    let started = Instant::now();
    while !std::fs::read_to_string(alpha.join("prompts.jsonl")).is_ok_and(|p| p.contains("BLOCK")) {
        assert!(started.elapsed() < Duration::from_mins(1), "Alpha never started");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // Released while the host is down: a turn taken up again would answer at once.
    host.restart(|| std::fs::write(alpha.join("release"), "").unwrap()).await;
    // The next room turn starts Alpha's group chat again: it answers that one alone.
    host.call("send", json!({"botId": group, "text": "@Alpha next"})).await;
    host.wait_for(&group, Duration::from_secs(30), |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    host.wait_idle().await;
    let entries = host.entries(&group).await;
    let finals = entries.iter().filter(|e| e["kind"] == "agent" && e["data"]["final"] == true).count();
    assert_eq!(finals, 1, "{entries:?}");
    let prompts = std::fs::read_to_string(alpha.join("prompts.jsonl")).unwrap();
    let prompts: Vec<&str> = prompts.lines().collect();
    assert_eq!(prompts.len(), 2, "the cut-off turn isn't asked again: {prompts:?}");
    assert!(prompts[1].contains(r#"from=\"user\">\n@Alpha next"#), "{prompts:?}");
}

/// A bot that answers and then passes too ("… doesn't qualify. (pass)") said something: its reply shows without the
/// token, which means nothing to the user.
#[tokio::test]
async fn a_reply_that_passes_too_shows_without_the_pass() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.bot("Chatty", "tests/fixtures/routine_agent.py").await;
    host.call("send", json!({"botId": bot, "text": "TRAILING_PASS"})).await;
    let reply =
        host.wait_for(&bot, Duration::from_mins(1), |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(reply["data"]["text"], "Product newsletter, doesn't qualify.");
}

#[tokio::test]
async fn a_reaction_can_be_the_whole_reply() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.bot("Warm", "tests/fixtures/team_agent.py").await;
    let finals = |entries: Vec<Value>| {
        entries.into_iter().filter(|e| e["kind"] == "agent" && e["data"]["final"] == true).count()
    };

    // In its own chat: the heart on the user's message is the reply; what the agent wrote stays in the trace.
    let thanks = host.call("send", json!({"botId": bot, "text": "THANKS"})).await;
    let heart = json!([{"bot": bot, "emoji": "❤️"}]);
    host.wait_for(&bot, Duration::from_mins(1), |e| {
        e["id"] == thanks["entry"]["id"] && e["data"]["botReactions"] == heart
    })
    .await;
    host.wait_idle().await;
    let entries = host.entries(&bot).await;
    assert!(entries.iter().any(|e| e["data"]["text"] == "Reacted with a heart" && e["data"]["final"] == false));
    assert_eq!(finals(entries), 0);

    // Reactions stay rare: thanked again right away, it holds back, and still says nothing.
    let again = host.call("send", json!({"botId": bot, "text": "THANKS"})).await;
    host.wait_for(&bot, Duration::from_mins(1), |e| e["data"]["text"] == "Held back a reaction").await;
    host.wait_idle().await;
    let entries = host.entries(&bot).await;
    assert!(entries.iter().any(|e| e["id"] == again["entry"]["id"] && e["data"]["botReactions"].is_null()));
    assert_eq!(finals(entries), 0);

    // A message that needs neither words nor a reaction: the bot passes, and the user sees nothing.
    host.call("send", json!({"botId": bot, "text": "OK"})).await;
    host.wait_for(&bot, Duration::from_mins(1), |e| e["data"]["text"] == "(pass)").await;
    host.wait_idle().await;
    assert_eq!(finals(host.entries(&bot).await), 0);

    // In a room: the member reacts to the user's message and passes.
    let group = host.call("createBot", json!({"name": "Room", "kind": "group", "members": [bot]})).await["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let asked = host.call("send", json!({"botId": group, "text": "REACT if you agree"})).await;
    let thumb = json!([{"bot": bot, "emoji": "👍"}]);
    host.wait_for(&group, Duration::from_mins(1), |e| {
        e["id"] == asked["entry"]["id"] && e["data"]["botReactions"] == thumb
    })
    .await;
    host.wait_idle().await;
    assert_eq!(finals(host.entries(&group).await), 0);
}

/// A final reply that starts with `speed` and ends with `word`, the user's message: the instructions before it in
/// the prompt may hold the word too.
fn speed_reply(speed: &'static str, word: &'static str) -> impl Fn(&Value) -> bool {
    move |e: &Value| {
        e["kind"] == "agent"
            && e["data"]["final"] == true
            && e["data"]["text"].as_str().is_some_and(|t| t.starts_with(speed) && t.trim_end().ends_with(word))
    }
}

const FAST_ON: &str = r#""configId": "fast", "value": "on""#;
const FAST_OFF: &str = r#""configId": "fast", "value": "off""#;

#[tokio::test]
async fn fast_mode_switches_live_sessions_without_a_restart() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.bot("Quick", "tests/fixtures/fast_mode_agent.py").await;
    let calls = common::folder(&host.home, "Quick").join("calls.jsonl");
    let log = || std::fs::read_to_string(&calls).unwrap();

    host.call("updateBot", json!({"id": bot, "fastMode": true})).await;
    host.call("send", json!({"botId": bot, "text": "one"})).await;
    host.wait_for(&bot, Duration::from_mins(1), speed_reply("fast on", "one")).await;
    assert_eq!(log().matches(FAST_ON).count(), 1);
    let sync = common::snapshot(&host.base, &host.token).await;
    assert_eq!(common::bot(&sync, &bot)["fastModeSupport"], "offered");

    // Off and on again: the same agent process switches the live session before each turn.
    host.call("updateBot", json!({"id": bot, "fastMode": false})).await;
    host.call("send", json!({"botId": bot, "text": "two"})).await;
    host.wait_for(&bot, Duration::from_mins(1), speed_reply("fast off", "two")).await;
    host.call("updateBot", json!({"id": bot, "fastMode": true})).await;
    host.call("send", json!({"botId": bot, "text": "three"})).await;
    host.wait_for(&bot, Duration::from_mins(1), speed_reply("fast on", "three")).await;
    let log = log();
    assert!(!log.contains("session/load"), "{log}");
    assert_eq!((log.matches(FAST_ON).count(), log.matches(FAST_OFF).count()), (2, 1), "{log}");
}

#[tokio::test]
async fn an_agent_without_config_options_has_no_fast_mode() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.bot("Plain", "tests/fixtures/fast_mode_agent.py").await;
    std::fs::write(common::folder(&host.home, "Plain").join("plain"), "").unwrap();
    let support =
        || async { common::bot(&common::snapshot(&host.base, &host.token).await, &bot)["fastModeSupport"].clone() };
    assert_eq!(support().await, "unknown", "clients offer /fast until a session says");

    host.call("send", json!({"botId": bot, "text": "one"})).await;
    host.wait_for(&bot, Duration::from_mins(1), speed_reply("fast off", "one")).await;
    assert_eq!(support().await, "unsupported");
}

#[tokio::test]
async fn a_refused_fast_mode_is_reported_and_not_asked_for_again() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.bot("Refused", "tests/fixtures/fast_mode_agent.py").await;
    let folder = common::folder(&host.home, "Refused");
    std::fs::write(folder.join("refuse"), "").unwrap();
    let log = || std::fs::read_to_string(folder.join("calls.jsonl")).unwrap();

    host.call("updateBot", json!({"id": bot, "fastMode": true})).await;
    host.call("send", json!({"botId": bot, "text": "one"})).await;
    host.wait_for(&bot, Duration::from_mins(1), speed_reply("fast off", "one")).await;
    let sync = common::snapshot(&host.base, &host.token).await;
    let state = common::bot(&sync, &bot);
    assert_eq!(state["fastModeSupport"], "refused");
    assert_eq!(state["fastModeIssue"], "requires extra usage");
    assert_eq!(state["fastMode"], true, "the user's choice stays");

    host.call("send", json!({"botId": bot, "text": "two"})).await;
    host.wait_for(&bot, Duration::from_mins(1), speed_reply("fast off", "two")).await;
    assert_eq!(log().matches(FAST_ON).count(), 1, "asked again after a refusal");

    // Changing the setting asks again.
    host.call("updateBot", json!({"id": bot, "fastMode": false})).await;
    host.call("updateBot", json!({"id": bot, "fastMode": true})).await;
    host.call("send", json!({"botId": bot, "text": "three"})).await;
    host.wait_for(&bot, Duration::from_mins(1), speed_reply("fast off", "three")).await;
    assert_eq!(log().matches(FAST_ON).count(), 2);
}

#[tokio::test]
async fn a_new_bot_works_in_its_agents_auto_mode_until_the_user_picks_another() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mode_agent.py");
    let bot = json!({"name": "Moded", "backend": "custom", "command": common::python_agent(&agent), "notify": false});
    let created = host.call("createBot", bot).await["bot"].clone();
    let cwd = common::folder(&host.home, "Moded");
    // The agent leaves the mode by itself during a turn, as Claude leaves Plan.
    std::fs::write(cwd.join("planless"), "").unwrap();
    assert_eq!(created["mode"], "auto", "the default: Auto");
    assert!(created.get("permission").is_none(), "the agent's mode alone says how it is approved");
    let bot = created["id"].as_str().unwrap().to_owned();
    let log = || std::fs::read_to_string(cwd.join("calls.jsonl")).unwrap();

    // `auto` is the agent's Auto mode under its own id.
    host.call("send", json!({"botId": bot, "text": "one"})).await;
    host.wait_for(&bot, Duration::from_mins(1), speed_reply("mode agent ", "one")).await;
    // Leaving it stands for the rest of the session: the mode is set once per session.
    host.call("send", json!({"botId": bot, "text": "two"})).await;
    host.wait_for(&bot, Duration::from_mins(1), speed_reply("mode agent-full-access ", "two")).await;
    assert_eq!(log().matches(r#""configId": "mode""#).count(), 1, "{}", log());

    // The user's pick switches the live session before its next turn.
    host.call("updateBot", json!({"id": bot, "mode": "read-only"})).await;
    host.call("send", json!({"botId": bot, "text": "three"})).await;
    host.wait_for(&bot, Duration::from_mins(1), speed_reply("mode read-only ", "three")).await;
    // Left again (planless); without a mode of its own, the bot goes back to the one its session opened in.
    host.call("updateBot", json!({"id": bot, "mode": null})).await;
    host.call("send", json!({"botId": bot, "text": "four"})).await;
    host.wait_for(&bot, Duration::from_mins(1), speed_reply("mode read-only ", "four")).await;
    let log = log();
    assert!(!log.contains("session/load"), "{log}");
    assert_eq!(log.matches(r#""value": "read-only""#).count(), 2, "{log}");
}

#[tokio::test]
async fn a_mode_switch_leaves_fast_mode_to_its_own() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.bot("Both", "tests/fixtures/fast_mode_agent.py").await;
    let folder = common::folder(&host.home, "Both");
    std::fs::write(folder.join("moded"), "").unwrap();
    host.call("updateBot", json!({"id": bot, "fastMode": true, "mode": "auto"})).await;
    host.call("send", json!({"botId": bot, "text": "one"})).await;
    host.wait_for(&bot, Duration::from_mins(1), speed_reply("fast on", "one")).await;
    let sync = common::snapshot(&host.base, &host.token).await;
    assert_eq!(common::bot(&sync, &bot)["fastModeSupport"], "offered", "the mode switch's answer isn't a refusal");
    let log = std::fs::read_to_string(folder.join("calls.jsonl")).unwrap();
    assert!(log.contains(r#""configId": "mode", "value": "agent""#) && log.contains(FAST_ON), "{log}");
}

#[tokio::test]
async fn a_bot_never_works_in_a_mode_its_agent_refused_to_switch_to() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.bot("Stuck", "tests/fixtures/mode_agent.py").await;
    let folder = common::folder(&host.home, "Stuck");
    std::fs::write(folder.join("stuck"), "").unwrap();
    host.call("updateBot", json!({"id": bot, "mode": "auto"})).await;

    host.call("send", json!({"botId": bot, "text": "one"})).await;
    let refused = |e: &Value| e["data"]["text"].as_str().is_some_and(|t| t.contains("mode switch refused"));
    let notice = host.wait_for(&bot, Duration::from_mins(1), refused).await;
    assert_eq!(notice["kind"], "notice", "{notice}");
    // Once the agent switches, the next turn runs in the bot's mode.
    std::fs::remove_file(folder.join("stuck")).unwrap();
    host.call("send", json!({"botId": bot, "text": "two"})).await;
    host.wait_for(&bot, Duration::from_mins(1), speed_reply("mode agent ", "two")).await;
    let entries = host.entries(&bot).await;
    assert!(
        !entries
            .iter()
            .any(|e| e["kind"] == "agent" && e["data"]["text"].as_str().is_some_and(|t| t.contains("· one")))
    );
}

#[tokio::test]
async fn a_tool_call_sent_again_while_it_runs_keeps_its_one_card() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.bot("Repeats", "tests/fixtures/repeated_tool_call_agent.py").await;
    host.call("send", json!({"botId": bot, "text": "run it twice"})).await;
    host.wait_for(&bot, Duration::from_mins(1), |e| e["kind"] == "agent" && e["data"]["text"] == "done").await;
    let cards: Vec<Value> = host.entries(&bot).await.into_iter().filter(|e| e["kind"] == "tool").collect();
    let shown: Vec<_> =
        cards.iter().map(|e| (&e["data"]["title"], &e["data"]["status"], &e["data"]["output"])).collect();
    // The call sent twice is one card; the id used again once that call had ended is another call.
    assert_eq!(
        shown,
        [
            (&json!("printf beta"), &json!("completed"), &json!("beta")),
            (&json!("printf gamma"), &json!("completed"), &json!("")),
        ]
    );
}

#[tokio::test]
async fn a_session_that_ended_in_the_agent_is_closed_and_loaded_again() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.bot("Ended", "tests/fixtures/ended_session_agent.py").await;
    host.call("send", json!({"botId": bot, "text": "hello"})).await;
    host.wait_for(&bot, Duration::from_mins(1), |e| e["kind"] == "agent" && e["data"]["text"] == "pong").await;
    host.call("send", json!({"botId": bot, "text": "end-this-session"})).await;
    host.wait_for(&bot, Duration::from_secs(30), |e| {
        e["kind"] == "notice" && e["data"]["text"].as_str().is_some_and(|t| t.contains("session has ended"))
    })
    .await;
    // Left open, the ended session would refuse this one too.
    host.call("send", json!({"botId": bot, "text": "still there?"})).await;
    host.wait_for(&bot, Duration::from_secs(30), |e| e["kind"] == "agent" && e["data"]["text"] == "still here").await;
}

/// A kept agent whose state broke while it sat idle (its files gone) refuses every new session: the bot starts it
/// again once and the message goes through, instead of failing every turn until someone stops the process.
#[tokio::test]
async fn a_kept_agent_that_broke_while_idle_starts_again_for_the_next_session() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.bot("Broken", "tests/fixtures/broken_idle_agent.py").await;
    host.call("send", json!({"botId": bot, "text": "hello"})).await;
    host.wait_for(&bot, Duration::from_mins(1), |e| e["kind"] == "agent" && e["data"]["text"] == "pong").await;
    host.wait_idle().await;
    host.call("newSession", json!({"botId": bot})).await;
    host.call("send", json!({"botId": bot, "text": "again"})).await;
    let pongs =
        |entries: &[Value]| entries.iter().filter(|e| e["kind"] == "agent" && e["data"]["text"] == "pong").count();
    let deadline = Instant::now() + Duration::from_secs(30);
    let entries = loop {
        let entries = host.entries(&bot).await;
        if pongs(&entries) == 2 || entries.iter().any(couldnt_start) {
            break entries;
        }
        assert!(Instant::now() < deadline, "the second message got no answer: {entries:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(pongs(&entries), 2, "the second message is answered, not failed: {entries:?}");
    let starts = std::fs::read_to_string(common::folder(&host.home, "Broken").join("starts")).expect("read starts");
    assert_eq!(starts.lines().count(), 2, "the broken process was started again once");
}

/// The same agent with something it left running, like a dev server, which would end with it: it stays, and the message
/// fails with the agent's own words.
#[tokio::test]
async fn a_kept_agent_that_broke_stays_while_something_it_started_runs() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.bot("Serving", "tests/fixtures/broken_idle_agent.py").await;
    host.call("send", json!({"botId": bot, "text": "DETACH"})).await;
    host.wait_for(&bot, Duration::from_mins(1), |e| e["kind"] == "agent" && e["data"]["text"] == "pong").await;
    host.wait_idle().await;
    host.call("newSession", json!({"botId": bot})).await;
    host.call("send", json!({"botId": bot, "text": "again"})).await;
    let failed = host.wait_for(&bot, Duration::from_secs(30), couldnt_start).await;
    assert!(failed["data"]["text"].as_str().is_some_and(|t| t.contains("ENOENT")), "{failed}");
    let starts = std::fs::read_to_string(common::folder(&host.home, "Serving").join("starts")).expect("read starts");
    assert_eq!(starts.lines().count(), 1, "stopping it would have ended what it runs");
}

/// Kimi Code 2.11.0 now and then keeps a turn stopped as it began on its books, and refuses every message after it as
/// busy (docs/upstream-agents/kimi-code.md): the next message is answered, by the same agent started again.
#[tokio::test]
async fn the_message_after_a_stop_is_answered_when_the_agent_still_counts_the_stopped_turn() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.bot("Busy", "tests/fixtures/busy_after_stop_agent.py").await;
    host.stopped_and_busy(&bot, "hello").await;
    let sent = host.call("send", json!({"botId": bot, "text": "again"})).await["entry"]["seq"].as_i64();
    let done = |e: &Value| (e["kind"] == "agent" && e["data"]["final"] == true) || refused_as_busy(e);
    let answer = host.wait_for(&bot, Duration::from_secs(30), |e| e["seq"].as_i64() > sent && done(e)).await;
    assert_eq!(answer["data"]["text"], "pong", "answered, not refused");
    assert_eq!(host.lines("Busy", "starts"), 2, "the agent was started again once");
    assert_eq!(host.lines("Busy", "sessions"), 1, "in the same conversation");
}

/// Refused again by the agent started again, the message fails with the agent's own words: never a third try.
#[tokio::test]
async fn a_message_refused_again_after_the_restart_fails() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.bot("Still", "tests/fixtures/busy_after_stop_agent.py").await;
    host.stopped_and_busy(&bot, "hello").await;
    std::fs::write(common::folder(&host.home, "Still").join("still-busy"), "").expect("write still-busy");
    host.call("send", json!({"botId": bot, "text": "again"})).await;
    host.wait_for(&bot, Duration::from_secs(30), refused_as_busy).await;
    assert_eq!(host.lines("Still", "starts"), 2, "the agent was started again once");
}

/// An agent started again for the message that can't reopen the conversation: the user is told, and no new one starts
/// in its place.
#[tokio::test]
async fn a_conversation_the_restarted_agent_cant_reopen_fails_the_message() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.bot("Lost", "tests/fixtures/busy_after_stop_agent.py").await;
    host.stopped_and_busy(&bot, "hello").await;
    std::fs::write(common::folder(&host.home, "Lost").join("lost"), "").expect("write lost");
    host.call("send", json!({"botId": bot, "text": "again"})).await;
    host.wait_for(&bot, Duration::from_secs(30), |e| {
        e["data"]["text"].as_str().is_some_and(|t| t.contains("couldn't reopen the conversation"))
    })
    .await;
    assert_eq!(host.lines("Lost", "sessions"), 1, "no new conversation in silence");
}

/// The same agent with something it left running, like a dev server, which would end with it: it stays, and the
/// message fails with the agent's own words.
#[tokio::test]
async fn an_agent_that_says_it_is_busy_stays_while_something_it_started_runs() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.bot("Occupied", "tests/fixtures/busy_after_stop_agent.py").await;
    host.stopped_and_busy(&bot, "DETACH").await;
    host.call("send", json!({"botId": bot, "text": "again"})).await;
    host.wait_for(&bot, Duration::from_secs(30), refused_as_busy).await;
    assert_eq!(host.lines("Occupied", "starts"), 1, "stopping it would have ended what it runs");
}

/// An agent that is busy with no stop before it may go on by itself with the turn it answered (Kimi Code does):
/// starting it again would end that.
#[tokio::test]
async fn an_agent_that_says_it_is_busy_after_an_answered_turn_stays() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.bot("Chained", "tests/fixtures/busy_after_stop_agent.py").await;
    host.call("send", json!({"botId": bot, "text": "CHAIN"})).await;
    host.wait_for(&bot, Duration::from_mins(1), |e| e["kind"] == "agent" && e["data"]["text"] == "pong").await;
    host.wait_idle().await;
    host.call("send", json!({"botId": bot, "text": "again"})).await;
    host.wait_for(&bot, Duration::from_secs(30), refused_as_busy).await;
    assert_eq!(host.lines("Chained", "starts"), 1, "it may still be at work");
}

/// Whether `entry` says that the agent refused the message as busy.
fn refused_as_busy(entry: &Value) -> bool {
    entry["data"]["text"].as_str().is_some_and(|t| t.contains("another turn is already in progress"))
}

/// Whether `entry` says that the message's agent couldn't start.
fn couldnt_start(entry: &Value) -> bool {
    entry["data"]["text"].as_str().is_some_and(|t| t.starts_with("Couldn't start the agent"))
}

#[tokio::test]
async fn reasoning_is_per_bot_and_applies_with_default_and_legacy_models() {
    if common::python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let bot = host.bot("Reasoning", "tests/fixtures/reasoning_agent.py").await;
    let other = host.bot("Other", "tests/fixtures/reasoning_agent.py").await;
    host.call("updateBot", json!({"id": bot, "modelOptions": {"effort": "high"}})).await;
    host.call("send", json!({"botId": bot, "text": "one"})).await;
    host.wait_for(&bot, Duration::from_mins(1), speed_reply("default high", "one")).await;
    host.call("send", json!({"botId": other, "text": "other"})).await;
    host.wait_for(&other, Duration::from_mins(1), speed_reply("default medium", "other")).await;
    host.wait_idle().await;

    // The saved preference survives the host and agent process restarting.
    common::stop(&mut host.child);
    let (child, base) = common::serve(&host.home).await;
    host.child = child;
    host.base = base;
    host.call("send", json!({"botId": bot, "text": "resumed"})).await;
    host.wait_for(&bot, Duration::from_mins(1), speed_reply("default high", "resumed")).await;
    host.wait_idle().await;
    host.call("updateBot", json!({"id": bot, "model": "explicit", "modelOptions": {"effort": "low"}})).await;
    host.call("send", json!({"botId": bot, "text": "explicit"})).await;
    host.wait_for(&bot, Duration::from_mins(1), speed_reply("explicit low", "explicit")).await;
    host.wait_idle().await;
    host.call("updateBot", json!({"id": bot, "modelOptions": {}})).await;
    host.call("send", json!({"botId": bot, "text": "reset"})).await;
    host.wait_for(&bot, Duration::from_mins(1), speed_reply("explicit medium", "reset")).await;
}

/// One scripted turn calls Codync's tools by every name an agent has for them: each agent's own name reads as Codync's
/// tool there, its memory as bookkeeping, and the other agents' names stay as they came.
#[tokio::test]
async fn codyncs_tools_are_read_by_the_names_the_bots_own_agent_gives_them() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/own_tool_names_agent.py");
    for (backend, task, memory) in [
        ("goose", "chat: add task · From Goose", "memory: read memory · MEMORY.md"),
        ("antigravity", "MCP Tool add_task", "MCP Tool read_memory"),
    ] {
        let bot = json!({
            "name": backend, "backend": backend, "command": common::python_agent(&agent), "notify": false,
        });
        let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
        host.call("send", json!({"botId": bot, "text": "go"})).await;
        host.wait_for(&bot, Duration::from_mins(1), |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
        let own: Vec<_> = host
            .entries(&bot)
            .await
            .into_iter()
            .filter(|e| ["chat", "memory"].contains(&e["data"]["tool"]["server"].as_str().unwrap_or_default()))
            .map(|e| (e["data"]["title"].clone(), e["data"]["bookkeeping"].clone()))
            .collect();
        assert_eq!(own, [(json!(task), json!(false)), (json!(memory), json!(true))], "{backend}");
    }
}
