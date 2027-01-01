//! A sign-in card goes by itself once nobody needs that sign-in any more
//! (docs/features/marketplace/sign-in-cards.md). It is needed while a message it holds still goes out after the
//! sign-in, and while whoever it asks for runs that login: its bot, or the thread whose task it is as long as that one
//! is at work. For a fallback that is until an agent above it answers again. A routine that waits for a login
//! (`routines::setup`) goes by the same rule.

use super::{SIGN_IN, goes_out};
use crate::LockExt;
use crate::agent::{fallback, login_profiles::Login};
use crate::analytics::{self, Event};
use crate::chat::{group::chats, work};
use crate::hub::Hub;
use crate::market::requests::{RequestStatus, end};
use crate::routines::setup::Via;
use crate::store::{BotConfig, Entry, Store, now_ms};
use crate::workflows::worker;
use anyhow::Result;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Duration;

/// Why a card went (`stale_sign_in_card`'s `stage`).
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum Stage {
    /// Its bot's agents changed.
    Switched,
    /// It is for a fallback, and an agent above that takes the turns again.
    Recovered,
    /// Its bot's own card, found as an agent of the bot's answered though the bot no longer runs its login: it outlived
    /// the change (#1118).
    Answered,
    /// Its thread's task ended, or its bot left the group it is in.
    Over,
    /// Nobody needed it any more as the host started: an older version never let it go (#1861).
    Left,
}

/// A card that waits for a sign-in, and who may still need it.
struct Card {
    entry: Entry,
    login: Login,
    /// The bot it asks for, on the chain it is about ([`chain`]). None once that is gone, or left the group the card
    /// is in.
    bot: Option<BotConfig>,
    /// The thread at work it asks for: the one whose task's card it is, or one that has it in a chat of its own.
    thread: Option<BotConfig>,
}

impl Card {
    fn of(store: &Store, entry: Entry) -> Result<Self> {
        let request = &entry.data["connectionRequest"];
        let login = Login {
            backend: request["backend"].as_str().unwrap_or_default().to_owned(),
            profile: request["loginProfile"].as_str().map(str::to_owned),
        };
        let asker = request["botId"].as_str().unwrap_or_default();
        let there = entry.bot_id == asker || needing(store, &chats::id(&entry.bot_id, asker))?.is_some();
        let (bot, thread) = match needing(store, asker)?.filter(|_| there) {
            Some(thread) if thread.in_box() => (None, Some(thread)),
            Some(bot) => {
                let thread = of_thread(&entry).map(|id| needing(store, id)).transpose()?.flatten();
                // The box of threads without a bot runs nothing itself.
                ((!bot.plain).then(|| chain(&entry, &bot)), thread)
            }
            None => (None, None),
        };
        Ok(Self { entry, login, bot, thread })
    }

    /// The chains of whoever it asks for.
    fn chains(&self) -> impl Iterator<Item = &BotConfig> {
        self.bot.iter().chain(&self.thread)
    }

    /// Whether it asks for `bot`, or for a thread of its.
    fn is_of(&self, bot: &str) -> bool {
        self.chains().any(|chain| chain.owner() == bot)
    }

    /// Whether whoever it asks for needs its login, with `takes` the step that takes their turns ([`needs`]).
    fn needed(&self, store: &Store, takes: impl Fn(&BotConfig) -> Option<usize>) -> bool {
        self.chains().any(|chain| needs(store, chain, &self.login, takes(chain)))
    }

    /// Why it went, nobody needing it: `found`, unless whoever it asks for still has its login as a fallback.
    fn stage(&self, store: &Store, found: Stage) -> Stage {
        if self.needed(store, |_| None) { Stage::Recovered } else { found }
    }

    /// The messages it holds.
    fn held(&self) -> impl Iterator<Item = &str> {
        self.entry.data["connectionRequest"]["entryIds"].as_array().into_iter().flatten().filter_map(Value::as_str)
    }

