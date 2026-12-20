use super::{
    Host, entry, flag, release, result, row, task, task_prompts, tell, thread_prompts, transcript, wait, work,
};
use serde_json::{Value, json};

const TITLE: &str = "Ship it";
const SKILL: &str = "- B: Release steps.";
const PROFILE_UPDATE: &str = r#"<warm_patch kind="profile">"#;

async fn setup_task(host: &Host) -> (String, Value, Value) {
    let bot = host.fixture_bot("Mika", "work_agent.py", "standard defer-system track-skills").await;
    host.reply(&bot, "ADD Ship it|Finish the release").await;
    let done = task(host, &bot, TITLE, "done").await;
    let [opening] = task_prompts(host, &bot, TITLE).try_into().unwrap();
    assert!(!text(&opening).contains(SKILL), "{opening}");
    (bot, done, opening)
}

async fn enable_skill(host: &Host, bot: &str) {
    host.call(
        "chatCall",
        json!({"botId": bot, "name": "save_skill",
            "arguments": {"name": "B", "description": "Release steps.", "instructions": "1. Build."}}),
    )
    .await;
}

async fn disable_skills(host: &Host, bot: &str) {
    assert_eq!(host.call("updateBot", json!({"id": bot, "skills": []})).await["bot"]["skills"], json!([]));
}

fn text(prompt: &Value) -> &str {
    prompt["text"].as_str().unwrap()
}

async fn prompt(host: &Host, bot: &str, words: &str) -> Value {
    wait(words, async || host.log(bot, "prompts.jsonl").into_iter().find(|p| text(p).contains(words))).await
}

fn assert_skill_revocation_on_reopens(
    host: &Host,
    bot: &str,
    initial: &Value,
    replies: &[Value],
    method: &str,
    update: &str,
    deferred: bool,
) {
    let session = &initial["session"];
    let events: Vec<_> = host
        .log(bot, "standard_sessions.jsonl")
        .into_iter()
        .filter(|event| &event["session"] == session && event["system"].is_string())
        .collect();
    let (opening, reopens) = events.split_first().unwrap();
    assert_eq!(opening["method"], "session/new");
    assert_eq!(opening["pid"], initial["pid"]);
    assert_eq!(reopens.len(), replies.len());
    let system = opening["system"].as_str().unwrap();
    let (before, skills_and_after) = system.split_once("\n\n<bot_skills>\n").unwrap();
    let (skills, after) = skills_and_after.split_once("\n</bot_skills>").unwrap();
    assert!(skills.contains(SKILL));
    let expected = format!("{before}{after}");
    for (event, reply) in reopens.iter().zip(replies) {
        assert_eq!(event["method"], method);
        assert_eq!(&reply["session"], session);
        assert_eq!(reply["pid"], event["pid"]);
        assert_eq!(event["system"], expected, "{method} must remove B and preserve the rest of the opening");
        if deferred {
            assert_eq!(event["activeSystem"], opening["system"], "the adapter still has the old system prompt");
        }
    }
    assert!(
        text(&replies[0]).contains(update) && text(&replies[0]).contains("\nSkills: none.\n"),
        "expected a withdrawal in {update}, got {}",
        replies[0]
    );
    assert!(!text(&replies[1]).contains(update), "don't repeat an acknowledged revocation: {}", replies[1]);
}

#[tokio::test]
async fn standard_reopens_do_not_restore_a_disabled_skill_in_a_handed_out_task() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "standard resume-only track-skills").await;
    enable_skill(&host, &bot).await;
    host.reply(&bot, "ADD Ship it|Finish the release").await;
    let mut done = task(&host, &bot, TITLE, "done").await;
    let [opening] = task_prompts(&host, &bot, TITLE).try_into().unwrap();
    disable_skills(&host, &bot).await;

    let mut replies = Vec::new();
    for message in ["continue the task without B", "continue the task again"] {
        assert_eq!(tell(&host, &bot, &done, message).await["reopened"], true);
        done = result(&host, &bot, TITLE, &format!("Thread {message}:")).await;
        replies.push(prompt(&host, &bot, message).await);
    }
    assert_skill_revocation_on_reopens(&host, &bot, &opening, &replies, "session/resume", "<skills_update>", false);
}

#[tokio::test]
async fn standard_reopens_do_not_restore_a_disabled_skill_in_chat() {
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "standard").await;
    enable_skill(&host, &bot).await;
    host.reply(&bot, "open a chat with B").await;
    let opening = prompt(&host, &bot, "open a chat with B").await;
    disable_skills(&host, &bot).await;
    host.call("updateBot", json!({"id": bot, "description": "Updated agent description"})).await;

    let mut replies = Vec::new();
    for message in ["continue the chat without B", "continue the chat again"] {
        host.restart(|_| {}).await;
        host.reply(&bot, message).await;
        replies.push(prompt(&host, &bot, message).await);
    }
    assert_skill_revocation_on_reopens(&host, &bot, &opening, &replies, "session/load", PROFILE_UPDATE, false);
    let first = text(&replies[0]);
    assert_eq!(first.matches(PROFILE_UPDATE).count(), 1, "{first}");
    assert!(first.contains("Current description: Updated agent description") && !first.contains("<skills_update>"));
}

