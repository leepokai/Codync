//! The roster's order: where the user dragged each bot and, with automatic order on, the bot with
//! the newest message moved to the top.

use super::Hub;
use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::store::{BotRow, Entry};
use anyhow::Result;

/// The `kv` key of the automatic order switch: "1" when on.
const AUTO_ORDER: &str = "autoOrderBots";
/// The `kv` key of hop review: "1" when on. Anything else, including a missing key, is off.
const HOP_REVIEW: &str = "hopReview";

/// The `kv` key of the hop-review switch, for a host starting over a stored setting.
pub(crate) fn hop_review_key() -> &'static str {
    HOP_REVIEW
}

impl Hub {
    /// Puts `ids` (the roster as shown, top first) in that order. Unknown and deleted ids are
    /// skipped; bots left out (hidden ones) keep their place.
    pub fn reorder_bots(&self, ids: &[String]) -> Result<()> {
        for (position, id) in (0_i64..).zip(ids) {
            {
                // Read and save under one lock: an edit in between would otherwise be written back.
                let _g = self.emit_lock.locked();
                let Some(mut row) = self.store.bot(id)?.filter(|r| !r.deleted) else { continue };
                if row.config.position == position {
                    continue;
                }
                row.config.position = position;
                self.store.save_bot(&row.config)?;
            }
            self.emit_bot(id);
        }
        Ok(())
    }

    /// Whether a bot moves to the top of the roster when it gets a new message.
    pub fn auto_order(&self) -> bool {
        self.switch(AUTO_ORDER)
    }

    /// Apps connected now hear the switch as an `autoOrder` event, the others in their next `hello`.
    pub fn set_auto_order(&self, on: bool) -> Result<()> {
        self.set_switch(AUTO_ORDER, "autoOrder", on)
    }

    /// Whether another bot may review an outbound chain stopped at 8 network hops. Off unless the key is exactly "1".
    /// Read through the request lock, so a send samples the switch and its permit together. The stored key is the
    /// authority, and `Requests.review` is seeded from it when the host starts (`Hub::start`): a switch the user turned
    /// on survives a restart.
    pub fn hop_review_enabled(&self) -> bool {
        self.team.review_on()
    }

    /// Apps connected now hear the switch as a `hopReview` event, the others in their next `hello`.
    pub fn set_hop_review(&self, on: bool) -> Result<()> {
        // One step under the request lock a send takes: the key a restart reads, the switch a send samples and the
        // event the apps hear change together. Two apps toggling at once cannot leave the key and the running value
        // disagreeing (the one saved last wins in both), and the events keep that order.
        self.team.flip_review(
            on,
            || if on { self.store.kv_set(HOP_REVIEW, "1") } else { self.store.kv_delete(HOP_REVIEW) },
            || {
                let _ = self.events.send(serde_json::json!({"type": "hopReview", "enabled": on}));
            },
        )?;
        // A process that already listed tools keeps that list until it restarts. Turning review on
        // is when a running non-lead, or a lead who already has a lift, gains the five tools.
        if on {
            let ids: Vec<String> = self.bots.locked().keys().cloned().collect();
            for id in ids {
                if !crate::chat::team::expose_lift_tools(self, &id) {
                    continue;
                }
                if let Err(error) = self.send_cmd(&id, Cmd::RefreshTools) {
                    tracing::warn!(bot = %id, error = format!("{error:#}"), "couldn't refresh hop-review tools");
                }
            }
        }
        Ok(())
    }

