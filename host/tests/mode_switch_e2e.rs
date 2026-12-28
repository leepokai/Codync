//! A real host where the user picks another permission mode while a turn runs: the bot says which mode the turn still
//! works in when its agent can't take the new one, and *Stop and apply now* goes on with the same work in it.

use common::host::Host;
use common::steer::{entries, idle};
use common::{eventually, python_missing};
use serde_json::{Value, json};
use std::time::Duration;

const SOON: Duration = Duration::from_secs(30);

/// The bot says its turn works in `mode`, and whether the picked one `waits`.
async fn shows(host: &Host, bot: &str, mode: &str, waits: bool) {
    eventually(&format!("the bot shows {mode}, waiting: {waits}"), SOON, async || {
        let sync = host.snapshot().await;
        let row = common::bot(&sync, bot);
        row["runningMode"] == mode && row["modeWaits"].is_object() == waits
    })
    .await;
}

/// A bot on an agent with `flags`, in Manual, whose turn on `text` runs; the user picks Accept edits then. Its agent
/// stands in for Claude Code, one whose running turn takes another mode.
async fn picked_mid_turn(host: &Host, flags: &str, text: &str) -> String {
    picked_mid_turn_of("claude", host, flags, text).await
}

async fn picked_mid_turn_of(backend: &str, host: &Host, flags: &str, text: &str) -> String {
    let bot = turn_in_manual(backend, host, flags, text).await;
    host.call("updateBot", json!({"id": bot, "mode": "acceptEdits"})).await;
    bot
}

