//! The cards an agent's own requests left waiting as the last host stopped (`Kept::cards`): the next host keeps them
//! open, and when the shim sends a request again it comes back to its card (a permission by its JSON-RPC id, as several
//! can wait on one tool call, a question by its parameters) before the bot's mode or a ceiling could answer it, so no second card shows and nothing
//! is approved by itself. A card no request comes back for soon after the take-over expires, and so does every one
//! when the take-over fails.

use super::Actor;
use crate::analytics::{CardKind, KeptCard};
use crate::chat::decision;
use crate::chat::work::external::StartedBy;
use crate::hub::{BotStatus, Hub};
use crate::store::{Entry, EntryKind};
use codync_agent::acp::{Permission, Request};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long after a take-over the shim's requests, sent again, have to come back.
const GRACE: Duration = Duration::from_secs(10);

/// The kept cards no request has come back to yet.
#[derive(Default)]
pub(super) struct KeptCards {
    ids: Vec<String>,
    until: Option<Instant>,
    /// A press on one of them before its request came back, which answers it as it does.
    early: HashMap<String, Early>,
}

/// A press on a kept card its request hasn't come back to yet.
enum Early {
    /// The option picked (none: dismissed).
    Permission(Option<String>),
    /// The choice, and the outside app that picked it.
    Question(String, Option<StartedBy>),
}

