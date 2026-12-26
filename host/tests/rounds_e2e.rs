//! Rounds on pages of two sides (docs/features/conversations.md#rounds), on a real host with scripted agents: questions
//! asked for one another, an answer that takes longer work, what a side leaves running in the background, the user's
//! Stop, and a host that dies in the middle of any of it.

#[path = "rounds_e2e/groups.rs"]
mod groups;

use common::host::Host;
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::time::Duration;

const FLOW: Duration = Duration::from_mins(1);

/// A bot on the scripted agent (`tests/fixtures/team_agent.py` with `flags`), which does what `rules` say of its prompts.
async fn bot(host: &Host, name: &str, flags: &str) -> String {
    host.fixture_bot(name, "team_agent.py", flags).await
}

/// What `bot`'s agent does on the prompts that hold given words (`script.json`).
fn script(host: &Host, bot: &str, rules: &Value) {
    std::fs::write(host.workspace(bot).join("script.json"), rules.to_string()).expect("write the script");
}

/// Lets the turns of `bot`'s agent that hold go on.
fn release(host: &Host, bot: &str) {
    std::fs::write(host.workspace(bot).join("release"), "").expect("write the test file");
}

/// The call that asks `to` something.
fn asks(to: &str, text: &str) -> Value {
    json!(["chat", "send_message", {"to": format!("bot:{to}"), "text": text}])
}

async fn say(host: &Host, chat: &str, text: &str) {
    host.call("send", json!({"botId": chat, "text": text})).await;
}

/// The final words said in `chat`, oldest first, without Codync's own lines about work handed out there.
async fn finals(host: &Host, chat: &str) -> Vec<String> {
    let history = host.call("history", json!({"botId": chat})).await;
    let entries = history["entries"].as_array().expect("entries is a list");
    let words = |e: &&Value| e["kind"] == "agent" && e["data"]["final"] == true && e["data"]["groupTask"].is_null();
    let said = entries.iter().filter(words);
    said.map(|e| e["data"]["text"].as_str().expect("text is a string").to_owned()).collect()
}

/// Waits until `text` was said in `chat`.
async fn hears(host: &Host, chat: &str, text: &str) {
    let mut said: Vec<String> = Vec::new();
    let heard = tokio::time::timeout(FLOW, async {
        while !said.iter().any(|s| s == text) {
            tokio::time::sleep(Duration::from_millis(50)).await;
            said = finals(host, chat).await;
        }
    });
    assert!(heard.await.is_ok(), "{text:?} was never said: {:?}", finals(host, chat).await);
}

/// The page of bots `a` and `b`, once it is there.
async fn page(host: &Host, a: &str, b: &str) -> String {
    let mut found = None;
    common::eventually("the two have a page", FLOW, async || {
        let bots = host.snapshot().await["bots"].as_array().cloned().unwrap_or_default();
        let theirs = bots.iter().find(|row| {
            let members = row["members"].as_array().cloned().unwrap_or_default();
            row["conversation"].is_object() && members.len() == 2 && [a, b].iter().all(|m| members.contains(&json!(m)))
        });
        found = theirs.map(|row| row["id"].as_str().expect("id is a string").to_owned());
        found.is_some()
    })
    .await;
    found.expect("eventually returned only once it was found")
}

/// The prompts `bot`'s agent took, in its chat and every fork and thread of it.
fn prompts(host: &Host, bot: &str) -> Vec<String> {
    host.log(bot, "prompts.jsonl").iter().map(|p| p.as_str().expect("a prompt").to_owned()).collect()
}

/// The rows `sql` picks from the host's database, each one JSON column.
fn rows(host: &Host, sql: &str) -> Vec<Value> {
    let db = rusqlite::Connection::open(host.home.join("codync.db")).expect("open the test host's database");
    let mut query = db.prepare(sql).expect("a query");
    let texts = query.query_map([], |row| row.get::<_, String>(0)).expect("rows");
    texts.map(|text| serde_json::from_str(&text.expect("text")).expect("a row is JSON")).collect()
}

/// The question that asks `text`.
fn question(host: &Host, text: &str) -> Value {
    let sql = "SELECT json_object('question', json(q.data), 'text', json_extract(e.data, '$.text'))
                 FROM questions q JOIN entries e ON e.id = json_extract(q.data, '$.entry')";
    let asked = rows(host, sql).into_iter().find(|row| row["text"] == text);
    asked.unwrap_or_else(|| panic!("nobody asked {text:?}"))["question"].clone()
}