#[tokio::test]
async fn standard_reopens_do_not_restore_a_disabled_skill_in_a_user_started_thread() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "standard defer-system").await;
    enable_skill(&host, &bot).await;
    host.call("startThread", json!({"botId": bot, "text": TITLE})).await;
    let mut done = result(&host, &bot, TITLE, "Thread Ship it:").await;
    let opening = prompt(&host, &bot, TITLE).await;
    disable_skills(&host, &bot).await;

    let mut replies = Vec::new();
    for message in ["continue the thread without B", "continue the thread again"] {
        assert_eq!(tell(&host, &bot, &done, message).await["reopened"], true);
        done = result(&host, &bot, TITLE, &format!("Thread {message}:")).await;
        replies.push(prompt(&host, &bot, message).await);
    }
    assert_skill_revocation_on_reopens(&host, &bot, &opening, &replies, "session/load", PROFILE_UPDATE, true);
}

#[tokio::test]
async fn a_failed_reopen_keeps_live_work_completion_without_replaying_history() {
    let host = Host::start().await;
    let title = "Review the branch";
    let bot = host.fixture_bot("Mika", "work_agent.py", "standard strict-reopen with-close modes tasks").await;
    host.call("updateBot", json!({"id": bot, "mode": "default"})).await;
    host.reply(&bot, "ADD Review the branch|WORKFLOW:review HOLD:review_turn FAIL_TASK_PROMPT").await;
    let running = wait("a live workflow under the current session", async || {
        work(&host, &bot)
            .await
            .into_iter()
            .find(|row| row["title"] == title && row["background"][0]["name"] == "code-change")
    })
    .await;
    let first = &task_prompts(&host, &bot, title)[0];
    let session = first["session"].as_str().unwrap();
    assert_eq!(tell(&host, &bot, &running, "prepare the next turn").await["queued"], true);
    flag(&host, &bot, &format!("finish-work-on-load-{session}"));
    let gate = flag(&host, &bot, &format!("hold-load-{session}"));
    let mode_gate = flag(&host, &bot, &format!("hold-reopen-mode-{session}"));
    release(&host, &bot, "review_turn");
    let reopened = wait("the held reopen of the original session", async || {
        host.log(&bot, "standard_sessions.jsonl")
            .into_iter()
            .find(|e| e["method"] == "session/load" && e["session"] == session && e["gate"] == "initial")
    })
    .await;
    assert_eq!(reopened["pid"], first["pid"], "the live workflow belonged to that agent");
    let starting = work(&host, &bot).await.into_iter().find(|row| row["title"] == title).unwrap();
    assert_eq!(starting["background"][0]["name"], "code-change", "{starting}");
    std::fs::remove_file(gate).unwrap();

    wait("the agent receiving the mode request", async || mode_gate.with_extension("seen").exists().then_some(()))
        .await;
    let completed = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        wait("the workflow's live completion before mode setup returns", async || {
            work(&host, &bot).await.into_iter().find(|row| row["title"] == title && row.get("background").is_none())
        }),
    )
    .await;
    std::fs::remove_file(mode_gate).unwrap();
    completed.expect("the host should handle the live completion before mode setup returns");

    wait("the mode failure after reopening the task", async || {
        transcript(&host, &bot, &running).await.into_iter().find(|entry| {
            entry["data"]["text"].as_str().is_some_and(|text| text.contains("Fixture rejected the reopen mode"))
        })
    })
    .await;
    let failed = task(&host, &bot, title, "failed").await;
    assert!(failed.get("background").is_none(), "no replayed or already finished work remains: {failed}");

    let retry = "retry the task after the mode refusal";
    assert_eq!(tell(&host, &bot, &failed, retry).await["reopened"], true);
    let finished = result(&host, &bot, title, &format!("Thread {retry}:")).await;
    let retried = prompt(&host, &bot, retry).await;
    assert_eq!(retried["session"], session);
    assert_ne!(retried["pid"], first["pid"], "the agent refusing the close could retire");
    assert!(
        transcript(&host, &bot, &finished)
            .await
            .iter()
            .all(|entry| entry["data"]["text"] != "Old reply from session history")
    );
}

#[tokio::test]
async fn a_task_retries_the_skill_update_after_refusal() {
    let host = Host::start().await;
    let (bot, done, opening) = setup_task(&host).await;
    enable_skill(&host, &bot).await;
    let refused = "read B RETURN_REFUSAL";
    assert_eq!(tell(&host, &bot, &done, refused).await["reopened"], true);
    let received = prompt(&host, &bot, refused).await;
    assert_eq!(received["session"], opening["session"]);
    assert!(text(&received).contains("<skills_update>") && text(&received).contains(SKILL), "{received}");

    let failed = task(&host, &bot, TITLE, "failed").await;
    let [outcome] = host.log(&bot, "prompt_outcomes.jsonl").try_into().unwrap();
    assert_eq!(outcome, json!({"session": opening["session"], "stopReason": "refusal", "cancelReceived": false}));

    let retry = "retry after refusal";
    assert_eq!(tell(&host, &bot, &failed, retry).await["reopened"], true);
    let finished = result(&host, &bot, TITLE, &format!("Thread {retry}:")).await;
    let retried = prompt(&host, &bot, retry).await;
    assert_eq!(retried["session"], opening["session"]);
    let again = "check after successful retry";
    assert_eq!(tell(&host, &bot, &finished, again).await["reopened"], true);
    result(&host, &bot, TITLE, &format!("Thread {again}:")).await;
    let checked = prompt(&host, &bot, again).await;
    assert_eq!(checked["session"], opening["session"]);
    let counts = [&received, &retried, &checked].map(|p| text(p).matches("<skills_update>").count());
    eprintln!("task refusal: {outcome}, skill updates {counts:?}");
    assert_eq!(counts, [1, 1, 0]);
    assert!(text(&retried).contains(SKILL), "{retried}");
}

