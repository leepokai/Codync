//! Scheduled sends (`scheduleSend`): the user's messages held for a future time, swept into the ordinary
//! queue when their time comes. There is no second queue and no second scheduler: a scheduled entry is a
//! user Entry with `data.status = "scheduled"` in the same transcript; the sweep only decides *when* it
//! becomes the ordinary queued send it already looks like (see `chat/messages::fire_scheduled`).
//!
//! Pause interplay: this crate has no paused field yet (it lands with PR #572). When it does, the sweep's
//! due-filter gains `!cfg.paused` so a fire while the target is paused is HELD (stays scheduled, zero
//! spend) until resumed; until then #572's pause gate refuses such a delivery — either way a paused bot is
//! never woken and never spends.

use crate::hub::Hub;
use crate::store::Entry;
use std::sync::Arc;
use std::time::Duration;

/// How often the sweep looks for due messages: minute-level scheduling doesn't need better than this.
const SWEEP_EVERY: Duration = Duration::from_secs(15);

pub fn start(hub: &Arc<Hub>) {
    // The fired schedules a previous host stopped on are handed on with the queued messages, in delivery order
    // (`chat::messages::hand_on_queued`); only the sweep is left to start here.
    let hub = hub.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(SWEEP_EVERY);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            if let Err(error) = sweep(&hub) {
                tracing::warn!(error = format!("{error:#}"), "couldn't sweep scheduled sends");
                count_deliver_failure(&hub, "lookup");
            }
        }
    });
}

/// Hands on the fired schedules whose durable flip landed before the last host stopped, in turn order. The start
/// hands them on with the queued messages instead (`chat::messages::hand_on_queued`), so a fired schedule and a
/// message queued after it keep their order; this is the same pass on its own, and what the tests drive.
#[cfg(test)]
pub fn dispatch_pending(hub: &Arc<Hub>) -> anyhow::Result<()> {
    for entry in hub.store.scheduled_dispatched()? {
        dispatch_one(hub, &entry);
    }
    Ok(())
}

/// [`dispatch_pending`] for one fired schedule. A bot that is gone, a group, or an actor that isn't up leaves the
/// row held for the next start, as any send into a dead chat would.
pub(crate) fn dispatch_one(hub: &Arc<Hub>, entry: &Entry) {
    let Ok(Some(row)) = hub.store.bot(&entry.bot_id) else { return };
    if row.deleted || row.config.is_group() || !hub.has_actor(&entry.bot_id) {
        return;
    }
    if let Err(error) = crate::chat::messages::hand_on(hub, &row.config, entry) {
        tracing::warn!(
            bot = %entry.bot_id,
            entry = %entry.id,
            error = format!("{error:#}"),
            "couldn't recover a scheduled message; it stays held for the next start"
        );
        count_deliver_failure(hub, "recover");
    }
}

/// Fires every scheduled message whose time has come, oldest first. A bot that has an actor gets its
/// messages handed on (`hand_on`); a bot whose actor is gone (a stopped or removed bot) keeps its
/// scheduled messages for the next start, like any send into a dead chat would.
pub fn sweep(hub: &Arc<Hub>) -> anyhow::Result<()> {
    let now = crate::store::now_ms();
    for row in hub.store.bots()? {
        if row.deleted || row.config.is_group() {
            continue;
        }
        for entry in hub.store.scheduled_due(&row.config.id, now)? {
            if !hub.has_actor(&row.config.id) {
                continue;
            }
            if let Err(error) = crate::chat::messages::fire_scheduled(hub, &entry) {
                tracing::warn!(
                    bot = %row.config.id,
                    entry = %entry.id,
                    error = format!("{error:#}"),
                    "couldn't fire a scheduled message"
                );
                count_deliver_failure(hub, "fire");
            }
        }
    }
    Ok(())
}

