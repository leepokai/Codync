//! Private drafts belong to one active side turn. Only settlement may publish a card.
use super::{Hub, MAX_BYTES, chats, conversation};
use crate::LockExt;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Submission {
    pub text: String,
    pub topic: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Draft {
    started: i64,
    submission: Submission,
}

pub fn tool() -> Value {
    json!({"name":"report_conclusion","description":"Only during a Conversation side turn. Submit a private result for your own home. This does not reply to the other participant or end the exchange. Use a short public topic without private details.",
    "inputSchema":{"type":"object","properties":{"text":{"type":"string","minLength":1},"topic":{"type":"string","maxLength":80}},"required":["text"],"additionalProperties":false}})
}

fn key(side: &str) -> String {
    format!("conversation.draft.{side}")
}

pub fn submit(hub: &Hub, side: &str, args: &Value) -> Result<Value> {
    let result = record(hub, side, args);
    let properties = json!({"outcome":if result.is_ok(){"accepted"}else{"rejected"}});
    crate::analytics::capture(
        hub,
        crate::analytics::Event::ConclusionSubmitted,
        properties.as_object().cloned().unwrap_or_default(),
    );
    result
}

fn record(hub: &Hub, side: &str, args: &Value) -> Result<Value> {
    let submission: Submission =
        serde_json::from_value(args.clone()).map_err(|_| anyhow::anyhow!("expected text and optional topic"))?;
    ensure!(!submission.text.trim().is_empty() && submission.text.len() <= MAX_BYTES, "invalid conclusion length");
    ensure!(
        submission
            .topic
            .as_ref()
            .is_none_or(|t| !t.trim().is_empty() && t.chars().count() <= 80 && !t.contains(char::is_control)),
        "invalid topic"
    );
    let group = chats::group_id(side).ok_or_else(|| anyhow::anyhow!("requires a conversation side"))?;
    let talk = conversation::get(&hub.store, group).ok_or_else(|| anyhow::anyhow!("not a conversation"))?;
    ensure!(
        talk.members.iter().any(|m| chats::id(group, m) == side && !conversation::closed_to(hub, &talk, m)),
        "not a participant"
    );
    let _guard = hub.unsettled.locked();
    let rt = hub.runtime(side);
    ensure!(
        rt.turn_runs() && !rt.turn_ended() && rt.lane.as_ref().is_some_and(|l| l.chat == group),
        "no active conversation turn"
    );
    let started = rt.started_at.ok_or_else(|| anyhow::anyhow!("turn has ended"))?;
    let key = key(side);
    if let Some(previous) = hub.store.kv_get_json::<Draft>(&key)
        && previous.started == started
    {
        ensure!(previous.submission == submission, "already submitted");
    } else {
        hub.store.kv_set_json(&key, &Draft { started, submission })?;
    }
    Ok(json!({"submitted":true}))
}

/// What the turn that just ended submitted. A query the thread answered meanwhile ends the exchange, never this turn's
/// own words.
pub fn finish(hub: &Hub, side: &str) -> Option<Submission> {
    let _guard = hub.unsettled.locked();
    let draft = hub.store.kv_get_json::<Draft>(&key(side))?;
    let rt = hub.runtime(side);
    (rt.started_at == Some(draft.started) && rt.turn_ended()).then_some(draft.submission)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::{
        hub::BotStatus,
        store::{EntryKind, Lane},
    };
    use codync_network::Access;

    #[tokio::test]
    async fn only_the_live_fork_can_submit_once_without_delivering() {
        let hub = hub();
        let a = bot("a", "Ada", "/tmp");
        let b = bot("b", "Bob", "/tmp");
        for cfg in [&a, &b] {
            hub.store.save_bot(cfg).unwrap();
        }
        let talk = conversation::between(&hub, &a, conversation::Side::Bot(&b), Access::Allow).unwrap();
        let side = chats::id(&talk.id, "a");
        let args = json!({"text":"private","topic":"Build"});
        assert!(submit(&hub, "a", &args).is_err());
        assert!(submit(&hub, &side, &args).is_err());
        let lane = Lane::main(&talk.id);
        hub.add_entry(&lane, EntryKind::User, 1, &json!({"text":"question"}));
        hub.set_runtime(&side, |rt| {
            rt.started_at = Some(55);
            rt.status = BotStatus::Working;
            rt.lane = Some(lane);
        });
        assert!(submit(&hub, &side, &json!({"text":"private","to":"b"})).is_err());
        for _ in 0..2 {
            submit(&hub, &side, &args).unwrap();
        }
        assert!(submit(&hub, &side, &json!({"text":"changed"})).is_err());
        assert!(super::super::take(&hub, "a").is_none());
        assert_eq!(super::super::covered(&hub.store, &talk.id).unwrap(), 0);
        // A query the thread answers meanwhile ends the exchange: this turn's words stay its own.
        hub.store.kv_set(&super::super::boundary_key(&talk.id), "9").unwrap();
        hub.mark_turn_ended(&side);
        assert!(submit(&hub, &side, &args).is_err());
        let draft = finish(&hub, &side).unwrap();
        assert_eq!(draft.text, "private");
        hub.set_runtime(&side, |rt| rt.started_at = Some(56));
        hub.mark_turn_ended(&side);
        assert!(finish(&hub, &side).is_none());
    }
}
