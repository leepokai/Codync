//! The agent's own `/` commands, through a real host and a fixture agent that lists some: the apps get the list
//! with the bot, and a message that starts with one reaches the agent as typed, so the agent runs it.

use common::host::Host;
use serde_json::json;

#[tokio::test]
async fn an_agents_commands_are_listed_and_a_message_with_one_goes_as_typed() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Commands", "commands_agent.py", "").await;

    // The list comes with the session the first message opens, in time for that message.
    host.reply(&bot, "/review the last commit").await;
    assert_eq!(host.prompts(&bot), ["/review the last commit"], "nothing in front of the command");
    let sync = host.snapshot().await;
    assert_eq!(
        common::bot(&sync, &bot)["agentCommands"],
        json!([
            {"name": "review", "description": "Review the changes", "hint": "what to look at", "source": "command"},
            {"name": "compact", "description": "Summarize the conversation", "source": "command"},
        ])
    );

    // The profile the command went without comes with the next message.
    host.reply(&bot, "thanks").await;
    let prompts = host.prompts(&bot);
    assert!(prompts[1].starts_with("<bot_profile>") && prompts[1].ends_with("thanks\n</user_message>"), "{prompts:?}");

    host.reply(&bot, "/compact").await;
    assert_eq!(host.prompts(&bot)[2], "/compact");

    let installed = host
        .call("installSkill", json!({"name": "Review", "description": "Read the notes.", "instructions": "Read."}))
        .await;
    assert_eq!(installed["skill"]["id"], "review");
    assert_eq!(
        common::bot(&host.snapshot().await, &bot)["agentCommands"],
        json!([{"name": "compact", "description": "Summarize the conversation", "source": "command"}])
    );
    host.reply(&bot, "/review the notes").await;
    let prompts = host.prompts(&bot);
    assert!(prompts[3].contains("<codync_note kind=\"skill\">\nThe user picked the \"Review\" skill"), "{prompts:?}");
    assert!(prompts[3].contains("first and follow it.\n</codync_note>\nthe notes\n</user_message>"), "{prompts:?}");
}

#[tokio::test]
async fn a_reopened_session_keeps_the_commands_the_agent_lists_while_it_loads() {
    if common::python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Commands", "commands_agent.py", "").await;
    host.reply(&bot, "hello").await;

    // The agent lists other commands now, and says so while it replays the session the host reopens.
    let listed = json!([{"name": "outline", "description": "Outline the work"}]);
    std::fs::write(host.workspace(&bot).join("commands.json"), listed.to_string()).unwrap();
    host.restart(|_| {}).await;
    host.reply(&bot, "/outline the release").await;
    assert_eq!(host.requests(&bot, "session/load").len(), 1, "the session was reopened");
    assert_eq!(host.prompts(&bot).last().unwrap(), "/outline the release", "the new command goes as typed");
    let shown = json!([{"name": "outline", "description": "Outline the work", "source": "command"}]);
    assert_eq!(common::bot(&host.snapshot().await, &bot)["agentCommands"], shown);
}

#[tokio::test]
async fn the_agents_own_skill_later_in_a_message_is_read_from_its_file() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Skills", "commands_agent.py", "skills").await;
    host.reply(&bot, "hello").await;
    let sync = host.snapshot().await;
    assert_eq!(
        common::bot(&sync, &bot)["agentCommands"][0],
        json!({"name": "tidy", "description": "Tidy up the text", "skill": true, "source": "skill"}),
        "a skill Codync found the file of"
    );
    assert!(common::bot(&sync, &bot)["agentCommands"][1].get("skill").is_none(), "a plain command isn't one");

    // Later in the text the agent is told to read it first; the words stay as written.
    host.reply(&bot, "fix this /tidy please").await;
    let file = host.workspace(&bot).join(".agents/skills").join("tidy").join("SKILL.md");
    let asked = host.prompts(&bot).last().unwrap().clone();
    let line = format!(
        "<codync_note kind=\"skill\">\nThe user picked the \"tidy\" skill for this message. Read {} first",
        file.display()
    );
    assert!(asked.contains(&line), "{asked}");
    assert!(asked.ends_with("fix this /tidy please\n</user_message>"), "{asked}");

    // Leading, it is the agent's own command and goes as typed.
    host.reply(&bot, "/tidy the notes").await;
    assert_eq!(host.prompts(&bot).last().unwrap(), "/tidy the notes");
}
