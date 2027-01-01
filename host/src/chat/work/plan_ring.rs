//! A thread's header ring (`work[].plan`): how much of its plan the account it runs on has used, in the window
//! [`crate::usage::Ring`] picks. The ring follows the usage readings, which land apart from the box: when one changes a
//! ring a bot's rows last carried, that bot's `work` goes out again; a reading that changes no ring sends nothing.

use crate::LockExt;
use crate::agent::login_profiles::Login;
use crate::hub::Hub;
use crate::store::{BotConfig, Store};
use crate::usage::{Ring, Usage};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

/// Whose plan a ring reads: the login a thread runs on and its model (empty: its agent's default), which picks a
/// model's own weekly window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub login: Login,
    pub model: String,
}

impl Key {
    /// What `cfg` runs on: its login ([`Login::of`]) and its model.
    pub fn of(store: &Store, cfg: &BotConfig) -> Self {
        Self { login: Login::of(store, cfg), model: cfg.model.clone().unwrap_or_default() }
    }

    /// Its ring in `usage`, now; none without a reading of its plan.
    fn ring_in(&self, usage: &Usage) -> Option<Ring> {
        usage.ring(&self.login.backend, self.login.profile.as_deref(), &self.model, crate::store::now_ms())
    }
}

/// The rings of the plans `keys` (each a task of `bot`'s and whose plan its row reads) read now, one each (none
/// without a reading). Which plan each row reads is noted, so [`broadcast`] knows whose ring a row it sends carries;
/// a read that sends nothing (an API answer, a thread list) notes no ring as sent.
pub fn read(hub: &Hub, bot: &str, keys: Vec<(String, Key)>) -> Vec<Option<Ring>> {
    let rings = {
        let usage = hub.usage.locked();
        keys.iter().map(|(_, key)| key.ring_in(&usage)).collect()
    };
    hub.work.rings.read(bot, keys);
    rings
}

/// The rings of a bot's `work` rows as they went out, each with whose plan it read.
pub type Sent = Vec<(Key, Option<Ring>)>;

/// Per bot, whose plan each of its rows reads, and the rings its `work` last went out with.
#[derive(Default)]
pub struct Rings {
    /// Bot → task → whose plan its row reads.
    keys: Mutex<HashMap<String, HashMap<String, Key>>>,
    /// Bot → the rings its last broadcast `work` carried.
    sent: Mutex<HashMap<String, Sent>>,
}

impl Rings {
    fn read(&self, bot: &str, keys: Vec<(String, Key)>) {
        let mut all = self.keys.locked();
        if keys.is_empty() {
            all.remove(bot);
        } else {
            all.insert(bot.to_owned(), keys.into_iter().collect());
        }
    }

    /// `bot`'s `work` went out with `rings`.
    #[cfg(test)]
    pub fn sent(&self, bot: &str, rings: Sent) {
        self.sent.locked().insert(bot.to_owned(), rings);
    }

    /// `bot` is gone: no reading sends its `work` again.
    pub fn forget(&self, bot: &str) {
        self.keys.locked().remove(bot);
        self.sent.locked().remove(bot);
    }

    /// The bots one of whose rings reads otherwise in `usage` now.
    fn moved(&self, usage: &Usage) -> Vec<String> {
        let moved = |rings: &Sent| rings.iter().any(|(key, was)| key.ring_in(usage) != *was);
        self.sent.locked().iter().filter(|(_, rings)| moved(rings)).map(|(bot, _)| bot.clone()).collect()
    }
}

/// `bot`'s `work` went out as `work` (its rows, each with the ring it carried): noted as sent under the usage lock.
/// Whether a reading landed since those rings were read, which sends it again.
pub fn broadcast(hub: &Hub, bot: &str, work: &Value) -> bool {
    let keys = hub.work.rings.keys.locked().get(bot).cloned().unwrap_or_default();
    let sent: Sent = work
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let key = keys.get(row["id"].as_str()?)?.clone();
            Some((key, serde_json::from_value(row["plan"].clone()).ok()))
        })
        .collect();
    let usage = hub.usage.locked();
    let behind = sent.iter().any(|(key, was)| key.ring_in(&usage) != *was);
    let mut all = hub.work.rings.sent.locked();
    if sent.is_empty() {
        all.remove(bot);
    } else {
        all.insert(bot.to_owned(), sent);
    }
    behind
}

