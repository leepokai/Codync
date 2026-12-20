//! Another computer's screen (the `screen` grant): `remote_screen_tools` and `remote_screen` at home become
//! `screen_tools` / `screen` calls there, run by that computer's own computer use (`screen::computer_elsewhere`) under
//! its computer lock, held per chat there (a bot's, or one of its threads') as `<bot>/<chat>@<home computer's key>`.
//! Screenshots travel as the call's data, never inside its answer (one frame holds at most 1 MiB). When the bot's turn
//! ends at home, a `screen_release` call gives that screen back at once; otherwise its hold lapses 20 s after the last
//! call.

use super::files::{Answer, Data};
use super::jobs::Owner;
use crate::LockExt;
use crate::hub::Hub;
use crate::network::calls::{self, Ask, Op};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;

/// The lock's name for a chat of another computer's bot (`chat`, its id there: the bot's own or a thread's), so two of
/// its threads wait for each other as two local sessions do; without one, one session for the whole bot.
pub fn session(owner: &Owner, chat: &Value) -> anyhow::Result<String> {
    let Some(chat) = chat.as_str() else { return Ok(format!("{}@{}", owner.bot, owner.computer_id)) };
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':');
    if chat.is_empty() || chat.len() > 128 || !chat.chars().all(plain) {
        anyhow::bail!("`chat` isn't a chat id");
    }
    Ok(format!("{}/{chat}@{}", owner.bot, owner.computer_id))
}

/// The bot a lock session of [`session`] belongs to, when it is one of `computer_id`'s.
fn bot_of<'a>(session: &'a str, computer_id: &str) -> Option<&'a str> {
    let held = session.strip_suffix(computer_id)?.strip_suffix('@')?;
    Some(held.rsplit_once('/').map_or(held, |(bot, _)| bot))
}

/// `screen_tools {looksOnly?}`: this computer's computer tools for another computer's bot.
pub async fn tools(hub: &Arc<Hub>, args: &Value) -> Answer {
    let tools = crate::screen::computer_tools_elsewhere(hub, args["looksOnly"] == true).await;
    Answer::of(tools, String::new())
}

/// `screen {tool, args, looksOnly?, chat?}`: runs one while `still` holds (its caller hasn't cancelled it), its images
/// moved into the answer's data (`{"type": "image", "mimeType", "dataLength"}` in their place, in order).
pub async fn run(
    hub: &Arc<Hub>,
    owner: &Owner,
    computer: &str,
    args: &Value,
    still: &(dyn Fn() -> bool + Sync),
) -> anyhow::Result<Answer> {
    let tool = args["tool"].as_str().filter(|t| !t.is_empty()).ok_or_else(|| anyhow::anyhow!("`tool` is required"))?;
    let session = session(owner, &args["chat"])?;
    let name = format!("{} on {computer}", owner.bot);
    // Its grant is read again while it waits for the screen, and once it has it.
    let still = || still() && super::grants::of(hub, &owner.computer_id, &owner.bot).is_some_and(|g| g.screen);
    let who = crate::screen::Elsewhere {
        session: &session,
        name: &name,
        looks_only: args["looksOnly"] == true,
        still: &still,
    };
    let ran = crate::screen::computer_elsewhere(hub, &who, tool, args["args"].clone()).await;
    // One whose grant lost `screen` meanwhile gives a screen it still holds back.
    recheck(hub, &owner.computer_id);
    let mut result = ran?;
    let data = take_images(&mut result);
    Ok(Answer { result, data: if data.is_empty() { Data::None } else { Data::Bytes(data) }, target: tool.to_owned() })
}

/// Moves every image's bytes out of `result`'s content, in order.
fn take_images(result: &mut Value) -> Vec<u8> {
    let mut data = Vec::new();
    for item in result["content"].as_array_mut().into_iter().flatten().filter(|i| i["type"] == "image") {
        let bytes = item["data"].as_str().and_then(|d| B64.decode(d).ok()).unwrap_or_default();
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
        *item = json!({"type": "image", "mimeType": item["mimeType"], "data": B64.encode(bytes)});
    }
}

/// `screen_release {chat?}`: the caller's turn ended at home; the screen goes back if it held it.
pub fn release(hub: &Hub, owner: &Owner, args: &Value) -> anyhow::Result<()> {
    hub.screen.release(&session(owner, &args["chat"])?);
    Ok(())
}