#[tokio::test]
async fn a_chat_revokes_a_skill_seen_before_stop_when_its_agent_returns_end_turn() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "standard").await;
    let hello = "open the chat for the skill test";
    host.reply(&bot, hello).await;
    let opening = prompt(&host, &bot, hello).await;
    enable_skill(&host, &bot).await;

    let stopped = "STOP_CHAT_WITH_END_TURN";
    host.call("send", json!({"botId": bot, "text": stopped})).await;
    let received = prompt(&host, &bot, stopped).await;
    assert_eq!(received["session"], opening["session"]);
    assert!(text(&received).contains(PROFILE_UPDATE) && text(&received).contains(SKILL), "{received}");
    host.call("stop", json!({"botId": bot})).await;
    entry(&host, &bot, "the chat stop notice", |e| e["data"]["stopReason"] == "cancelled").await;
    let [outcome] = host.log(&bot, "prompt_outcomes.jsonl").try_into().unwrap();
    assert_eq!(outcome, json!({"session": opening["session"], "stopReason": "end_turn", "cancelReceived": true}));
    wait("the stopped chat to be idle", async || (row(&host, &bot).await["status"] == "idle").then_some(())).await;

    disable_skills(&host, &bot).await;
    let retry = "continue the chat without B";
    host.reply(&bot, retry).await;
    let retried = prompt(&host, &bot, retry).await;
    assert_eq!(retried["session"], opening["session"]);
    let again = "check the chat after successful retry";
    host.reply(&bot, again).await;
    let checked = prompt(&host, &bot, again).await;
    assert_eq!(checked["session"], opening["session"]);
    let counts = [&received, &retried, &checked].map(|p| text(p).matches(PROFILE_UPDATE).count());
    eprintln!("chat stop: {outcome}, profile updates {counts:?}");
    assert_eq!(counts, [1, 1, 0]);
    assert!(text(&retried).contains("\nSkills: none.\n"), "{retried}");
}

#[tokio::test]
async fn a_reopened_claude_user_thread_revokes_a_skill_from_a_profile_update() {
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "claude report-compaction track-skills").await;
    host.call("startThread", json!({"botId": bot, "text": TITLE})).await;
    let opened = result(&host, &bot, TITLE, "Thread Ship it:").await;
    let first = prompt(&host, &bot, TITLE).await;
    let session = &first["session"];
    let overlay = host.workspace(&bot).join(format!("fixture-skills-{}", session.as_str().unwrap()));

    enable_skill(&host, &bot).await;
    tell(&host, &bot, &opened, "read the release steps").await;
    let done = result(&host, &bot, TITLE, "Thread read the release steps:").await;
    assert!(std::fs::read_to_string(&overlay).unwrap().contains(SKILL));
    host.restart(|_| {}).await;
    tell(&host, &bot, &done, "keep the release skill").await;
    let done = result(&host, &bot, TITLE, "Thread keep the release skill:").await;
    let kept = prompt(&host, &bot, "keep the release skill").await;
    assert_eq!(&kept["session"], session);
    assert!(!text(&kept).contains(PROFILE_UPDATE), "the thread already heard this skill");
    disable_skills(&host, &bot).await;
    host.restart(|_| {}).await;

    tell(&host, &bot, &done, "continue after restart").await;
    let revoked = result(&host, &bot, TITLE, "Thread continue after restart:").await;
    let resumed = prompt(&host, &bot, "continue after restart").await;
    assert_eq!(&resumed["session"], session);
    assert!(
        host.log(&bot, "claude_sessions.jsonl")
            .iter()
            .any(|e| { e["method"] == "session/load" && &e["session"] == session && e["pid"] == resumed["pid"] })
    );
    assert!(text(&resumed).contains("\nSkills: none.\n"), "the resumed thread must revoke its earlier profile update");
    assert!(std::fs::read_to_string(overlay).unwrap().lines().any(|line| line == "Skills: none."));
    tell(&host, &bot, &revoked, "check after revocation").await;
    result(&host, &bot, TITLE, "Thread check after revocation:").await;
    let checked = prompt(&host, &bot, "check after revocation").await;
    assert!(!text(&checked).contains(PROFILE_UPDATE), "the revocation was already delivered");
}

async fn profile_turn(host: &Host, bot: &str, thread: &mut Option<Value>, message: &str) -> Value {
    if let Some(done) = thread {
        assert_eq!(tell(host, bot, done, message).await["reopened"], true);
        *done = result(host, bot, TITLE, &format!("Thread {message}:")).await;
    } else {
        host.reply(bot, message).await;
    }
    prompt(host, bot, message).await
}