/// Each bot one of whose rings now reads otherwise sends its `work` again: after the usage changed, and on each poll,
/// since a window that resets drops out of its ring with no new reading. `usage` is the locked usage, compared while
/// still held so a `work` sent after the change can't hide it; it is released before the bots go out.
pub fn resend_moved(hub: &Hub, usage: MutexGuard<'_, Usage>) {
    let moved = hub.work.rings.moved(&usage);
    drop(usage);
    for bot in moved {
        hub.emit_bot(&bot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::usage::Window;

    #[test]
    fn a_reading_that_moves_a_ring_sends_its_bots_work_again_and_one_that_doesnt_sends_nothing() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
        let key = Key { login: Login { backend: "claude".into(), profile: None }, model: String::new() };
        hub.work.rings.sent("b1", vec![(key.clone(), None)]);
        let mut events = hub.events.subscribe();
        let read = |percent: f64| {
            hub.update_usage(|u| u.land_for_test("claude", vec![Window::new("seven_day", "Weekly", percent, None)]));
        };
        read(40.0);
        let sent = |events: &mut tokio::sync::broadcast::Receiver<Value>| {
            std::iter::from_fn(|| events.try_recv().ok()).filter(|e| e["type"] == "bot").count()
        };
        assert_eq!(sent(&mut events), 1, "the ring appeared");
        let ring = key.ring_in(&hub.usage.locked()).expect("read");
        assert_eq!((ring.id.as_str(), ring.percent), ("seven_day", 40));
        hub.work.rings.sent("b1", vec![(key, Some(ring))]);
        read(40.4);
        assert_eq!(sent(&mut events), 0, "the same whole percent: nothing to send");
    }

    #[test]
    fn a_row_carries_the_ring_of_the_plan_its_thread_runs_on() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
        let task = serde_json::json!({"id": "i1", "title": "Later", "brief": "x", "status": "waiting", "order": 1,
            "createdAt": 0, "source": {"kind": "user"}});
        super::super::tasks::change(&hub, "b1", |tasks| {
            tasks.push(serde_json::from_value(task).expect("a task"));
            Ok(())
        })
        .expect("saved");
        let cfg = || hub.store.bot("b1").expect("read").expect("there").config;
        assert!(super::super::tasks::wire(&hub, &cfg())[0].get("plan").is_none(), "no reading: no ring");
        let windows =
            vec![Window::new("five_hour", "5-hour", 91.0, None), Window::new("seven_day", "Weekly", 30.0, None)];
        hub.update_usage(|u| u.land_for_test("claude", windows));
        let plan = &super::super::tasks::wire(&hub, &cfg())[0]["plan"];
        assert_eq!(plan, &serde_json::json!({"id": "five_hour", "label": "5-hour", "percent": 91, "level": "near"}));
    }

    /// A thread of `b1` (on Opus) that runs on `cfg`'s login and fallbacks, kept on step `step` of its chain.
    fn thread_on(hub: &Hub, cfg: BotConfig, step: usize) -> Key {
        let thread = BotConfig { thread_of: Some("b1".into()), ..cfg };
        hub.store.save_bot(&thread).expect("saved");
        if step > 0 {
            hub.store
                .kv_set(&format!("fallback.on.{}", thread.id), &crate::agent::fallback::key(&thread, step))
                .expect("kept");
        }
        super::super::tasks::runs(hub, &thread).plan
    }

    #[test]
    fn a_thread_reads_the_plan_of_its_login_profile_or_of_the_fallback_step_it_is_on() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
        crate::agent::login_profiles::tests::insert(&hub.store, &[("a1", "claude"), ("c1", "codex")]);
        let on_profile = BotConfig { login_profile: Some("a1".into()), ..bot("t1", "Mika", "/nowhere") };
        let key = thread_on(&hub, on_profile, 0);
        assert_eq!(key.login, Login { backend: "claude".into(), profile: Some("a1".into()) });
        assert_eq!(key.model, "opus");
        let fallback = crate::store::Fallback {
            backend: "codex".into(),
            login_profile: Some("c1".into()),
            model: Some("gpt-5".into()),
            ..Default::default()
        };
        let chained = BotConfig { fallbacks: vec![fallback], ..bot("t2", "Mika", "/nowhere") };
        let key = thread_on(&hub, chained, 1);
        assert_eq!(
            (key.login, key.model.as_str()),
            (Login { backend: "codex".into(), profile: Some("c1".into()) }, "gpt-5"),
            "the fallback's own login and model"
        );
    }

    #[test]
    fn an_agent_whose_usage_the_user_hides_shows_no_ring_and_a_deleted_bot_sends_nothing() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
        let key = Key::of(&hub.store, &bot("b1", "Mika", "/nowhere"));
        hub.update_usage(|u| u.land_for_test("claude", vec![Window::new("seven_day", "Weekly", 40.0, None)]));
        let read = key.ring_in(&hub.usage.locked());
        assert!(read.is_some());
        hub.work.rings.sent("b1", vec![(key.clone(), read)]);
        let mut events = hub.events.subscribe();
        crate::usage::set_shown(&hub, "claude", false).expect("hidden");
        assert_eq!(key.ring_in(&hub.usage.locked()), None, "as the Usage tab shows none of it");
        let bots = std::iter::from_fn(|| events.try_recv().ok()).filter(|e| e["type"] == "bot").count();
        assert_eq!(bots, 1, "its ring went");
        hub.work.rings.sent("b1", vec![(key, None)]);
        super::super::forget(&hub, "b1");
        crate::usage::set_shown(&hub, "claude", true).expect("shown");
        assert!(std::iter::from_fn(|| events.try_recv().ok()).all(|e| e["type"] != "bot"), "a gone bot's box is out");
    }

    #[test]
    fn a_read_that_sends_nothing_doesnt_hide_a_ring_that_moved() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
        let task = serde_json::json!({"id": "i1", "title": "Later", "brief": "x", "status": "waiting", "order": 1,
            "createdAt": 0, "source": {"kind": "user"}});
        super::super::tasks::change(&hub, "b1", |tasks| {
            tasks.push(serde_json::from_value(task).expect("a task"));
            Ok(())
        })
        .expect("saved");
        let weekly = |percent| vec![Window::new("seven_day", "Weekly", percent, None)];
        hub.update_usage(|u| u.land_for_test("claude", weekly(40.0)));
        hub.emit_bot("b1");
        let mut events = hub.events.subscribe();
        // A reading lands unseen (as a window that resets with no new reading), then an API answer reads the box.
        hub.usage.locked().land_for_test("claude", weekly(60.0));
        let cfg = hub.store.bot("b1").expect("read").expect("there").config;
        assert_eq!(super::super::tasks::wire(&hub, &cfg)[0]["plan"]["percent"], 60);
        resend_moved(&hub, hub.usage.locked());
        let sent: Vec<Value> = std::iter::from_fn(|| events.try_recv().ok()).filter(|e| e["type"] == "bot").collect();
        assert_eq!(sent.len(), 1, "the apps still had 40: it goes out");
        assert_eq!(sent[0]["bot"]["work"][0]["plan"]["percent"], 60);
    }
}
