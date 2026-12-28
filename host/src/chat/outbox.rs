//! How a bot talks to the user, Grok Bot's way: in its chat the user sees
//! only the messages the bot sends with the built-in `chat` MCP server's `send_message`,
//! each one its own bubble. What the agent writes as its reply stays in the trace, unless
//! it sent nothing in the turn: then its last text becomes the reply, as before.

use crate::agent::bot::{Cmd, Handed, Handover, hand_over};
use crate::hub::Hub;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

/// The tool that shares a file with the user.
pub const SEND_FILE: &str = "send_file";

/// How to talk to the user: part of every bot's instructions (`context`).
pub const INSTRUCTIONS: &str = "In your chat with the user, the user sees only what you send with send_message to user; \
text you write as your reply never reaches them. Send a message whenever you have something worth telling them: \
short and plain, one thought per message, in the user's language. Lead with the result, then what needs the user. \
Use send_file(path, name?) to share a generated regular file (any type, up to 100 MiB); a local path in text is not a download. To speak your message, send_file(path, text) with the voice note's audio and the message: it plays at the top of that message. Don't send just to acknowledge, to say you started or are still working, or to repeat yourself. \
For something the user will read as a whole or come back to (a report, plan, comparison, tracker or dashboard), make an Artifact \
instead of a long message: write one self-contained HTML file (inline CSS and JS; it may load libraries from a CDN) and \
publish_artifact(path, title). It shows as a card in your chat and in its Library. To change an artifact, edit a copy of its HTML and \
publish_artifact(path, artifact: its id), with notify: false when the change needs no new card in your chat (a routine refresh of a tracker); never make a second artifact for the same thing. list_artifacts shows your artifacts and where each one's HTML is. \
Reactions are rare: react(emoji) only where a person would (❤️ to thanks, 👍 to a plain OK, 🎉 to big news, 😂 to a real joke), \
never to a question or a request. When a message needs no words, the reaction is the whole reply; when it needs neither, \
end your turn by replying exactly \"(pass)\".";
/// What a thread's `chat` server tells it: its last message is what it hands back, so only how to share and ask.
const THREAD_INSTRUCTIONS: &str = "Your last message is what you hand back. Use send_file(path, name?) to share a \
generated regular file (any type, up to 100 MiB) with the user; a local path in text is not a download. For something \
the user will read as a whole or come back to (a report, plan or comparison), write one self-contained HTML file \
(inline CSS and JS; it may load libraries from a CDN) and publish_artifact(path, title); to change it, edit a copy of \
its HTML and publish_artifact(path, artifact: its id). list_artifacts shows the bot's artifacts and where each one's \
HTML is.";

/// What the `chat` server tells a bot's own sessions: every one of them holds the bot's instructions, whose Messages
/// paragraph is [`instructions`]`(false)` word for word (`context::render_bot`), so it isn't said twice.
pub const BOT_SERVER: &str =
    "Codync's chat tools: when and how to use them is in the Messages part of your instructions.";

/// The rules of talking in a chat, a thread's (`thread`) or the bot's ([`INSTRUCTIONS`]), plus how to ask the user
/// to choose: a thread's `chat` server's instructions, and the Messages paragraph of the bot's own.
pub fn instructions(thread: bool) -> String {
    let own = if thread { THREAD_INSTRUCTIONS } else { INSTRUCTIONS };
    // The checklist shows above the bot's own message box, so a thread isn't told about it.
    let plan = if thread { String::new() } else { format!(" {}", crate::chat::plan::INSTRUCTIONS) };
    format!("{own} {}{plan}", crate::chat::decision::INSTRUCTIONS)
}

/// Longest message accepted, in bytes.
const MAX_MESSAGE_BYTES: usize = 32 * 1024;
/// How long the bot's actor has to take the message.
const DELIVERY_TIMEOUT: Duration = Duration::from_secs(10);
/// `reply_to` in the send tools' input schemas.
const REPLY_TO: &str = "Optional: the id of a message in this chat to quote above yours, so a late answer shows what it answers. \
In your own chat a user message reaches you with its id (the id of its user_message tag); in a group's room each \
room_message tag carries its message's id. search_history returns older ones, yours included. \
Leave it out when you answer the message you were just sent.";

pub fn tools() -> Value {
    json!([{
        "name": "send_message",
        "description": "Send one message. user posts only here (a thread stays in its own window). bot:<address> asks another bot, or your own when you are one of its threads. thread:<taskId> from work_status asks a thread of your bot's or tells it something: a copy of it reads that and answers, and its work goes on as it was. Several addresses in one call ask all of them the same: they answer at the same time and you read all of it in one turn. group:<id> puts your words in a group you are in and asks nobody; bot:<id> beside it asks that member there. What a task should do changes only with update_task, one that ended too. Replies arrive later, never wait or poll.",
        "inputSchema":{"type":"object","additionalProperties":false,"required":["to","text"],"properties":{
            "to":{"type":"string","description":"user, bot:<list_bots id>, thread:<work_status taskId> or group:<list_bots id>. Several, separated by commas, get the same message."},
            "text":{"type":"string","minLength":1},
            "quote":{"type":"string","description":REPLY_TO},
            "replyTo":{"type":"string","description":"Answer the open request with this id in its conversation."}
        }},
        "annotations":{"readOnlyHint":false,"idempotentHint":false},
        "_meta":{"anthropic/alwaysLoad":true},
    }, {
        "name": SEND_FILE,
        "description": "Share one regular file with the user in the chat you are answering (your own chat, or the group's room). Any file type, including empty files, up to 100 MiB. The host saves an immutable copy. Paths are absolute or relative to your working directory. With text, the file is a voice note (mp3, m4a, wav or aac, up to 20 MiB) that plays at the top of that message, which counts as one you sent. A successful response means the file message was published; do not repeat it.",
        "inputSchema": {"type": "object", "properties": {
            "path": {"type": "string"},
            "name": {"type": "string", "description": "Optional display filename, without folders."},
            "text": {"type": "string", "description": "Optional message (Markdown) the voice note belongs to."},
            "reply_to": {"type": "string", "description": REPLY_TO},
        }, "required": ["path"]},
        "annotations": {"readOnlyHint": false, "idempotentHint": false},
    }, crate::chat::decision::tool()])
}