async fn claude_profile_reasserts_a_withdrawal(in_thread: bool, keep_a: bool) {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "claude report-compaction track-skills").await;
    let remaining = if keep_a {
        host.call(
            "chatCall",
            json!({"botId": bot, "name": "save_skill",
                "arguments": {"name": "A", "description": "Planning steps.", "instructions": "1. Check."}}),
        )
        .await;
        row(&host, &bot).await["skills"].clone()
    } else {
        json!([])
    };
    let a = "- A: Planning steps.";
    let mut thread = None;
    let first = if in_thread {
        host.call("startThread", json!({"botId": bot, "text": TITLE})).await;
        thread = Some(result(&host, &bot, TITLE, "Thread Ship it:").await);
        prompt(&host, &bot, TITLE).await
    } else {
        profile_turn(&host, &bot, &mut thread, "open the chat").await
    };
    let session = &first["session"];

    enable_skill(&host, &bot).await;
    let learned = profile_turn(&host, &bot, &mut thread, "learn B").await;
    assert_eq!(&learned["session"], session);
    assert!(text(&learned).contains(PROFILE_UPDATE) && text(&learned).contains(SKILL), "{learned}");
    assert_eq!(host.call("updateBot", json!({"id": bot, "skills": remaining})).await["bot"]["skills"], remaining);

    let mut withdrawals = Vec::new();
    for message in [
        "withdraw B before summarizing",
        "summarize the conversation COMPACT_AGAIN",
        "continue after the summary",
        "continue with the withdrawal confirmed",
    ] {
        let received = profile_turn(&host, &bot, &mut thread, message).await;
        assert_eq!(&received["session"], session);
        let text = text(&received);
        assert!(!text.contains("<bot_profile>") && !text.contains("<skills_update>"), "{received}");
        if let Some((_, update)) = text.split_once(PROFILE_UPDATE) {
            let (body, _) = update.split_once("</warm_patch>").unwrap();
            if keep_a {
                assert!(body.contains(a) && !body.contains(SKILL), "{received}");
                assert_eq!(body.lines().filter(|line| line.starts_with("- ")).count(), 1, "{received}");
            } else {
                assert_eq!(body.lines().skip(2).collect::<Vec<_>>(), ["Skills: none."], "{received}");
            }
        }
        withdrawals.push(text.matches(PROFILE_UPDATE).count());
    }
    let [dropped] = host.log(&bot, "compacted_skills.jsonl").try_into().unwrap();
    assert_eq!(&dropped["session"], session);
    let dropped_list = dropped["dropped"].as_str().unwrap();
    assert!(dropped_list.contains(if keep_a { a } else { "Skills: none." }), "{dropped}");
    assert!(!dropped_list.contains(SKILL), "{dropped}");
    let sessions: Vec<_> =
        host.log(&bot, "claude_sessions.jsonl").into_iter().filter(|event| &event["session"] == session).collect();
    let (opening, reopens) = sessions.split_first().expect("the session has a Claude system prompt");
    assert_eq!(opening["pid"], first["pid"], "the opening belongs to the session under test");
    let system = &opening["system"];
    assert_eq!(system.as_str().unwrap().contains("<bot_skills>"), keep_a);
    assert_eq!(system.as_str().unwrap().contains(a), keep_a);
    assert!(!system.as_str().unwrap().contains(SKILL));
    assert!(reopens.iter().all(|event| &event["system"] == system), "don't rewrite the opening: {sessions:?}");
    assert_eq!(withdrawals, [1, 0, 1, 0], "reassert the withdrawn list once after compaction");
}

#[tokio::test]
async fn a_compacted_claude_chat_reasserts_a_withdrawal_from_an_empty_opening() {
    claude_profile_reasserts_a_withdrawal(false, false).await;
}

#[tokio::test]
async fn a_compacted_claude_user_thread_reasserts_a_withdrawal_from_an_empty_opening() {
    claude_profile_reasserts_a_withdrawal(true, false).await;
}

#[tokio::test]
async fn a_compacted_claude_chat_reasserts_a_partial_withdrawal() {
    claude_profile_reasserts_a_withdrawal(false, true).await;
}

#[tokio::test]
async fn a_compacted_claude_user_thread_reasserts_a_partial_withdrawal() {
    claude_profile_reasserts_a_withdrawal(true, true).await;
}

#[tokio::test]
async fn a_standard_chat_resends_a_skill_revocation_dropped_by_compaction() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "standard report-compaction track-skills").await;
    enable_skill(&host, &bot).await;
    let hello = "open the chat with B";
    host.reply(&bot, hello).await;
    let opening = prompt(&host, &bot, hello).await;
    let session = &opening["session"];
    let [created] = host.log(&bot, "standard_sessions.jsonl").try_into().unwrap();
    assert_eq!(created["method"], "session/new");
    assert_eq!(&created["session"], session);
    assert!(created["system"].as_str().unwrap().contains(SKILL), "{created}");

    disable_skills(&host, &bot).await;
    let compact = "revoke B and COMPACT_AGAIN";
    host.reply(&bot, compact).await;
    let received = prompt(&host, &bot, compact).await;
    let notice = entry(&host, &bot, "the agent's compaction notice", |e| e["data"]["compaction"].is_object()).await;
    assert_eq!(notice["data"]["compaction"]["byHost"], false);
    let [outcome] = host.log(&bot, "prompt_outcomes.jsonl").try_into().unwrap();
    assert_eq!(outcome, json!({"session": session, "stopReason": "end_turn", "cancelReceived": false}));
    let [dropped] = host.log(&bot, "compacted_skills.jsonl").try_into().unwrap();
    assert_eq!(&dropped["session"], session);
    assert!(dropped["dropped"].as_str().unwrap().lines().any(|line| line == "Skills: none."), "{dropped}");
    let overlay = host.workspace(&bot).join(format!("fixture-skills-{}", session.as_str().unwrap()));
    assert!(!overlay.exists(), "compaction discarded the revocation");

    let retry = "continue the compacted chat";
    host.reply(&bot, retry).await;
    let retried = prompt(&host, &bot, retry).await;
    let again = "check the chat after compaction recovery";
    host.reply(&bot, again).await;
    let checked = prompt(&host, &bot, again).await;
    assert_eq!(host.log(&bot, "standard_sessions.jsonl"), [created]);
    let counts = [&received, &retried, &checked].map(|p| {
        assert_eq!(&p["session"], session);
        assert_eq!(p["pid"], opening["pid"]);
        text(p).matches(PROFILE_UPDATE).count()
    });
    eprintln!(
        "standard chat {session} kept B in its system prompt and dropped the Skills: none. update before {outcome}, profile updates {counts:?}"
    );
    assert_eq!(counts, [1, 1, 0], "repeat the revocation once after its turn compacted");
    assert!(text(&retried).contains("\nSkills: none.\n"), "{retried}");
    assert!(std::fs::read_to_string(overlay).unwrap().lines().any(|line| line == "Skills: none."));
}