fn open_rounds(host: &Host) -> Vec<Value> {
    rows(host, "SELECT data FROM rounds WHERE state = 'open'")
}

/// Every round is over and every question ended and heard.
async fn all_settled(host: &Host) {
    let left = || (open_rounds(host), rows(host, "SELECT data FROM questions WHERE open = 1"));
    let settled = tokio::time::timeout(FLOW, async {
        while left() != (vec![], vec![]) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
    assert!(settled.await.is_ok(), "somebody still waits: {:#?}", left());
}

/// Ada asks Bo, who asks Cy for it, who asks Ada for that, who asks Bo again: that question joins the round Bo's own
/// answer is still open in. Each waits for the next one's answer and no page waits on a turn, so all four are answered.
#[tokio::test]
async fn questions_that_come_round_in_a_circle_resolve() {
    let host = Host::start().await;
    let (a, b, c) = (bot(&host, "Ada", "").await, bot(&host, "Bo", "").await, bot(&host, "Cy", "").await);
    script(&host, &b, &json!([{"when": "START", "calls": [asks(&c, "MIDDLE")], "say": "asked Cy"}]));
    script(&host, &c, &json!([{"when": "MIDDLE", "calls": [asks(&a, "LAST")], "say": "asked Ada"}]));
    script(&host, &a, &json!([{"when": ["LAST", "<group_chat"], "calls": [asks(&b, "AGAIN")], "say": "asked Bo"}]));
    say(&host, &a, &format!("DELEGATE {b} START")).await;
    hears(&host, &a, "Relayed: Relayed: Relayed: Relayed: reply: AGAIN").await;
    all_settled(&host).await;
    // Each page has its question, that its side asked on, and the answer once the next page's was back.
    let (ab, bc, ca) = (page(&host, &a, &b).await, page(&host, &b, &c).await, page(&host, &c, &a).await);
    let answer = "Relayed: Relayed: Relayed: reply: AGAIN";
    assert_eq!(finals(&host, &ab).await, ["START", "asked Cy", "AGAIN", "reply: AGAIN", answer]);
    assert_eq!(finals(&host, &bc).await, ["MIDDLE", "asked Ada", "Relayed: Relayed: reply: AGAIN"]);
    assert_eq!(finals(&host, &ca).await, ["LAST", "asked Bo", "Relayed: reply: AGAIN"]);
    let told = ["Message queued", "Relayed: Relayed: Relayed: Relayed: reply: AGAIN"];
    assert_eq!(finals(&host, &a).await, told, "told once");
    for page in [ab, bc, ca] {
        let rounds = rows(&host, &format!("SELECT data FROM rounds WHERE page = '{page}'"));
        assert_eq!(rounds.len(), 1, "one round held all of it");
    }
}

/// An answer that takes longer work comes once, when the work is done: meanwhile whoever asked from a page hears once
/// that it is under way, a chat hears nothing, and no round waits for it.
#[tokio::test]
async fn an_answer_that_takes_longer_work_comes_once_it_is_done() {
    let host = Host::start().await;
    let (lead, a) = (bot(&host, "Lead", "").await, bot(&host, "Ada", "").await);
    let b = bot(&host, "Bo", "").await;
    script(
        &host,
        &a,
        &json!([
            {"when": "BIG question", "calls": [asks(&b, "DIG for gold")], "say": "asked Bo"},
            {"when": "Bo is still at work on", "say": "Bo is on it"},
            {"when": "Dug three nuggets", "say": "Gold: three nuggets"},
        ]),
    );
    script(
        &host,
        &b,
        &json!([
            {"when": "DIG for gold", "calls": [["chat", "add_task", {"title": "Dig", "brief": "with a spade"}]],
             "say": "On it"},
            {"when": "<task_brief", "hold": true, "say": "three nuggets"},
            {"when": ["three nuggets", "<group_chat"], "say": "Dug three nuggets"},
        ]),
    );
    say(&host, &lead, &format!("DELEGATE {a} BIG question")).await;
    let (leads, digs) = (page(&host, &lead, &a).await, page(&host, &a, &b).await);
    hears(&host, &leads, "Bo is on it").await;
    common::eventually("no round waits for work", FLOW, async || open_rounds(&host).is_empty()).await;
    for asked in ["BIG question", "DIG for gold"] {
        let question = question(&host, asked);
        assert_eq!(question["state"], "waiting", "{question}");
        assert!(question["underWay"].is_object(), "{question}");
    }
    assert_eq!(finals(&host, &lead).await, ["Message queued"], "the user's chat hears the answer alone");

    release(&host, &b);
    hears(&host, &lead, "Relayed: Gold: three nuggets").await;
    all_settled(&host).await;
    assert_eq!(finals(&host, &digs).await, ["DIG for gold", "On it", "Dug three nuggets"]);
    assert_eq!(finals(&host, &leads).await, ["BIG question", "asked Bo", "Bo is on it", "Gold: three nuggets"]);
    let told = prompts(&host, &a).iter().filter(|p| p.contains("Bo is still at work on")).count();
    assert_eq!(told, 1, "said once");
}

/// What a side's agent leaves running in the background is part of its answer: its question waits while that runs, and
/// what the agent says as it ends, by itself or asked, is the answer.
#[tokio::test]
async fn what_a_side_runs_in_the_background_is_part_of_its_answer() {
    let host = Host::start().await;
    let ada = host.fixture_bot("Ada", "work_agent.py", "").await;
    let mika = host.fixture_bot("Mika", "work_agent.py", "tasks").await;
    // `STOP`: the command is stopped, and the agent begins no turn about it by itself.
    let asked = [("SHELL:tests", "Report Request: the tests passed"), ("SHELL:lint STOP", "Asked: it was stopped")];
    for (nth, (request, answer)) in asked.into_iter().enumerate() {
        host.reply(&ada, &format!("MESSAGE {mika}|{request}")).await;
        let talk = page(&host, &ada, &mika).await;
        let turns = async || finals(&host, &talk).await.iter().filter(|s| *s == "Request done: the tests run").count();
        common::eventually("its turn ends, and the command runs on", FLOW, async || turns().await > nth).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(question(&host, request)["state"], "waiting", "it isn't answered while that runs");
        assert_eq!(open_rounds(&host).len(), 1, "and the talk isn't over");
        let name = request.split([':', ' ']).nth(1).expect("the command's name");
        std::fs::write(host.workspace(&mika).join(format!("release-{name}")), "").expect("write the test file");
        hears(&host, &talk, answer).await;
        let replies = || -> Vec<String> {
            let taken = host.log(&ada, "prompts.jsonl");
            let replies = taken.iter().filter_map(|p| p["text"].as_str()).filter(|t| t.contains("<bot_reply"));
            replies.map(str::to_owned).collect()
        };
        common::eventually("whoever asked has the answer", FLOW, async || replies().len() > nth).await;
        all_settled(&host).await;
        let replies = replies();
        assert_eq!(replies.len(), nth + 1, "one answer each");
        assert!(replies[nth].contains(answer), "{}", replies[nth]);
        // The next round's fork says it again.
        std::fs::remove_file(host.workspace(&mika).join(format!("release-{name}"))).expect("remove the test file");
    }
}

/// What is asked while a round is open joins it, in the same forks; the next round starts from new ones, which read what
/// the last came to.
#[tokio::test]
async fn questions_join_the_open_round_and_the_next_one_starts_from_new_forks() {
    let host = Host::start().await;
    let (lead, b) = (bot(&host, "Lead", "").await, bot(&host, "Bo", "--fork").await);
    host.reply(&b, "what we talked about").await;
    let forks = || host.log(&b, "sessions.jsonl").iter().filter(|r| r["method"] == "session/fork").count();
    say(&host, &lead, &format!("DELEGATE {b} BLOCK first")).await;
    common::eventually("Bo is at it", FLOW, async || prompts(&host, &b).iter().any(|p| p.contains("BLOCK first")))
        .await;
    say(&host, &lead, &format!("DELEGATE {b} second")).await;
    let talk = page(&host, &lead, &b).await;
    hears(&host, &talk, "second").await;
    release(&host, &b);
    hears(&host, &talk, "reply: second").await;
    all_settled(&host).await;
    assert_eq!(forks(), 1, "one round, one fork");
    let joined = prompts(&host, &b).into_iter().find(|p| p.contains("second")).expect("the second question's turn");
    assert!(!joined.contains("Taking part:"), "its fork knows where it is: {joined}");

    say(&host, &lead, &format!("DELEGATE {b} third")).await;
    hears(&host, &talk, "reply: third").await;
    all_settled(&host).await;
    assert_eq!(forks(), 2, "the next round starts from a new fork");
    let opening = prompts(&host, &b).into_iter().find(|p| p.contains("third")).expect("the third question's turn");
    for words in ["Taking part:", "<record round=\"1\"", "Lead asked Bo: \"BLOCK first\" (answered)", "reply: second"] {
        assert!(opening.contains(words), "{words}: {opening}");
    }
    let rounds = rows(&host, "SELECT data FROM rounds ORDER BY n");
    assert_eq!(rounds.iter().map(|r| r["state"].clone()).collect::<Vec<_>>(), ["settled", "settled"]);
}

/// Stop on a page ends what waits there, and whoever asked hears so. The work it handed out goes on: its report opens a
/// round, and reaches the bot whose work it is.
#[tokio::test]
async fn stop_ends_a_round_and_the_work_it_handed_out_goes_on() {
    let host = Host::start().await;
    let (lead, b) = (bot(&host, "Lead", "").await, bot(&host, "Bo", "").await);
    script(
        &host,
        &b,
        &json!([
            {"when": "DIG for gold", "calls": [["chat", "add_task", {"title": "Dig", "brief": "with a spade"}]],
             "say": "On it"},
            {"when": "<task_brief", "hold": true, "say": "three nuggets"},
        ]),
    );
    say(&host, &lead, &format!("DELEGATE {b} DIG for gold")).await;
    let talk = page(&host, &lead, &b).await;
    hears(&host, &talk, "On it").await;
    common::eventually("the work is under way", FLOW, async || prompts(&host, &b).len() == 2).await;
    host.call("stop", json!({"botId": talk})).await;
    hears(&host, &lead, "Relayed: failed").await;
    let stopped = question(&host, "DIG for gold");
    assert_eq!((&stopped["state"], &stopped["reason"]), (&json!("failed"), &json!("stopped")), "{stopped}");

    release(&host, &b);
    hears(&host, &b, "Relayed: three nuggets").await;
    let concluded = prompts(&host, &b).into_iter().find(|p| common::wakes(p)).expect("its report came home");
    assert!(concluded.contains("three nuggets"), "{concluded}");
    all_settled(&host).await;
    assert_eq!(finals(&host, &lead).await, ["Message queued", "Relayed: failed"], "nobody asks for it any more");
}

/// A coding agent's session here, `t1` of Codex's, calls `tool` as its own MCP server does.
async fn session(host: &Host, tool: &str, arguments: Value) -> Value {
    let agent = json!({"kind": "codex", "session": "t1", "process": "1-e2e", "cwd": "/work/api"});
    host.call("agentCall", json!({"agent": agent, "name": tool, "arguments": arguments})).await
}

/// The session reads that somebody asks it `text`, and answers `answer`.
async fn session_answers(host: &Host, text: &str, answer: &str) {
    let inbox = session(host, "check_inbox", json!({"waitSecs": 20})).await;
    session(host, "ack_inbox", json!({"cursor": inbox["cursor"]})).await;
    let letters = inbox["letters"].as_str().expect("letters is a string");
    assert!(letters.contains(text) && inbox["count"] == 1, "{inbox}");
    let attr = |name: &str| letters.split(&format!(" {name}=\"")).nth(1).and_then(|rest| rest.split('"').next());
    let (from, id) = (attr("from").expect("who asks"), attr("id").expect("the letter's id"));
    session(host, "send_message", json!({"to": format!("bot:{from}"), "text": answer, "replyTo": id})).await;
}

/// A session's answer leaves something open. Nothing can hold that agent to a level and its words hold Ada's fork, but
/// they are its own: the fork asks it on, and Ada's chat hears both answers at once.
#[tokio::test]
async fn a_fork_asks_a_session_on_about_its_answer_and_the_chat_that_asked_hears_once() {
    let host = Host::start().await;
    let ada = host.able_bot("Ada").await;
    let codex = session(&host, "whoami", json!({})).await["address"].as_str().expect("an address").to_owned();
    let asks_on = json!({"when": "One is missing.", "calls": [asks(&codex, "Which one?")], "say": "I asked which."});
    script(&host, &ada, &json!([asks_on]));
    say(&host, &ada, &format!("DELEGATE {codex} Is it fixed?")).await;
    session_answers(&host, "Is it fixed?", "One is missing.").await;
    session_answers(&host, "Which one?", "The first.").await;
    common::eventually("her chat hears", FLOW, async || prompts(&host, &ada).iter().any(|p| common::wakes(p))).await;
    all_settled(&host).await;
    let heard: Vec<String> = prompts(&host, &ada).into_iter().filter(|p| common::wakes(p)).collect();
    assert_eq!(heard.len(), 1, "{heard:#?}");
    assert!(heard[0].contains("One is missing.") && heard[0].contains("The first."), "{heard:#?}");
}

/// What a fork hands on is all its chat hears of a talk, never the other side's own words: with its next turn, whatever
/// that is for, and once, also when the host died before it.
#[tokio::test]
async fn a_chat_reads_what_its_fork_handed_on_once_and_never_the_answer_itself() {
    let mut host = Host::start().await;
    let (lead, b) = (bot(&host, "Lead", "").await, bot(&host, "Bo", "").await);
    script(&host, &b, &json!([{"when": "how many?", "say": "raw count 42"}]));
    let hand_on = json!(["chat", "report_conclusion", {"text": "Enough of them.", "topic": "Stock"}]);
    script(&host, &lead, &json!([{"when": "raw count 42", "calls": [hand_on]}]));
    say(&host, &lead, &format!("DELEGATE {b} how many?")).await;
    let waits = format!("SELECT data FROM records WHERE home = '{lead}' AND unread = 1");
    common::eventually("it waits for a turn", FLOW, async || rows(&host, &waits).len() == 1).await;
    all_settled(&host).await;

    host.crash();
    host.restart(|_| {}).await;
    say(&host, &lead, "hello").await;
    hears(&host, &lead, "reply: hello").await;
    say(&host, &lead, "and again").await;
    hears(&host, &lead, "reply: and again").await;
    assert_eq!(rows(&host, &waits), [] as [Value; 0]);
    let chat: Vec<String> = prompts(&host, &lead).into_iter().filter(|p| !p.contains("<group_chat")).collect();
    assert!(!chat.iter().any(|p| common::wakes(p)), "nothing had to be read at once: {chat:#?}");
    let read: Vec<&String> = chat.iter().filter(|p| p.contains("Enough of them.")).collect();
    assert!(read.len() == 1 && read[0].contains("hello"), "{chat:#?}");
    assert!(!chat.iter().any(|p| p.contains("raw count 42")), "{chat:#?}");
    let shown = host.call("history", json!({"botId": lead})).await.to_string();
    assert!(!shown.contains("raw count 42") && !shown.contains("Enough of them."), "{shown}");
}

/// What [`every_question_is_answered_after`] waits for: `chat` says `answer`.
struct Awaits {
    chat: String,
    answer: &'static str,
    /// The bots whose turns hold until released.
    holding: Vec<String>,
}

/// Brings five talks on `host` to a step each a host can die in: one side mid-turn with a question behind it, an answer
/// its asker is too busy to read, an answer being read, work under way, and a conclusion its home is too busy to read.
async fn at_every_step(host: &Host) -> Vec<Awaits> {
    let resumed = |say: &str| json!({"when": "Codync restarted", "say": say});
    let mut awaits = Vec::new();

    let (lead, b) = (bot(host, "Lead 1", "").await, bot(host, "Bo 1", "").await);
    script(host, &b, &json!([{"when": "first", "hold": true, "say": "one"}, resumed("one")]));
    for text in ["first", "then this"] {
        say(host, &lead, &format!("DELEGATE {b} {text}")).await;
    }
    hears(host, &page(host, &lead, &b).await, "then this").await;
    common::eventually("Bo 1 is at it", FLOW, async || prompts(host, &b).len() == 1).await;
    awaits.push(Awaits { chat: lead, answer: "Relayed: one\n\nreply: then this", holding: vec![b] });

    let (lead, b) = (bot(host, "Lead 2", "").await, bot(host, "Bo 2", "").await);
    let asking = json!({"when": "ask and go on", "calls": [asks(&b, "quick one")], "hold": true, "say": "went on"});
    script(host, &lead, &json!([asking, resumed("went on")]));
    say(host, &lead, "ask and go on").await;
    hears(host, &page(host, &lead, &b).await, "reply: quick one").await;
    common::eventually("it waits", FLOW, async || question(host, "quick one")["state"] == "answered").await;
    awaits.push(Awaits { chat: lead.clone(), answer: "Relayed: reply: quick one", holding: vec![lead] });

    let (lead, a) = (bot(host, "Lead 3", "").await, bot(host, "Ada 3", "").await);
    let c = bot(host, "Cy 3", "").await;
    let asking = json!({"when": "ask Cy", "calls": [asks(&c, "is it so?")], "say": "asked Cy"});
    let reading = json!({"when": "Cy 3 replied to your", "hold": true, "say": "Cy says so"});
    script(host, &a, &json!([asking, reading, resumed("Cy says so")]));
    say(host, &lead, &format!("DELEGATE {a} ask Cy")).await;
    common::eventually("Ada 3 reads it", FLOW, async || prompts(host, &a).len() == 2).await;
    awaits.push(Awaits { chat: lead, answer: "Relayed: Cy says so", holding: vec![a] });

    let (lead, b) = (bot(host, "Lead 4", "").await, bot(host, "Bo 4", "").await);
    let adding = json!(["chat", "add_task", {"title": "Dig", "brief": "with a spade"}]);
    script(
        host,
        &b,
        &json!([
            {"when": "DIG for gold", "calls": [adding], "say": "On it"},
            {"when": "<task_brief", "hold": true, "say": "three nuggets"},
            resumed("three nuggets"),
            {"when": ["three nuggets", "<group_chat"], "say": "Dug three nuggets"},
        ]),
    );
    say(host, &lead, &format!("DELEGATE {b} DIG for gold")).await;
    common::eventually("Bo 4's thread digs", FLOW, async || prompts(host, &b).len() == 2).await;
    awaits.push(Awaits { chat: lead, answer: "Relayed: Dug three nuggets", holding: vec![b] });

    let (lead, b) = (bot(host, "Lead 5", "").await, bot(host, "Bo 5", "--report").await);
    script(host, &b, &json!([{"when": "busy here", "hold": true, "say": "was busy"}, resumed("was busy")]));
    say(host, &b, "busy here").await;
    common::eventually("Bo 5 is busy", FLOW, async || prompts(host, &b).len() == 1).await;
    say(host, &lead, &format!("DELEGATE {b} REPORT")).await;
    hears(host, &lead, "Relayed: Answer for the requesting bot").await;
    let waits = format!("SELECT data FROM records WHERE home = '{b}' AND unread = 1");
    common::eventually("its conclusion waits", FLOW, async || rows(host, &waits).len() == 1).await;
    awaits.push(Awaits { chat: b.clone(), answer: "Noted", holding: vec![b] });
    awaits
}

/// The host stops or crashes with talks in every step: a turn goes on (taken over with its agent, or resumed once), what
/// hadn't begun is asked again, an answer or conclusion nobody read is brought again, and each is heard once.
async fn every_question_is_answered_after(shims: &str, crash: bool) {
    let mut host = Host::start_with(&[("CODYNC_AGENT_SHIMS", OsStr::new(shims))]).await;
    let awaits = at_every_step(&host).await;
    if crash {
        host.crash();
    }
    host.restart(|_| {}).await;
    for bot in awaits.iter().flat_map(|a| &a.holding) {
        release(&host, bot);
    }
    // The turn that goes on after a restart may bring it along with its own words.
    let heard = async |awaited: &Awaits| {
        finals(&host, &awaited.chat).await.iter().filter(|said| said.contains(awaited.answer)).count()
    };
    for awaited in &awaits {
        common::eventually(awaited.answer, FLOW, async || heard(awaited).await > 0).await;
    }
    all_settled(&host).await;
    for awaited in &awaits {
        assert_eq!(heard(awaited).await, 1, "{:?}", finals(&host, &awaited.chat).await);
    }
    let refused = rows(&host, "SELECT data FROM entries WHERE kind = 'notice' AND data LIKE '%couldn''t answer here%'");
    assert!(refused.is_empty(), "a turn the next host takes up failed nobody: {refused:#?}");
}

#[tokio::test]
async fn a_host_that_stops_with_its_agents_leaves_every_question_answered() {
    every_question_is_answered_after("off", false).await;
}

#[cfg(unix)] // Windows has no shim (docs/architecture/agent-shim.md): its agents always end with the host.
#[tokio::test]
async fn a_host_that_stops_while_its_agents_run_on_leaves_every_question_answered() {
    every_question_is_answered_after("on", false).await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_host_that_crashes_while_its_agents_run_on_leaves_every_question_answered() {
    every_question_is_answered_after("on", true).await;
}
