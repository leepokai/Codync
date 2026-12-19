//! Another computer's screen (the `screen` grant): `remote_screen_tools` and `remote_screen` at home become
//! `screen_tools` / `screen` calls there, run by that computer's own computer use (`screen::computer_elsewhere`) under
//! its computer lock, held as `<bot>@<home computer's key>`. Screenshots travel as the call's data, never inside its
//! answer (one frame holds at most 1 MiB). When the bot's turn ends at home, a `screen_release` call gives that screen
//! back at once; otherwise its hold lapses 20 s after the last call.

use super::files::{Answer, Data};
use super::jobs::Owner;
use crate::LockExt;
use crate::hub::Hub;
use crate::network::calls::{self, Ask, Op};
use base64::Engine as _;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The lock's name for a bot of another computer: one session per bot and computer, whatever its turn.
pub fn session(owner: &Owner) -> String {
    format!("{}@{}", owner.bot, owner.computer_id)
}

/// `screen_tools {looksOnly?}`: this computer's computer tools for another computer's bot.
pub async fn tools(hub: &Arc<Hub>, args: &Value) -> Answer {
    let tools = crate::screen::computer_tools_elsewhere(hub, args["looksOnly"] == true).await;
    Answer::of(tools, String::new())
}

/// `screen {tool, args, looksOnly?}`: runs one, its images moved into the answer's data
/// (`{"type": "image", "mimeType", "dataLength"}` in their place, in order).
pub async fn run(hub: &Arc<Hub>, owner: &Owner, computer: &str, args: &Value) -> anyhow::Result<Answer> {
    let tool = args["tool"].as_str().filter(|t| !t.is_empty()).ok_or_else(|| anyhow::anyhow!("`tool` is required"))?;
    let session = session(owner);
    let name = format!("{} on {computer}", owner.bot);
    let who = crate::screen::Elsewhere { session: &session, name: &name, looks_only: args["looksOnly"] == true };
    let mut result = crate::screen::computer_elsewhere(hub, &who, tool, args["args"].clone()).await?;
    let data = take_images(&mut result);
    Ok(Answer { result, data: if data.is_empty() { Data::None } else { Data::Bytes(data) }, target: tool.to_owned() })
}

/// Moves every image's bytes out of `result`'s content, in order.
fn take_images(result: &mut Value) -> Vec<u8> {
    let mut data = Vec::new();
    for item in result["content"].as_array_mut().into_iter().flatten().filter(|i| i["type"] == "image") {
        let bytes = item["data"].as_str().and_then(|d| base64::engine::general_purpose::STANDARD.decode(d).ok());
        let bytes = bytes.unwrap_or_default();
        *item = json!({"type": "image", "mimeType": item["mimeType"], "dataLength": bytes.len()});
        data.extend(bytes);
    }
    data
}

/// Puts the images `take_images` moved out back into `result`, from `data`.
pub fn put_images(result: &mut Value, data: &[u8]) {
    let mut at: usize = 0;
    for item in result["content"].as_array_mut().into_iter().flatten().filter(|i| i["type"] == "image") {
        let len = usize::try_from(item["dataLength"].as_u64().unwrap_or_default()).unwrap_or(usize::MAX);
        let Some(bytes) = data.get(at..at.saturating_add(len)) else { break };
        at += len;
        *item = json!({"type": "image", "mimeType": item["mimeType"],
            "data": base64::engine::general_purpose::STANDARD.encode(bytes)});
    }
}

/// `screen_release`: the caller's turn ended at home; the screen goes back if it held it.
pub fn release(hub: &Hub, owner: &Owner) {
    hub.screen.release(&session(owner));
}

/// The screens a computer's bots of other computers may no longer use (their grant lost `screen`, or went): one held
/// is given back.
pub fn recheck(hub: &Hub, computer_id: &str) {
    let Some(holding) = hub.screen.holding() else { return };
    let Some(bot) = holding.strip_suffix(&format!("@{computer_id}")) else { return };
    let owner = Owner { computer_id: computer_id.to_owned(), bot: bot.to_owned() };
    if !super::grant_of(hub, &owner).is_some_and(|g| g.screen) {
        hub.screen.release(&holding);
    }
}

/// The computers whose screen each home session (a bot's or thread's id) used in its turn.
static USED: Mutex<Option<HashMap<String, HashSet<String>>>> = Mutex::new(None);

/// Home side: `session` used `computer`'s screen in this turn.
pub fn used(session: &str, computer: &str) {
    USED.locked().get_or_insert_default().entry(session.to_owned()).or_default().insert(computer.to_owned());
}

/// Home side: `session`'s turn ended or stopped; each screen it used is given back there now (`Hub::end_turn`).
pub fn turn_ended(hub: &Hub, session: &str) {
    let Some(computers) = USED.locked().as_mut().and_then(|used| used.remove(session)) else { return };
    let (Some(hub), Ok(runtime)) = (hub.me(), tokio::runtime::Handle::try_current()) else { return };
    let caller = super::computers::caller(&hub, session, "");
    runtime.spawn(async move {
        for computer in computers {
            let ask = Ask { limit: Duration::from_secs(10), ..Ask::new(caller.clone(), Op::ScreenRelease, json!({})) };
            if let Err(error) = calls::ask(&hub, &computer, ask).await {
                tracing::debug!(
                    error = format!("{error:#}"),
                    "couldn't give another computer's screen back: its hold lapses"
                );
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshots_travel_as_data_and_come_back_in_place() {
        let png = base64::engine::general_purpose::STANDARD.encode([1u8, 2, 3]);
        let jpg = base64::engine::general_purpose::STANDARD.encode([9u8; 5]);
        let mut result = json!({"content": [
            {"type": "text", "text": "Safari"},
            {"type": "image", "mimeType": "image/png", "data": png},
            {"type": "image", "mimeType": "image/jpeg", "data": jpg},
        ]});
        let original = result.clone();
        let data = take_images(&mut result);
        assert_eq!(data.len(), 8);
        assert!(result.to_string().len() < 200 && result["content"][1].get("data").is_none());
        put_images(&mut result, &data);
        assert_eq!(result, original);
    }
}
