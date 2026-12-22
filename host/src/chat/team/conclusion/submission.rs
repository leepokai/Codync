//! `report_conclusion`: what a fork hands its own chat or thread, which hears it once the round is over
//! (`rounds::submit`). It is kept with the page, where the other side reads it too.
use super::MAX_BYTES;
use crate::hub::Hub;
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Submission {
    text: String,
    topic: Option<String>,
}

pub fn tool() -> Value {
    json!({
        "name": "report_conclusion",
        "description": "Only during your turn in a conversation (with another bot, a thread or someone outside): hand your own chat, or your thread, what it should know of this talk. It hears that once the talk is over; calling this again replaces what you handed before. It answers nobody here and ends nothing. It is kept with the conversation, where the other side reads it too, so leave out what is private to your own chat.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "text": {"type": "string", "minLength": 1, "description": "What your own chat should know, in your words."},
                "topic": {"type": "string", "maxLength": 80, "description": "What this talk is about, in a few words: the conversation goes by it."},
            },
            "required": ["text"],
            "additionalProperties": false,
        },
    })
}

pub fn submit(hub: &Hub, side: &str, args: &Value) -> Result<Value> {
    let result = record(hub, side, args);
    let properties = json!({"outcome": if result.is_ok() { "accepted" } else { "rejected" }});
    crate::analytics::capture(
        hub,
        crate::analytics::Event::ConclusionSubmitted,
        properties.as_object().cloned().unwrap_or_default(),
    );
    result
}

fn record(hub: &Hub, side: &str, args: &Value) -> Result<Value> {
    let Submission { text, topic } =
        serde_json::from_value(args.clone()).map_err(|_| anyhow::anyhow!("expected text and optional topic"))?;
    let text = text.trim();
    ensure!(!text.is_empty() && text.len() <= MAX_BYTES, "text must be nonempty and at most {MAX_BYTES} bytes");
    ensure!(
        topic.as_ref().is_none_or(|t| !t.trim().is_empty() && t.chars().count() <= 80 && !t.contains(char::is_control)),
        "topic must be one line of at most 80 characters"
    );
    crate::chat::rounds::submit(hub, side, text.to_owned(), topic)?;
    Ok(json!({"submitted": true, "note": "Your own chat hears it once this talk is over."}))
}
