//! What a fallback chain does once every agent of it is out of usage, and below the agent: a turn every agent rested
//! for waits for the first reset and goes out again then (*Resend when the limit resets*), starting from the top of the
//! chain, and a model whose own weekly limit is used up hands the turn to the next model on the same login.

use common::host::Host;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn agent(name: &str) -> String {
    common::fixture_command("relay_agent.py", name)
}

/// The entries of `bot`'s chat.
async fn entries(host: &Host, bot: &str) -> Vec<Value> {
    host.call("history", json!({"botId": bot})).await["entries"].as_array().expect("history has entries").clone()
}

/// The newest entry of `bot`'s chat that `found` picks, within 30 s.
async fn wait_for(host: &Host, bot: &str, what: &str, found: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let entries = entries(host, bot).await;
        if let Some(e) = entries.iter().rev().find(|e| found(e)) {
            return e.clone();
        }
        assert!(Instant::now() < deadline, "no {what}: {entries:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Waits until `bot`'s turn is over: a host stopped after the reply shows but before that resumes the turn.
async fn idle(host: &Host, bot: &str) {
    common::eventually("the bot is idle", Duration::from_secs(30), async || common::steer::idle(host, bot).await).await;
}

fn resend(state: &str) -> impl Fn(&Value) -> bool + '_ {
    move |e: &Value| e["data"]["resend"]["state"] == state
}

/// The requests of `method` agent `name` got in `bot`'s workspace, oldest first.
fn requests(host: &Host, bot: &str, name: &str, method: &str) -> Vec<Value> {
    host.log(bot, &format!("{name}.jsonl")).into_iter().filter(|r| r["method"] == method).collect()
}

/// The text of every prompt agent `name` got in `bot`'s workspace, oldest first.
fn prompts(host: &Host, bot: &str, name: &str) -> Vec<String> {
    let prompts = requests(host, bot, name, "session/prompt");
    prompts.iter().map(|r| r["params"]["prompt"][0]["text"].as_str().expect("a prompt is text").to_owned()).collect()
}

/// Bot `bot` as the snapshot has it.
async fn bot_of(host: &Host, bot: &str) -> Value {
    let snapshot = host.snapshot().await;
    let bots = snapshot["bots"].as_array().expect("a snapshot lists its bots");
    bots.iter().find(|b| b["id"] == bot).cloned().expect("the bot is in the snapshot")
}

async fn relay_bot(host: &Host, fallbacks: Value) -> String {
    let bot = json!({"name": "Relay", "backend": "custom", "command": agent("primary"), "connectors": [],
        "notify": false, "fallbacks": fallbacks});
    host.call("createBot", bot).await["bot"]["id"].as_str().expect("createBot returns an id").to_owned()
}

/// The rests of the logins `rests` (a `LIKE` pattern of their key) in the data folder `home` end now.
fn rests_end(home: &std::path::Path, rests: &str) {
    let db = rusqlite::Connection::open(home.join("codync.db")).expect("open the host's database");
    let now = chrono::Utc::now().timestamp_millis();
    let ended = "UPDATE kv SET v = json_set(v, '$.until', ?1) WHERE k LIKE ?2";
    db.execute(ended, rusqlite::params![now, rests]).expect("move the rests");
}

/// Stops the host, moves every waiting resend and the rests of the logins `rests` (a `LIKE` pattern of their key) to
/// now, so they come due as it starts again, and starts it. What the turns failed on is no longer kept.
async fn time_passes(host: &mut Host, rests: &str) {
    host.restart(|home| {
        let db = rusqlite::Connection::open(home.join("codync.db")).expect("open the host's database");
        let now = chrono::Utc::now().timestamp_millis();
        db.execute("UPDATE kv SET v = json_set(v, '$.at', ?1) WHERE k LIKE 'fallback.resend.%'", [now])
            .expect("move the resends");
        rests_end(home, rests);
        let tried: i64 = db
            .query_row("SELECT COUNT(*) FROM kv WHERE k LIKE 'fallback.tried.%'", [], |r| r.get(0))
            .expect("count the tried agents");
        assert_eq!(tried, 0, "a turn that ended doesn't keep what it failed on");
    })
    .await;
}

#[tokio::test]
async fn a_turn_its_only_agent_rested_for_goes_out_again_once_the_limit_resets() {
    let mut host = Host::start().await;
    let bot = relay_bot(&host, json!([])).await;
    let folder = host.workspace(&bot);
    std::fs::write(folder.join("primary.limit"), "").unwrap();

    host.call("send", json!({"botId": bot, "text": "Hello", "clientNonce": "n1"})).await;
    let first = wait_for(&host, &bot, "a waiting notice", resend("pending")).await;
    assert!(first["data"]["resend"]["at"].as_i64().is_some_and(|at| at > 0), "{first}");
    assert_eq!(host.call("hello", json!({})).await["autoResend"], true, "on by default");
    // A second message while it waits fails the same way and goes with it: both notices follow the one resend.
    host.call("send", json!({"botId": bot, "text": "And this", "clientNonce": "n2"})).await;
    wait_for(&host, &bot, "a second notice", |e| resend("pending")(e) && e["id"] != first["id"]).await;

    std::fs::remove_file(folder.join("primary.limit")).unwrap();
    time_passes(&mut host, "rest.custom%").await;
    // Both messages go out again, in order.
    let deadline = Instant::now() + Duration::from_secs(30);
    let answered = |all: &[Value]| all.iter().filter(|e| e["data"]["text"] == "primary answered").count();
    while answered(&entries(&host, &bot).await) < 2 {
        assert!(Instant::now() < deadline, "both messages answered");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let all = entries(&host, &bot).await;
    assert_eq!(all.iter().filter(|e| resend("sent")(e)).count(), 2, "{all:?}");
    assert!(!all.iter().any(resend("pending")), "{all:?}");
    let prompts = prompts(&host, &bot, "primary");
    let resent = &prompts[prompts.len() - 2..];
    assert!(
        resent[0].ends_with("Hello\n</user_message>") && resent[1].ends_with("And this\n</user_message>"),
        "{prompts:?}"
    );
}

#[tokio::test]
async fn a_message_rewound_while_it_waits_never_goes_out_again() {
    let mut host = Host::start().await;
    let bot = relay_bot(&host, json!([])).await;
    let folder = host.workspace(&bot);
    std::fs::write(folder.join("primary.limit"), "").unwrap();
    host.call("send", json!({"botId": bot, "text": "Take me back", "clientNonce": "n1"})).await;
    wait_for(&host, &bot, "a waiting notice", resend("pending")).await;
    let message = wait_for(&host, &bot, "the message", |e| e["data"]["text"] == "Take me back").await;
    host.call("rewind", json!({"botId": bot, "entryId": message["id"]})).await;

    std::fs::remove_file(folder.join("primary.limit")).unwrap();
    time_passes(&mut host, "rest.custom%").await;
    host.reply(&bot, "Later").await;
    let prompts = prompts(&host, &bot, "primary");
    assert!(!prompts.iter().skip(1).any(|p| p.ends_with("Take me back\n</user_message>")), "{prompts:?}");
}

#[tokio::test]
async fn a_rewind_to_the_second_waiting_message_resends_only_the_first() {
    let mut host = Host::start().await;
    let bot = relay_bot(&host, json!([])).await;
    let folder = host.workspace(&bot);
    std::fs::write(folder.join("primary.limit"), "").unwrap();
    host.call("send", json!({"botId": bot, "text": "Hello", "clientNonce": "n1"})).await;
    let first = wait_for(&host, &bot, "a waiting notice", resend("pending")).await;
    host.call("send", json!({"botId": bot, "text": "And this", "clientNonce": "n2"})).await;
    wait_for(&host, &bot, "a second notice", |e| resend("pending")(e) && e["id"] != first["id"]).await;
    let message = wait_for(&host, &bot, "the second message", |e| e["data"]["text"] == "And this").await;
    host.call("rewind", json!({"botId": bot, "entryId": message["id"]})).await;
    let before = prompts(&host, &bot, "primary").len();

    std::fs::remove_file(folder.join("primary.limit")).unwrap();
    time_passes(&mut host, "rest.custom%").await;
    host.reply(&bot, "Later").await;
    let prompts = prompts(&host, &bot, "primary");
    let resent = &prompts[before..];
    assert_eq!(resent.iter().filter(|p| p.ends_with("Hello\n</user_message>")).count(), 1, "{prompts:?}");
    assert!(!resent.iter().any(|p| p.ends_with("And this\n</user_message>")), "{prompts:?}");
}

#[tokio::test]
async fn a_resend_starts_from_the_top_of_the_chain_on_the_agent_that_recovered() {
    let mut host = Host::start().await;
    let bot = relay_bot(&host, json!([{"backend": "codex", "command": agent("standin")}])).await;
    let folder = host.workspace(&bot);
    std::fs::write(folder.join("primary.limit"), "").unwrap();
    std::fs::write(folder.join("standin.limit"), "").unwrap();

    host.call("send", json!({"botId": bot, "text": "Fix the build", "clientNonce": "n1"})).await;
    wait_for(&host, &bot, "a waiting notice", resend("pending")).await;

    // Only the fallback recovers: the turn passes the bot's own agent, still resting, and the fallback takes it, though
    // the same message already failed on it.
    std::fs::remove_file(folder.join("standin.limit")).unwrap();
    time_passes(&mut host, "rest.codex%").await;
    wait_for(&host, &bot, "the reply", |e| e["kind"] == "agent" && e["data"]["text"] == "standin answered").await;
    wait_for(&host, &bot, "the sent notice", resend("sent")).await;
    assert_eq!(prompts(&host, &bot, "standin").len(), 2, "the failed try, and the resend");
}

#[tokio::test]
async fn a_fallback_that_needs_a_sign_in_waits_for_the_agent_above_it_not_for_the_user() {
    let mut host = Host::start().await;
    let bot = relay_bot(&host, json!([{"backend": "codex", "command": agent("standin")}])).await;
    let folder = host.workspace(&bot);
    // Online, an API the bot's own agent can't reach reads as an overload: it rests a minute, and the turn moves on.
    std::fs::write(folder.join("primary.unreachable"), "").unwrap();
    std::fs::write(folder.join("standin.signedout"), "").unwrap();

    host.call("send", json!({"botId": bot, "text": "Fix the build", "clientNonce": "n1"})).await;
    let line = wait_for(&host, &bot, "the switch line", |e| e["data"]["agentSwitch"].is_object()).await;
    assert_eq!(line["data"]["agentSwitch"]["reason"], "overloaded", "{line}");
    let waiting = wait_for(&host, &bot, "a waiting notice", resend("pending")).await;
    let card = wait_for(&host, &bot, "the sign-in card", |e| e["data"]["connectionRequest"]["kind"] == "agent").await;
    assert_eq!(card["data"]["connectionRequest"]["entryIds"], json!([]), "the card holds nothing: {card}");
    assert!(waiting["data"]["resend"]["at"].as_i64().is_some(), "{waiting}");

    // The bot's own agent recovers: the turn goes out again from the top of the chain, with no sign-in.
    std::fs::remove_file(folder.join("primary.unreachable")).unwrap();
    time_passes(&mut host, "rest.custom%").await;
    wait_for(&host, &bot, "the reply", |e| e["kind"] == "agent" && e["data"]["text"] == "primary answered").await;
    wait_for(&host, &bot, "the back line", |e| e["data"]["text"] == "Back on Custom command.").await;
    assert!(prompts(&host, &bot, "primary").last().unwrap().ends_with("Fix the build\n</user_message>"));
}

#[tokio::test]
async fn signing_in_to_the_fallback_sends_the_waiting_turn_at_once() {
    let mut host = Host::start().await;
    let bot = relay_bot(&host, json!([{"backend": "codex", "command": agent("standin")}])).await;
    let folder = host.workspace(&bot);
    std::fs::write(folder.join("primary.unreachable"), "").unwrap();
    // Only its text says it's about signing in: the turn stops there and waits for the agent above it.
    std::fs::write(folder.join("standin.authtext"), "").unwrap();
    host.call("send", json!({"botId": bot, "text": "Fix the build", "clientNonce": "n1"})).await;
    let waiting = wait_for(&host, &bot, "a waiting notice", resend("pending")).await;
    let card = wait_for(&host, &bot, "the sign-in card", |e| e["data"]["connectionRequest"]["kind"] == "agent").await;
    assert_eq!(card["data"]["connectionRequest"]["entryIds"], json!([]), "the card holds nothing: {card}");

    // A turn of Codex elsewhere means it's signed in: the waiting turn goes out now, not when the limit ends.
    std::fs::remove_file(folder.join("standin.authtext")).unwrap();
    let solo =
        json!({"name": "Solo", "backend": "codex", "command": agent("helper"), "connectors": [], "notify": false});
    let solo = host.call("createBot", solo).await["bot"]["id"].as_str().unwrap().to_owned();
    host.reply(&solo, "Hello").await;
    wait_for(&host, &bot, "the reply", |e| e["kind"] == "agent" && e["data"]["text"] == "standin answered").await;
    let sent = wait_for(&host, &bot, "the notice sent", |e| e["id"] == waiting["id"] && resend("sent")(e)).await;
    assert_eq!(sent["data"]["resend"]["at"], waiting["data"]["resend"]["at"]);

    // When the limit would have ended, nothing goes out a second time.
    idle(&host, &bot).await;
    let before = (prompts(&host, &bot, "primary").len(), prompts(&host, &bot, "standin").len());
    std::fs::remove_file(folder.join("primary.unreachable")).unwrap();
    time_passes(&mut host, "rest.custom%").await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let after = (prompts(&host, &bot, "primary").len(), prompts(&host, &bot, "standin").len());
    assert_eq!(after, before, "it isn't sent a second time");
}

/// A bot of its own on `backend`, answering through `relay_agent.py` as `name`: a turn of it says that login is signed in.
async fn turn_elsewhere(host: &Host, backend: &str, name: &str) {
    let bot = json!({"name": name, "backend": backend, "command": agent(name), "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("createBot returns an id").to_owned();
    host.reply(&bot, "Hello").await;
    idle(host, &bot).await;
}

#[tokio::test]
async fn finding_an_agent_signed_in_leaves_a_turn_that_waits_for_its_limit_waiting() {
    let mut host = Host::start().await;
    let bot = json!({"name": "Limited", "backend": "codex", "command": agent("primary"), "connectors": [],
        "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("createBot returns an id").to_owned();
    let folder = host.workspace(&bot);
    std::fs::write(folder.join("primary.limit"), "").unwrap();
    host.call("send", json!({"botId": bot, "text": "Hello", "clientNonce": "n1"})).await;
    let waiting = wait_for(&host, &bot, "a waiting notice", resend("pending")).await;
    let still_waits = async |host: &Host, when: &str| {
        let all = entries(host, &bot).await;
        let notices: Vec<&Value> = all.iter().filter(|e| e["data"]["resend"].is_object()).collect();
        assert_eq!(notices.len(), 1, "{when}: {all:?}");
        assert_eq!(notices[0]["data"]["resend"], waiting["data"]["resend"], "{when}");
        assert_eq!(prompts(host, &bot, "primary").len(), 1, "{when}: it went out before its limit reset");
    };

    // Codex was never signed out, only out of usage: learning that it's signed in is no reason to send.
    turn_elsewhere(&host, "codex", "helper").await;
    still_waits(&host, "a turn of Codex elsewhere").await;
    // The next host knows nothing of its sign-in, so it learns it again.
    host.restart(|_| ()).await;
    turn_elsewhere(&host, "codex", "helper").await;
    host.call("refreshBackends", json!({})).await;
    still_waits(&host, "after a restart").await;

    // Its limit resets: it goes out, once.
    std::fs::remove_file(folder.join("primary.limit")).unwrap();
    time_passes(&mut host, "rest.codex%").await;
    wait_for(&host, &bot, "the reply", |e| e["kind"] == "agent" && e["data"]["text"] == "primary answered").await;
    wait_for(&host, &bot, "the sent notice", resend("sent")).await;
    idle(&host, &bot).await;
    assert_eq!(prompts(&host, &bot, "primary").len(), 2, "the failed try, and the resend");
}

#[tokio::test]
async fn a_sign_in_after_a_restart_sends_the_turn_that_needed_it() {
    let mut host = Host::start().await;
    let bot = relay_bot(&host, json!([{"backend": "codex", "command": agent("standin")}])).await;
    let folder = host.workspace(&bot);
    std::fs::write(folder.join("primary.limit"), "").unwrap();
    std::fs::write(folder.join("standin.signedout"), "").unwrap();
    host.call("send", json!({"botId": bot, "text": "Fix the build", "clientNonce": "n1"})).await;
    let waiting = wait_for(&host, &bot, "a waiting notice", resend("pending")).await;
    host.restart(|_| ()).await;
    let notice = wait_for(&host, &bot, "the notice", |e| e["id"] == waiting["id"]).await;
    assert_eq!(notice["data"]["resend"], waiting["data"]["resend"], "a restart alone sends nothing");
    std::fs::remove_file(folder.join("standin.signedout")).unwrap();
    turn_elsewhere(&host, "codex", "helper").await;
    wait_for(&host, &bot, "the reply", |e| e["kind"] == "agent" && e["data"]["text"] == "standin answered").await;
    wait_for(&host, &bot, "the notice sent", |e| e["id"] == waiting["id"] && resend("sent")(e)).await;
}

/// Sends `bot` a message its own agent can't answer, and waits until its fallback `name`, holding every prompt, works
/// on it.
async fn on_a_held_fallback(host: &Host, bot: &str, name: &str) {
    std::fs::write(host.workspace(bot).join(format!("{name}.held")), "").expect("write the flag file");
    host.call("send", json!({"botId": bot, "text": "Fix the build"})).await;
    let works = async || !prompts(host, bot, name).is_empty();
    common::eventually("the fallback works", Duration::from_secs(30), works).await;
}

/// The fallback `name` goes on with the prompt it held.
fn let_go(host: &Host, bot: &str, name: &str) {
    std::fs::remove_file(host.workspace(bot).join(format!("{name}.held"))).expect("the fallback holds its prompt");
}

/// A bot whose own agent, Kimi Code, is signed out (one Codync signs in to, so it gets a card), with a message its
/// fallback `name` works on ([`on_a_held_fallback`]). Once let go, the fallback fails as its flag file `fails` says.
/// `others` are its fallbacks after that one.
async fn signed_out_bot(host: &Host, name: &str, fails: &str, others: &[&str]) -> String {
    let mut fallbacks = vec![json!({"backend": "codex", "command": agent(name)})];
    fallbacks.extend(others.iter().map(|other| json!({"backend": "custom", "command": agent(other)})));
    let bot = json!({"name": name, "backend": "kimi", "command": agent("primary"), "connectors": [],
        "notify": false, "fallbacks": fallbacks});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("createBot returns an id").to_owned();
    let folder = host.workspace(&bot);
    std::fs::write(folder.join("primary.signedout"), "").expect("write the flag file");
    std::fs::write(folder.join(format!("{name}.{fails}")), "").expect("write the flag file");
    on_a_held_fallback(host, &bot, name).await;
    bot
}

/// Kimi Code's sign-in card, once it is `status`.
fn kimis_card(status: &str) -> impl Fn(&Value) -> bool + '_ {
    move |e: &Value| {
        let request = &e["data"]["connectionRequest"];
        request["backend"] == "kimi" && request["status"] == status
    }
}

/// The turn went back to the bot's own agent, told what Codex did, and nothing waits any more.
async fn went_back(host: &Host, bot: &str) {
    wait_for(host, bot, "the reply", |e| e["kind"] == "agent" && e["data"]["text"] == "primary answered").await;
    let all = entries(host, bot).await;
    assert!(!all.iter().any(|e| e["data"]["resend"].is_object()), "nothing waits for a limit: {all:?}");
    let asks = |e: &&Value| e["data"]["connectionRequest"]["entryIds"].as_array().is_some_and(|ids| !ids.is_empty());
    assert_eq!(all.iter().find(asks), None, "nothing waits for a sign-in");
    let told = prompts(host, bot, "primary");
    assert!(told.last().is_some_and(|p| p.contains("Codex") && p.contains("Fix the build")), "{told:?}");
}

/// The turn failed on the bot's own agent, signed out, and its fallback works. The sign-in comes then, when the card
/// holds no message yet: once the fallback fails too, a second card asked to sign in again, and held the message until
/// the user did, or the message waited hours for the fallback's limit.
#[tokio::test]
async fn an_agent_signed_in_while_its_fallback_worked_takes_the_turn_when_that_fails() {
    let host = Host::start().await;
    for (fallback, fails) in [("unsigned", "signedout"), ("limited", "limit")] {
        let bot = signed_out_bot(&host, fallback, fails, &[]).await;

        std::fs::remove_file(host.workspace(&bot).join("primary.signedout")).expect("it was signed out");
        turn_elsewhere(&host, "kimi", &format!("before-{fallback}")).await;
        wait_for(&host, &bot, "the card done", kimis_card("ready")).await;
        let_go(&host, &bot, fallback);

        went_back(&host, &bot).await;
        let of_kimi = |e: &&Value| e["data"]["connectionRequest"]["backend"] == "kimi";
        let cards = entries(&host, &bot).await.iter().filter(of_kimi).count();
        assert_eq!(cards, 1, "{fallback}: it isn't asked to sign in again");
    }
}

/// The sign-in didn't help, and the bot's own agent refuses the turn a second time: its card asks again and holds the
/// message, which the next sign-in sends.
#[tokio::test]
async fn an_agent_that_refuses_a_turn_again_after_the_sign_in_asks_again() {
    let host = Host::start().await;
    let bot = signed_out_bot(&host, "standin", "signedout", &[]).await;
    turn_elsewhere(&host, "kimi", "first").await;
    wait_for(&host, &bot, "the first card done", kimis_card("ready")).await;
    let_go(&host, &bot, "standin");

    let asks = wait_for(&host, &bot, "the second card", kimis_card("pending")).await;
    let over = async || bot_of(&host, &bot).await["status"] != "working";
    common::eventually("the turn is over", Duration::from_secs(30), over).await;
    let holds = asks["data"]["connectionRequest"]["entryIds"].as_array().map(Vec::len);
    assert_eq!((holds, prompts(&host, &bot, "primary").len()), (Some(1), 2), "it has the turn twice, no more: {asks}");

    std::fs::remove_file(host.workspace(&bot).join("primary.signedout")).expect("it was signed out");
    turn_elsewhere(&host, "kimi", "second").await;
    wait_for(&host, &bot, "the reply", |e| e["kind"] == "agent" && e["data"]["text"] == "primary answered").await;
}

/// As above, with an agent left to answer the message: the sign-in is asked for again all the same, as the first card
/// says it's done.
#[tokio::test]
async fn an_agent_that_refuses_a_turn_again_asks_again_though_another_one_answers() {
    let host = Host::start().await;
    let bot = signed_out_bot(&host, "standin", "limit", &["spare"]).await;
    turn_elsewhere(&host, "kimi", "first").await;
    wait_for(&host, &bot, "the first card done", kimis_card("ready")).await;
    let_go(&host, &bot, "standin");

    wait_for(&host, &bot, "the reply", |e| e["kind"] == "agent" && e["data"]["text"] == "spare answered").await;
    let all = entries(&host, &bot).await;
    let cards = all.iter().map(|e| &e["data"]["connectionRequest"]).filter(|card| card["backend"] == "kimi");
    let cards: Vec<(&Value, &Value)> = cards.map(|card| (&card["status"], &card["entryIds"])).collect();
    let (done, asks, none) = (json!("ready"), json!("pending"), json!([]));
    assert_eq!(cards, [(&done, &none), (&asks, &none)], "it asks again, holding no message, as that is answered");
}

#[tokio::test]
async fn an_agent_whose_limit_reset_while_its_fallback_worked_takes_the_turn_when_that_fails() {
    let host = Host::start().await;
    let bot = relay_bot(&host, json!([{"backend": "codex", "command": agent("standin")}])).await;
    let folder = host.workspace(&bot);
    std::fs::write(folder.join("primary.limit"), "").expect("write the flag file");
    std::fs::write(folder.join("standin.limit"), "").expect("write the flag file");
    on_a_held_fallback(&host, &bot, "standin").await;

    std::fs::remove_file(folder.join("primary.limit")).expect("it was out of usage");
    rests_end(&host.home, "rest.custom%");
    let_go(&host, &bot, "standin");
    went_back(&host, &bot).await;
}

#[tokio::test]
async fn auto_resend_off_leaves_the_turn_failed() {
    let host = Host::start().await;
    assert_eq!(host.call("setAutoResend", json!({"enabled": false})).await["enabled"], false);
    assert_eq!(host.call("hello", json!({})).await["autoResend"], false);
    let bot = relay_bot(&host, json!([])).await;
    std::fs::write(host.workspace(&bot).join("primary.limit"), "").unwrap();
    host.call("send", json!({"botId": bot, "text": "Hello", "clientNonce": "n1"})).await;
    let failed = wait_for(&host, &bot, "the failure", |e| e["data"]["style"] == "error").await;
    assert!(failed["data"]["resend"].is_null(), "{failed}");
}

#[tokio::test]
async fn a_models_own_limit_hands_the_turn_to_the_next_model_on_the_same_login() {
    let host = Host::start().await;
    let bot = json!({"name": "Fable", "backend": "claude", "command": agent("primary"), "model": "fable",
        "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().unwrap().to_owned();
    std::fs::write(host.workspace(&bot).join("primary.limit.fable"), "").unwrap();

    host.reply(&bot, "Fix the build").await;
    let line = wait_for(&host, &bot, "the model line", |e| e["data"]["modelFallback"].is_object()).await;
    assert_eq!(line["data"]["agentSwitch"]["label"], "Weekly limit");
    let change = &line["data"]["modelFallback"];
    assert_eq!((change["from"].as_str(), change["to"].as_str()), (Some("Fable"), Some("Opus")), "{line}");
    assert!(line["data"]["text"].as_str().unwrap().starts_with("Fable reached its weekly limit; Opus carries on"));
    wait_for(&host, &bot, "the reply", |e| e["kind"] == "agent" && e["data"]["text"] == "primary answered").await;
    let snapshot = host.snapshot().await;
    let on = snapshot["bots"].as_array().unwrap().iter().find(|b| b["id"] == bot).unwrap();
    let rests = on["resting"].as_array().unwrap();
    assert!(rests.iter().any(|r| r["model"] == "fable"), "only the model rests: {rests:?}");
    assert!(rests.iter().all(|r| r["model"].is_string()), "the login doesn't: {rests:?}");
    assert_eq!((on["agentStep"]["step"].as_i64(), on["agentStep"]["model"].as_str()), (Some(0), Some("opus")), "{on}");

    // A settings change keeps the model it moved to: no new session on the resting model, no second line.
    host.call("updateBot", json!({"id": bot, "description": "Builds things"})).await;
    host.reply(&bot, "And the tests").await;
    let models = requests(&host, &bot, "primary", "session/set_model");
    assert_eq!(models.last().unwrap()["params"]["modelId"], "opus", "{models:?}");
    let lines = entries(&host, &bot).await.into_iter().filter(|e| e["data"]["modelFallback"].is_object()).count();
    assert_eq!(lines, 1);
}

#[tokio::test]
async fn a_chain_from_one_model_to_another_on_a_login_keeps_its_session_and_passes_the_login_when_it_fails() {
    let host = Host::start().await;
    let fallbacks = json!([{"backend": "custom", "command": agent("primary"), "model": "small"},
        {"backend": "codex", "command": agent("standin")}]);
    let bot = json!({"name": "Models", "backend": "custom", "command": agent("primary"), "model": "big",
        "fallbacks": fallbacks, "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().unwrap().to_owned();
    let saved = bot_of(&host, &bot).await;
    assert_eq!(saved["fallbacks"].as_array().map(Vec::len), Some(2), "the same login on another model stays: {saved}");
    let folder = host.workspace(&bot);
    std::fs::write(folder.join("primary.limit.big"), "").unwrap();

    // The big model's limit, which the agent doesn't say is the model's or the login's: the small one on the same login
    // carries on, in the same session.
    host.reply(&bot, "Fix the build").await;
    // A general usage limit keeps both models in the switch divider.
    let line = wait_for(&host, &bot, "the model line", |e| {
        e["data"]["text"].as_str().is_some_and(|t| t.starts_with("big ") && t.contains("; small carries on"))
    })
    .await;
    let change = &line["data"]["agentSwitch"];
    assert_eq!(change["label"], "Usage limit");
    assert!(change["fromName"].as_str().unwrap().ends_with(" · big"));
    assert!(change["toName"].as_str().unwrap().ends_with(" · small"));
    assert!(line["data"]["modelFallback"].is_null(), "{line}");
    wait_for(&host, &bot, "the reply", |e| e["kind"] == "agent" && e["data"]["text"] == "primary answered").await;
    assert!(prompts(&host, &bot, "standin").is_empty(), "the next login isn't asked");
    let opened = requests(&host, &bot, "primary", "session/new").len();
    assert_eq!(opened, 1, "the session stays");
    let loaded = requests(&host, &bot, "primary", "session/resume");
    assert_eq!(loaded.last().unwrap()["params"]["sessionId"], "primary-s1", "{loaded:?}");
    let on = bot_of(&host, &bot).await;
    assert_eq!((on["agentStep"]["step"].as_i64(), on["agentStep"]["model"].as_str()), (Some(1), Some("small")), "{on}");
    assert_eq!(on["agentStep"]["headRest"]["reason"], "usageLimit", "the head's own model rests: {on}");
    let rests = on["resting"].as_array().unwrap();
    assert!(rests.iter().any(|r| r["model"] == "big") && rests.iter().all(|r| r["model"].is_string()), "{rests:?}");

    // Now the whole login is out: the next turn passes every step on it and goes to Codex.
    std::fs::write(folder.join("primary.limit"), "").unwrap();
    host.reply(&bot, "And the tests").await;
    wait_for(&host, &bot, "the fallback's reply", |e| e["data"]["text"] == "standin answered").await;
    let on = bot_of(&host, &bot).await;
    assert_eq!(on["agentStep"]["agent"], "codex", "{on}");
    assert!(on["resting"].as_array().unwrap().iter().any(|r| r["model"].is_null()), "the login rests: {on}");
}

#[tokio::test]
async fn a_pick_in_the_chats_box_is_the_bots_own_and_brings_it_back_from_a_fallback() {
    let host = Host::start().await;
    let bot = relay_bot(&host, json!([{"backend": "codex", "command": agent("standin")}])).await;
    let folder = host.workspace(&bot);
    std::fs::write(folder.join("primary.limit"), "").unwrap();
    host.reply(&bot, "Fix the build").await;
    wait_for(&host, &bot, "the reply", |e| e["data"]["text"] == "standin answered").await;
    std::fs::remove_file(folder.join("primary.limit")).unwrap();

    // A model of its own agent, picked while it runs on the fallback: the bot's own, its rest over, and it goes back.
    let pick = json!({"botId": bot, "backend": "custom", "loginProfile": null, "model": {"id": "bigger"}});
    let saved = host.call("setChatModel", pick).await["bot"].clone();
    assert_eq!((saved["backend"].as_str(), saved["model"].as_str()), (Some("custom"), Some("bigger")), "{saved}");
    assert_eq!(saved["fallbacks"].as_array().map(Vec::len), Some(1), "its fallbacks stay: {saved}");
    wait_for(&host, &bot, "the back line", |e| e["data"]["text"] == "Back on Custom command.").await;
    host.reply(&bot, "Thanks").await;
    assert!(prompts(&host, &bot, "primary").last().unwrap().contains("Thanks"));
    let models = requests(&host, &bot, "primary", "session/set_model");
    assert_eq!(models.last().unwrap()["params"]["modelId"], "bigger", "{models:?}");
}

#[tokio::test]
async fn a_pick_of_a_fallback_on_a_command_runs_on_that_command() {
    let host = Host::start().await;
    let bot = relay_bot(&host, json!([{"backend": "codex", "command": agent("standin")}])).await;

    // The fallback's agent picked as the bot's own: it runs on the step's command, not on the computer's own Codex, and
    // the agent it ran on goes behind it with its own command.
    let pick = json!({"botId": bot, "backend": "codex", "loginProfile": null, "model": {"id": "gpt"}});
    let saved = host.call("setChatModel", pick).await["bot"].clone();
    assert_eq!(
        (saved["backend"].as_str(), saved["command"].as_str()),
        (Some("codex"), Some(agent("standin").as_str())),
        "{saved}"
    );
    let behind = &saved["fallbacks"][0];
    assert_eq!(
        (behind["backend"].as_str(), behind["command"].as_str()),
        (Some("custom"), Some(agent("primary").as_str())),
        "{saved}"
    );
}