/// A bot on an agent with `flags`, in Manual, whose turn on `text` runs.
async fn turn_in_manual(backend: &str, host: &Host, flags: &str, text: &str) -> String {
    let command = common::fixture_command("mode_switch_agent.py", flags);
    let bot = json!({"name": "Mika", "backend": backend, "command": command, "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    host.call("updateBot", json!({"id": bot, "mode": "default"})).await;
    host.call("send", json!({"botId": bot, "text": text})).await;
    eventually("the turn runs", SOON, async || {
        let working = entries(host, &bot).await.iter().any(|e| e["kind"] == "tool");
        host.requests(&bot, "session/prompt").len() == 1 && (working || !text.contains("WORK"))
    })
    .await;
    bot
}

fn release(host: &Host, bot: &str) {
    std::fs::write(host.workspace(bot).join("release"), "").expect("write the release file");
}

/// The bot's replies in its chat, once it is idle.
async fn replies(host: &Host, bot: &str) -> Vec<String> {
    eventually("the turn ended", SOON, async || idle(host, bot).await).await;
    let entries = entries(host, bot).await;
    let finals = entries.iter().filter(|e| e["kind"] == "agent" && e["data"]["final"] == true);
    finals.map(|e| e["data"]["text"].as_str().expect("text is a string").to_owned()).collect()
}

async fn notices(host: &Host, bot: &str) -> Vec<Value> {
    entries(host, bot).await.into_iter().filter(|e| e["kind"] == "notice").collect()
}

#[tokio::test]
async fn a_mode_the_running_turn_takes_is_in_effect_at_once() {
    if python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = picked_mid_turn(&host, "", "WORK").await;
    shows(&host, &bot, "acceptEdits", false).await;
    let switched = host.requests(&bot, "session/set_mode");
    assert_eq!(switched.last().map(|r| r["inTurn"] == true), Some(true), "during the turn");
    // Nothing waits, so there is nothing to stop for.
    host.call("applyModeNow", json!({"botId": bot})).await;
    release(&host, &bot);
    assert_eq!(replies(&host, &bot).await, ["finished in acceptEdits"]);
    assert_eq!(host.requests(&bot, "session/cancel"), Vec::<Value>::new());
}

#[tokio::test]
async fn a_mode_the_running_turn_cant_take_shows_as_waiting_until_the_next_turn() {
    if python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = picked_mid_turn(&host, "keeps", "WORK").await;
    shows(&host, &bot, "default", true).await;
    let sync = host.snapshot().await;
    let row = common::bot(&sync, &bot);
    assert_eq!(row["mode"], "acceptEdits", "the user's pick is kept");
    assert_eq!(row["modeWaits"], json!({"name": "Manual", "next": "acceptEdits"}), "by the agent's name of it");

    // Picked back: the turn works in it already.
    host.call("updateBot", json!({"id": bot, "mode": "default"})).await;
    shows(&host, &bot, "default", false).await;
    host.call("updateBot", json!({"id": bot, "mode": "acceptEdits"})).await;
    shows(&host, &bot, "default", true).await;

    release(&host, &bot);
    assert_eq!(replies(&host, &bot).await, ["finished in default"]);
    shows(&host, &bot, "acceptEdits", false).await;
    host.reply(&bot, "next").await;
    assert_eq!(replies(&host, &bot).await, ["finished in default", "finished in acceptEdits"]);
}

/// An agent may answer the switch and keep the turn as it began, so one nobody checked isn't believed.
#[tokio::test]
async fn an_agent_nobody_checked_isnt_asked_to_switch_until_the_next_turn() {
    if python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = picked_mid_turn_of("custom", &host, "", "WORK").await;
    shows(&host, &bot, "default", true).await;
    release(&host, &bot);
    assert_eq!(replies(&host, &bot).await, ["finished in default"]);
    host.reply(&bot, "next").await;
    assert_eq!(replies(&host, &bot).await, ["finished in default", "finished in acceptEdits"]);
    assert!(host.requests(&bot, "session/set_mode").iter().all(|r| r["inTurn"] == false));
}

/// A Codex bot on Codync's own adapter, whose `app-server` is `script`.
async fn codex_bot(host: &Host, script: &str) -> String {
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(script);
    let codex = codync_agent::shell::python_bin(&script, &host.home);
    let words = [common::host_binary(), "agent-native".into(), "codex".into(), codex.into()];
    let command = words.map(|word| codync_agent::shell::quote(&word.to_string_lossy())).join(" ");
    let bot = json!({"name": "Mika", "backend": "codex", "command": command, "connectors": [], "notify": false});
    host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned()
}

/// Codex takes Auto review at once, and Default once nothing of the turn can still be reviewed for the user; until then
/// the bot shows the freer one.
#[tokio::test]
async fn codexs_running_turn_shows_default_only_once_it_asks_the_user() {
    if python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = codex_bot(&host, "crates/agent/tests/fixtures/codex_shell.py").await;
    let pick = async |mode| host.call("updateBot", json!({"id": bot, "mode": mode})).await;
    let say = async |text| {
        let sent = host.call("send", json!({"botId": bot, "text": text})).await;
        host.call("steer", json!({"botId": bot, "entryId": sent["entry"]["id"]})).await;
    };
    pick("workspace").await;
    host.call("send", json!({"botId": bot, "text": "start build\nhang"})).await;
    eventually("the turn runs", SOON, async || entries(&host, &bot).await.iter().any(|e| e["kind"] == "tool")).await;

    pick("auto").await;
    shows(&host, &bot, "auto", false).await;
    pick("workspace").await;
    shows(&host, &bot, "auto", true).await;
    say("answer\nstart test\nanswer").await;
    shows(&host, &bot, "workspace", false).await;
    say("silent helper").await;
    shows(&host, &bot, "auto", true).await;
    // Another sandbox: only a new turn takes it.
    pick("agent-full-access").await;
    shows(&host, &bot, "auto", true).await;
    host.call("applyModeNow", json!({"botId": bot})).await;
    // What joined the turn without a word from Codex may go out again: only how the last turn ends is certain.
    assert_eq!(replies(&host, &bot).await.last().map(String::as_str), Some("ok"));
    shows(&host, &bot, "agent-full-access", false).await;
}

/// Auto review picked back while Default was still on its way into the turn: Codex hears of it, so the turn doesn't
/// come into Default later by itself.
#[tokio::test]
async fn auto_review_picked_back_before_default_took_stays_for_codexs_turn() {
    if python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = codex_bot(&host, "crates/agent/tests/fixtures/codex_shell.py").await;
    let pick = async |mode| host.call("updateBot", json!({"id": bot, "mode": mode})).await;
    let tools = async || entries(&host, &bot).await.iter().filter(|e| e["kind"] == "tool").count();
    let say = async |text| {
        let sent = host.call("send", json!({"botId": bot, "text": text})).await;
        host.call("steer", json!({"botId": bot, "entryId": sent["entry"]["id"]})).await;
    };
    pick("workspace").await;
    host.call("send", json!({"botId": bot, "text": "start build\nhang"})).await;
    eventually("the turn runs", SOON, async || tools().await == 1).await;

    pick("auto").await;
    pick("workspace").await;
    shows(&host, &bot, "auto", true).await;
    pick("auto").await;
    shows(&host, &bot, "auto", false).await;
    let reviewers = host.log(&bot, "reviewers.jsonl");
    let reviewers: Vec<_> = reviewers.iter().map(|r| &r["approvalsReviewer"]).collect();
    assert_eq!(reviewers, ["auto_review", "user", "auto_review"], "Codex reviews for the user again");
    // Steps later, when Default would have been in effect.
    say("answer\nstart test\nanswer").await;
    eventually("the turn went on", SOON, async || tools().await == 2).await;
    say("start more").await;
    eventually("the turn went on", SOON, async || tools().await == 3).await;
    shows(&host, &bot, "auto", false).await;
}

/// A card Codex opened in Default is the user's to answer, also once the turn is in Auto review.
#[tokio::test]
async fn a_card_codex_opened_stays_when_its_running_turn_takes_auto_review() {
    if python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = codex_bot(&host, "tests/fixtures/fake_codex.py").await;
    host.call("updateBot", json!({"id": bot, "mode": "workspace"})).await;
    host.call("send", json!({"botId": bot, "text": "approve two"})).await;
    let card = async || entries(&host, &bot).await.into_iter().find(|e| e["kind"] == "permission").unwrap_or_default();
    eventually("Codex asks", SOON, async || card().await["data"]["status"] == "pending").await;

    host.call("updateBot", json!({"id": bot, "mode": "auto"})).await;
    shows(&host, &bot, "auto", false).await;
    let open = card().await;
    assert_eq!(open["data"]["status"], "pending");
    let answers =
        || host.log(&bot, "requests.jsonl").into_iter().filter(|r| !r["answer"].is_null()).collect::<Vec<_>>();
    assert_eq!(answers(), Vec::<Value>::new(), "nothing answered Codex for the user");

    host.call("respondPermission", json!({"entryId": open["id"], "optionId": "allow-once"})).await;
    eventually("the turn ended", SOON, async || idle(&host, &bot).await).await;
    assert_eq!(answers().iter().map(|r| &r["answer"]["action"]).collect::<Vec<_>>(), ["accept"]);
}

/// Cline answers a switch and goes on as its session began, in later turns too: only a new session works in another.
#[tokio::test]
async fn an_agent_that_fixes_the_mode_at_the_first_turn_goes_on_in_a_new_session() {
    if python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = picked_mid_turn_of("cline", &host, "builds", "WORK").await;
    shows(&host, &bot, "default", true).await;
    host.call("applyModeNow", json!({"botId": bot})).await;
    let asked = async || host.requests(&bot, "session/prompt").len() == 2;
    eventually("the new session is asked", SOON, asked).await;
    release(&host, &bot);
    assert_eq!(replies(&host, &bot).await, ["finished in acceptEdits"]);
    let told = &host.prompts(&bot)[1];
    assert!(told.contains("WORK") && told.contains("- make"), "asked again, with what was done: {told}");

    host.call("updateBot", json!({"id": bot, "mode": "default"})).await;
    host.reply(&bot, "next").await;
    host.reply(&bot, "last").await;
    assert_eq!(replies(&host, &bot).await, ["finished in acceptEdits", "finished in default", "finished in default"]);
    let told = &host.prompts(&bot)[2];
    assert!(told.contains("another permission mode") && told.contains("WORK"), "told the chat so far: {told}");
    assert_eq!(host.requests(&bot, "session/new").len(), 3, "a new session for each change, none without one");
    let switches = host.requests(&bot, "session/set_mode");
    assert!(switches.iter().all(|r| r["inTurn"] == false), "a running turn keeps its session: {switches:?}");
}

#[tokio::test]
async fn stop_and_apply_now_goes_on_with_the_same_work_in_the_new_mode() {
    if python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = picked_mid_turn(&host, "keeps", "WORK").await;
    shows(&host, &bot, "default", true).await;
    host.call("applyModeNow", json!({"botId": bot})).await;
    assert_eq!(replies(&host, &bot).await, ["finished in acceptEdits"]);

    let told = &host.prompts(&bot)[1];
    assert!(told.contains("kind=\"new_mode\"") && !told.contains("WORK"), "told to go on, not asked again: {told}");
    assert_eq!(host.requests(&bot, "session/new").len(), 1, "in the same session");
    assert!(notices(&host, &bot).await.is_empty(), "nothing reads as stopped");
    let entries = entries(&host, &bot).await;
    assert_eq!(entries.iter().filter(|e| e["kind"] == "user").count(), 1, "the user typed nothing more");
    let turns: Vec<&Value> = entries.iter().map(|e| &e["turn"]).collect();
    assert!(turns.windows(2).all(|t| t[0] == t[1]), "one turn: {turns:?}");
    shows(&host, &bot, "acceptEdits", false).await;
}

/// The agent goes on in silence: its message was worked on before the first stop, so it isn't asked again.
#[tokio::test]
async fn a_mode_applied_twice_in_a_turn_goes_on_with_the_work_both_times() {
    if python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = picked_mid_turn(&host, "keeps holds", "WORK").await;
    shows(&host, &bot, "default", true).await;
    host.call("applyModeNow", json!({"botId": bot})).await;
    eventually("it goes on", SOON, async || host.requests(&bot, "session/prompt").len() == 2).await;
    host.call("updateBot", json!({"id": bot, "mode": "auto"})).await;
    shows(&host, &bot, "acceptEdits", true).await;
    host.call("applyModeNow", json!({"botId": bot})).await;
    eventually("it goes on again", SOON, async || host.requests(&bot, "session/prompt").len() == 3).await;
    let told = &host.prompts(&bot)[2];
    assert!(told.contains("kind=\"new_mode\"") && !told.contains("WORK"), "told to go on, not asked again: {told}");
    release(&host, &bot);
    assert_eq!(replies(&host, &bot).await, ["finished in auto"]);
}

#[tokio::test]
async fn an_agent_that_takes_over_after_a_mode_was_applied_hears_what_was_done_before() {
    if python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = picked_mid_turn(&host, "keeps limits", "WORK").await;
    shows(&host, &bot, "default", true).await;
    let next = json!([{"backend": "custom", "command": common::fixture_command("mode_switch_agent.py", "")}]);
    host.call("updateBot", json!({"id": bot, "fallbacks": next})).await;
    host.call("applyModeNow", json!({"botId": bot})).await;
    eventually("the next agent is asked", SOON, async || host.requests(&bot, "session/prompt").len() == 3).await;
    let told = &host.prompts(&bot)[2];
    assert!(told.contains("WORK") && told.contains("<done_so_far>"), "asked with what was done: {told}");
    assert!(told.contains("- make"), "the command from before the mode was applied: {told}");
    release(&host, &bot);
    assert_eq!(replies(&host, &bot).await, ["finished in acceptEdits"]);
}

#[tokio::test]
async fn a_message_the_agent_did_nothing_with_yet_goes_out_again_in_the_new_mode() {
    if python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = picked_mid_turn(&host, "keeps", "THINK first").await;
    shows(&host, &bot, "default", true).await;
    host.call("applyModeNow", json!({"botId": bot})).await;
    eventually("it was asked again", SOON, async || host.requests(&bot, "session/prompt").len() == 2).await;
    assert!(host.prompts(&bot)[1].contains("THINK first"));
    release(&host, &bot);
    assert_eq!(replies(&host, &bot).await, ["finished in acceptEdits"]);
    assert_eq!(notices(&host, &bot).await, Vec::<Value>::new());
}

#[tokio::test]
async fn a_turn_that_ends_as_it_is_stopped_to_apply_a_mode_ends_as_done() {
    if python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = picked_mid_turn(&host, "keeps ends", "WORK").await;
    shows(&host, &bot, "default", true).await;
    host.call("applyModeNow", json!({"botId": bot})).await;
    assert_eq!(replies(&host, &bot).await, ["finished in default"], "its reply is kept");
    assert_eq!(host.requests(&bot, "session/prompt").len(), 1);
    assert_eq!(notices(&host, &bot).await, Vec::<Value>::new());
}

/// The turn goes on in the agent the last host left running, still in the mode it was in: the next host says so too.
#[cfg(unix)]
#[tokio::test]
async fn a_mode_that_waits_still_shows_as_waiting_after_a_host_restart() {
    if python_missing() {
        return;
    }
    let mut host = Host::start_with(&[("CODYNC_AGENT_SHIMS", std::ffi::OsStr::new("on"))]).await;
    let bot = picked_mid_turn(&host, "keeps", "WORK").await;
    shows(&host, &bot, "default", true).await;
    host.restart(|_| {}).await;
    shows(&host, &bot, "default", true).await;
    host.call("applyModeNow", json!({"botId": bot})).await;
    assert_eq!(replies(&host, &bot).await, ["finished in acceptEdits"]);
    shows(&host, &bot, "acceptEdits", false).await;
}

/// The agent left the bot's mode by itself, which stands: no turn is going to switch it back, so nothing waits.
#[cfg(unix)]
#[tokio::test]
async fn a_mode_the_agent_moved_to_by_itself_doesnt_show_as_waiting_after_a_host_restart() {
    if python_missing() {
        return;
    }
    let mut host = Host::start_with(&[("CODYNC_AGENT_SHIMS", std::ffi::OsStr::new("on"))]).await;
    let bot = turn_in_manual("claude", &host, "leaves", "WORK").await;
    shows(&host, &bot, "auto", false).await;
    host.restart(|_| {}).await;
    shows(&host, &bot, "auto", false).await;
    release(&host, &bot);
    assert_eq!(replies(&host, &bot).await, ["finished in auto"]);
}