pub async fn call(hub: &Arc<Hub>, bot: &str, name: &str, args: &Value) -> Result<Value> {
    if name == SEND_FILE {
        return send_file(hub, bot, args).await;
    }
    if name == crate::chat::reactions::TOOL {
        let (emoji, to) =
            (args["emoji"].as_str().unwrap_or_default().to_owned(), args["to"].as_str().map(str::to_owned));
        deliver(hub, bot, Handed::Reaction, |reply| Cmd::React { emoji, to, reply }).await?;
        return Ok(json!({"reacted": true}));
    }
    if name != "send_message" {
        bail!("unknown chat tool: {name}");
    }
    let text = message_text(args["text"].as_str().unwrap_or_default())?;
    let (quote, sent) = reply_quote(hub, &landing(hub, bot, bot.to_owned()), args);
    deliver(hub, bot, Handed::Message, |reply| Cmd::SendToUser { text, quote, reply }).await?;
    Ok(sent)
}

/// The id a send tool's `reply_to` names, if it names one.
pub fn reply_to(args: &Value) -> Option<&str> {
    args["reply_to"].as_str().map(str::trim).filter(|id| !id.is_empty())
}

/// The chat `bot`'s message lands in: the room its group chat answers, else `chat`.
fn landing(hub: &Hub, bot: &str, chat: String) -> String {
    crate::chat::group::chats::answering(hub, bot).map_or(chat, |group| group.id)
}

/// `reply_to`'s quote (`replies::quote`) of a message in `chat`, where the bot's message lands, and what the tool
/// answers: a message it can't quote (unknown, deleted, not in that chat) still goes out, without the quote, and the
/// answer warns the bot.
fn reply_quote(hub: &Hub, chat: &str, args: &Value) -> (Option<Value>, Value) {
    let Some(id) = reply_to(args) else { return (None, json!({"sent": true})) };
    match crate::chat::replies::quote(&hub.store, chat, id, None) {
        Ok(quote) => (Some(quote), json!({"sent": true})),
        Err(e) => (None, json!({"sent": true, "warning": format!("sent without a quote: can't quote {id} ({e:#})")})),
    }
}

/// A message for the user, trimmed: nonempty and at most `MAX_MESSAGE_BYTES`.
fn message_text(text: &str) -> Result<String> {
    let text = text.trim();
    if text.is_empty() || text.len() > MAX_MESSAGE_BYTES {
        bail!("text must be nonempty and at most {MAX_MESSAGE_BYTES} bytes");
    }
    Ok(text.to_owned())
}

/// Hands the bot's actor a command for its running turn and waits for its answer.
async fn deliver(hub: &Hub, bot: &str, handed: Handed, cmd: impl FnOnce(Handover<()>) -> Cmd) -> Result<()> {
    hand_over(hub, bot, handed, DELIVERY_TIMEOUT, cmd).await
}

struct CancelCopy(Arc<std::sync::atomic::AtomicBool>);
impl Drop for CancelCopy {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Release);
    }
}

async fn send_file(hub: &Arc<Hub>, bot: &str, args: &Value) -> Result<Value> {
    let path = args["path"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| anyhow!("path is required"))?;
    let name = match args.get("name") {
        Some(value) => Some(crate::chat::files::name(value.as_str().ok_or_else(|| anyhow!("name must be a string"))?)?),
        None => None,
    };
    let text = match args.get("text") {
        Some(value) => Some(message_text(value.as_str().ok_or_else(|| anyhow!("text must be a string"))?)?),
        None => None,
    };
    // A group chat's file shows in its room, a thread's in its bot's chat (`Actor::add_for_user`): the chat it quotes
    // from.
    let (quote, sent) = reply_quote(hub, &landing(hub, bot, crate::chat::work::owner(&hub.store, bot)), args);
    let guard = CancelCopy(Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let cancelled = guard.0.clone();
    hand_over(hub, bot, Handed::File, Duration::from_mins(1), |reply| Cmd::SendFile {
        path: path.to_owned(),
        name,
        text,
        quote,
        cancelled,
        reply,
    })
    .await?;
    Ok(sent)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Issue #402: a bot can reply-quote a message, so `send_message` and `send_file` take an optional quote id.
    #[test]
    fn send_tools_take_an_optional_quote() {
        let tools = tools();
        for (name, field) in [("send_message", "quote"), (SEND_FILE, "reply_to")] {
            let tool = tools.as_array().into_iter().flatten().find(|t| t["name"] == name).expect("tool is listed");
            let schema = &tool["inputSchema"];
            assert_eq!(schema["properties"][field]["type"], "string", "{name} takes {field}");
            assert!(
                !schema["required"].as_array().into_iter().flatten().any(|r| r == field),
                "{name}'s {field} is optional"
            );
        }
    }
}