/// The screens a computer's bots of other computers may no longer use (their grant lost `screen`, or went): one held
/// is given back.
pub fn recheck(hub: &Hub, computer_id: &str) {
    let Some(holding) = hub.screen.holding() else { return };
    let Some(bot) = bot_of(&holding, computer_id) else { return };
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

/// The releases each home session's ended turns still have on their way (done once `true`).
static RELEASING: Mutex<Option<HashMap<String, watch::Receiver<bool>>>> = Mutex::new(None);

/// Home side: `session`'s turn ended or stopped; each screen it used is given back there now (`Hub::end_turn`).
pub fn turn_ended(hub: &Hub, session: &str) {
    let Some(computers) = USED.locked().as_mut().and_then(|used| used.remove(session)) else { return };
    let (Some(hub), Ok(runtime)) = (hub.me(), tokio::runtime::Handle::try_current()) else { return };
    let caller = super::computers::caller(&hub, session, "");
    let chat = session.to_owned();
    let done = releasing(&chat);
    runtime.spawn(async move {
        for computer in computers {
            let args = json!({"chat": chat});
            let ask = Ask { limit: Duration::from_secs(10), ..Ask::new(caller.clone(), Op::ScreenRelease, args) };
            if let Err(error) = calls::ask(&hub, &computer, ask).await {
                tracing::debug!(
                    error = format!("{error:#}"),
                    "couldn't give another computer's screen back: its hold lapses"
                );
            }
        }
        finished(&chat, &done);
    });
}

/// Home side: `session`'s turn ended with releases to send: its next call waits for them.
fn releasing(session: &str) -> watch::Sender<bool> {
    let (done, releasing) = watch::channel(false);
    RELEASING.locked().get_or_insert_default().insert(session.to_owned(), releasing);
    done
}

/// Home side: `session`'s releases of [`turn_ended`] were answered (or gave up).
fn finished(session: &str, done: &watch::Sender<bool>) {
    done.send_replace(true);
    // A later turn's end may have put its own in its place meanwhile: that one stays.
    let mine = done.subscribe();
    if let Some(releasing) = RELEASING.locked().as_mut() {
        releasing.retain(|s, r| s != session || !r.same_channel(&mine));
    }
}

/// Home side: waits until the releases `session`'s ended turns sent were answered, so a late one never gives back the
/// hold its next turn's call takes there (each at most its 10 s limit).
pub async fn released(session: &str) {
    let releasing = RELEASING.locked().as_ref().and_then(|r| r.get(session).cloned());
    if let Some(mut releasing) = releasing {
        // Its sender gone means the task ended without saying so: nothing more is on its way either.
        let _ = releasing.wait_for(|done| *done).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshots_travel_as_data_and_come_back_in_place() {
        let png = B64.encode([1u8, 2, 3]);
        let jpg = B64.encode([9u8; 5]);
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

    #[test]
    fn each_chat_of_a_bot_holds_the_screen_as_its_own_session() {
        let owner = Owner { computer_id: "k1".into(), bot: "lead".into() };
        let chat = session(&owner, &json!("lead")).expect("a chat");
        let thread = session(&owner, &json!("thread-1")).expect("a thread");
        assert_ne!(chat, thread, "two threads wait for each other");
        assert_eq!(session(&owner, &Value::Null).expect("an older home"), "lead@k1");
        for held in [&chat, &thread, &"lead@k1".to_owned()] {
            assert_eq!(bot_of(held, "k1"), Some("lead"), "{held}");
        }
        assert_eq!(bot_of(&thread, "k2"), None);
        assert!(session(&owner, &json!("x@k2")).is_err() && session(&owner, &json!("a/b")).is_err());
    }

    #[tokio::test]
    async fn a_screen_call_waits_for_its_last_turns_release() {
        released("idle-chat").await;
        let done = releasing("ended-chat");
        let waiting = tokio::spawn(released("ended-chat"));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!waiting.is_finished(), "the release is still on its way");
        let later = releasing("ended-chat");
        finished("ended-chat", &done);
        waiting.await.expect("waited");
        let next = tokio::spawn(released("ended-chat"));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!next.is_finished(), "a later turn's release stays in place");
        finished("ended-chat", &later);
        next.await.expect("waited");
        assert!(RELEASING.locked().as_ref().is_some_and(|r| !r.contains_key("ended-chat")));
    }
}