/// What a question's card keeps of its request (its parameters), to know it when it comes again.
pub(super) fn request_key(params: &Value) -> String {
    use sha2::{Digest as _, Sha256};
    use std::fmt::Write as _;
    Sha256::digest(params.to_string().as_bytes()).iter().take(12).fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Whether `request`, for the tool call `tool`, is the one the permission `card` was shown for. A card from before
/// 2.66.0 kept only the call.
fn asked_on(card: &Entry, request: &Request, tool: &str) -> bool {
    card.kind == EntryKind::Permission.as_str()
        && card.data["toolCallId"] == tool
        && (card.data["request"].is_null() || card.data["request"].as_str() == Some(&request.id().to_string()))
}

impl Actor {
    /// The cards the last host left waiting on the agent this actor took over.
    pub(super) fn keep_cards(&mut self, cards: &[String]) {
        self.kept_cards = KeptCards { ids: cards.to_vec(), until: Some(Instant::now() + GRACE), early: HashMap::new() };
    }

    /// The kept cards still waiting for their request, for a host after this one.
    pub(super) fn unbound_kept(&self) -> impl Iterator<Item = &String> {
        self.kept_cards.ids.iter()
    }

    /// The kept card `matches` finds, no longer waiting for its request.
    fn take_kept(&mut self, matches: impl Fn(&Entry) -> bool) -> Option<Entry> {
        let store = &self.hub.store;
        let (at, card) = self
            .kept_cards
            .ids
            .iter()
            .enumerate()
            .find_map(|(at, id)| store.entry(id).filter(|e| pending(e) && matches(e)).map(|card| (at, card)))?;
        self.kept_cards.ids.remove(at);
        Some(card)
    }

    /// Whether `id` is a kept card whose request hasn't come back yet.
    fn unbound(&self, id: &str) -> bool {
        self.kept_cards.ids.iter().any(|kept| kept == id)
    }

    /// A press on a permission card no request waits on: kept for its request to come back to, when the card is
    /// kept. Whether it was.
    pub(super) fn hold_kept_permission(&mut self, id: &str, option: Option<String>) -> bool {
        let held = self.unbound(id);
        // The first press answers it, as on a card its request waits on.
        if held && !self.kept_cards.early.contains_key(id) {
            self.kept_cards.early.insert(id.to_owned(), Early::Permission(option));
        }
        held
    }

    /// A press on a question card no call waits on yet, kept like [`Self::hold_kept_permission`]: `None` when the
    /// card isn't kept.
    pub(super) fn hold_kept_question(
        &mut self,
        id: &str,
        wanted: &str,
        by: Option<&StartedBy>,
    ) -> Option<anyhow::Result<Value>> {
        if !self.unbound(id) {
            return None;
        }
        if self.kept_cards.early.contains_key(id) {
            return Some(Err(anyhow::anyhow!("that card is already answered or expired")));
        }
        let picked = self.hub.store.entry(id).and_then(|card| decision::answer_card(&card, wanted, false));
        let Some((choice, _)) = picked else { return Some(Err(anyhow::anyhow!("no such option on that card"))) };
        self.kept_cards.early.insert(id.to_owned(), Early::Question(wanted.to_owned(), by.cloned()));
        Some(Ok(json!({"choice": choice})))
    }

    /// `request` comes back to its kept card, which then waits on it (answered at once when it was pressed before);
    /// it is handed back when it has none.
    pub(super) async fn bind_kept_permission(&mut self, request: Request, permission: &Permission) -> Option<Request> {
        let tool = permission.tool.id.as_str();
        let Some(card) = self.take_kept(|e| asked_on(e, &request, tool)) else { return Some(request) };
        let title = card.data["tool"]["title"].as_str().or_else(|| card.data["title"].as_str()).unwrap_or_default();
        let activity = format!("Needs approval: {title}");
        self.hub.set_runtime(&self.cfg.id, |r| {
            r.status = BotStatus::NeedsYou;
            r.activity = activity;
        });
        self.perms.insert(card.id.clone(), request);
        crate::analytics::card_kept(&self.hub, CardKind::Permission, KeptCard::Bound);
        if let Some(Early::Permission(option)) = self.kept_cards.early.remove(&card.id) {
            self.answer_permission(&card.id, option).await;
        }
        None
    }

    /// The kept card of the question whose request has `key` ([`request_key`]), no longer waiting for it.
    pub(super) fn kept_question(&mut self, key: &str) -> Option<Entry> {
        let card = self.take_kept(|e| decision::is_card(e) && e.data["request"] == key)?;
        crate::analytics::card_kept(&self.hub, CardKind::Question, KeptCard::Bound);
        Some(card)
    }

    /// A question card whose call waits on it again takes the press it had before (`hold_kept_question`).
    pub(super) fn answer_held_question(&mut self, id: &str) {
        if let Some(Early::Question(wanted, by)) = self.kept_cards.early.remove(id)
            && let Err(error) = self.decided(id, &wanted, None, by.as_ref())
        {
            tracing::warn!(error = format!("{error:#}"), "a press held for a kept question was not delivered");
        }
    }

    /// The kept cards no request came back to expire: once the grace after the take-over is over, or `now` (the
    /// turn they were asked in ended).
    pub(super) fn expire_unbound_kept(&mut self, now: bool) {
        let over = now || self.kept_cards.until.is_some_and(|until| Instant::now() >= until);
        if over && !self.kept_cards.ids.is_empty() {
            self.kept_cards.early.clear();
            expire_kept_cards(&self.hub, &std::mem::take(&mut self.kept_cards.ids));
        }
    }
}

/// Kept `cards` that still wait expire: their requests won't come back (a failed take-over, an agent nobody claimed,
/// the grace over).
pub(crate) fn expire_kept_cards(hub: &Hub, cards: &[String]) {
    for id in cards {
        let Some(mut card) = hub.store.entry(id).filter(pending) else { continue };
        let kind = if decision::is_card(&card) {
            decision::expire(hub, id);
            CardKind::Question
        } else {
            card.data["status"] = "expired".into();
            hub.set_entry(id, &card.data);
            CardKind::Permission
        };
        crate::analytics::card_kept(hub, kind, KeptCard::Expired);
    }
}

fn pending(card: &Entry) -> bool {
    card.data["status"] == "pending"
}

#[cfg(all(test, unix))]
mod tests {
    use super::request_key;
    use crate::agent::bot::test_support::{turbo_cfg, turbo_test_actor};
    use crate::chat::calls::context::tests::hub;
    use crate::store::EntryKind;
    use codync_network::Access;
    use serde_json::json;

    /// A press on a kept card before its request comes back is kept for it (its choice checked), and goes with the
    /// card when no request comes back.
    #[tokio::test]
    async fn a_press_before_its_request_comes_back_waits_for_it() {
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-kept-early-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create the fixture folder");
        let mut fixture =
            turbo_test_actor(hub(), turbo_cfg("kept-early", &dir, None, false), &dir, Access::Allow, None).await;
        let actor = &mut fixture.actor;
        let lane = actor.lane.clone();
        let permission = json!({"status": "pending", "toolCallId": "t1", "options": [{"optionId": "allow"}]});
        let permission = actor.hub.add_entry(&lane, EntryKind::Permission, 1, &permission).expect("permission card");
        let question =
            json!({"decision": true, "text": "Choose?\n1. A\n2. B", "choices": ["A", "B"], "status": "pending"});
        let question = actor.hub.add_entry(&lane, EntryKind::Notice, 1, &question).expect("question card");
        actor.keep_cards(&[permission.id.clone(), question.id.clone()]);

        assert!(actor.hold_kept_permission(&permission.id, Some("allow".into())));
        assert!(!actor.hold_kept_permission("another", None), "only a kept card holds a press");
        assert!(actor.hold_kept_question(&question.id, "Z", None).is_some_and(|r| r.is_err()), "no such option");
        assert_eq!(
            actor.hold_kept_question(&question.id, "B", None).map(Result::ok),
            Some(Some(json!({"choice": "B"})))
        );
        assert!(actor.hold_kept_question("another", "A", None).is_none(), "not kept: answered as usual");
        assert!(
            actor.hold_kept_question(&question.id, "A", None).is_some_and(|r| r.is_err()),
            "the first press stands"
        );
        assert!(actor.hold_kept_permission(&permission.id, None));
        assert!(
            matches!(actor.kept_cards.early.get(&permission.id), Some(super::Early::Permission(Some(o))) if o == "allow"),
            "the first press stands"
        );
        assert_eq!(actor.kept_cards.early.len(), 2);

        actor.expire_unbound_kept(true);
        assert!(actor.kept_cards.early.is_empty(), "the presses go with their cards");
        for id in [&permission.id, &question.id] {
            assert_eq!(actor.hub.store.entry(id).expect("card").data["status"], "expired");
        }
    }

    /// The user's answer typed while a kept question waited for its request went in the queue (no call waited yet):
    /// once the question waits on its card again, that message answers it instead of waiting behind the turn. One
    /// written before the question stays for the next turn.
    #[tokio::test]
    async fn an_answer_typed_before_its_question_comes_back_answers_it() {
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-kept-typed-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create the fixture folder");
        let mut fixture =
            turbo_test_actor(hub(), turbo_cfg("kept-typed", &dir, None, false), &dir, Access::Allow, None).await;
        let actor = &mut fixture.actor;
        let lane = actor.lane.clone();
        // Queued for the next turn before the question was asked: it isn't the question's answer.
        let earlier = actor.hub.add_entry(&lane, EntryKind::User, 1, &json!({"text": "A"})).expect("earlier message");
        let question =
            json!({"decision": true, "text": "Choose?\n1. A\n2. B", "choices": ["A", "B"], "status": "pending"});
        let question = actor.hub.add_entry(&lane, EntryKind::Notice, 1, &question).expect("question card");
        let typed = actor.hub.add_entry(&lane, EntryKind::User, 1, &json!({"text": "B"})).expect("typed answer");
        actor.turn = Some(1);
        for (entry, text) in [(&earlier, "A"), (&typed, "B")] {
            actor.queue.push_back(crate::agent::bot::Queued::User {
                lane: lane.clone(),
                entry_id: entry.id.clone(),
                text: text.into(),
            });
        }

        let (reply, answered) = tokio::sync::oneshot::channel();
        actor.ask_again_on(&question, reply);
        actor.answer_queued_typed(&question.id);

        assert_eq!(answered.await.expect("answered").expect("a choice"), json!({"choice": "B"}));
        assert!(
            matches!(actor.queue.iter().collect::<Vec<_>>()[..],
                [crate::agent::bot::Queued::User { entry_id, .. }] if *entry_id == earlier.id),
            "the answer no longer waits as an ordinary message; the earlier one still does"
        );
        assert_eq!(actor.hub.store.entry(&typed.id).expect("typed").data["decisionId"], question.id.as_str());
    }

    #[test]
    fn a_question_sent_again_is_known_by_its_parameters() {
        let asked = json!({"sessionId": "s", "message": "Which?", "requestedSchema": {"type": "object"}});
        assert_eq!(request_key(&asked), request_key(&asked.clone()));
        assert_ne!(request_key(&asked), request_key(&json!({"sessionId": "s", "message": "Other?"})));
    }
}
