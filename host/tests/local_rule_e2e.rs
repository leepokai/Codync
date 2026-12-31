//! This computer's own access row (docs/features/codync-network.md#access-rules) against a real host, with scripted ACP
//! agents that log every mode switch: how far its threads and bots go with each other, what it never touches, and that
//! at Allow nothing changes.

use common::host::Host;
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::time::{Duration, Instant};

const BYPASS: &str = "bypassPermissions";

async fn wait<T>(what: &str, mut check: impl AsyncFnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(40);
    loop {
        if let Some(found) = check().await {
            return found;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn bot(host: &Host, name: &str) -> String {
    let bot = host.fixture_bot(name, "work_agent.py", "modes").await;
    host.call("updateBot", json!({"id": bot, "mode": BYPASS})).await;
    bot
}

/// The bot's task `title` once it is `status` and `check` holds for it.
async fn task(host: &Host, bot: &str, title: &str, status: &str, check: impl Fn(&Value) -> bool) -> Value {
    wait(&format!("{title} to be {status}"), async || {
        let snapshot = host.snapshot().await;
        let row = snapshot["bots"].as_array()?.iter().find(|b| b["id"] == bot)?.clone();
        row["work"].as_array()?.iter().find(|t| t["title"] == title && t["status"] == status && check(t)).cloned()
    })
    .await
}

/// Lets the fixture's `HOLD:<name>` go on.
fn release(host: &Host, bot: &str, name: &str) {
    std::fs::write(host.workspace(bot).join(format!("release-{name}")), "").expect("write the test file");
}

/// The modes the thread whose brief says `words` was put in, in order.
fn thread_modes(host: &Host, bot: &str, words: &str) -> Vec<String> {
    let prompts = host.log(bot, "prompts.jsonl");
    let mut texts = prompts.iter().filter_map(|p| p["text"].as_str());
    let brief = texts.find(|t| t.contains("<task_brief") && t.contains(words)).expect("its brief").to_owned();
    modes(host, bot, &brief)
}

/// The modes the session that heard `words` was put in, in order.
fn modes(host: &Host, bot: &str, words: &str) -> Vec<String> {
    let prompts = host.log(bot, "prompts.jsonl");
    let heard = |p: &&Value| p["text"].as_str().is_some_and(|t| t.contains(words));
    let session = prompts.iter().find(heard).unwrap_or_else(|| panic!("no session heard {words}"))["session"].clone();
    let switches = host.log(bot, "modes.jsonl");
    switches
        .iter()
        .filter(|m| m["session"] == session)
        .map(|m| m["mode"].as_str().expect("a mode").to_owned())
        .collect()
}

/// What the sessions of `bot` were prompted with that holds `words`, oldest first.
#[cfg(unix)]
fn heard(host: &Host, bot: &str, words: &str) -> Vec<String> {
    let prompts = host.log(bot, "prompts.jsonl");
    prompts.iter().filter_map(|p| p["text"].as_str()).filter(|t| t.contains(words)).map(str::to_owned).collect()
}

async fn set(host: &Host, level: &str) {
    let view = host.call("setAccessRules", json!({"local": level})).await;
    let groups = view["accessRules"].as_array().expect("the rules");
    let local = groups.iter().find(|g| g["kind"] == "local").expect("this computer's own row");
    assert_eq!((&local["access"], &local["defaultLevel"]), (&json!(level), &json!("allow")), "{local}");
}

fn says(words: &'static str) -> impl Fn(&Value) -> bool {
    move |t| t["result"].as_str().is_some_and(|r| r.contains(words))
}

/// The chat of `bot` heard a report that says `words` and said so.
async fn relayed(host: &Host, bot: &str, words: &str) -> String {
    wait(&format!("the report that says {words}"), async || {
        let history = host.call("history", json!({"botId": bot})).await;
        let texts = history["entries"].as_array()?.iter().filter_map(|e| e["data"]["text"].as_str());
        texts.filter(|t| t.contains("Relayed:") && t.contains(words)).map(str::to_owned).next_back()
    })
    .await
}

/// Where the user changed nothing, and once they put it back, no turn is lowered and no message says a level.
#[tokio::test]
async fn at_allow_messages_between_this_computers_bots_and_threads_run_as_before() {
    let host = Host::start().await;
    let (mika, bo) = (bot(&host, "Mika").await, bot(&host, "Bo").await);
    for round in ["unset", "restored"] {
        if round == "restored" {
            set(&host, "ask").await;
            set(&host, "allow").await;
        }
        let waits = format!("Wait {round}");
        host.reply(&mika, &format!("ADD Chat {round}|CHATQ:chat {round}?;")).await;
        task(&host, &mika, &format!("Chat {round}"), "done", says("Chat: chat")).await;
        host.reply(&mika, &format!("ADD Bot {round}|BOTQ:{bo} bot {round}?;")).await;
        task(&host, &mika, &format!("Bot {round}"), "done", says("Heard bot:")).await;
        host.reply(&mika, &format!("ADD {waits}|HOLD:{round}")).await;
        task(&host, &mika, &waits, "working", |_| true).await;
        host.reply(&mika, &format!("ADD Peer {round}|PEERQ:{waits};")).await;
        task(&host, &mika, &format!("Peer {round}"), "done", says("Heard thread:")).await;
        release(&host, &mika, round);
        task(&host, &mika, &waits, "done", says("Heard thread:")).await;
    }
    for bot in [&mika, &bo] {
        let lowered: Vec<_> = host.log(bot, "modes.jsonl").into_iter().filter(|m| m["mode"] != BYPASS).collect();
        assert!(lowered.is_empty(), "no turn was lowered: {lowered:?}");
        let heard = host.log(bot, "prompts.jsonl");
        // A conclusion names the level it came at: only one below Allow would say a turn was held.
        let below = ["lower level", "level=\"ask\"", "level=\"auto\""];
        let held = |p: &&Value| p["text"].as_str().is_some_and(|t| below.iter().any(|b| t.contains(b)));
        assert!(heard.iter().find(held).is_none(), "no prompt says a level");
    }
}

/// At Ask a message between them is handled in an asking turn, its answer too, and only that turn: the thread's report
/// reaches its chat free, and the chat goes on as it is set.
#[tokio::test]
async fn at_ask_only_the_turn_that_handles_the_message_is_held() {
    let host = Host::start().await;
    let (mika, bo) = (bot(&host, "Mika").await, bot(&host, "Bo").await);
    host.reply(&mika, "hello").await;
    set(&host, "ask").await;

    host.reply(&mika, &format!("ADD Research|BOTQ:{bo} which database?;")).await;
    task(&host, &mika, "Research", "done", says("Heard bot:")).await;
    assert_eq!(modes(&host, &bo, "which database?").last().unwrap(), "default", "Bo's turn on it");
    let thread = thread_modes(&host, &mika, "BOTQ:");
    assert_eq!(thread, [BYPASS, "default"], "its brief runs free, the answer held");
    relayed(&host, &mika, "which database?").await;
    assert_eq!(modes(&host, &mika, "hello"), [BYPASS], "the report's turn in the chat isn't held");
    let heard = host.log(&bo, "prompts.jsonl");
    let asked = heard.iter().find(|p| p["text"].as_str().unwrap().contains("which database?")).unwrap();
    let asked = asked["text"].as_str().unwrap();
    assert!(asked.contains("a bot or thread here whose messages the user limits"), "{asked}");
    assert!(!asked.contains("trusts less"), "{asked}");

    // A question to its chat: the bot's side session's turn on it is held; the chat never is.
    host.reply(&mika, "ADD Question|CHATQ:which cache?;").await;
    task(&host, &mika, "Question", "done", says("which cache?")).await;
    relayed(&host, &mika, "which cache?").await;
    assert!(modes(&host, &mika, "<thread_question").contains(&"default".to_owned()), "the side's turn on it");
    assert_eq!(modes(&host, &mika, "hello"), [BYPASS]);
    let thread = thread_modes(&host, &mika, "CHATQ:which cache");
    assert!(thread.iter().all(|m| m == BYPASS), "its answer isn't held to the row: {thread:?}");

    // One thread to another: the side session that answers it is held, and nothing else; the teller reads the
    // answer under the row, and the thread told reads the conclusion free.
    host.reply(&mika, "ADD Refactor|HOLD:refactor").await;
    task(&host, &mika, "Refactor", "working", |_| true).await;
    host.reply(&mika, "ADD OAuth|PEERQ:Refactor;").await;
    task(&host, &mika, "OAuth", "done", says("Heard thread:")).await;
    release(&host, &mika, "refactor");
    task(&host, &mika, "Refactor", "done", says("Heard thread:")).await;
    assert_eq!(modes(&host, &mika, "<thread_message"), ["default"], "the side session's turn, never free");
    assert_eq!(thread_modes(&host, &mika, "HOLD:refactor"), [BYPASS], "the thread told isn't held");
    assert_eq!(thread_modes(&host, &mika, "PEERQ:Refactor"), [BYPASS, "default"], "its answer is read held");
}

/// Closed, such a message is refused as it is sent, and the work itself never strands: what the user writes, tasks, words
/// passed on to them and their reports go through.
#[tokio::test]
async fn at_read_and_deny_messages_are_refused_and_handed_out_work_goes_on() {
    let host = Host::start().await;
    let (mika, bo) = (bot(&host, "Mika").await, bot(&host, "Bo").await);
    for level in ["read", "deny"] {
        set(&host, level).await;
        let (asks, works) = (format!("Ask {level}"), format!("Work {level}"));
        host.reply(&mika, &format!("ADD {asks}|CHATQ:secret one?;BOTQ:{bo} secret two;")).await;
        let row = task(&host, &mika, &asks, "done", |_| true).await;
        let said = row["result"].as_str().unwrap();
        assert_eq!(
            said.matches("Refused: the user closed messages between this computer's bots and threads").count(),
            2,
            "{said}"
        );
        relayed(&host, &mika, &asks).await;

        host.reply(&mika, &format!("ADD {works}|HOLD:{level}")).await;
        task(&host, &mika, &works, "working", |_| true).await;
        host.reply(&mika, &format!("UPDATE {works}|mind the {level} docs")).await;
        release(&host, &mika, level);
        let heard = format!("Heard mind the {level} docs");
        task(&host, &mika, &works, "done", |t| t["result"].as_str().is_some_and(|r| r.contains(&heard))).await;
        relayed(&host, &mika, &heard).await;
    }
    assert!(!host.log(&bo, "prompts.jsonl").iter().any(|p| p.to_string().contains("secret")), "Bo heard nothing");
    assert!(host.log(&mika, "modes.jsonl").iter().all(|m| m["mode"] == BYPASS), "and nothing was lowered");
}

/// What the teller's turn on its sibling's answer heard, in [`cut_in_a_held_turn`].
const CUT: &str = "answered your message (\"AWAIT:cut\")";

/// With the row at `level`, one of Mika's threads is in the middle of a turn on another thread's answer, held by the
/// row (`AWAIT:cut`): Mika's id.
async fn cut_in_a_held_turn(host: &Host, level: &str) -> String {
    let mika = bot(host, "Mika").await;
    set(host, level).await;
    host.reply(&mika, "ADD Asker|HOLD:asker").await;
    let asker = task(host, &mika, "Asker", "working", |_| true).await;
    host.reply(&mika, "ADD Target|HOLD:target").await;
    let target = task(host, &mika, "Target", "working", |t| t["thread"].is_string()).await;
    let tell = json!({"botId": asker["thread"], "name": "send_message",
        "arguments": {"to": format!("thread:{}", target["id"].as_str().expect("target task id")), "text": "AWAIT:cut"}});
    host.call("chatCall", tell).await;
    release(host, &mika, "asker");
    wait("the held turn", async || {
        let heard = host.log(&mika, "prompts.jsonl");
        heard.iter().any(|p| p["text"].as_str().is_some_and(|t| t.contains(CUT))).then_some(())
    })
    .await;
    mika
}

/// The cut-off turn of [`cut_in_a_held_turn`] ends: the modes it was put in since the `before` first ones.
async fn finish_cut_turn(host: &Host, mika: &str, before: usize) -> Vec<String> {
    release(host, mika, "cut");
    release(host, mika, "target");
    task(host, mika, "Asker", "done", |_| true).await;
    modes(host, mika, CUT)[before..].to_vec()
}

/// A host restart or crash in the middle of a held turn: it goes on held, resumed or taken over in its shim, and the
/// row itself is still set.
#[tokio::test]
async fn a_held_turn_goes_on_held_after_a_host_restart_or_crash() {
    // Windows has no shim (docs/architecture/agent-shim.md): its agent always ends with the host.
    let cases: &[(&str, bool)] =
        if cfg!(windows) { &[("off", false)] } else { &[("off", false), ("on", false), ("on", true)] };
    for &(shims, crash) in cases {
        let mut host = Host::start_with(&[("CODYNC_AGENT_SHIMS", OsStr::new(shims))]).await;
        let mika = cut_in_a_held_turn(&host, "ask").await;
        let before = modes(&host, &mika, CUT);
        assert_eq!(before.last().unwrap(), "default");
        if crash {
            host.crash();
        }
        host.restart(|_| {}).await;
        let after = finish_cut_turn(&host, &mika, before.len()).await;
        assert!(!after.iter().any(|m| m == BYPASS), "shims {shims}, crash {crash}: never freer than it was: {after:?}");
        let view = host.call("networkStatus", json!({})).await;
        assert_eq!(view["accessRules"].as_array().unwrap().last().unwrap()["access"], "ask", "kept");
    }
}

/// The user lowers the row while a turn on such a message runs at Allow, then the host restarts or crashes: the turn goes on under the
/// row as it is now, also where its agent worked on in its shim.
#[tokio::test]
async fn a_turn_goes_on_under_the_row_as_it_is_after_a_host_restart_or_crash() {
    // Windows has no shim (docs/architecture/agent-shim.md): its agent always ends with the host.
    let cases: &[(&str, bool)] =
        if cfg!(windows) { &[("off", false)] } else { &[("off", false), ("on", false), ("on", true)] };
    for &(shims, crash) in cases {
        let mut host = Host::start_with(&[("CODYNC_AGENT_SHIMS", OsStr::new(shims))]).await;
        let mika = cut_in_a_held_turn(&host, "allow").await;
        let before = modes(&host, &mika, CUT);
        assert_eq!(before.last().unwrap(), BYPASS);
        set(&host, "ask").await;
        if crash {
            host.crash();
        }
        // Two hours in: a turn its agent still worked on goes on however old it is.
        host.restart(|home| {
            if shims == "on" {
                let db = rusqlite::Connection::open(home.join("codync.db")).unwrap();
                let hours_ago = chrono::Utc::now().timestamp_millis() - 2 * 60 * 60 * 1000;
                let aged = "UPDATE durable SET value = json_set(value, '$.started', ?1)
                    WHERE kind = 'turn' AND (json_extract(value, '$.own_row') OR json_extract(value, '$.hold') IS NOT NULL)";
                assert_eq!(db.execute(aged, [hours_ago]).unwrap(), 1);
            }
        })
        .await;
        let after = finish_cut_turn(&host, &mika, before.len()).await;
        assert_eq!(after.first().map(String::as_str), Some("default"), "shims {shims}, crash {crash}: {after:?}");
    }
}

/// The turn of a conversation's side that its agent runs in a shim, `why` it has it (`question`, `answers`).
#[cfg(unix)]
fn side_row(host: &Host, why: &str) -> Option<Value> {
    use rusqlite::OptionalExtension;
    let db = rusqlite::Connection::open(host.home.join("codync.db")).expect("open the test host database");
    let sql = "SELECT json_extract(value, '$.side') FROM durable WHERE kind='actor'
               AND json_extract(value, '$.side.why') = ?1";
    let side: String = db.query_row(sql, [why], |r| r.get(0)).optional().expect("read the side row")?;
    Some(serde_json::from_str(&side).expect("a side row is JSON"))
}

#[cfg(unix)]
async fn held_request() -> (Host, String, String, Value) {
    let host = Host::start_with(&[("CODYNC_AGENT_SHIMS", OsStr::new("on"))]).await;
    let (a, b) = (bot(&host, "Mika").await, bot(&host, "Bo").await);
    set(&host, "ask").await;
    host.reply(&a, &format!("MESSAGE {b}|HOLD:question AWAIT:sideanswer")).await;
    let side = wait("the request in its shim", async || side_row(&host, "question")).await;
    assert_eq!(side["row"], "ask");
    (host, a, b, side)
}

#[cfg(unix)]
#[tokio::test]
async fn a_crash_on_each_side_of_a_message_prompts_each_side_once() {
    let (mut host, a, b, side) = held_request().await;
    host.crash();
    host.restart(|_| {}).await;
    release(&host, &b, "question");
    let answer = wait("the reply in its shim", async || side_row(&host, "answers")).await;
    assert_eq!(answer["page"], side["page"]);
    assert_eq!(answer["row"], "ask");
    host.crash();
    host.restart(|_| {}).await;
    release(&host, &a, "sideanswer");
    wait("the sender finished reading the reply", async || {
        let history = host.call("history", json!({"botId": side["page"]})).await;
        history["entries"]
            .as_array()?
            .iter()
            .any(|e| e["data"]["text"].as_str().is_some_and(|s| s.contains("Heard bot:")))
            .then_some(())
    })
    .await;
    for (bot, tag) in [(&a, "<bot_reply"), (&b, "<bot_request")] {
        let prompts = host.log(bot, "prompts.jsonl");
        assert_eq!(prompts.iter().filter(|p| p["text"].as_str().unwrap().contains(tag)).count(), 1);
    }
}

/// A bot's chat asks another at Ask, and its side only reads the answer: the chat gets it once, as it came and framed at
/// its level. So too when the host stops or crashes while the side reads: the turn goes on in its shim, or in its
/// session once the host is back.
#[cfg(unix)]
#[tokio::test]
async fn at_ask_a_chat_gets_once_the_answer_its_side_only_read() {
    for (shims, down) in [("on", None), ("on", Some("stop")), ("on", Some("crash")), ("off", Some("stop"))] {
        let mut host = Host::start_with(&[("CODYNC_AGENT_SHIMS", OsStr::new(shims))]).await;
        let (mika, bo) = (bot(&host, "Mika").await, bot(&host, "Bo").await);
        set(&host, "ask").await;
        host.reply(&mika, &format!("MESSAGE {bo}|AWAIT:sideanswer")).await;
        wait("its side to read the answer", async || heard(&host, &mika, "<bot_reply").pop()).await;
        let kept = if shims == "on" {
            Some(wait("the turn in its shim", async || side_row(&host, "answers")).await)
        } else {
            None
        };
        if down == Some("crash") {
            host.crash();
        }
        if down.is_some() {
            host.restart(|_| {}).await;
        }
        release(&host, &mika, "sideanswer");
        if let Some(turn) = kept {
            wait("its side to finish", async || {
                let history = host.call("history", json!({"botId": turn["page"]})).await;
                let finished = |e: &Value| e["data"]["text"] == "Heard bot: sideanswer";
                history["entries"].as_array()?.iter().any(finished).then_some(())
            })
            .await;
        }
        wait("the answer", async || heard(&host, &mika, "<record with").pop()).await;
        // A second one would be a turn of the chat before this one's.
        host.reply(&mika, "hello").await;
        let answers = heard(&host, &mika, "<record with");
        assert_eq!(answers.len(), 1, "shims {shims}, {down:?}: {answers:?}");
        for words in ["level=\"ask\"", "Bo replied to your send_message request", "Request done:"] {
            assert!(answers[0].contains(words), "shims {shims}, {down:?}: {}", answers[0]);
        }
    }
}

/// The user changes the row while a turn it holds runs, then the host crashes: its agent, still in the mode the old row
/// gave it, isn't taken over. The turn goes on once in an agent of its own, under the row as it is.
#[cfg(unix)]
#[tokio::test]
async fn a_freer_rule_never_adopts_the_held_request() {
    let (mut host, _, b, side) = held_request().await;
    set(&host, "allow").await;
    host.crash();
    host.restart(|_| {}).await;
    wait("the request is answered", async || {
        let history = host.call("history", json!({"botId": side["page"]})).await;
        history["entries"]
            .as_array()?
            .iter()
            .any(|e| e["data"]["request"]["to"][0]["state"] == "answered")
            .then_some(())
    })
    .await;
    let prompts = host.log(&b, "prompts.jsonl");
    let [asked, goes_on] = prompts.as_slice() else { panic!("asked once, then told of the restart: {prompts:?}") };
    assert!(goes_on["text"].as_str().is_some_and(|t| t.contains("Codync restarted")), "{goes_on}");
    assert_eq!(asked["session"], goes_on["session"]);
    assert_ne!(asked["pid"], goes_on["pid"], "not the agent that was held");
}

#[cfg(unix)]
#[tokio::test]
async fn stop_after_takeover_still_reaches_the_side_and_survives_another_crash() {
    let (mut host, _, b, side) = held_request().await;
    host.crash();
    host.restart(|_| {}).await;
    host.call("stop", json!({"botId": side["page"]})).await;
    wait("stop removed the actor row", async || side_row(&host, "question").is_none().then_some(())).await;
    host.crash();
    host.restart(|_| {}).await;
    release(&host, &b, "question");
    let history = host.call("history", json!({"botId": side["page"]})).await;
    assert!(history["entries"].as_array().unwrap().iter().any(|e| e["data"]["request"]["to"][0]["state"] == "stopped"));
    assert_eq!(host.log(&b, "prompts.jsonl").len(), 1);
}