    /// With automatic order on, puts the chat `entry` is in on top of the roster when `entry` is a message
    /// its preview shows (`Store::last_message`): the user's, or an agent's finished reply. Dragging still
    /// works; the chat's next message moves it again.
    pub(crate) fn order_on_message(&self, entry: &Entry) {
        let listed = !crate::store::is_side_id(&entry.bot_id);
        if !listed || !entry.is_message() || !entry.data["call"].is_null() || !self.auto_order() {
            return;
        }
        match self.move_to_top(&entry.bot_id) {
            Ok(true) => self.emit_bot(&entry.bot_id),
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(error = format!("{error:#}"), bot = entry.bot_id, "couldn't move the bot to the top");
            }
        }
    }

    /// Gives `id` a position above every other live bot; `false` when it already had one.
    fn move_to_top(&self, id: &str) -> Result<bool> {
        let _g = self.emit_lock.locked();
        let bots = self.store.bots()?;
        let top = top_position(&bots, Some(id));
        let Some(mut row) = bots.into_iter().find(|b| b.config.id == id && !b.deleted) else { return Ok(false) };
        let Some(top) = top.filter(|&t| row.config.position >= t) else { return Ok(false) };
        row.config.position = top - 1;
        self.store.save_bot(&row.config)?;
        Ok(true)
    }

    /// A new bot goes on top once the user has arranged the roster; until then it stays at 0,
    /// so recent activity keeps ordering everything.
    pub(super) fn new_bot_position(&self) -> Result<i64> {
        let bots = self.store.bots()?;
        let arranged = bots.iter().any(|b| !b.deleted && b.config.position != 0);
        Ok(if arranged { top_position(&bots, None).unwrap_or(0) - 1 } else { 0 })
    }
}

/// The lowest position among live bots other than `except`: the top of the roster.
fn top_position(bots: &[BotRow], except: Option<&str>) -> Option<i64> {
    bots.iter().filter(|b| !b.deleted && Some(b.config.id.as_str()) != except).map(|b| b.config.position).min()
}

#[cfg(test)]
mod tests {
    use crate::hub::Hub;
    use crate::remote::identity::Identity;
    use crate::store::{BotConfig, EntryKind, Lane, Store};