#[tokio::test]
async fn a_standard_chat_repeats_a_confirmed_revocation_after_later_compaction() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "standard report-compaction track-skills").await;
    enable_skill(&host, &bot).await;
    host.reply(&bot, "open with B").await;
    let [opening] = host.log(&bot, "standard_sessions.jsonl").try_into().unwrap();
    assert!(opening["system"].as_str().unwrap().contains(SKILL));

    disable_skills(&host, &bot).await;
    host.reply(&bot, "revoke B before summarizing").await;
    let revoked = prompt(&host, &bot, "revoke B before summarizing").await;
    assert!(text(&revoked).contains("\nSkills: none.\n"), "{revoked}");
    host.reply(&bot, "summarize after revocation COMPACT_AGAIN").await;
    let compacted = prompt(&host, &bot, "summarize after revocation COMPACT_AGAIN").await;
    assert!(!text(&compacted).contains(PROFILE_UPDATE), "the revocation was already confirmed");
    let [dropped]: [Value; 1] = host.log(&bot, "compacted_skills.jsonl").try_into().unwrap();
    assert!(dropped["dropped"].as_str().unwrap().lines().any(|line| line == "Skills: none."), "{dropped}");

    host.reply(&bot, "continue after summarizing").await;
    let retried = prompt(&host, &bot, "continue after summarizing").await;
    assert_eq!(retried["session"], opening["session"]);
    assert!(text(&retried).contains("\nSkills: none.\n"), "the retained system prompt still lists B: {retried}");
    host.reply(&bot, "continue after profile refresh").await;
    let next = prompt(&host, &bot, "continue after profile refresh").await;
    assert!(!text(&next).contains(PROFILE_UPDATE), "{next}");
}

#[tokio::test]
async fn a_retried_first_prompt_revokes_a_skill_from_its_frozen_opening() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "report-compaction").await;
    enable_skill(&host, &bot).await;
    let first = "reject the initial prompt FAIL_SKILL_PROMPT COMPACT_AGAIN";
    host.call("send", json!({"botId": bot, "text": first})).await;
    entry(&host, &bot, "the rejected prompt", |e| {
        e["data"]["text"].as_str().is_some_and(|text| text.contains("Fixture rejected the prompt"))
    })
    .await;
    let rejected = prompt(&host, &bot, first).await;
    let (frozen, _) = text(&rejected).split_once("</bot_profile>").unwrap();
    assert!(frozen.contains(SKILL), "{rejected}");
    disable_skills(&host, &bot).await;

    let retry = "retry after the rejected opening";
    host.reply(&bot, retry).await;
    let retried = prompt(&host, &bot, retry).await;
    assert_eq!(retried["session"], rejected["session"]);
    let (opening, rest) = text(&retried).split_once("</bot_profile>").unwrap();
    let frozen_body = frozen.strip_prefix("<bot_profile>\n").unwrap();
    let opening_body = opening
        .strip_prefix(
            "<bot_profile>\nYour context was summarized. This is your profile and memory again; it replaces any earlier bot profile in this conversation.\n",
        )
        .expect("compacted retry carries the post-summary profile intro");
    assert_eq!(opening_body, frozen_body, "compaction did not rewrite the opening");
    assert!(rest.contains(PROFILE_UPDATE) && rest.contains("\nSkills: none.\n"), "{rest}");
    host.reply(&bot, "continue without the revoked skill").await;
    let next = prompt(&host, &bot, "continue without the revoked skill").await;
    assert!(!text(&next).contains(PROFILE_UPDATE) && !text(&next).contains(SKILL), "{next}");
}