    /// Whether one of them still goes out once the user has signed in.
    fn holds(&self, store: &Store) -> Result<bool> {
        for id in self.held() {
            if goes_out(store, id)?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Bot or thread `id`, unless it is gone, or a thread not at work: its next task starts as its bot is set up then.
fn needing(store: &Store, id: &str) -> Result<Option<BotConfig>> {
    let live = store.bot(id)?.filter(|row| !row.deleted).map(|row| row.config);
    // A workflow's own agent has no task: it is there only while its step runs.
    let at_work = |cfg: &BotConfig| worker::private(&cfg.id) || work::card_task(store, cfg).is_some();
    Ok(live.filter(|cfg| !cfg.in_box() || at_work(cfg)))
}

/// The thread whose task's card `card` is.
fn of_thread(card: &Entry) -> Option<&str> {
    card.data["thread"]["id"].as_str()
}

/// The chain of `bot` that `card` is about: its chat's, or its threads' for a card of one's task.
fn chain(card: &Entry, bot: &BotConfig) -> BotConfig {
    if of_thread(card).is_some() { fallback::threads(bot) } else { bot.clone() }
}

/// Whether `chain` needs `login`: it runs it, and not only below step `taking`, which takes its turns (none: unknown).
fn needs(store: &Store, chain: &BotConfig, login: &Login, taking: Option<usize>) -> bool {
    let first = fallback::sign_ins(store, chain).position(|on| on == *login);
    first.is_some_and(|step| taking.is_none_or(|taking| step <= taking))
}

/// Whether chain `before`, now `after`, still needs `login`. One moved to another agent or login needs only that: what
/// its fallbacks need, they ask for again (#1118).
fn still_needs(store: &Store, before: &BotConfig, after: &BotConfig, login: &Login) -> bool {
    let moved = Login::of(store, before) != Login::of(store, after);
    needs(store, after, login, moved.then_some(0))
}

/// Bot `before` became `after`: the sign-in cards it no longer needs go, and its routines stop waiting for those logins.
/// Gives back the messages the cards held, for the caller to send again once the bot's actor runs on `after`
/// ([`super::send_again`]).
#[must_use = "the messages the cancelled cards held go out again once the actor has the new config"]
pub fn agent_changed(hub: &Hub, before: &BotConfig, after: &BotConfig) -> Vec<String> {
    let store = &hub.store;
    let [was, now] = [before, after].map(fallback::threads);
    hub.routines.stop_waiting_for(store, &after.id, Via::AgentChanged, |login| !still_needs(store, &was, &now, login));
    let_go(hub, |card| {
        let login = &card.login;
        let kept = !card.is_of(&after.id)
            || card.bot.as_ref().is_some_and(|now| still_needs(store, &chain(&card.entry, before), now, login))
            || card.thread.as_ref().is_some_and(|thread| needs(store, thread, login, None));
        Ok((!kept).then_some(Stage::Switched))
    })
}

/// `cfg` answered a turn: its bot's cards go for the fallbacks below it, which no turn needs now, and for agents the bot
/// no longer runs. Its routines that waited for one of them run again: they start above it.
pub(super) fn answered(hub: &Hub, cfg: &BotConfig) {
    let (store, bot, key) = (&hub.store, cfg.owner(), fallback::key_of(cfg));
    let took = |chain: &BotConfig| fallback::step_of(chain, &key);
    end_waits(hub, bot, Via::Answered, took);
    let_go(hub, |card| {
        let kept = !card.is_of(bot)
            || !card.chains().any(|chain| took(chain).is_some())
            || card.needed(store, took)
            || card.holds(store)?;
        let found = if of_thread(&card.entry).is_some() { Stage::Over } else { Stage::Answered };
        Ok((!kept).then(|| card.stage(store, found)))
    });
}

/// Ends the waits of `bot`'s routines for the logins below the step that takes their runs (`takes`; none: unknown, and
/// they stay), and for those its threads no longer run.
fn end_waits(hub: &Hub, bot: &str, via: Via, takes: impl Fn(&BotConfig) -> Option<usize>) {
    let store = &hub.store;
    let row = store.bot(bot).unwrap_or_else(|error| {
        tracing::warn!(bot, error = format!("{error:#}"), "couldn't tell which routines still need a login");
        None
    });
    if let Some(threads) = row.map(|row| fallback::threads(&row.config))
        && let Some(step) = takes(&threads)
    {
        hub.routines.stop_waiting_for(store, bot, via, |login| !needs(store, &threads, login, Some(step)));
    }
}

/// Looks for cards nobody needs, now and every ten minutes: neither a change nor an answer tells of a task that ended, a
/// group its bot left, or what an older version left behind.
pub fn watch(hub: &Arc<Hub>) {
    let hub = Arc::clone(hub);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_mins(10));
        let mut stage = Stage::Left;
        loop {
            tick.tick().await;
            look(&hub, stage);
            stage = Stage::Over;
        }
    });
}