/// A due message that did not go out (`message_schedule_failed`). `error` is a reason code.
/// The log above keeps the sentence; the event does not, and it carries no id and no name.
pub(crate) fn count_deliver_failure(hub: &Hub, error: &'static str) {
    let properties = serde_json::json!({"stage": "deliver", "error": error});
    crate::analytics::capture(
        hub,
        crate::analytics::Event::MessageScheduleFailed,
        properties.as_object().cloned().unwrap_or_default(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::Hub;
    use crate::remote::identity::Identity;
    use crate::store::{BotConfig, EntryKind, Lane, Store};
    use serde_json::json;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    /// A store with `bot`'s row saved, for the store-level tests.
    fn store_with_bot(id: &str) -> Store {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": id, "name": id, "backend": "claude", "cwd": ".",
        }))
        .unwrap();
        store.save_bot(&cfg).unwrap();
        store
    }

    /// A host with one fixture agent: real actors, so a fired message reaches the agent the ordinary way.
    struct Fixture {
        hub: Arc<Hub>,
        dir: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("codync-schedule-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            let store = Store::open(&dir.join("test.db")).unwrap();
            let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/team_agent.py");
            let cwd = dir.join("b");
            std::fs::create_dir_all(&cwd).unwrap();
            let cfg: BotConfig = serde_json::from_value(json!({
                "id": "b", "name": "b", "backend": "fixture", "cwd": cwd, "skills": ["pdf"],
                "command": codync_agent::shell::python(&agent),
                "notify": false, "permission": "ask",
            }))
            .unwrap();
            store.save_bot(&cfg).unwrap();
            store.kv_set("skills", &json!([{"id": "pdf", "name": "PDF", "source": "custom"}]).to_string()).unwrap();
            let hub = Hub::new(
                store,
                "test-host".into(),
                Identity::load_or_create(&dir).unwrap(),
                "test-token".into(),
                19222,
            );
            hub.start().unwrap();
            Self { hub, dir }
        }

        /// What the agent was prompted with, in order (the fixture logs each prompt as one JSON line).
        fn prompts(&self) -> Vec<String> {
            std::fs::read_to_string(self.dir.join("b").join("prompts.jsonl"))
                .unwrap_or_default()
                .lines()
                .filter_map(|l| serde_json::from_str::<String>(l).ok())
                .collect()
        }

        /// What the bot's own session was prompted with. A side question runs in the bot's folder with a
        /// `<chat_snapshot>` prompt, so the fixture logs it alongside the bot's own prompts; it is not a turn
        /// of the bot's own session.
        fn own_prompts(&self) -> Vec<String> {
            self.prompts().into_iter().filter(|p| !p.contains("Conversation so far")).collect()
        }

        /// Runs the sweep until `condition`, generously but bounded (awaiting, so the runtime's tasks run).
        async fn until(&self, condition: impl Fn() -> bool) {
            for _ in 0..400 {
                if condition() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
                sweep(&self.hub).unwrap();
            }
            let r = self.hub.runtime("b");
            panic!(
                "fixture condition timed out: prompts={:?} status={:?} activity={:?} has_actor={}",
                self.prompts(),
                r.status,
                r.activity,
                self.hub.has_actor("b")
            );
        }

        fn schedule(&self, text: &str, in_ms: i64) -> Entry {
            let e = crate::chat::messages::save_scheduled(
                &self.hub,
                &self.hub.store.bot("b").unwrap().unwrap().config,
                json!({"text": text, "clientNonce": uuid::Uuid::new_v4().to_string()}),
                crate::store::now_ms() + 60_000,
                None,
            )
            .unwrap();
            // The sweep's clock is what these tests exercise, not the floor: move the fire time to where the
            // test wants it.
            let mut data = e.data.clone();
            data["notBefore"] = json!(crate::store::now_ms() + in_ms);
            self.hub.set_entry(&e.id, &data).unwrap()
        }

        async fn call(&self, method: &str, data: serde_json::Value) -> anyhow::Result<serde_json::Value> {
            crate::api::dispatch(&self.hub, &crate::api::devices::Caller::Local, method, data).await
        }

        async fn send(&self, text: &str) {
            self.call("send", json!({"botId": "b", "text": text})).await.unwrap();
        }

        fn message(&self, text: &str) -> Entry {
            self.hub
                .store
                .history("b", i64::MAX, 50)
                .unwrap()
                .into_iter()
                .find(|e| e.data["text"] == text)
                .expect("the waiting message is saved")
        }

        async fn close(&self) {
            self.hub.shutdown().await;
            let _ = std::fs::remove_dir_all(&self.dir);
        }

        fn status_of(&self, id: &str) -> String {
            self.hub.store.entry(id).unwrap().data["status"].as_str().unwrap_or_default().to_owned()
        }

        /// The newest notice the chat got, once a background answer lands (bounded).
        async fn notice(&self) -> Option<Entry> {
            for _ in 0..200 {
                if let Some(notice) = self.hub.store.last_of_kind(&Lane::main("b"), EntryKind::Notice, 0) {
                    return Some(notice);
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            None
        }
    }

    #[test]
    fn a_scheduled_message_is_saved_but_not_handed_on() {
        let hub = crate::chat::calls::context::tests::hub();
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "b", "name": "b", "backend": "claude", "cwd": ".",
        }))
        .unwrap();
        hub.store.save_bot(&cfg).unwrap();
        let e = crate::chat::messages::save_scheduled(
            &hub,
            &cfg,
            json!({"text": "later", "clientNonce": "n"}),
            crate::store::now_ms() + 60_000,
            None,
        )
        .unwrap();
        assert_eq!(e.data["status"], "scheduled");
        assert!(e.data["notBefore"].as_i64().unwrap() > crate::store::now_ms());
        assert_eq!(hub.store.queued_messages("b").unwrap().len(), 0, "a scheduled message is not queued yet");
    }

    /// A bare `/new` starts a fresh session when it is sent now; scheduled, its words would reach the agent as an
    /// ordinary turn, so the save refuses it. `/new` followed by words is not the command, and `/side` and `/plan`
    /// keep scheduling: the fire routes those itself.
    #[test]
    fn a_new_session_command_cannot_be_scheduled() {
        let hub = crate::chat::calls::context::tests::hub();
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "b", "name": "b", "backend": "claude", "cwd": ".",
        }))
        .unwrap();
        hub.store.save_bot(&cfg).unwrap();
        let at = crate::store::now_ms() + 60_000;
        let refused = crate::chat::messages::save_scheduled(&hub, &cfg, json!({"text": " /new "}), at, None)
            .expect_err("a scheduled /new would only reach the agent as text");
        assert!(refused.to_string().contains("/new"), "{refused}");
        assert_eq!(
            hub.store.scheduled_due("b", at + 1_000_000).unwrap().len(),
            0,
            "the refused command left nothing waiting"
        );
        crate::chat::messages::save_scheduled(&hub, &cfg, json!({"text": "/new please"}), at, None)
            .expect("/new with words is ordinary text");
        crate::chat::messages::save_scheduled(&hub, &cfg, json!({"text": "/side what changed?"}), at, None)
            .expect("/side still schedules");
        crate::chat::messages::save_scheduled(&hub, &cfg, json!({"text": "/plan the login"}), at, None)
            .expect("/plan still schedules");
    }

    /// An edit cannot turn a waiting message into a scheduled `/new` either: it would fire as text.
    #[tokio::test]
    async fn a_scheduled_message_cannot_be_edited_into_a_new_session_command() {
        let f = Fixture::new();
        let held = f.schedule("/side keep this", 120_000);
        let refused = f
            .call("updateScheduled", json!({"botId": "b", "entryId": held.id, "text": "/new"}))
            .await
            .expect_err("a scheduled /new is refused");
        assert!(refused.to_string().contains("/new"), "{refused}");
        let row = f.hub.store.entry(&held.id).unwrap();
        assert_eq!(row.data["status"], "scheduled");
        assert_eq!(row.data["text"], "/side keep this", "the row kept the words it had");
        f.close().await;
    }

    /// A queued row that already says `/new` (an API caller can create one) cannot be held for later without an edit:
    /// the words being scheduled are the row's own, so the hold is refused and the row stays queued.
    #[tokio::test]
    async fn holding_an_existing_new_session_command_for_later_is_refused() {
        let f = Fixture::new();
        let queued = f
            .hub
            .store
            .insert_entry(&Lane::main("b"), EntryKind::User, 1, &json!({"text": "/new", "status": "queued"}))
            .unwrap();
        let refused = f
            .call(
                "updateScheduled",
                json!({"botId": "b", "entryId": queued.id, "notBefore": crate::store::now_ms() + 120_000}),
            )
            .await
            .expect_err("a queued /new cannot be held for later");
        assert!(refused.to_string().contains("/new"), "{refused}");
        let row = f.hub.store.entry(&queued.id).unwrap();
        assert_eq!(row.data["status"], "queued", "it did not become a scheduled row");
        assert_eq!(row.data.get("notBefore"), None, "no time was written");
        f.close().await;
    }

    /// The API checks the row it read, but a second caller can hold for later after another caller changed the
    /// text. The actor re-checks the effective text inside the write, so a queued `/new` cannot become a
    /// scheduled one through that race.
    #[tokio::test]
    async fn a_hold_rechecks_the_text_after_a_racing_edit() {
        let f = Fixture::new();
        f.send("live now BLOCK").await;
        f.until(|| f.prompts().len() == 1).await;
        f.send("race me").await;
        let waiting = f.message("race me");
        assert_eq!(f.status_of(&waiting.id), "queued");
        // Caller A: a text-only edit, which is allowed to stay in the live queue.
        f.call("updateScheduled", json!({"botId": "b", "entryId": waiting.id, "text": "/new"})).await.unwrap();
        assert_eq!(f.hub.store.entry(&waiting.id).unwrap().data["text"], "/new");
        // Caller B: its API snapshot predates A's write, so only the actor can refuse it now.
        let (reply, answered) = tokio::sync::oneshot::channel();
        f.hub
            .send_cmd(
                "b",
                crate::agent::bot::Cmd::Hold {
                    entry_id: waiting.id.clone(),
                    text: None,
                    not_before: Some(crate::store::now_ms() + 120_000),
                    expected_rev: None,
                    pasted: vec![],
                    reply,
                },
            )
            .unwrap();
        let refused = answered.await.unwrap().expect_err("the actor re-checks the effective text");
        assert!(refused.to_string().contains("/new"), "{refused}");
        let row = f.hub.store.entry(&waiting.id).unwrap();
        assert_eq!(row.data["status"], "queued", "the row stayed live-queued");
        assert_eq!(row.data.get("notBefore"), None, "no time was written");
        f.close().await;
    }

    /// A retry whose draft was corrected after the answer was lost can rewrite the held row; that correction cannot
    /// turn it into a scheduled `/new` either.
    #[tokio::test]
    async fn a_retry_corrected_into_a_new_session_command_is_refused() {
        let f = Fixture::new();
        let at = crate::store::now_ms() + 120_000;
        let saved = f
            .call("scheduleSend", json!({"botId": "b", "text": "keep this", "notBefore": at, "clientNonce": "n-fix"}))
            .await
            .unwrap();
        let id = saved["entry"]["id"].as_str().unwrap().to_owned();
        let rev = saved["entry"]["rev"].as_i64().unwrap();
        let refused = f
            .call(
                "scheduleSend",
                json!({"botId": "b", "text": "/new", "notBefore": at, "clientNonce": "n-fix", "expectedRev": rev}),
            )
            .await
            .expect_err("the correction is refused");
        assert!(refused.to_string().contains("/new"), "{refused}");
        assert_eq!(f.hub.store.entry(&id).unwrap().data["text"], "keep this", "the row kept its words");
        f.close().await;
    }

    /// "Clear the time" carries the sheet's edit and sends it now; an edit into `/new` is refused instead of handing
    /// the command to the agent as ordinary text. The row keeps waiting as it was.
    #[tokio::test]
    async fn send_scheduled_now_refuses_an_edit_into_a_new_session_command() {
        let f = Fixture::new();
        let held = f.schedule("later words", 120_000);
        let refused = f
            .call("sendScheduledNow", json!({"botId": "b", "entryId": held.id, "text": "/new"}))
            .await
            .expect_err("sending /new now is refused");
        assert!(refused.to_string().contains("/new"), "{refused}");
        let row = f.hub.store.entry(&held.id).unwrap();
        assert_eq!(row.data["status"], "scheduled", "nothing was sent or cancelled");
        assert_eq!(row.data["text"], "later words", "the row kept its words");
        f.close().await;
    }

    /// Two asks to hold the same words (a doubled press, a retry whose answer was dropped) carry one
    /// `clientNonce`. The lookup and the save are one transaction, so only one message is saved and the sweep
    /// can never deliver it twice.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn schedule_sends_racing_on_one_nonce_are_saved_once() {
        let f = Fixture::new();
        let nonce = "one-send";
        // One time for every racer. Each call used to read the clock itself, so the payloads differed by a
        // few milliseconds and a corrected retry would try to overwrite the row the others were still saving.
        let at = crate::store::now_ms() + 120_000;
        let mut racing = Vec::new();
        for _ in 0..8 {
            let hub = f.hub.clone();
            racing.push(tokio::spawn(async move {
                crate::api::dispatch(
                    &hub,
                    &crate::api::devices::Caller::Local,
                    "scheduleSend",
                    json!({"botId": "b", "text": "only once", "notBefore": at, "clientNonce": nonce}),
                )
                .await
            }));
        }
        let mut ids = Vec::new();
        for task in racing {
            ids.push(task.await.unwrap().unwrap()["entry"]["id"].as_str().unwrap().to_owned());
        }
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 1, "every racer is answered with the one save: {ids:?}");
        let saved = f.hub.store.scheduled_due("b", crate::store::now_ms() + 1_000_000).unwrap();
        assert_eq!(
            saved.len(),
            1,
            "one message waits for its time: {:?}",
            saved.iter().map(|e| &e.id).collect::<Vec<_>>()
        );
        assert_eq!(saved[0].id, ids[0]);
        f.close().await;
    }

    #[test]
    fn a_scheduled_message_must_be_in_the_future_and_a_group_cannot_have_one() {
        let hub = crate::chat::calls::context::tests::hub();
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "b", "name": "b", "backend": "claude", "cwd": ".",
        }))
        .unwrap();
        hub.store.save_bot(&cfg).unwrap();
        assert!(
            crate::chat::messages::save_scheduled(
                &hub,
                &cfg,
                json!({"text": "later"}),
                crate::store::now_ms() - 1,
                None
            )
            .is_err()
        );
        // The floor is exactly the constant: at it the save is refused (it is a send by then); a hair
        // past it lands.
        assert!(
            crate::chat::messages::save_scheduled(
                &hub,
                &cfg,
                json!({"text": "later"}),
                crate::store::now_ms() + crate::chat::messages::SOONEST,
                None,
            )
            .is_err()
        );
        assert!(
            crate::chat::messages::save_scheduled(
                &hub,
                &cfg,
                json!({"text": "later"}),
                crate::store::now_ms() + crate::chat::messages::SOONEST + 5_000,
                None,
            )
            .is_ok()
        );
        let group: BotConfig = serde_json::from_value(json!({
            "id": "g", "name": "g", "kind": "group", "members": ["b"], "backend": "claude", "cwd": ".",
        }))
        .unwrap();
        assert!(
            crate::chat::messages::save_scheduled(
                &hub,
                &group,
                json!({"text": "later"}),
                crate::store::now_ms() + 60_000,
                None,
            )
            .is_err()
        );
    }

    /// A restart keeps the live queue for the next host (a queued message goes to its bot once the actors run) and
    /// keeps scheduled ones on their time.
    #[test]
    fn a_restart_keeps_scheduled_messages_and_the_live_queue() {
        let store = store_with_bot("b");
        let chat = Lane::main("b");
        let queued =
            store.insert_entry(&chat, EntryKind::User, 1, &json!({"text": "now", "status": "queued"})).unwrap();
        let scheduled = store
            .insert_entry(
                &chat,
                EntryKind::User,
                2,
                &json!({"text": "later", "status": "scheduled", "notBefore": crate::store::now_ms() + 60_000}),
            )
            .unwrap();
        let fired = store
            .insert_entry(
                &chat,
                EntryKind::User,
                3,
                &json!({"text": "fired before the stop", "status": "queued", "scheduledFired": true}),
            )
            .unwrap();
        store.expire_pending().unwrap();
        assert_eq!(store.entry(&queued.id).unwrap().data["status"], "queued", "the next host hands it on");
        assert_eq!(store.entry(&scheduled.id).unwrap().data["status"], "scheduled", "it fires after the restart");
        assert_eq!(store.entry(&fired.id).unwrap().data["status"], "queued", "its own outbox recovers it once");
        let queued_at_start: Vec<String> = store.queued_at_start().unwrap().into_iter().map(|e| e.id).collect();
        assert_eq!(queued_at_start, [queued.id], "a fired schedule is not handed on twice");
        let dispatched: Vec<String> = store.scheduled_dispatched().unwrap().into_iter().map(|e| e.id).collect();
        assert_eq!(dispatched, [fired.id]);
    }

    /// The sweep fires due messages oldest-time first, each taking its delivery-time place in the chat.
    #[tokio::test]
    async fn the_sweep_fires_due_messages_in_time_order() {
        let f = Fixture::new();
        let first = f.schedule("first", 150);
        let second = f.schedule("second", 700);
        f.until(|| f.prompts().len() == 2).await;
        let prompts = f.prompts();
        assert!(prompts[0].contains("first"), "earliest first: {prompts:?}");
        assert!(prompts[1].contains("second"), "earliest first: {prompts:?}");
        // Each took its delivery-time place, as a message typed then would.
        let turns = [first.id.clone(), second.id.clone()].map(|id| f.hub.store.entry(&id).unwrap().turn);
        assert!(turns[0] < turns[1], "the delivery-time turns, in fire order: {turns:?}");
        for e in [&first, &second] {
            assert_eq!(f.status_of(&e.id), "sent", "the turn started: it is no longer scheduled");
            assert!(f.hub.store.entry(&e.id).unwrap().data["notBefore"].is_null(), "firing clears the fields");
        }
        f.close().await;
    }

    /// A scheduled message whose time comes while the bot's turn is running enters the ordinary queue: it
    /// waits behind the running turn instead of pre-empting it, and delivers after.
    #[tokio::test]
    async fn a_scheduled_message_enters_the_queue_behind_a_live_one() {
        let f = Fixture::new();
        // A live send starts a turn (the agent's start takes a moment): the bot is busy while it runs.
        f.send("live now").await;
        let live = f
            .hub
            .store
            .history("b", i64::MAX, 50)
            .unwrap()
            .into_iter()
            .find(|e| e.kind == "user")
            .expect("the live message is saved");
        f.until(|| f.prompts().len() == 1).await;
        // Its time comes while that turn runs: it queues instead of interrupting.
        let scheduled = f.schedule("later", 1);
        f.until(|| f.status_of(&scheduled.id) != "scheduled").await;
        f.until(|| f.prompts().len() == 2).await;
        assert!(f.prompts()[0].contains("live now"), "the running turn first: {:#?}", f.prompts());
        assert!(f.prompts()[1].contains("later"), "the scheduled one delivered after: {:#?}", f.prompts());
        assert!(f.hub.store.entry(&scheduled.id).unwrap().turn > live.turn, "its place is its delivery time");
        assert_eq!(f.status_of(&scheduled.id), "sent");
        f.close().await;
    }

    /// `updateScheduled` on a message waiting in the live queue: its text changes where it waits, and a
    /// time holds it for later — it leaves the queue, so the ending turn delivers it only at its time,
    /// with the edited text.
    #[tokio::test]
    async fn a_waiting_message_can_be_edited_and_held_for_later() {
        let f = Fixture::new();
        // A live send starts a turn; a second message right behind it waits in the queue.
        f.send("live now").await;
        f.send("first draft").await;
        let waiting = f.message("first draft");
        assert_eq!(f.status_of(&waiting.id), "queued");
        // The text changes where it waits…
        f.call("updateScheduled", json!({"botId": "b", "entryId": waiting.id, "text": "held and edited"}))
            .await
            .unwrap();
        // …and a time holds it out of the live queue.
        f.call(
            "updateScheduled",
            json!({"botId": "b", "entryId": waiting.id, "notBefore": crate::store::now_ms() + 60_000}),
        )
        .await
        .unwrap();
        f.until(|| f.status_of(&waiting.id) == "scheduled").await;
        // The floor is not what this test exercises: move the fire time to just about now.
        let mut held = f.hub.store.entry(&waiting.id).unwrap();
        held.data["notBefore"] = json!(crate::store::now_ms() + 150);
        f.hub.set_entry(&waiting.id, &held.data).unwrap();
        // The running turn ends with nothing new to deliver: the live queue no longer holds it.
        f.until(|| f.prompts().len() == 2 && f.prompts()[1].contains("held and edited")).await;
        assert!(!f.prompts()[1].contains("first draft"), "the queue's copy is the edited one");
        assert_eq!(f.status_of(&waiting.id), "sent");
        f.close().await;
    }

    /// Editing a queued message rebuilds the prompt waiting in its actor: the new words still carry the
    /// quote, the expanded skill command and the attachment paths of the entry the user originally sent.
    #[tokio::test]
    async fn a_waiting_message_edit_keeps_its_whole_prompt_context() {
        let f = Fixture::new();
        // A turn that stays open (the fixture waits for `release`): the second message waits in the queue
        // while the edit lands, so the test is not racing the first turn's end.
        f.send("live now BLOCK").await;
        f.until(|| f.prompts().len() == 1).await;
        let live = f
            .hub
            .store
            .history("b", i64::MAX, 50)
            .unwrap()
            .into_iter()
            .find(|e| e.kind == "user" && e.data["text"] == "live now BLOCK")
            .expect("the live message is saved");
        let upload = uuid::Uuid::new_v4().to_string();
        f.call(
            "upload",
            json!({"botId": "b", "uploadId": upload, "name": "context.txt", "data": "Y29udGV4dA==", "done": true}),
        )
        .await
        .unwrap();
        f.call(
            "send",
            json!({"botId": "b", "text": "/pdf original draft", "replyTo": live.id,
                  "attachments": [upload], "clientNonce": "queued-context"}),
        )
        .await
        .unwrap();
        let waiting = f.message("/pdf original draft");
        f.until(|| f.status_of(&waiting.id) == "queued").await;
        f.call("updateScheduled", json!({"botId": "b", "entryId": waiting.id, "text": "/pdf edited draft"}))
            .await
            .unwrap();
        // The first turn was held open by `BLOCK`: release it so the queued message starts.
        let root = PathBuf::from(f.hub.store.bot("b").unwrap().unwrap().config.cwd);
        std::fs::write(root.join("release"), "").unwrap();
        f.until(|| f.prompts().len() == 2).await;
        let delivered = &f.prompts()[1];
        assert!(delivered.contains("edited draft"), "the edit reaches the agent: {delivered}");
        assert!(!delivered.contains("original draft"), "the old words are gone: {delivered}");
        assert!(delivered.contains("This replies to the user's earlier message:"), "the quote survives: {delivered}");
        assert!(delivered.contains("The user picked the \"PDF\" skill"), "the skill expansion survives: {delivered}");
        assert!(delivered.contains("read them from these paths"), "the attachment instruction survives: {delivered}");
        assert!(delivered.contains("context.txt"), "the attachment path survives: {delivered}");
        f.close().await;
    }

    /// Two windows edit the same waiting message from the same revision. The first lands; the second
    /// carries that now-stale revision and is refused by the actor instead of overwriting the newer words.
    #[tokio::test]
    async fn a_second_edit_at_the_same_revision_is_refused_by_the_actor() {
        let f = Fixture::new();
        f.send("live now BLOCK").await;
        f.until(|| f.prompts().len() == 1).await;
        f.send("first draft").await;
        let waiting = f.message("first draft");
        f.until(|| f.status_of(&waiting.id) == "queued").await;
        let rev = waiting.rev;
        let first = f
            .call(
                "updateScheduled",
                json!({"botId": "b", "entryId": waiting.id, "text": "first editor", "expectedRev": rev}),
            )
            .await;
        assert!(first.is_ok(), "the first edit is acknowledged: {first:?}");
        f.until(|| f.hub.store.entry(&waiting.id).unwrap().data["text"] == "first editor").await;
        let landed = f.hub.store.entry(&waiting.id).unwrap();
        let second = f
            .call(
                "updateScheduled",
                json!({"botId": "b", "entryId": waiting.id, "text": "stale editor", "expectedRev": rev}),
            )
            .await;
        assert!(second.is_err(), "a stale revision is refused to the caller, not stored as success");
        let now = f.hub.store.entry(&waiting.id).unwrap();
        assert_eq!(now.data["text"], "first editor", "the stale edit did not overwrite the first");
        assert_eq!(now.rev, landed.rev, "a refused edit writes nothing");
        // Release the running turn: the bot receives the words the first editor saved.
        let root = PathBuf::from(f.hub.store.bot("b").unwrap().unwrap().config.cwd);
        std::fs::write(root.join("release"), "").unwrap();
        f.until(|| f.prompts().len() == 2).await;
        assert!(f.prompts()[1].contains("first editor"), "{:?}", f.prompts());
        assert!(!f.prompts()[1].contains("stale editor"), "{:?}", f.prompts());
        f.close().await;
    }

    /// A message edited into a `/side` question while it waits is answered off to the side: it leaves the
    /// live queue instead of reaching the bot's own session as the user's next turn.
    #[tokio::test]
    async fn a_waiting_message_edited_into_side_is_answered_off_to_the_side() {
        let f = Fixture::new();
        f.send("live now BLOCK").await;
        f.until(|| f.prompts().len() == 1).await;
        f.send("a normal message").await;
        let waiting = f.message("a normal message");
        f.until(|| f.status_of(&waiting.id) == "queued").await;
        f.call(
            "updateScheduled",
            json!({"botId": "b", "entryId": waiting.id, "text": "/side what did you find so far?"}),
        )
        .await
        .unwrap();
        // The aside starts its own answer and is marked sent, out of the live queue.
        f.until(|| f.status_of(&waiting.id) == "sent").await;
        // Let the live BLOCK turn end while the side answer is still running: a still-queued message would
        // now reach the bot's own session, which is exactly what this edit must prevent.
        let root = PathBuf::from(f.hub.store.bot("b").unwrap().unwrap().config.cwd);
        std::fs::write(root.join("release"), "").unwrap();
        // The side agent's snapshot quotes the live turn's "BLOCK", and the fixture holds any prompt containing it
        // until a `release` appears in its own working folder.
        let background = crate::service::data_dir().join("background");
        std::fs::create_dir_all(&background).unwrap();
        let side_release = background.join("release");
        std::fs::write(&side_release, "").unwrap();
        f.until(|| f.hub.store.last_of_kind(&Lane::main("b"), EntryKind::Notice, 0).is_some()).await;
        let notice = f.notice().await.expect("the aside is answered with a notice");
        let _ = std::fs::remove_file(&side_release);
        assert_eq!(notice.data["side"], true);
        assert!(
            notice.data["text"].as_str().unwrap_or_default().contains("what did you find so far"),
            "{}",
            notice.data["text"]
        );
        tokio::time::sleep(Duration::from_millis(400)).await;
        let own = f.own_prompts();
        assert_eq!(own.len(), 1, "the bot's own session only ever saw the live turn: {own:?}");
        assert!(!own.iter().any(|p| p.contains("what did you find")), "{own:?}");
        f.close().await;
    }

    /// A message edited into `/plan` while it waits goes to the plan command path. It leaves the live queue
    /// instead of becoming the bot's next turn, which would run the command with the bot's own tools. The unit
    /// test host has no OS sandbox, so the plan thread itself reports why it didn't open.
    #[tokio::test]
    async fn a_waiting_message_edited_into_plan_is_not_a_turn_of_the_bot() {
        let f = Fixture::new();
        f.send("live now BLOCK").await;
        f.until(|| f.prompts().len() == 1).await;
        f.send("a normal message").await;
        let waiting = f.message("a normal message");
        f.until(|| f.status_of(&waiting.id) == "queued").await;
        f.call("updateScheduled", json!({"botId": "b", "entryId": waiting.id, "text": "/plan fix the login"}))
            .await
            .unwrap();
        let edited = f.hub.store.entry(&waiting.id).unwrap();
        assert_eq!(edited.data["plan"], true, "the edit made it a plan command");
        assert_eq!(edited.data["status"], "sent", "a plan command is handed on, not left queued for the bot");
        let notice = f.notice().await.expect("the plan command's outcome is said in the chat");
        let said = notice.data["text"].as_str().unwrap_or_default();
        assert!(
            said.contains("fix the login")
                || said.starts_with("The plan thread didn't open: Plan mode isn't available"),
            "the plan command went to the plan handler: {said}"
        );
        let root = PathBuf::from(f.hub.store.bot("b").unwrap().unwrap().config.cwd);
        std::fs::write(root.join("release"), "").unwrap();
        tokio::time::sleep(Duration::from_millis(400)).await;
        let own = f.own_prompts();
        assert_eq!(own.len(), 1, "the bot's own session only ever saw the live turn: {own:?}");
        assert!(!own.iter().any(|p| p.contains("fix the login")), "{own:?}");
        f.close().await;
    }

    /// `updateScheduled` changes the text and the time; `cancelScheduled` takes it back for good; a fire
    /// after a cancel delivers nothing.
    #[tokio::test]
    async fn a_scheduled_message_can_be_edited_and_cancelled() {
        let f = Fixture::new();
        let e = f.schedule("first draft", 60_000);
        let edited = f
            .call(
                "updateScheduled",
                json!({"botId": "b", "entryId": e.id, "text": "edited", "notBefore": crate::store::now_ms() + 120_000}),
            )
            .await
            .unwrap();
        assert_eq!(edited["entry"]["data"]["text"], "edited");
        assert!(edited["entry"]["data"]["notBefore"].as_i64().unwrap() > crate::store::now_ms() + 100_000);
        f.call("cancelScheduled", json!({"botId": "b", "entryId": e.id})).await.unwrap();
        assert_eq!(f.status_of(&e.id), "cancelled");
        // Past its (cancelled) time — the due query must leave it out — the sweep delivers nothing more.
        let mut cancelled = f.hub.store.entry(&e.id).unwrap();
        cancelled.data["notBefore"] = (crate::store::now_ms() - 1).into();
        f.hub.store.update_entry(&e.id, &cancelled.data).unwrap();
        sweep(&f.hub).unwrap();
        assert_eq!(f.status_of(&e.id), "cancelled");
        assert_eq!(f.prompts().len(), 0);
        // Editing something that already went out is refused (while it merely waited it was editable).
        let fired = f.schedule("will fire", 50);
        f.until(|| f.status_of(&fired.id) == "sent").await;
        let late_edit = f.call("updateScheduled", json!({"botId": "b", "entryId": fired.id, "text": "too late"})).await;
        assert!(late_edit.is_err());
        f.close().await;
    }

    /// Two windows hold the same sheet. After one saves newer words, the other's save is refused
    /// and leaves those words and the scheduled time alone.
    #[tokio::test]
    async fn a_stale_update_does_not_replace_a_newer_edit() {
        let f = Fixture::new();
        let e = f.schedule("the first window's old words", 60_000);
        let edited = f
            .call("updateScheduled", json!({"botId": "b", "entryId": e.id, "text": "the second window's newer words"}))
            .await
            .unwrap();
        assert!(edited["entry"]["rev"].as_i64().unwrap() > e.rev);
        let stale = f
            .call(
                "updateScheduled",
                json!({"botId": "b", "entryId": e.id, "text": "the first window's stale words",
                   "notBefore": crate::store::now_ms() + 120_000, "expectedRev": e.rev}),
            )
            .await;
        assert!(stale.is_err(), "the stale sheet is refused");
        let current = f.hub.store.entry(&e.id).unwrap();
        assert_eq!(current.data["text"], "the second window's newer words");
        assert_eq!(current.data["status"], "scheduled");
        assert!(f.prompts().is_empty(), "nothing reaches the agent: {:?}", f.prompts());
        let saved = f
            .call(
                "updateScheduled",
                json!({"botId": "b", "entryId": e.id, "text": "the current final words", "expectedRev": current.rev}),
            )
            .await;
        assert!(saved.is_ok(), "the current sheet can still save: {saved:?}");
        assert_eq!(f.hub.store.entry(&e.id).unwrap().data["text"], "the current final words");
        f.close().await;
    }

    /// `sendScheduledNow` delivers at once: it enters the ordinary queue as the sweep would.
    #[tokio::test]
    async fn send_scheduled_now_delivers_immediately() {
        let f = Fixture::new();
        let e = f.schedule("now please", 60_000);
        f.call("sendScheduledNow", json!({"botId": "b", "entryId": e.id})).await.unwrap();
        f.until(|| f.prompts().len() == 1).await;
        assert!(f.prompts()[0].contains("now please"));
        assert_eq!(f.status_of(&e.id), "sent");
        f.close().await;
    }

    /// "Clear the time" in the edit sheet sends the text currently in the sheet, not the saved draft.
    #[tokio::test]
    async fn send_scheduled_now_carries_the_sheet_edit() {
        let f = Fixture::new();
        let e = f.schedule("the old draft", 60_000);
        f.call("sendScheduledNow", json!({"botId": "b", "entryId": e.id, "text": "the edited words"})).await.unwrap();
        f.until(|| f.prompts().len() == 1).await;
        assert!(f.prompts()[0].contains("the edited words"), "{:?}", f.prompts());
        assert!(!f.prompts()[0].contains("the old draft"));
        assert_eq!(f.status_of(&e.id), "sent");
        f.close().await;
    }

    /// Two windows hold the same sheet. After one saves newer words, the other's Clear-the-time action is
    /// rejected as one operation: it neither replaces those words nor fires the message.
    #[tokio::test]
    async fn a_stale_clear_time_neither_replaces_nor_fires_a_newer_edit() {
        let f = Fixture::new();
        let e = f.schedule("the first window's old words", 60_000);
        let edited = f
            .call("updateScheduled", json!({"botId": "b", "entryId": e.id, "text": "the second window's newer words"}))
            .await
            .unwrap();
        assert!(edited["entry"]["rev"].as_i64().unwrap() > e.rev);
        let stale = f
            .call(
                "sendScheduledNow",
                json!({"botId": "b", "entryId": e.id, "expectedRev": e.rev, "text": "the first window's stale words"}),
            )
            .await;
        assert!(stale.is_err(), "the stale sheet is refused");
        let current = f.hub.store.entry(&e.id).unwrap();
        assert_eq!(current.data["text"], "the second window's newer words");
        assert_eq!(current.data["status"], "scheduled", "a refused replacement does not fire");
        assert!(current.data["notBefore"].is_i64());
        assert!(f.prompts().is_empty(), "nothing reaches the agent: {:?}", f.prompts());

        let sent = f
            .call(
                "sendScheduledNow",
                json!({"botId": "b", "entryId": e.id, "expectedRev": current.rev, "text": "the current final words"}),
            )
            .await;
        assert!(sent.is_ok(), "the current sheet can still send: {sent:?}");
        f.until(|| f.prompts().len() == 1).await;
        assert!(f.prompts()[0].contains("the current final words"), "{:?}", f.prompts());
        f.close().await;
    }

    /// An update and a clear-time fire that start from the same sheet rev cannot both land. Whichever wins,
    /// the loser's snapshot never overwrites it.
    #[tokio::test]
    async fn an_edit_and_clear_time_are_atomic_when_they_race() {
        let f = Fixture::new();
        let e = f.schedule("before the race", 60_000);
        let edit = f.call("updateScheduled", json!({"botId": "b", "entryId": e.id, "text": "the edit that raced"}));
        let fire = f.call(
            "sendScheduledNow",
            json!({"botId": "b", "entryId": e.id, "expectedRev": e.rev, "text": "the clear that raced"}),
        );
        let (edit, fire) = tokio::join!(edit, fire);
        assert_ne!(edit.is_ok(), fire.is_ok(), "exactly one transition lands: edit={edit:?} fire={fire:?}");
        let current = f.hub.store.entry(&e.id).unwrap();
        if edit.is_ok() {
            assert_eq!(current.data["status"], "scheduled");
            assert_eq!(current.data["text"], "the edit that raced");
            assert!(f.prompts().is_empty(), "the losing fire delivered nothing");
        } else {
            assert_ne!(current.data["status"], "scheduled");
            assert_eq!(current.data["text"], "the clear that raced");
            f.until(|| f.prompts().len() == 1).await;
        }
        f.close().await;
    }

    /// The due sweep and Send-now racing on the same scheduled row deliver exactly one turn: both use the
    /// revision-checked one-way flip, and the loser finds the row is no longer scheduled.
    #[tokio::test]
    async fn a_due_sweep_and_send_now_deliver_once() {
        let f = Fixture::new();
        let e = f.schedule("only once", 1);
        let snapshot = f.hub.store.entry(&e.id).unwrap();
        let fired = crate::chat::messages::fire_scheduled(&f.hub, &snapshot).unwrap();
        assert!(fired.is_some(), "the sweep's flip wins");
        let late = f.call("sendScheduledNow", json!({"botId": "b", "entryId": e.id})).await;
        assert!(late.is_err(), "Send-now loses to the message that already fired");
        f.until(|| f.prompts().len() == 1 && f.status_of(&e.id) == "sent").await;
        sweep(&f.hub).unwrap();
        assert_eq!(f.prompts().len(), 1, "{:?}", f.prompts());
        f.close().await;
    }

    /// A crash after the durable flip but before hand-on leaves a queued marker; the next start hands it on
    /// once, and running recovery again cannot deliver it a second time.
    #[tokio::test]
    async fn a_restart_recovers_a_fired_message_once() {
        let f = Fixture::new();
        let e = f.schedule("after the restart", 60_000);
        let current = f.hub.store.entry(&e.id).unwrap();
        let mut data = current.data.clone();
        data["status"] = "queued".into();
        data["scheduledFired"] = true.into();
        if let Some(o) = data.as_object_mut() {
            o.remove("notBefore");
        }
        let fired = f.hub.store.flip_scheduled(&e.id, Some(2), &data, current.rev).unwrap().expect("the fire lands");
        assert_eq!(fired.data["status"], "queued");
        f.hub.store.expire_pending().unwrap();
        assert_eq!(f.status_of(&e.id), "queued", "restart does not expire a fired scheduled message");
        dispatch_pending(&f.hub).unwrap();
        f.until(|| f.prompts().len() == 1 && f.status_of(&e.id) == "sent").await;
        dispatch_pending(&f.hub).unwrap();
        sweep(&f.hub).unwrap();
        assert_eq!(f.prompts().len(), 1, "the entry id keeps recovery idempotent: {:?}", f.prompts());
        f.close().await;
    }

    /// A `/side` question held for later is answered off to the side when its time comes: it is never queued
    /// behind the bot's running turn and its text never reaches the bot's own session.
    #[tokio::test]
    async fn a_scheduled_side_question_is_answered_off_to_the_side() {
        let f = Fixture::new();
        let e = f.schedule("/side what did you find so far?", 1);
        assert_eq!(e.data["side"], true, "the aside is marked as one while it waits");
        f.until(|| f.status_of(&e.id) == "sent").await;
        let fired = f.hub.store.entry(&e.id).unwrap();
        assert_eq!(fired.data["side"], true);
        // The aside answered — the fixture agent answers the snapshot's question — rather than being dropped on
        // the floor: the notice is this question's answer, kept aside.
        let notice = f.notice().await.expect("the aside is answered with a notice");
        assert_eq!(notice.data["side"], true, "the answer is an aside too, kept out of the transcript");
        assert!(
            notice.data["text"].as_str().unwrap_or_default().contains("what did you find so far"),
            "{}",
            notice.data["text"]
        );
        f.hub.shutdown().await;
        let own = f.own_prompts();
        let _ = std::fs::remove_dir_all(&f.dir);
        assert!(own.is_empty(), "the bot's own session never sees it: {own:?}");
    }

    /// A `/plan` command held for later goes to the plan command path when it fires. It is not queued as a turn of
    /// the bot's own, and the command text never reaches that session. The unit test host has no OS sandbox, so
    /// the plan thread itself reports why it didn't open.
    #[tokio::test]
    async fn a_scheduled_plan_command_is_not_a_turn_of_the_bot() {
        let f = Fixture::new();
        let e = f.schedule("/plan fix the login", 1);
        assert_eq!(e.data["plan"], true, "the plan command is marked while it waits");
        f.until(|| f.status_of(&e.id) == "sent").await;
        let fired = f.hub.store.entry(&e.id).unwrap();
        assert_eq!(fired.data["plan"], true);
        assert!(fired.data["notBefore"].is_null(), "a fired plan command is no longer waiting on a clock");
        let notice = f.notice().await.expect("the plan command's outcome is said in the chat");
        let said = notice.data["text"].as_str().unwrap_or_default();
        assert!(
            said.contains("fix the login")
                || said.starts_with("The plan thread didn't open: Plan mode isn't available"),
            "the plan command went to the plan handler: {said}"
        );
        f.hub.shutdown().await;
        let own = f.own_prompts();
        let _ = std::fs::remove_dir_all(&f.dir);
        assert!(own.is_empty(), "the bot's own session never sees the command: {own:?}");
    }

    /// A host that stops between the flip and the hand-on of a scheduled aside leaves the queued outbox row: the
    /// next start answers it once and marks it sent, so a later start does not answer it again.
    #[tokio::test]
    async fn a_restart_recovers_a_fired_aside_once() {
        let f = Fixture::new();
        let e = f.schedule("/side what did you find so far?", 60_000);
        let current = f.hub.store.entry(&e.id).unwrap();
        let mut data = current.data.clone();
        data["status"] = "queued".into();
        data["scheduledFired"] = true.into();
        if let Some(o) = data.as_object_mut() {
            o.remove("notBefore");
        }
        let fired = f.hub.store.flip_scheduled(&e.id, Some(2), &data, current.rev).unwrap().expect("the fire lands");
        assert_eq!(fired.data["status"], "queued");
        // The host stops here, before the aside was handed on.
        dispatch_pending(&f.hub).unwrap();
        assert_eq!(f.status_of(&e.id), "sent", "the recovered aside stops waiting");
        dispatch_pending(&f.hub).unwrap();
        sweep(&f.hub).unwrap();
        assert!(f.notice().await.is_some(), "the aside is answered");
        // One answer, not one per start: the row is no longer the outbox's.
        assert!(f.hub.store.scheduled_dispatched().unwrap().is_empty());
        f.hub.shutdown().await;
        let own = f.own_prompts();
        let _ = std::fs::remove_dir_all(&f.dir);
        assert!(own.is_empty(), "the bot's own session never sees it: {own:?}");
    }

    /// A reaction after the flip bumps the revision before the aside is marked sent. The mark still lands,
    /// the reaction and any newer words stay, and a later start does not answer the question again.
    #[tokio::test]
    async fn a_reaction_after_the_flip_still_marks_the_aside_sent() {
        let f = Fixture::new();
        let e = f.schedule("/side what did you find so far?", 60_000);
        let current = f.hub.store.entry(&e.id).unwrap();
        let mut data = current.data.clone();
        data["status"] = "queued".into();
        data["scheduledFired"] = true.into();
        data["side"] = true.into();
        if let Some(o) = data.as_object_mut() {
            o.remove("notBefore");
            o.remove("scheduledAt");
        }
        let turned = f.hub.store.flip_scheduled(&e.id, Some(2), &data, current.rev).unwrap().expect("the fire lands");
        f.hub
            .edit_entry(&turned.id, |cur| {
                cur.data["text"] = "words that landed during the flip".into();
                Ok(true)
            })
            .unwrap();
        let reacted = f.hub.react(&turned.id, "👍").unwrap();
        assert_ne!(reacted.rev, turned.rev, "the reaction moved the revision the mark used to require");
        let cfg = f.hub.store.bot("b").unwrap().unwrap().config;
        // The snapshot from the flip, not the reacted row: that is the revision `mark_sent` used to require.
        crate::chat::messages::hand_on(&f.hub, &cfg, &turned).unwrap();
        let row = f.hub.store.entry(&e.id).unwrap();
        assert_eq!(row.data["status"], "sent");
        assert_eq!(row.data["text"], "words that landed during the flip");
        assert_eq!(row.data["reactions"], json!(["👍"]));
        assert!(f.hub.store.scheduled_dispatched().unwrap().is_empty(), "the aside is no longer waiting");
        dispatch_pending(&f.hub).unwrap();
        assert!(f.hub.store.scheduled_dispatched().unwrap().is_empty(), "a later start does not answer it again");
        f.close().await;
    }

    /// An edit decides the routing too: a held `/side` question edited into an ordinary message delivers to the
    /// bot, and an ordinary message edited into a `/side` question goes off to the side.
    #[tokio::test]
    async fn an_edited_schedule_delivers_where_its_text_now_belongs() {
        let f = Fixture::new();
        let ordinary = f.schedule("/side what did you find?", 60_000);
        let edited = f
            .call("updateScheduled", json!({"botId": "b", "entryId": ordinary.id, "text": "an ordinary message now"}))
            .await;
        assert!(edited.is_ok(), "{edited:?}");
        let mut due = f.hub.store.entry(&ordinary.id).unwrap();
        due.data["notBefore"] = json!(crate::store::now_ms() + 1);
        f.hub.set_entry(&ordinary.id, &due.data).unwrap();
        f.until(|| f.prompts().len() == 1).await;
        assert!(f.prompts()[0].contains("an ordinary message now"), "{:?}", f.prompts());
        assert_eq!(f.status_of(&ordinary.id), "sent");
        assert!(f.hub.store.entry(&ordinary.id).unwrap().data["side"].is_null(), "the aside mark is gone");

        // The other way round: what is now a `/side` question stays out of the bot's session.
        let aside = f.schedule("a normal message", 60_000);
        let edited = f
            .call("updateScheduled", json!({"botId": "b", "entryId": aside.id, "text": "/side what did you find?"}))
            .await;
        assert!(edited.is_ok(), "{edited:?}");
        let mut due = f.hub.store.entry(&aside.id).unwrap();
        due.data["notBefore"] = json!(crate::store::now_ms() + 1);
        f.hub.set_entry(&aside.id, &due.data).unwrap();
        f.until(|| f.status_of(&aside.id) != "scheduled").await;
        let fired = f.hub.store.entry(&aside.id).unwrap();
        assert_eq!(fired.data["side"], true, "the edit made it an aside");
        assert_eq!(fired.data["status"], "sent");
        f.hub.shutdown().await;
        let own = f.own_prompts();
        let _ = std::fs::remove_dir_all(&f.dir);
        assert_eq!(own.len(), 1, "only the ordinary message reached the bot: {own:?}");
        assert!(own[0].contains("an ordinary message now"), "{own:?}");
    }

    /// The due query: only due entries, soonest first.
    #[test]
    fn the_due_query_filters_and_orders_by_fire_time() {
        let store = store_with_bot("b");
        let chat = Lane::main("b");
        let now = crate::store::now_ms();
        let late = store
            .insert_entry(
                &chat,
                EntryKind::User,
                1,
                &json!({"text": "late", "status": "scheduled", "notBefore": now + 5_000}),
            )
            .unwrap();
        let due_second = store
            .insert_entry(
                &chat,
                EntryKind::User,
                2,
                &json!({"text": "due-second", "status": "scheduled", "notBefore": now}),
            )
            .unwrap();
        let due_first = store
            .insert_entry(
                &chat,
                EntryKind::User,
                3,
                &json!({"text": "due-first", "status": "scheduled", "notBefore": now - 1_000}),
            )
            .unwrap();
        let due = store.scheduled_due("b", now).unwrap();
        assert_eq!(due.iter().map(|e| e.id.clone()).collect::<Vec<_>>(), [due_first.id, due_second.id]);
        assert!(!due.iter().any(|e| e.id == late.id));
    }

    /// A rewind marks a scheduled message `removed` and leaves its status and fire time. It must not
    /// come due, it must not flip into the queue, and neither the sweep nor `hand_on` may send it.
    #[tokio::test]
    async fn a_rewound_schedule_never_fires() {
        let f = Fixture::new();
        // A cancel writes `removed` into the new payload. The guard looks at the current row, so this still lands.
        let live = f.schedule("still waiting", 60_000);
        let mut cancel = live.data.clone();
        cancel["status"] = "cancelled".into();
        cancel["removed"] = true.into();
        let cancelled = f.hub.store.flip_scheduled(&live.id, None, &cancel, live.rev).unwrap();
        let cancelled = cancelled.expect("a waiting schedule can still be cancelled");
        assert_eq!(cancelled.data["status"], "cancelled");
        assert_eq!(cancelled.data["removed"], true);
        let e = f.schedule("taken back", -1_000);
        assert!(
            f.hub.store.scheduled_due("b", i64::MAX).unwrap().iter().any(|row| row.id == e.id),
            "it is due before the rewind"
        );
        let rewound = f.hub.store.rewind_entries("b", e.seq, e.turn).unwrap();
        assert!(rewound.iter().any(|row| row.id == e.id), "the rewind took this row");
        let row = f.hub.store.entry(&e.id).unwrap();
        assert_eq!(row.data["status"], "scheduled");
        assert_eq!(row.data["removed"], true);
        assert!(
            f.hub.store.scheduled_due("b", i64::MAX).unwrap().iter().all(|due| due.id != e.id),
            "a withdrawn schedule is not due"
        );
        let flipped = f
            .hub
            .store
            .flip_scheduled(
                &row.id,
                Some(2),
                &json!({"text": "taken back", "status": "queued", "scheduledFired": true}),
                row.rev,
            )
            .unwrap();
        assert!(flipped.is_none(), "a withdrawn schedule cannot be fired");
        let still = f.hub.store.entry(&e.id).unwrap();
        assert_eq!(still.data["status"], "scheduled");
        assert_eq!(still.data["removed"], true);
        sweep(&f.hub).unwrap();
        assert!(f.prompts().is_empty(), "the sweep does not send it: {:?}", f.prompts());
        let cfg = f.hub.store.bot("b").unwrap().unwrap().config;
        crate::chat::messages::hand_on(&f.hub, &cfg, &still).unwrap();
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_secs(2) && f.prompts().is_empty() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(f.prompts().is_empty(), "hand_on does not send a withdrawn schedule: {:?}", f.prompts());
        f.close().await;
    }

    /// A scheduled message's moves are one-way: the first transition lands, and a later one — a cancel racing a
    /// fire, two fires — is refused, so a snapshot taken earlier can never overwrite it.
    #[test]
    fn a_scheduled_message_moves_one_way() {
        let store = store_with_bot("b");
        let e = store
            .insert_entry(
                &Lane::main("b"),
                EntryKind::User,
                1,
                &json!({"text": "later", "status": "scheduled", "notBefore": crate::store::now_ms() + 60_000}),
            )
            .unwrap();
        let fired = store.flip_scheduled(&e.id, Some(2), &json!({"text": "later", "status": "queued"}), e.rev).unwrap();
        assert!(fired.is_some(), "the first move lands");
        let raced = store
            .flip_scheduled(&e.id, None, &json!({"text": "later", "status": "cancelled", "removed": true}), e.rev)
            .unwrap();
        assert!(raced.is_none(), "a second mover finds it isn't scheduled any more");
        assert_eq!(store.entry(&e.id).unwrap().data["status"], "queued", "the first move stands");
        assert_eq!(store.entry(&e.id).unwrap().turn, 2, "the fire's turn is kept");
    }

    /// An edit that lands first keeps its text: a fire holding a snapshot from before the edit finds the rev
    /// moved and refuses, so the sweep re-reads and delivers what was actually said.
    #[test]
    fn a_stale_fire_loses_to_a_landed_edit() {
        let store = store_with_bot("b");
        let e = store
            .insert_entry(
                &Lane::main("b"),
                EntryKind::User,
                1,
                &json!({"text": "first words", "status": "scheduled", "notBefore": crate::store::now_ms() + 60_000}),
            )
            .unwrap();
        // The edit lands first, as `updateScheduled` does: new text, still scheduled.
        let edited = store
            .flip_scheduled(
                &e.id,
                None,
                &json!({"text": "edited words", "status": "scheduled", "notBefore": crate::store::now_ms() + 60_000}),
                e.rev,
            )
            .unwrap();
        assert!(edited.is_some(), "the edit lands");
        // A fire holding the pre-edit snapshot loses: the rev moved under it.
        let raced =
            store.flip_scheduled(&e.id, Some(2), &json!({"text": "first words", "status": "queued"}), e.rev).unwrap();
        assert!(raced.is_none(), "the stale fire is refused");
        assert_eq!(store.entry(&e.id).unwrap().data["text"], "edited words", "the edit's text stands");
    }

    /// The refusals the desktop relies on: files and calls can't be scheduled, and a time too soon to be
    /// anything but a send is refused on both paths — a save and a hold.
    #[tokio::test]
    async fn files_calls_and_a_too_soon_time_are_refused() {
        let f = Fixture::new();
        // Files and calls are immediate-only.
        let files = f
            .call(
                "scheduleSend",
                json!({"botId": "b", "text": "with a file", "notBefore": crate::store::now_ms() + 60_000,
                  "attachments": [{"id": "a1", "name": "a.txt"}], "clientNonce": "n-files"}),
            )
            .await
            .unwrap_err();
        assert!(format!("{files:#}").contains("files"), "files refused: {files:#}");
        let call = f
            .call(
                "scheduleSend",
                json!({"botId": "b", "text": "in a call", "notBefore": crate::store::now_ms() + 60_000,
                  "call": "c1", "clientNonce": "n-call"}),
            )
            .await
            .unwrap_err();
        assert!(format!("{call:#}").contains("call"), "calls refused: {call:#}");
        // A time at the floor is a send, not a schedule: refused on the save path...
        let floor = f
            .call(
                "scheduleSend",
                json!({"botId": "b", "text": "too soon", "notBefore": crate::store::now_ms() + 10_000,
                  "clientNonce": "n-floor"}),
            )
            .await
            .unwrap_err();
        assert!(format!("{floor:#}").contains("at least 30"), "the floor refuses a save: {floor:#}");
        // ...and on the hold path (a queued message asked to fire too soon).
        f.send("live now").await;
        f.send("waiting").await;
        let waiting = f.message("waiting");
        let hold = f
            .call(
                "updateScheduled",
                json!({"botId": "b", "entryId": waiting.id, "notBefore": crate::store::now_ms() + 10_000}),
            )
            .await
            .unwrap_err();
        assert!(format!("{hold:#}").contains("at least 30"), "the floor refuses a hold: {hold:#}");
        f.close().await;
    }

    /// A retry whose answer was lost, after the user corrected the draft, must not leave the first words
    /// scheduled. The nonce still names one row.
    #[tokio::test]
    async fn a_changed_retry_updates_the_one_scheduled_row() {
        let f = Fixture::new();
        let nonce = "retry-changed";
        let first_at = crate::store::now_ms() + 120_000;
        let first = f
            .call("scheduleSend", json!({"botId": "b", "text": "first", "clientNonce": nonce, "notBefore": first_at}))
            .await
            .unwrap();
        let id = first["entry"]["id"].as_str().unwrap().to_owned();
        let second_at = first_at + 60_000;
        let second = f.call(
            "scheduleSend",
            json!({"botId": "b", "text": "second", "clientNonce": nonce, "notBefore": second_at, "pasted": ["second"], "expectedRev": first["entry"]["rev"]}),
        )
        .await
        .unwrap();
        assert_eq!(second["entry"]["id"].as_str().unwrap(), id);
        let saved = f.hub.store.entry(&id).unwrap();
        assert_eq!(saved.data["text"], "second");
        assert_eq!(saved.data["notBefore"].as_i64(), Some(second_at));
        assert_eq!(saved.data["pasted"], json!(["second"]));
        assert_eq!(f.hub.store.scheduled_due("b", crate::store::now_ms() + 1_000_000).unwrap().len(), 1);
        f.close().await;
    }

    /// A corrected schedule retry must not overwrite a newer edit that landed in another window while
    /// the first answer was lost. A retry is read-only unless the correction carries the revision it was
    /// based on - so a correction based on a stale revision, or with no revision at all, returns the row
    /// as it stands instead of rewriting it.
    #[tokio::test]
    async fn a_stale_retry_cannot_overwrite_a_newer_edit() {
        let f = Fixture::new();
        let nonce = "stale-retry";
        let first_at = crate::store::now_ms() + 120_000;
        let first = f
            .call(
                "scheduleSend",
                json!({"botId": "b", "text": "original", "clientNonce": nonce, "notBefore": first_at}),
            )
            .await
            .unwrap();
        let id = first["entry"]["id"].as_str().unwrap().to_owned();
        let base_rev = first["entry"]["rev"].as_i64().unwrap();
        // Another window edits the same row before the first answer is lost and the retry lands.
        let newer = f
            .call(
                "updateScheduled",
                json!({"botId": "b", "entryId": id, "text": "newer words", "expectedRev": base_rev}),
            )
            .await
            .unwrap();
        let newer_rev = newer["entry"]["rev"].as_i64().unwrap();
        // A retry based on the stale revision is refused: the newer edit stands.
        let stale = f
            .call(
                "scheduleSend",
                json!({"botId": "b", "text": "stale words", "clientNonce": nonce,
                   "notBefore": first_at + 60_000, "expectedRev": base_rev}),
            )
            .await
            .unwrap();
        assert_eq!(stale["entry"]["id"].as_str().unwrap(), id, "the retry returns the row, not a second one");
        let current = f.hub.store.entry(&id).unwrap();
        assert_eq!(current.data["text"], "newer words", "the stale retry must not overwrite the newer edit");
        assert_eq!(current.rev, newer_rev, "the retry is read-only: the revision does not move");
        // A retry with no base revision is read-only too.
        let bare = f
            .call(
                "scheduleSend",
                json!({"botId": "b", "text": "bare retry", "clientNonce": nonce, "notBefore": first_at + 60_000}),
            )
            .await
            .unwrap();
        assert_eq!(bare["entry"]["id"].as_str().unwrap(), id);
        let current = f.hub.store.entry(&id).unwrap();
        assert_eq!(current.data["text"], "newer words", "a retry with no base revision never writes");
        assert_eq!(current.rev, newer_rev, "the retry is read-only: the revision does not move");
        // A retry whose correction carries the revision it was based on lands.
        let fresh = f
            .call(
                "scheduleSend",
                json!({"botId": "b", "text": "corrected words", "clientNonce": nonce,
                   "notBefore": first_at + 60_000, "expectedRev": newer_rev}),
            )
            .await
            .unwrap();
        assert_eq!(fresh["entry"]["id"].as_str().unwrap(), id);
        let corrected = f.hub.store.entry(&id).unwrap();
        assert_eq!(corrected.data["text"], "corrected words");
        assert_eq!(corrected.data["notBefore"].as_i64(), Some(first_at + 60_000));
        assert!(corrected.rev > newer_rev, "the correction flips at the base revision");
        f.close().await;
    }

    /// The same words on the same nonce are the same row, and the revision does not move just to echo them.
    #[tokio::test]
    async fn an_identical_retry_returns_the_saved_row() {
        let f = Fixture::new();
        let nonce = "retry-same";
        let at = crate::store::now_ms() + 120_000;
        let body = json!({"botId": "b", "text": "same", "clientNonce": nonce, "notBefore": at, "pasted": ["same"]});
        let first = f.call("scheduleSend", body.clone()).await.unwrap();
        let second = f.call("scheduleSend", body).await.unwrap();
        assert_eq!(second["entry"]["id"], first["entry"]["id"]);
        assert_eq!(second["entry"]["rev"], first["entry"]["rev"]);
        f.close().await;
    }

    /// Once the row has fired, a corrected retry must not report success or rewrite the words that went out.
    #[tokio::test]
    async fn a_changed_retry_of_a_fired_message_is_refused() {
        let f = Fixture::new();
        let nonce = "retry-fired";
        let made = f.call(
            "scheduleSend",
            json!({"botId": "b", "text": "went out", "clientNonce": nonce, "notBefore": crate::store::now_ms() + 120_000}),
        )
        .await
        .unwrap();
        let id = made["entry"]["id"].as_str().unwrap();
        f.call("sendScheduledNow", json!({"botId": "b", "entryId": id, "expectedRev": made["entry"]["rev"]}))
            .await
            .unwrap();
        let again = f
            .call(
                "scheduleSend",
                json!({"botId": "b", "text": "corrected too late", "clientNonce": nonce,
                   "notBefore": crate::store::now_ms() + 180_000}),
            )
            .await;
        assert!(again.is_err(), "a fired row is not a successful schedule of the new words: {again:?}");
        assert_eq!(f.hub.store.entry(id).unwrap().data["text"], "went out");
        f.close().await;
    }

    /// The same words on a row that was cancelled are not a successful schedule. The sheet must stay open.
    #[tokio::test]
    async fn an_identical_retry_of_a_cancelled_row_is_refused() {
        let f = Fixture::new();
        let nonce = "retry-cancelled";
        let at = crate::store::now_ms() + 120_000;
        let made = f
            .call(
                "scheduleSend",
                json!({"botId": "b", "text": "still these words", "clientNonce": nonce, "notBefore": at}),
            )
            .await
            .unwrap();
        let id = made["entry"]["id"].as_str().unwrap();
        f.call("cancelScheduled", json!({"botId": "b", "entryId": id})).await.unwrap();
        let again = f
            .call(
                "scheduleSend",
                json!({"botId": "b", "text": "still these words", "clientNonce": nonce, "notBefore": at}),
            )
            .await;
        assert!(again.is_err(), "a cancelled row is not scheduled again by echoing it: {again:?}");
        let stored = f.hub.store.entry(id).unwrap();
        assert_eq!(stored.data["status"], "cancelled");
        assert_eq!(stored.data["text"], "still these words");
        f.close().await;
    }

    /// A rewind leaves `status` scheduled and sets `removed`: the row will never fire, so no retry may report it
    /// as a successful schedule and let the desktop clear the draft.
    #[tokio::test]
    async fn a_retry_of_a_rewound_schedule_is_refused() {
        let f = Fixture::new();
        let nonce = "retry-rewound";
        let at = crate::store::now_ms() + 120_000;
        let made = f
            .call(
                "scheduleSend",
                json!({"botId": "b", "text": "still these words", "clientNonce": nonce, "notBefore": at}),
            )
            .await
            .unwrap();
        let id = made["entry"]["id"].as_str().unwrap().to_owned();
        let rewound = f
            .hub
            .store
            .rewind_entries("b", made["entry"]["seq"].as_i64().unwrap(), made["entry"]["turn"].as_i64().unwrap())
            .unwrap();
        assert!(rewound.iter().any(|row| row.id == id), "the rewind took this row");
        let again = f
            .call(
                "scheduleSend",
                json!({"botId": "b", "text": "still these words", "clientNonce": nonce, "notBefore": at}),
            )
            .await;
        assert!(again.is_err(), "a withdrawn row is not scheduled again by echoing it: {again:?}");
        let corrected = f
            .call(
                "scheduleSend",
                json!({"botId": "b", "text": "corrected", "clientNonce": nonce,
                    "notBefore": at + 60_000, "expectedRev": made["entry"]["rev"]}),
            )
            .await;
        assert!(corrected.is_err(), "a corrected retry must not revive a withdrawn row: {corrected:?}");
        let stored = f.hub.store.entry(&id).unwrap();
        assert_eq!(stored.data["status"], "scheduled");
        assert_eq!(stored.data["removed"], true);
        assert_eq!(stored.data["text"], "still these words");
        f.close().await;
    }

    /// An edit keeps pasted marks that are still in the text and adds the blocks pasted in the sheet.
    #[tokio::test]
    async fn an_edit_keeps_pasted_marks_and_adds_the_sheets() {
        let f = Fixture::new();
        let made = f
            .call(
                "scheduleSend",
                json!({"botId": "b", "text": "DROP KEEP", "clientNonce": "edit-pasted",
                   "notBefore": crate::store::now_ms() + 120_000, "pasted": ["DROP", "KEEP"]}),
            )
            .await
            .unwrap();
        let id = made["entry"]["id"].as_str().unwrap();
        f.call(
            "updateScheduled",
            json!({"botId": "b", "entryId": id, "text": "KEEP COPIED", "pasted": ["COPIED"],
                   "expectedRev": made["entry"]["rev"]}),
        )
        .await
        .unwrap();
        let saved = f.hub.store.entry(id).unwrap();
        let pasted = saved.data["pasted"].as_array().unwrap();
        assert!(pasted.iter().any(|mark| mark == "KEEP"), "a mark still in the text stays: {pasted:?}");
        assert!(pasted.iter().any(|mark| mark == "COPIED"), "the sheet's new paste is stored: {pasted:?}");
        assert!(!pasted.iter().any(|mark| mark == "DROP"), "a mark the text lost is dropped: {pasted:?}");
        f.close().await;
    }

    /// A paste into the sheet for a message still in the live queue is stored on that row. The
    /// queued path is the actor's hold, which used to drop the sheet's new blocks.
    #[tokio::test]
    async fn a_queued_edit_keeps_pasted_marks_and_adds_the_sheets() {
        let f = Fixture::new();
        f.send("live now BLOCK").await;
        f.until(|| f.prompts().len() == 1).await;
        f.send("KEEP draft").await;
        let waiting = f.message("KEEP draft");
        f.until(|| f.status_of(&waiting.id) == "queued").await;
        let mut row = f.hub.store.entry(&waiting.id).unwrap();
        row.data["pasted"] = json!(["KEEP"]);
        f.hub.set_entry(&waiting.id, &row.data).unwrap();
        f.call(
            "updateScheduled",
            json!({"botId": "b", "entryId": waiting.id, "text": "KEEP COPIED", "pasted": ["COPIED", "NOWHERE"]}),
        )
        .await
        .unwrap();
        let saved = f.hub.store.entry(&waiting.id).unwrap();
        assert_eq!(saved.data["status"], "queued");
        assert_eq!(saved.data["text"], "KEEP COPIED");
        let pasted = saved.data["pasted"].as_array().unwrap();
        assert!(pasted.iter().any(|mark| mark == "KEEP"), "a mark still in the text stays: {pasted:?}");
        assert!(pasted.iter().any(|mark| mark == "COPIED"), "the sheet's new paste is stored: {pasted:?}");
        assert!(
            !pasted.iter().any(|mark| mark == "NOWHERE"),
            "a block the text does not contain is dropped: {pasted:?}"
        );
        f.close().await;
    }

    /// Clear the time delivers the sheet's text and still marks what was pasted there.
    #[tokio::test]
    async fn send_scheduled_now_keeps_a_paste_from_the_sheet() {
        let f = Fixture::new();
        let e = f.schedule("the old draft", 60_000);
        let sent = f.call(
            "sendScheduledNow",
            json!({"botId": "b", "entryId": e.id, "expectedRev": e.rev, "text": "see COPIED", "pasted": ["COPIED"]}),
        )
        .await
        .unwrap();
        assert!(sent["entry"]["data"]["pasted"].as_array().unwrap().iter().any(|mark| mark == "COPIED"));
        let stored = f.hub.store.entry(&e.id).unwrap();
        assert!(stored.data["pasted"].as_array().unwrap().iter().any(|mark| mark == "COPIED"), "{stored:?}");
        assert_eq!(stored.data["text"], "see COPIED");
        f.close().await;
    }
}
