//! A thread's header ring (`work[].plan`): how much of its plan the account it runs on has used, in the window
//! [`crate::usage::Ring`] picks. The ring follows the usage readings, which land apart from the box: when one changes a
//! ring a bot's rows last carried, that bot's `work` goes out again; a reading that changes no ring sends nothing.

use crate::LockExt;
use crate::hub::Hub;
use crate::store::{BotConfig, Store};
use crate::usage::Ring;
use std::collections::HashMap;
use std::sync::Mutex;

/// Whose plan a ring reads: the agent a thread runs on, its login profile (none: the default login) and its model
/// (empty: its agent's default), which picks a model's own weekly window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub backend: String,
    pub login: Option<String>,
    pub model: String,
}

impl Key {
    /// What `cfg` runs on: its agent, its login profile where that is one of the agent's, and its model.
    pub fn of(store: &Store, cfg: &BotConfig) -> Self {
        let login = crate::agent::login_profiles::of_bot(store, &cfg.backend, cfg).map(str::to_owned);
        Self { backend: cfg.backend.clone(), login, model: cfg.model.clone().unwrap_or_default() }
    }
}

/// The ring of the plan `key` reads, now; none without a reading of it.
pub fn ring(hub: &Hub, key: &Key) -> Option<Ring> {
    let usage = hub.usage.locked();
    usage.ring(&key.backend, key.login.as_deref(), &key.model, crate::store::now_ms())
}

/// The rings of a bot's `work` rows, each with whose plan it read.
pub type Sent = Vec<(Key, Option<Ring>)>;

/// Bot → the rings its `work` last carried.
#[derive(Default)]
pub struct Rings(Mutex<HashMap<String, Sent>>);

impl Rings {
    /// `bot`'s `work` went out with `rings`.
    pub fn sent(&self, bot: &str, rings: Sent) {
        let mut all = self.0.locked();
        if rings.is_empty() {
            all.remove(bot);
        } else {
            all.insert(bot.to_owned(), rings);
        }
    }
}

/// The usage changed: each bot one of whose rings now reads otherwise sends its `work` again. Called without the usage
/// lock, which [`ring`] takes.
pub fn usage_changed(hub: &Hub) {
    let sent: Vec<(String, Sent)> =
        hub.work.rings.0.locked().iter().map(|(bot, rings)| (bot.clone(), rings.clone())).collect();
    for (bot, rings) in sent {
        if rings.iter().any(|(key, was)| ring(hub, key) != *was) {
            hub.emit_bot(&bot);
        }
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
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let key = Key { backend: "claude".into(), login: None, model: String::new() };
        hub.work.rings.sent("b1", vec![(key.clone(), None)]);
        let mut events = hub.events.subscribe();
        let read = |percent: f64| {
            hub.update_usage(|u| u.land_for_test("claude", vec![Window::new("seven_day", "Weekly", percent, None)]));
        };
        read(40.0);
        let sent = |events: &mut tokio::sync::broadcast::Receiver<serde_json::Value>| {
            std::iter::from_fn(|| events.try_recv().ok()).filter(|e| e["type"] == "bot").count()
        };
        assert_eq!(sent(&mut events), 1, "the ring appeared");
        let ring = ring(&hub, &key).expect("read");
        assert_eq!((ring.id.as_str(), ring.percent), ("seven_day", 40));
        hub.work.rings.sent("b1", vec![(key, Some(ring))]);
        read(40.4);
        assert_eq!(sent(&mut events), 0, "the same whole percent: nothing to send");
    }

    #[test]
    fn a_row_carries_the_ring_of_the_plan_its_thread_runs_on() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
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
}