/// Lets go of the cards nobody needs, found at `stage`. As the host starts, also of one for a fallback while turns would
/// start above it, and routines stop waiting for that login: an older version left both as their bot moved to another
/// agent (#1861). Not later, as an agent above that only comes back to fail again would have the card back each time.
fn look(hub: &Hub, stage: Stage) {
    let (store, now) = (&hub.store, now_ms());
    let starts = |chain: &BotConfig| match stage {
        Stage::Left => fallback::first_step(store, chain, now, |_| false),
        _ => None,
    };
    if let Stage::Left = stage {
        for bot in hub.routines.waiting_bots() {
            end_waits(hub, &bot, Via::AgentChanged, starts);
        }
    }
    let waited_for = |card: &Card| card.chains().any(|chain| hub.routines.wait_for(chain.owner(), &card.login));
    let_go(hub, |card| {
        let kept = card.needed(store, starts) || card.holds(store)? || waited_for(card);
        Ok((!kept).then(|| card.stage(store, stage)))
    });
}

/// Cancels the waiting sign-in cards for which `unneeded` says why nobody needs them, and gives back the messages they
/// held. One that can't be read or cancelled doesn't keep the others.
fn let_go(hub: &Hub, unneeded: impl Fn(&Card) -> Result<Option<Stage>>) -> Vec<String> {
    let _guard = SIGN_IN.locked();
    let cancel = |entry: Entry| -> Result<Vec<String>> {
        let card = Card::of(&hub.store, entry)?;
        let Some(stage) = unneeded(&card)? else { return Ok(Vec::new()) };
        if !end(hub, &card.entry.id, RequestStatus::Cancelled)? {
            return Ok(Vec::new());
        }
        let props = Map::from_iter([("agent".into(), json!(card.login.backend)), ("stage".into(), json!(stage))]);
        analytics::capture(hub, Event::StaleSignInCard, props);
        Ok(card.held().map(str::to_owned).collect())
    };
    let waiting = hub.store.every_pending_sign_in().unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't read the sign-in cards");
        Vec::new()
    });
    let mut held = Vec::new();
    for entry in waiting {
        let id = entry.id.clone();
        match cancel(entry) {
            Ok(messages) => held.extend(messages),
            Err(error) => tracing::warn!(card = id, error = format!("{error:#}"), "couldn't let a sign-in card go"),
        }
    }
    held
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::hub;
    use crate::market::agent_sign_in::invite;
    use crate::market::agent_sign_in::tests::{own, thread_card};
    use crate::store::{EntryKind, Lane};

    // Agents Codync doesn't know, so an answer changes no sign-in state, which is the process's.

    /// Bot `id`, saved on `backend` with `more` of its settings.
    fn save(hub: &Hub, id: &str, backend: &str, more: &Value) -> BotConfig {
        let mut cfg = json!({"id": id, "name": id, "backend": backend});
        cfg.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let cfg = serde_json::from_value(cfg).unwrap();
        hub.store.save_bot(&cfg).unwrap();
        cfg
    }

    /// Bot `bot` on `top`, with `low` behind it.
    fn bot(hub: &Hub) -> BotConfig {
        save(hub, "bot", "top", &json!({"fallbacks": [{"backend": "low"}]}))
    }

    /// `bot`'s card for `backend` in `chat`, holding `messages`.
    fn card(hub: &Hub, bot: &str, chat: &str, backend: &str, messages: &[String]) {
        invite(hub, bot, &Lane::main(chat), &own(backend), messages, None).unwrap();
    }

    /// The agents whose cards still wait.
    fn waiting(hub: &Hub) -> Vec<String> {
        let cards = hub.store.every_pending_sign_in().unwrap();
        cards.iter().map(|c| c.data["connectionRequest"]["backend"].as_str().unwrap().to_owned()).collect()
    }

    /// Each cause apart, so a fixed bug doesn't read as back from what goes as it should.
    #[tokio::test]
    async fn a_card_nobody_needs_is_reported_with_why_it_went() {
        let hub = hub();
        let cfg = bot(&hub);
        let own_chat = |backend: &str| card(&hub, "bot", "bot", backend, &[]);
        let of_ended_task = || {
            thread_card(&hub, "bot", "thread-1", "pinned");
            hub.store.delete_bot("thread-1").unwrap();
        };
        own_chat("gone");
        assert_eq!(agent_changed(&hub, &cfg, &cfg), [] as [String; 0], "it held no message");
        own_chat("low");
        look(&hub, Stage::Over);
        assert_eq!(waiting(&hub), ["low"], "a fallback of the bot's");
        answered(&hub, &cfg);
        own_chat("gone");
        answered(&hub, &cfg);
        of_ended_task();
        answered(&hub, &cfg);
        of_ended_task();
        look(&hub, Stage::Over);
        own_chat("low");
        of_ended_task();
        look(&hub, Stage::Left);
        assert_eq!(waiting(&hub), [] as [String; 0]);
        let events = hub.analytics.take_events();
        let reported = events.iter().filter(|e| e["event"] == "stale_sign_in_card").map(|e| &e["properties"]);
        let reported: Vec<_> = reported.map(|p| (p["agent"].as_str().unwrap(), p["stage"].as_str().unwrap())).collect();
        let expected = [
            ("gone", "switched"),
            ("low", "recovered"),
            ("gone", "answered"),
            ("pinned", "over"),
            ("pinned", "over"),
            ("low", "recovered"),
            ("pinned", "left"),
        ];
        assert_eq!(reported, expected);
    }

    /// Whoever isn't a bot of the user's keeps a card only while it is at work: a plan thread, whose card is in its own
    /// chat, a thread without a bot, whose box runs nothing itself, and a workflow's own agent.
    #[tokio::test]
    async fn a_card_goes_with_the_work_of_the_thread_it_asks_for() {
        let hub = hub();
        bot(&hub);
        save(&hub, "thread-plan", "plans", &json!({"threadOf": "bot", "plan": true}));
        work::put_working_for_test(&hub.store, "bot", "thread-plan");
        card(&hub, "thread-plan", "thread-plan", "plans", &[]);
        save(&hub, "box", "alone", &json!({"plain": true, "hidden": true}));
        thread_card(&hub, "box", "thread-alone", "alone");
        let worker = save(&hub, "thread-workflow-s1", "works", &json!({"threadOf": "bot", "plain": true}));
        let mark = work::mark(&hub.store, &worker);
        invite(&hub, "bot", &Lane::main("bot"), &own("works"), &[], mark.as_ref()).unwrap();
        look(&hub, Stage::Over);
        assert_eq!(waiting(&hub), ["plans", "alone", "works"]);
        for owner in ["bot", "box"] {
            work::put_working_for_test(&hub.store, owner, "thread-next");
        }
        hub.store.delete_bot("thread-workflow-s1").unwrap();
        look(&hub, Stage::Over);
        assert_eq!(waiting(&hub), [] as [String; 0]);
    }

    #[tokio::test]
    async fn a_card_in_a_group_goes_once_its_bot_left_it() {
        let hub = hub();
        bot(&hub);
        let member = chats::id("room", "bot");
        save(&hub, &member, "top", &json!({"threadOf": "bot"}));
        card(&hub, "bot", "room", "top", &[]);
        look(&hub, Stage::Over);
        assert_eq!(waiting(&hub), ["top"], "the bot's own agent, signed out");
        hub.store.delete_bot(&member).unwrap();
        look(&hub, Stage::Over);
        assert_eq!(waiting(&hub), [] as [String; 0]);
    }

    #[tokio::test]
    async fn a_card_stays_for_a_message_that_goes_out_again() {
        let hub = hub();
        let cfg = bot(&hub);
        let data = json!({"text": "hi", "status": "sent"});
        let held = hub.add_entry(&Lane::main("bot"), EntryKind::User, 1, &data).unwrap().id;
        card(&hub, "bot", "bot", "gone", std::slice::from_ref(&held));
        look(&hub, Stage::Left);
        answered(&hub, &cfg);
        assert_eq!(waiting(&hub), ["gone"]);
        hub.store.backdate_entry(&held, now_ms() - super::super::MAX_AGE - 1);
        look(&hub, Stage::Over);
        assert_eq!(waiting(&hub), [] as [String; 0], "a day-old message doesn't go out any more");
    }

    /// What can't be read says nothing about who needs a login: the card and the routine's wait stay, `host.log` says why,
    /// and the next answer looks again.
    #[tokio::test]
    async fn a_read_that_fails_is_logged_and_the_next_answer_ends_what_it_left_waiting() {
        let dir = std::env::temp_dir().join(format!("codync-unneeded-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let (db, log) = (dir.join("t.db"), dir.join("t.log"));
        let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
        let hub = Hub::new(Store::open(&db).unwrap(), "h".into(), identity, "t".into(), 0);
        let cfg = bot(&hub);
        // The bot's card holds a message too old to go out, written in another chat.
        save(&hub, "room", "top", &json!({}));
        let data = json!({"text": "hi", "status": "sent"});
        let held = hub.add_entry(&Lane::main("room"), EntryKind::User, 1, &data).unwrap().id;
        hub.store.backdate_entry(&held, now_ms() - super::super::MAX_AGE - 1);
        card(&hub, "bot", "bot", "low", &[held]);
        crate::routines::setup::wait_for_test(&hub, "bot", &own("low"));
        let answer = |unreadable: &str| {
            // Bytes in a text column: SQLite keeps them, and that row can't be read.
            let spoil = format!("UPDATE bots SET session_id = iif(id = '{unreadable}', x'00', NULL)");
            rusqlite::Connection::open(&db).unwrap().execute_batch(&spoil).unwrap();
            let file = std::fs::File::create(&log).unwrap();
            let lines = tracing_subscriber::fmt().with_ansi(false).with_writer(file).finish();
            tracing::subscriber::with_default(lines, || answered(&hub, &cfg));
            let waits = hub.routines.wait_for("bot", &own("low"));
            (waiting(&hub).len(), waits, std::fs::read_to_string(&log).unwrap())
        };
        let (cards, waits, log) = answer("bot");
        assert_eq!((cards, waits), (1, true));
        assert!(log.contains("couldn't tell which routines still need a login"), "{log}");
        let (cards, waits, log) = answer("room");
        assert_eq!((cards, waits), (1, false), "the routine runs again, and the held message might still go out");
        assert!(log.contains("couldn't let a sign-in card go"), "{log}");
        assert_eq!(answer("").0, 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_fallback_is_needed_until_a_step_above_its_first_answers() {
        let hub = hub();
        let steps = json!([{"backend": "low"}, {"backend": "top", "model": "small"}]);
        let cfg = save(&hub, "bot", "top", &json!({"model": "large", "fallbacks": steps}));
        card(&hub, "bot", "bot", "top", &[]);
        card(&hub, "bot", "bot", "low", &[]);
        for step in [1, 2] {
            answered(&hub, &fallback::effective(&cfg, step));
            assert_eq!(waiting(&hub), ["top", "low"], "step {step} is no higher than either");
        }
        answered(&hub, &cfg);
        assert_eq!(waiting(&hub), ["top"], "its own login's card completes by the sign-in it shows");
    }

    /// Such a routine puts up no second card (`Actor::note_routine_setup`).
    #[tokio::test]
    async fn the_card_of_a_login_a_routine_waits_for_stays_with_it() {
        let hub = hub();
        let cfg = bot(&hub);
        thread_card(&hub, "bot", "thread-run", "gone");
        hub.store.delete_bot("thread-run").unwrap();
        crate::routines::setup::wait_for_test(&hub, "bot", &own("gone"));
        look(&hub, Stage::Over);
        assert_eq!(waiting(&hub), ["gone"]);
        answered(&hub, &cfg);
        assert!(!hub.routines.wait_for("bot", &own("gone")), "its next run starts on the bot's own agent");
        assert_eq!(waiting(&hub), [] as [String; 0]);
    }

    /// An older version left a routine waiting for the agent its bot had moved off, which stays behind the new one, and
    /// the card with it (#1861).
    #[tokio::test]
    async fn a_routine_left_waiting_for_an_agent_below_the_bots_own_runs_again_as_the_host_starts() {
        let hub = hub();
        bot(&hub);
        thread_card(&hub, "bot", "thread-run", "low");
        hub.store.delete_bot("thread-run").unwrap();
        crate::routines::setup::wait_for_test(&hub, "bot", &own("low"));
        let left = || (waiting(&hub).len(), hub.routines.wait_for("bot", &own("low")));
        look(&hub, Stage::Over);
        assert_eq!(left(), (1, true), "the agent above it may only have come back to fail again");
        look(&hub, Stage::Left);
        assert_eq!(left(), (0, false));
    }
}
