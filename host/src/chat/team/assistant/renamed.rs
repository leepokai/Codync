//! The names `send_message` replaced for agents that aren't Codync bots, before 2.65.0: `message_bot` (`botId`,
//! `message`) and `thread_send` (`botId`, `taskId`, `message`, `mode`). They are listed nowhere, but callers that read
//! their tools before this host was updated still use them: a coding agent's open session, whose `codync-host mcp
//! network` lists them once as it starts, a hosted assistant's saved tool list, and a Codync cloud not deployed yet.
//! `assistant_tool` counts them under the old name; this file goes once nobody calls them.

use crate::chat::work::{SEND, external};
use crate::hub::Hub;
use serde_json::{Value, json};
use std::borrow::Cow;

const MESSAGE_BOT: &str = "message_bot";
const THREAD_SEND: &str = "thread_send";

/// On a `thread_update` that came as `thread_send`: a thread the caller didn't start is asked instead of refused.
pub(crate) const OR_ASK: &str = "orAsk";

/// Whether `tool` is one of the old names.
pub(crate) fn is_old_name(tool: &str) -> bool {
    [MESSAGE_BOT, THREAD_SEND].contains(&tool)
}

/// The call as this host takes it.
pub(super) fn current<'a>(hub: &Hub, tool: &'a str, args: &'a Value) -> (&'a str, Cow<'a, Value>) {
    let text = args["message"].as_str().unwrap_or_default();
    let named = |field: &str| args[field].as_str().unwrap_or_default().trim();
    let call = match tool {
        MESSAGE_BOT => {
            json!({"to": format!("bot:{}", named("botId")), "text": text, "replyTo": args["replyTo"].as_str()})
        }
        // Into the work of a thread an app started, if the caller did; else it is asked as any other (`OR_ASK`).
        THREAD_SEND
            if external::target(hub, named("botId"), named("taskId")).is_some_and(|t| t.started_by.is_some()) =>
        {
            let call = json!({
                "botId": named("botId"), "taskId": named("taskId"), "text": text,
                "clientRequestId": args["clientRequestId"].as_str(), "accessLimit": args["accessLimit"].as_str(),
                OR_ASK: true,
            });
            return ("thread_update", Cow::Owned(call));
        }
        THREAD_SEND => {
            json!({
                "to": format!("thread:{}", named("taskId")), "text": text,
                "clientRequestId": args["clientRequestId"].as_str(), "accessLimit": args["accessLimit"].as_str(),
            })
        }
        _ => return (tool, Cow::Borrowed(args)),
    };
    (SEND, Cow::Owned(call))
}
