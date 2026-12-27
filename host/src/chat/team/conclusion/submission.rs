//! `report_conclusion`: what a fork hands its own chat or thread, which reads it with its next turn, or at once
//! (`rounds::submit`). It is kept with the page, where the other side reads it too.
use super::MAX_BYTES;
use crate::chat::rounds::Handing;
use crate::hub::Hub;
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Submission {
    text: String,
    topic: Option<String>,
    #[serde(default)]
    now: bool,
}

pub fn tool() -> Value {
    json!({
        "name": "report_conclusion",
        "description": "Only during your turn in a conversation (with another bot, a thread or someone outside): hand your own chat, or your thread, what it should know of this talk. It reads that with its next turn, or at once with now. Call it for each thing it should know, as soon as you know it; every call is a conclusion of its own, so say each thing once. It answers nobody here and ends nothing. It is kept with the conversation, where the other side reads it too, so leave out what is private to your own chat.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "text": {"type": "string", "minLength": 1, "description": "What your own chat should know, in your words: what was found or settled, what was ruled out, and how certain it is."},
                "topic": {"type": "string", "maxLength": 80, "description": "What this talk is about, in a few words: the conversation goes by it."},
                "now": {"type": "boolean", "description": "true: your chat reads it at once, as when it or the user waits for it. Leave it out when it can wait for the next turn there."},
            },
            "required": ["text"],
            "additionalProperties": false,
        },
    })
}

pub fn submit(hub: &Hub, side: &str, args: &Value) -> Result<Value> {
    let result = record(hub, side, args);
    let now = args["now"] == true;
    let properties = json!({"outcome": if result.is_ok() { "accepted" } else { "rejected" }, "now": now});
    crate::analytics::capture(
        hub,
        crate::analytics::Event::ConclusionSubmitted,
        properties.as_object().cloned().unwrap_or_default(),
    );
    result
}

fn record(hub: &Hub, side: &str, args: &Value) -> Result<Value> {
    let Submission { text, topic, now } =
        serde_json::from_value(args.clone()).map_err(|_| anyhow::anyhow!("expected text, optional topic and now"))?;
    let text = text.trim();
    ensure!(!text.is_empty() && text.len() <= MAX_BYTES, "text must be nonempty and at most {MAX_BYTES} bytes");
    ensure!(
        topic.as_ref().is_none_or(|t| !t.trim().is_empty() && t.chars().count() <= 80 && !t.contains(char::is_control)),
        "topic must be one line of at most 80 characters"
    );
    crate::chat::rounds::submit(hub, side, Handing { text: text.to_owned(), topic, now })?;
    let note = if now { "Your own chat reads it now." } else { "Your own chat reads it with its next turn." };
    Ok(json!({"submitted": true, "note": note}))
}