    #[tokio::test]
    async fn dragged_order_sticks_and_new_bots_go_on_top() {
        let dir = std::env::temp_dir().join(format!("codync-order-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "order-test".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        for id in ["a", "b", "c"] {
            let cfg: BotConfig =
                serde_json::from_value(serde_json::json!({"id": id, "name": id, "backend": "claude", "cwd": "/tmp"}))
                    .unwrap();
            hub.store.save_bot(&cfg).unwrap();
        }
        assert_eq!(hub.new_bot_position().unwrap(), 0, "unarranged: recent activity orders new bots too");

        hub.reorder_bots(&["c".into(), "a".into(), "gone".into(), "b".into()]).unwrap();
        let position = |id: &str| hub.store.bot(id).unwrap().unwrap().config.position;
        assert!(position("c") < position("a") && position("a") < position("b"));
        assert_eq!(hub.new_bot_position().unwrap(), -1, "arranged: a new bot goes on top");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn automatic_order_puts_the_bot_with_a_new_message_on_top() {
        let dir = std::env::temp_dir().join(format!("codync-auto-order-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "auto-order-test".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        for id in ["a", "b", "c"] {
            let cfg: BotConfig =
                serde_json::from_value(serde_json::json!({"id": id, "name": id, "backend": "claude", "cwd": "/tmp"}))
                    .unwrap();
            hub.store.save_bot(&cfg).unwrap();
        }
        hub.reorder_bots(&["a".into(), "b".into(), "c".into()]).unwrap();
        let position = |id: &str| hub.store.bot(id).unwrap().unwrap().config.position;
        let say = |id: &str, kind: EntryKind, data: serde_json::Value| {
            hub.add_entry(&Lane::main(id), kind, 1, &data).unwrap();
        };

        say("c", EntryKind::User, serde_json::json!({"text": "hi"}));
        assert!(position("a") < position("c"), "off: the dragged order stays");

        let mut events = hub.events.subscribe();
        hub.set_auto_order(true).unwrap();
        assert!(hub.auto_order());
        let heard = std::iter::from_fn(|| events.try_recv().ok()).find(|e| e["type"] == "autoOrder");
        assert_eq!(
            heard,
            Some(serde_json::json!({"type": "autoOrder", "enabled": true})),
            "connected apps hear the switch"
        );
        say("c", EntryKind::User, serde_json::json!({"text": "hi"}));
        assert!(position("c") < position("a") && position("a") < position("b"), "a message puts the bot on top");
        say("b", EntryKind::Agent, serde_json::json!({"text": "working", "final": false}));
        assert!(position("c") < position("b"), "an unfinished reply doesn't");
        say("b", EntryKind::Agent, serde_json::json!({"text": "done", "final": true}));
        assert!(position("b") < position("c"), "a finished reply does");
        let top = position("b");
        say("b", EntryKind::User, serde_json::json!({"text": "again"}));
        assert_eq!(position("b"), top, "already on top: left alone");

        let reply = hub.add_entry(&Lane::main("a"), EntryKind::Agent, 1, &serde_json::json!({"text": "…"})).unwrap();
        hub.set_entry(&reply.id, &serde_json::json!({"text": "done", "final": true})).unwrap();
        assert!(position("a") < position("b"), "finishing a reply puts the bot on top");

        let sent = hub.add_entry(&Lane::main("c"), EntryKind::User, 1, &serde_json::json!({"text": "hi"})).unwrap();
        hub.reorder_bots(&["b".into(), "c".into(), "a".into()]).unwrap();
        hub.set_entry(&sent.id, &serde_json::json!({"text": "hi", "status": "sent"})).unwrap();
        hub.set_entry(&reply.id, &serde_json::json!({"text": "done!", "final": true})).unwrap();
        assert!(position("b") < position("c"), "a status change after a drag leaves the order alone");
        assert!(position("c") < position("a"), "so does editing a reply that was already finished");

        hub.set_auto_order(false).unwrap();
        assert!(!hub.auto_order());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn turning_hop_review_on_refreshes_actors_that_gain_the_tools() {
        use crate::LockExt;
        use crate::agent::bot::{BotHandle, Cmd};

        let dir = std::env::temp_dir().join(format!("codync-hop-review-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "order-test".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        for id in ["a", "b", "d"] {
            let cfg: BotConfig = serde_json::from_value(serde_json::json!({
                "id": id, "name": id, "backend": "claude", "cwd": dir,
            }))
            .unwrap();
            hub.store.save_bot(&cfg).unwrap();
        }
        hub.make_lead("b").unwrap();

        let (a_tx, mut a_rx) = tokio::sync::mpsc::unbounded_channel();
        let (b_tx, mut b_rx) = tokio::sync::mpsc::unbounded_channel();
        {
            let mut bots = hub.bots.locked();
            bots.insert("a".into(), BotHandle { tx: a_tx, task: tokio::spawn(async {}) });
            bots.insert("b".into(), BotHandle { tx: b_tx, task: tokio::spawn(async {}) });
        }

        let mut events = hub.events.subscribe();
        hub.set_hop_review(true).unwrap();
        assert!(matches!(a_rx.try_recv(), Ok(Cmd::RefreshTools)), "a running non-lead lists the tools again");
        assert!(b_rx.try_recv().is_err(), "the lead has no lift yet, so its list is unchanged");
        let event = events.try_recv().unwrap();
        assert_eq!(event, serde_json::json!({"type": "hopReview", "enabled": true}));

        hub.set_hop_review(false).unwrap();
        assert!(a_rx.try_recv().is_err(), "turning review off does not refresh");

        assert!(hub.team.open_review("a", 8, "text", "to").is_some());
        hub.set_hop_review(true).unwrap();
        assert!(matches!(a_rx.try_recv(), Ok(Cmd::RefreshTools)));
        assert!(matches!(b_rx.try_recv(), Ok(Cmd::RefreshTools)), "a lead with a lift open gains the tools too");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn turning_hop_review_off_drops_a_pending_permit() {
        let dir = std::env::temp_dir().join(format!("codync-hop-review-off-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "order-test".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        hub.set_hop_review(true).unwrap();
        hub.team.start_turn("b", 8);
        let refusal = hub.team.open_review("b", 8, "text", "to").unwrap();
        hub.team.approve(refusal).unwrap();
        hub.set_hop_review(false).unwrap();
        assert_eq!(hub.team.take_permit("b"), None, "turning review off drops the permit");
        hub.set_hop_review(true).unwrap();
        assert_eq!(hub.team.take_permit("b"), None, "turning review back on does not revive it");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The switch a send samples is off the moment review is turned off, and a turn-on re-seeds it: one value in one
    /// lock, alongside the permit a send may spend.
    #[tokio::test]
    async fn the_hop_review_switch_is_the_value_a_send_samples() {
        let dir = std::env::temp_dir().join(format!("codync-hop-review-race-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "order-test".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        hub.set_hop_review(true).unwrap();
        hub.team.start_turn("b", 8);
        let refusal = hub.team.open_review("b", 8, "text", "to").unwrap();
        hub.team.approve(refusal).unwrap();

        hub.set_hop_review(false).unwrap();
        assert!(!hub.hop_review_enabled(), "the switch the send reads is off");
        assert!(!hub.team.review_on(), "the value a send samples agrees");
        assert_eq!(hub.team.take_permit("b"), None, "the permit is gone before a send could find it");

        hub.set_hop_review(true).unwrap();
        assert!(hub.hop_review_enabled());
        assert!(hub.team.review_on());
        assert!(hub.team.explain("b", refusal, "why").is_ok(), "the review is open again, not stranded approved");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Two apps toggling the switch at once cannot leave the saved key and the running switch disagreeing: the save
    /// happens in the same step under the lock a send samples. While that lock is held away from a toggle, the toggle
    /// must not have saved anything yet; once it lands, the key, the running value and a restart's view all agree.
    #[tokio::test]
    async fn a_hop_review_toggle_saves_and_switches_in_one_step() {
        let dir = std::env::temp_dir().join(format!("codync-hop-review-toggle-step-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.db");
        {
            let store = Store::open(&path).unwrap();
            let hub = Hub::new(store, "order-test".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
            let mut saved_while_blocked = None;
            let toggle = hub.team.with_lock_held(|| {
                let toggle = {
                    let hub = hub.clone();
                    std::thread::spawn(move || hub.set_hop_review(true).unwrap())
                };
                let deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
                while std::time::Instant::now() < deadline && hub.store.kv_get(super::HOP_REVIEW).is_none() {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                saved_while_blocked = hub.store.kv_get(super::HOP_REVIEW);
                toggle
            });
            toggle.join().unwrap();
            assert_eq!(
                saved_while_blocked, None,
                "a toggle saved the key while it was held at the switch, so a restart could disagree with the running value"
            );
            assert!(hub.hop_review_enabled(), "the toggle lands once the lock is free");
            assert_eq!(hub.store.kv_get(super::HOP_REVIEW).as_deref(), Some("1"));
            hub.set_hop_review(false).unwrap();
            assert_eq!(
                hub.store.kv_get(super::HOP_REVIEW),
                None,
                "turning it off takes the key with it in the same step"
            );
            assert!(!hub.hop_review_enabled());
        }
        // A host started over that store samples what the last toggle saved.
        let store = Store::open(&path).unwrap();
        let hub = Hub::new(store, "order-test".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        hub.start().unwrap();
        assert!(!hub.hop_review_enabled(), "the restart reads the switch the last toggle saved");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The switch survives a restart: a host started over a store whose key is set samples it as on, so a user who
    /// turned review on does not silently lose it.
    #[tokio::test]
    async fn the_hop_review_switch_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("codync-hop-review-restart-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.db");
        {
            let store = Store::open(&path).unwrap();
            let hub = Hub::new(store, "order-test".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
            hub.set_hop_review(true).unwrap();
        }
        let store = Store::open(&path).unwrap();
        let hub = Hub::new(store, "order-test".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        hub.start().unwrap();
        assert!(hub.hop_review_enabled(), "the setting the user turned on comes back");
        // The store's WAL handles close with the runtime, not here: a Windows run can't unlink them yet.
        let _ = std::fs::remove_dir_all(&dir);
    }
}
