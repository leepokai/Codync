//! `message_bot` (`botId`, `message`), what `send_message` was called for agents that aren't Codync bots before 2.65.0.
//! It is listed nowhere, but callers that read their tools before this host was updated still use it: a coding agent's
//! open session, whose `codync-host mcp network` lists them once as it starts, and a Codync cloud not deployed yet.
//! `assistant_tool` counts them under the old name; this file goes once nobody calls it.

use crate::chat::work::SEND;
use serde_json::{Value, json};
use std::borrow::Cow;

pub(crate) const MESSAGE_BOT: &str = "message_bot";

/// The call as this host takes it.
pub(super) fn current<'a>(tool: &'a str, args: &'a Value) -> (&'a str, Cow<'a, Value>) {
    if tool != MESSAGE_BOT {
        return (tool, Cow::Borrowed(args));
    }
    let to = format!("bot:{}", args["botId"].as_str().unwrap_or_default().trim());
    let text = args["message"].as_str().unwrap_or_default();
    (SEND, Cow::Owned(json!({"to": to, "text": text, "replyTo": args["replyTo"].as_str()})))
}