#[tokio::test]
async fn a_first_message_chat_clears_its_last_skill_after_compaction() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "report-compaction track-skills").await;
    enable_skill(&host, &bot).await;
    let first = "open with B and COMPACT_AGAIN";
    host.reply(&bot, first).await;
    let opening = prompt(&host, &bot, first).await;
    assert!(text(&opening).contains(SKILL));
    entry(&host, &bot, "the compaction notice", |e| e["data"]["compaction"].is_object()).await;

    disable_skills(&host, &bot).await;
    let resume = "continue with no skills";
    host.reply(&bot, resume).await;
    let refreshed = prompt(&host, &bot, resume).await;
    assert_eq!(refreshed["session"], opening["session"]);
    assert!(text(&refreshed).contains("Your context was summarized"));
    let (frozen, update) = text(&refreshed).split_once("</bot_profile>").unwrap();
    assert!(frozen.contains(SKILL), "the saved opening still lists the skill");
    assert_eq!(update.lines().filter(|line| *line == "Skills: none.").count(), 1);

    let next = "continue after the refresh";
    host.reply(&bot, next).await;
    let later = prompt(&host, &bot, next).await;
    assert_eq!(later["session"], opening["session"]);
    assert!(!text(&later).contains("Skills: none."));
}

#[tokio::test]
async fn a_compacted_task_clears_its_last_disabled_skill() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "report-compaction track-skills").await;
    enable_skill(&host, &bot).await;
    host.reply(&bot, "ADD Ship it|Finish the release COMPACT_AGAIN").await;
    let done = task(&host, &bot, TITLE, "done").await;
    let [opening] = task_prompts(&host, &bot, TITLE).try_into().unwrap();
    assert!(text(&opening).contains(SKILL), "{opening}");

    disable_skills(&host, &bot).await;
    let resume = "continue the compacted task";
    assert_eq!(tell(&host, &bot, &done, resume).await["reopened"], true);
    let resumed = prompt(&host, &bot, resume).await;
    assert_eq!(resumed["session"], opening["session"]);
    assert!(text(&resumed).contains("\nSkills: none.\n</skills_update>"), "{resumed}");
}

#[tokio::test]
async fn a_first_message_task_repeats_a_confirmed_revocation_after_compaction() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "report-compaction track-skills").await;
    enable_skill(&host, &bot).await;
    host.reply(&bot, "ADD Ship it|Finish the release").await;
    let mut done = task(&host, &bot, TITLE, "done").await;
    let [opening] = task_prompts(&host, &bot, TITLE).try_into().unwrap();
    let session = &opening["session"];
    assert!(text(&opening).contains(SKILL), "{opening}");
    disable_skills(&host, &bot).await;

    let mut updates = Vec::new();
    for message in
        ["revoke B", "summarize after revocation COMPACT_AGAIN", "continue after the summary", "continue again"]
    {
        assert_eq!(tell(&host, &bot, &done, message).await["reopened"], true);
        done = result(&host, &bot, TITLE, &format!("Thread {message}:")).await;
        let received = prompt(&host, &bot, message).await;
        assert_eq!(&received["session"], session);
        updates.push(text(&received).matches("\nSkills: none.\n</skills_update>").count());
    }
    let dropped = host
        .log(&bot, "compacted_skills.jsonl")
        .into_iter()
        .find(|event| &event["session"] == session)
        .expect("compaction dropped the task's skill update");
    assert!(dropped["dropped"].as_str().unwrap().ends_with("\nSkills: none."), "{dropped}");
    assert_eq!(updates, [1, 0, 1, 0], "repeat the revocation once after compaction");
}

#[tokio::test]
async fn a_compacted_claude_task_retries_its_confirmed_empty_skill_list() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "claude report-compaction track-skills").await;
    host.reply(&bot, "ADD Ship it|Finish the release").await;
    let done = task(&host, &bot, TITLE, "done").await;
    let [first] = task_prompts(&host, &bot, TITLE).try_into().unwrap();
    let session = &first["session"];

    enable_skill(&host, &bot).await;
    tell(&host, &bot, &done, "learn B").await;
    let mut done = result(&host, &bot, TITLE, "Thread learn B:").await;
    assert!(text(&prompt(&host, &bot, "learn B").await).contains(SKILL));
    disable_skills(&host, &bot).await;

    let mut updates = Vec::new();
    for message in [
        "revoke B",
        "summarize after revocation COMPACT_AGAIN",
        "continue after the summary RETURN_REFUSAL",
        "retry after the refusal",
        "continue again",
    ] {
        assert_eq!(tell(&host, &bot, &done, message).await["reopened"], true);
        done = if message.ends_with("RETURN_REFUSAL") {
            task(&host, &bot, TITLE, "failed").await
        } else {
            result(&host, &bot, TITLE, &format!("Thread {message}:")).await
        };
        let received = prompt(&host, &bot, message).await;
        assert_eq!(&received["session"], session);
        assert!(!text(&received).contains("<bot_profile>"), "don't repeat the system prompt");
        updates.push(text(&received).matches("\nSkills: none.\n</skills_update>").count());
    }
    let dropped = host
        .log(&bot, "compacted_skills.jsonl")
        .into_iter()
        .find(|event| &event["session"] == session)
        .expect("compaction dropped the task's skill update");
    assert!(dropped["dropped"].as_str().unwrap().ends_with("\nSkills: none."), "{dropped}");
    let sessions: Vec<_> =
        host.log(&bot, "claude_sessions.jsonl").into_iter().filter(|event| &event["session"] == session).collect();
    let system = &sessions[0]["system"];
    assert!(!system.as_str().unwrap().contains("<bot_skills>"));
    assert!(sessions.iter().all(|event| &event["system"] == system), "don't rewrite the opening");
    assert_eq!(updates, [1, 0, 1, 1, 0], "resend after compaction and retry only until acknowledged");
}

