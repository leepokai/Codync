//! The running turn as `kv` keeps it (`fallback.tried.<bot>`): its messages, their words and the agents (logins) it
//! already failed on. A host restart that cuts the turn off, or takes it over, restores it, so it can still move on
//! past those agents (`Actor::passed`); one no agent had heard yet starts again instead of being resumed
//! (`Actor::resume_interrupted`). Any end of the turn (an answer, a failure, a stop, a resend or a sign-in that
//! holds its messages) lets it go, so the same messages sent again later start from the top of the chain.

use super::super::Actor;
use crate::store::Store;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(in crate::agent::bot) struct Turn {
    pub(in crate::agent::bot) entries: Vec<String>,
    pub(super) tried: Vec<String>,
    /// What the agent was asked (none in a record an older host left).
    #[serde(default)]
    pub(in crate::agent::bot) text: String,
    /// Its prompt never went out, to any agent.
    #[serde(default)]
    pub(in crate::agent::bot) unsent: bool,
    /// The user's handoff it still carries into the new conversation it starts (`Actor::take_handoff`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::agent::bot) handoff: Option<String>,
}

fn key(bot: &str) -> String {
    format!("fallback.tried.{bot}")
}

/// The turn bot `bot` was running, as a host that stopped left it.
fn load(store: &Store, bot: &str) -> Option<Turn> {
    store.kv_get_json(&key(bot))
}

/// The logins bot `bot`'s turn of `entries` failed on before a restart; none for another turn.
pub(super) fn kept(store: &Store, bot: &str, entries: &[String]) -> Option<Turn> {
    load(store, bot).filter(|k| !entries.is_empty() && k.entries == entries)
}

impl Turn {
    pub(super) fn recover(&self, hub: &crate::hub::Hub, lane: &crate::store::Lane) -> Option<String> {
        if self.unsent || self.entries.is_empty() {
            return None;
        }
        let result = super::carry::interrupted(&hub.store, lane, &self.entries);
        let outcome = match &result {
            Ok(_) => "recovered",
            Err(super::carry::Recovery::Empty) => "empty",
            Err(super::carry::Recovery::InvalidBatchMember) => "skipped",
            Err(_) => "failed",
        };
        let properties = serde_json::Map::from_iter([
            ("outcome".to_owned(), outcome.into()),
            ("reason".to_owned(), serde_json::json!(result.as_ref().err())),
        ]);
        crate::analytics::capture(hub, crate::analytics::Event::HandoffRecovery, properties);
        match result {
            Err(super::carry::Recovery::InvalidBatchMember) => Some(super::carry::retry_check().to_string()),
            other => other.ok(),
        }
    }
}

/// Whether the turn bot `bot` was running as its host stopped had gone out to no agent.
pub(in crate::agent::bot) fn unsent(store: &Store, bot: &str) -> bool {
    load(store, bot).is_some_and(|turn| turn.unsent)
}

impl Actor {
    /// The cut-off turn, for `relay_restored`: read before the next turn's start writes over it.
    pub(in crate::agent::bot) fn kept_turn(&self) -> Option<Turn> {
        load(&self.hub.store, &self.cfg.id).filter(|turn| !turn.text.is_empty())
    }