#[tokio::test]
async fn a_compacted_task_gets_a_skill_reenabled_after_its_opening_was_rendered() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "report-compaction track-skills").await;
    host.reply(&bot, "ADD Ship it|Finish the release COMPACT_AGAIN").await;
    let done = task(&host, &bot, TITLE, "done").await;
    let [opening] = task_prompts(&host, &bot, TITLE).try_into().unwrap();
    assert!(!text(&opening).contains(SKILL), "{opening}");
    enable_skill(&host, &bot).await;
    let session = opening["session"].as_str().unwrap();
    let db = rusqlite::Connection::open(host.home.join("codync.db")).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    db.execute_batch(
        "CREATE TABLE fixture_skill_reenable(snapshot TEXT PRIMARY KEY, bot TEXT NOT NULL, skills TEXT NOT NULL);
         CREATE TRIGGER reenable_skill AFTER UPDATE OF v ON kv
         WHEN CASE WHEN EXISTS (SELECT 1 FROM fixture_skill_reenable WHERE snapshot = NEW.k)
                   THEN json_extract(NEW.v, '$.epoch') = 1 END
         BEGIN
             UPDATE bots SET config = json_set(config, '$.skills', json((SELECT skills FROM fixture_skill_reenable)))
             WHERE id = (SELECT bot FROM fixture_skill_reenable);
             DELETE FROM fixture_skill_reenable;
         END;",
    )
    .unwrap();
    db.execute(
        "INSERT INTO fixture_skill_reenable SELECT ?1, id, json_extract(config, '$.skills') FROM bots WHERE id = ?2",
        [&format!("context.{bot}.{session}"), &bot],
    )
    .unwrap();
    disable_skills(&host, &bot).await;

    let resume = "continue with the reenabled skill";
    assert_eq!(tell(&host, &bot, &done, resume).await["reopened"], true);
    let resumed =
        wait(resume, async || thread_prompts(&host, &bot).into_iter().find(|p| text(p).contains(resume))).await;
    assert_eq!(resumed["session"], session);
    let pending: i64 = db.query_row("SELECT count(*) FROM fixture_skill_reenable", [], |r| r.get(0)).unwrap();
    assert_eq!(pending, 0, "the skill was reenabled when the frozen snapshot recorded compaction");
    let (opening, rest) = text(&resumed).split_once("</bot_profile>").unwrap();
    assert!(opening.contains("Your context was summarized") && !opening.contains(SKILL), "{opening}");
    assert!(rest.contains("<skills_update>") && rest.contains(SKILL), "missing refreshed skill list: {rest}");
}

#[tokio::test]
async fn a_task_revokes_a_skill_delivered_by_an_unanswered_load_after_a_host_crash() {
    revoke_skill_after_unanswered_reopen("standard defer-system", "session/load").await;
}

#[tokio::test]
async fn a_task_revokes_a_skill_delivered_by_an_unanswered_resume_after_a_host_crash() {
    revoke_skill_after_unanswered_reopen("standard resume-only defer-system", "session/resume").await;
}

async fn revoke_skill_after_unanswered_reopen(options: &str, method: &str) {
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", options).await;
    host.call(
        "chatCall",
        json!({"botId": bot, "name": "save_skill",
            "arguments": {"name": "A", "description": "Old steps.", "instructions": "1. Check."}}),
    )
    .await;
    host.reply(&bot, "ADD Ship it|Finish the release").await;
    let done = task(&host, &bot, TITLE, "done").await;
    let [initial] = task_prompts(&host, &bot, TITLE).try_into().unwrap();
    let session = initial["session"].as_str().unwrap();
    let db =
        rusqlite::Connection::open_with_flags(host.home.join("codync.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    let snapshot = || -> Value {
        let raw: String =
            db.query_row("SELECT v FROM kv WHERE k = ?1", [format!("context.{bot}.{session}")], |r| r.get(0)).unwrap();
        serde_json::from_str(&raw).unwrap()
    };
    let frozen = snapshot();
    let frozen_skills = frozen["systemIdentity"]["skills_brief"].as_str().unwrap();
    assert!(frozen_skills.contains("- A: Old steps."));
    let (before_skills, after_skills) = frozen["system"]
        .as_str()
        .unwrap()
        .split_once(&format!("\n\n<bot_skills>\n{frozen_skills}\n</bot_skills>"))
        .unwrap();

    disable_skills(&host, &bot).await;
    assert_eq!(tell(&host, &bot, &done, "withdraw A").await["reopened"], true);
    let done = result(&host, &bot, TITLE, "Thread withdraw A:").await;
    let settled = snapshot();
    assert_eq!(settled["announced"]["skills_brief"], "");
    assert_eq!(settled["confirmedTaskSkills"], "");
    assert!(settled.get("pendingTaskSkills").is_none());

    enable_skill(&host, &bot).await;
    let apply = flag(&host, &bot, &format!("apply-system-{session}"));
    let gate = flag(&host, &bot, &format!("hold-load-{session}"));
    assert_eq!(tell(&host, &bot, &done, "try to use B").await["reopened"], true);
    let delivered = wait("the fixture to save B before replying to reopen", async || {
        host.log(&bot, "standard_sessions.jsonl")
            .into_iter()
            .find(|event| event["session"] == session && event["method"] == method && event["gate"] == "initial")
    })
    .await;
    let system = delivered["system"].as_str().unwrap();
    assert_eq!(delivered["activeSystem"], system, "the agent saved this opening before it replied");
    let wire_skills = system.strip_prefix(before_skills).unwrap().strip_suffix(after_skills).unwrap();
    let wire_skills = wire_skills.strip_prefix("\n\n<bot_skills>\n").unwrap().strip_suffix("\n</bot_skills>").unwrap();
    let [heading, entry]: [&str; 2] = wire_skills.lines().collect::<Vec<_>>().try_into().unwrap();
    assert_eq!(heading, frozen_skills.lines().next().unwrap());
    assert!(entry.starts_with(SKILL), "{entry}");
    assert!(!thread_prompts(&host, &bot).iter().any(|p| text(p).contains("try to use B")));
    let interrupted = snapshot();

    disable_skills(&host, &bot).await;
    host.crash();
    host.restart(|_| {
        std::fs::remove_file(apply).unwrap();
        std::fs::remove_file(gate).unwrap();
    })
    .await;

    let resumed = prompt(&host, &bot, "Codync restarted on this computer").await;
    assert_eq!(resumed["session"], session);
    assert_ne!(resumed["pid"], delivered["pid"]);
    let reopened = host
        .log(&bot, "standard_sessions.jsonl")
        .into_iter()
        .find(|e| e["session"] == session && e["method"] == method && e["pid"] == resumed["pid"])
        .unwrap();
    assert_eq!(reopened["system"], format!("{before_skills}{after_skills}"));
    assert_eq!(reopened["activeSystem"], delivered["system"], "the adapter still has B after the restart");
    assert!(
        text(&resumed).contains("\nSkills: none.\n</skills_update>"),
        "the agent kept B in the session opening, but got no withdrawal on {method}: {resumed}"
    );
    assert_eq!(interrupted["system"], frozen["system"]);
    assert_eq!(interrupted["announced"], settled["announced"]);
    assert_eq!(interrupted["confirmedTaskSkills"], "");
    assert!(interrupted.get("pendingTaskSkills").is_none(), "no ACP response yet");
    assert_eq!(
        interrupted["taskSkillsUncertain"], true,
        "uncertainty must already be durable when B reaches the agent"
    );

    let finished = task(&host, &bot, TITLE, "done").await;
    let again = "check after revoking B";
    assert_eq!(tell(&host, &bot, &finished, again).await["reopened"], true);
    result(&host, &bot, TITLE, &format!("Thread {again}:")).await;
    let repeated = prompt(&host, &bot, again).await;
    assert_eq!(repeated["session"], session);
    assert!(!text(&repeated).contains("<skills_update>"), "don't repeat an acknowledged withdrawal");
    let confirmed = snapshot();
    assert_eq!(confirmed["system"], frozen["system"]);
    assert_eq!(confirmed["systemIdentity"], frozen["systemIdentity"]);
    assert_eq!(confirmed["confirmedTaskSkills"], "");
    assert!(confirmed.get("pendingTaskSkills").is_none());
    assert!(confirmed.get("taskSkillsUncertain").is_none());
}

#[tokio::test]
async fn a_task_revokes_an_unacknowledged_skill_after_a_host_crash() {
    let mut host = Host::start().await;
    let (bot, done, opening) = setup_task(&host).await;
    let session = &opening["session"];
    enable_skill(&host, &bot).await;
    let interrupted = "read B HOLD:crash_delivery";
    assert_eq!(tell(&host, &bot, &done, interrupted).await["reopened"], true);
    let received = prompt(&host, &bot, interrupted).await;
    assert_eq!(&received["session"], session);
    assert!(text(&received).contains("<skills_update>") && text(&received).contains(SKILL), "{received}");
    let overlay = host.workspace(&bot).join(format!("fixture-skills-{}", session.as_str().unwrap()));
    wait("the fixture to apply B", async || {
        std::fs::read_to_string(&overlay).ok().filter(|skills| skills.contains(SKILL))
    })
    .await;
    disable_skills(&host, &bot).await;
    let working = task(&host, &bot, TITLE, "working").await;
    assert_eq!(working["thread"], done["thread"]);
    assert!(!host.workspace(&bot).join("release-crash_delivery").exists());
    host.crash();
    host.restart(|_| {}).await;

    let resumed = prompt(&host, &bot, "Codync restarted on this computer").await;
    assert_eq!(&resumed["session"], session);
    assert_ne!(resumed["pid"], received["pid"]);
    assert!(host.log(&bot, "standard_sessions.jsonl").iter().any(|event| {
        event["method"] == "session/load" && &event["session"] == session && event["pid"] == resumed["pid"]
    }));
    let finished = task(&host, &bot, TITLE, "done").await;
    assert_eq!(finished["thread"], done["thread"]);
    let again = "check after the host restart";
    assert_eq!(tell(&host, &bot, &finished, again).await["reopened"], true);
    result(&host, &bot, TITLE, &format!("Thread {again}:")).await;
    let checked = prompt(&host, &bot, again).await;
    assert_eq!(&checked["session"], session);
    let counts = [&received, &resumed, &checked].map(|p| text(p).matches("<skills_update>").count());
    eprintln!("task crash: reapplied session {session} on a new fixture process, skill updates {counts:?}");
    assert_eq!(counts, [1, 1, 0]);
    assert!(text(&resumed).contains("\nSkills: none.\n</skills_update>"), "{resumed}");
    assert!(std::fs::read_to_string(overlay).unwrap().ends_with("\nSkills: none."));
}