    /// Keeps the running turn (`relay.attempt`) and what it failed on (`relay.tried`).
    pub(super) fn keep_turn(&self) {
        let Some(attempt) = &self.relay.attempt else { return };
        let turn = Turn {
            entries: attempt.entries.clone(),
            tried: self.relay.tried.clone(),
            text: attempt.text.clone(),
            unsent: !self.relay.sent,
            handoff: self.handoff.clone(),
        };
        if let Err(error) = self.hub.store.kv_set_json(&key(&self.cfg.id), &turn) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't keep the running turn");
        }
    }

    /// The turn's prompt goes out: kept as sent before the agent can have it, so a host killed right then never has the
    /// agent do the turn twice.
    pub(in crate::agent::bot) fn prompt_goes_out(&mut self) {
        self.relay.sent = true;
        self.keep_turn();
    }

    /// What the turn tells its agent grew to `text`, once: whichever agent or host starts it again says so too.
    pub(in crate::agent::bot) fn relay_text(&mut self, text: &str) {
        if let Some(attempt) = &mut self.relay.attempt {
            text.clone_into(&mut attempt.text);
            self.keep_turn();
        }
    }

    /// The turn is over, however it ended: it is let go.
    pub(in crate::agent::bot) fn forget_tried(&self) {
        if let Err(error) = self.hub.store.kv_delete(&key(&self.cfg.id)) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't let go of the running turn");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{EntryKind, Lane};
    use serde_json::json;

    #[test]
    fn only_the_same_messages_keep_what_they_failed_on() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        let kept_for = serde_json::json!({"entries": ["e1"], "tried": ["claude", "codex"], "text": "go"});
        store.kv_set_json(&key("b"), &kept_for).expect("saved");
        assert_eq!(kept(&store, "b", &["e1".into()]).unwrap().tried, ["claude", "codex"]);
        assert!(kept(&store, "b", &["e2".into()]).is_none(), "another turn starts from the top");
        assert!(kept(&store, "b", &[]).is_none(), "a hidden turn");
        assert!(kept(&store, "other", &["e1".into()]).is_none(), "another bot's");
    }

    #[test]
    fn interrupted_work_requires_visible_user_endpoints_and_withholds_credentials() {
        let hub = crate::chat::calls::context::tests::hub();
        let store = &hub.store;
        let lane = Lane::main("a");
        let add = |kind, data| store.insert_entry(&lane, kind, 7, &data).unwrap().id;
        let valid = add(EntryKind::User, json!({"text":"submit"}));
        let invalid = [
            add(EntryKind::Tool, json!({"title":"earlier"})),
            add(EntryKind::User, json!({"text":"go","removed":true})),
            add(EntryKind::User, json!({"text":"go","status":"queued"})),
        ];
        let token = format!("ghp_{}", "R8xK2mP9qL4vN7wT3yH6jB1cF5dG0sA2eZ8u");
        add(EntryKind::Tool, json!({"toolKind":"execute","title":token,"status":"running"}));
        let recover = |first: &str, last: &str| {
            let turn: Turn =
                serde_json::from_value(json!({"entries":[first,last],"tried":[],"text":"submit"})).unwrap();
            turn.recover(&hub, &lane)
        };
        for id in &invalid {
            assert!(recover(id, &valid).is_none());
            assert!(recover(&valid, id).is_none());
        }
        let text = recover(&valid, &valid).unwrap();
        assert!(text.contains("[withheld]") && !text.contains(&token));
    }

    #[test]
    fn a_skipped_batch_reports_only_the_category_of_the_missing_context() {
        let hub = crate::chat::calls::context::tests::hub();
        let lane = Lane::main("a");
        let send = |data| hub.store.insert_entry(&lane, EntryKind::User, 1, &data).unwrap().id;
        let ids = [
            send(json!({"text":"first"})),
            send(json!({"text":"private note","status":"cancelled"})),
            send(json!({"text":"last"})),
        ];
        let prior: Turn = serde_json::from_value(json!({"entries":ids,"tried":[],"text":"resume"})).unwrap();
        let note = prior.recover(&hub, &lane).unwrap();
        assert!(note.contains("outcome is unknown") && !note.contains("private note"));
        let events = crate::analytics::tests::drained(&hub);
        let event = events.iter().find(|e| e["event"] == "handoff_recovery").unwrap();
        let fields = &event["properties"];
        assert_eq!(fields["outcome"], "skipped");
        assert_eq!(fields["reason"], "invalid_batch_member");
        let payload = fields.to_string();
        assert!(!payload.contains("private note") && !ids.iter().any(|id| payload.contains(id)));
    }

    #[test]
    fn an_interrupted_action_requires_a_sent_request_in_the_same_turn_and_lane() {
        let hub = crate::chat::calls::context::tests::hub();
        let store = &hub.store;
        let lane = Lane::main("a");
        let other = Lane::main("b");
        let request = store.insert_entry(&lane, EntryKind::User, 7, &json!({"text":"submit"})).unwrap();
        let mut prior: Turn =
            serde_json::from_value(json!({"entries":[request.id],"tried":[],"text":"submit"})).unwrap();
        assert!(prior.recover(&hub, &lane).is_none());
        for (source, turn, title) in [(&lane, 7, "create draft"), (&lane, 8, "wrong turn"), (&other, 7, "wrong lane")] {
            store
                .insert_entry(
                    source,
                    EntryKind::Tool,
                    turn,
                    &json!({"toolKind":"execute","title":title,"status":"running"}),
                )
                .unwrap();
        }
        let text = prior.recover(&hub, &lane).unwrap();
        assert!(text.contains("outcome is unknown") && text.matches("create draft").count() == 1);
        assert!(!text.contains("wrong"));
        assert!(prior.recover(&hub, &other).is_none());
        prior.unsent = true;
        assert!(prior.recover(&hub, &lane).is_none());
        prior.unsent = false;
        store.kv_set(&super::super::section::fresh_key("a"), &request.seq.to_string()).unwrap();
        assert!(prior.recover(&hub, &lane).is_none());
        let events = crate::analytics::tests::drained(&hub);
        let outcomes: Vec<_> = events
            .iter()
            .filter(|event| event["event"] == "handoff_recovery")
            .map(|event| {
                let fields = &event["properties"];
                let payload = fields.to_string();
                assert!(!payload.contains("submit") && !payload.contains("create draft"));
                (fields["outcome"].as_str(), fields["reason"].as_str())
            })
            .collect();
        assert_eq!(
            outcomes,
            [
                (Some("empty"), Some("empty")),
                (Some("recovered"), None),
                (Some("failed"), Some("unavailable")),
                (Some("failed"), Some("unavailable")),
            ]
        );
    }
}
