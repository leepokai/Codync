//! What a working task's thread is doing, and so whose move it is (docs/plans/thread-lifecycle-and-mailbox.md §1):
//! a turn runs, work the turn left runs in the background, it waits on someone, or nothing runs and the host has asked
//! for its report (`settling`). Derived from the thread's runtime each time it is read, except `settling`, which the
//! task keeps (`Task::settling`) because the host holds a deadline on it across restarts. A working task with none of
//! these is a bug: nothing would ever move it (`thread_phase_invalid`).

use super::tasks::{Status, Task};
use crate::chat::rounds;
use crate::hub::{BotStatus, Hub};
use crate::store::rounds::Via;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

/// What a working task's thread is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// A turn runs: a prompt's, or one its agent began by itself.
    Turn,
    /// No turn; work the turn left runs apart from it (a build, CI, a workflow), as its agent reports it or as it runs
    /// detached. Never idle, never stuck: it ends when that work does.
    Background,
    /// It waits on someone else before it can go on.
    Awaiting(Await),
    /// Nothing runs and nothing waits: the host asked it for its report once and waits for it until
    /// [`SETTLE_DEADLINE`].
    Settling,
}

/// Whom a thread in [`Phase::Awaiting`] waits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Await {
    /// A card or a sign-in in the bot's chat.
    User,
    /// Its `ask_chat` question, while its call waits for the bot's answer.
    Chat,
    /// Another bot's answer to a routine run's `send_message` (`thread_reply`).
    Bot,
    /// Its turn waits to go out again: a usage limit's reset, the network.
    Resend,
}

/// Whose move it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Next {
    /// The thread's: it works, or waits on work of its own.
    Thread,
    /// The user's: a card or a sign-in.
    User,
    /// The bot's chat: a question to answer.
    Chat,
    /// Another bot's: a request to answer.
    OtherBot,
    /// The host's: a timer of its own (a limit's reset, the report's deadline).
    Host,
}

/// How long a settling thread has to report, counted while nothing of it runs or waits: then its task fails
/// (`NoReport`).
pub const SETTLE_DEADLINE_MS: i64 = 15 * 60 * 1000;

/// Why the host asked a thread for its report: `thread_settled`'s `why`, and the line its request starts with.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum SettleWhy {
    /// Its turn ended with nothing running and nothing to report.
    NoText,
    /// Work its agent reported ended, and no turn of its own followed.
    BackgroundEnded,
    /// Work its agent reported was stopped: the agent hears nothing of a stop.
    BackgroundStopped,
    /// What it ran detached ended.
    DetachedEnded,
    /// Only servers it left running still run, which are meant to stay: one began to listen after its turn ended.
    Serving,
    /// A rewind of its bot's chat took back the question it asked, so no answer comes (#847).
    QuestionTakenBack,
    /// Its agent came to its idle stop with no other phase: a bug, settled rather than left working.
    Invalid,
}

/// The host asked a task's thread for its report at `at` (Unix ms), for `why`.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Settling {
    pub at: i64,
    pub why: SettleWhy,
}

impl Settling {
    pub fn now(why: SettleWhy) -> Self {
        Self { at: crate::store::now_ms(), why }
    }

    /// Past its deadline at `now` while nothing of its thread runs or waits (`busy`, [`busy`]).
    pub fn overdue(&self, busy: bool, now: i64) -> bool {
        !busy && now - self.at >= SETTLE_DEADLINE_MS
    }
}

impl Phase {
    pub fn next(self) -> Next {
        match self {
            Self::Turn | Self::Background => Next::Thread,
            Self::Awaiting(Await::User) => Next::User,
            Self::Awaiting(Await::Chat) => Next::Chat,
            Self::Awaiting(Await::Bot) => Next::OtherBot,
            Self::Awaiting(Await::Resend) | Self::Settling => Next::Host,
        }
    }

    /// Its wire fields (`phase`, `awaiting`, `next`), on a task's row.
    pub fn put(self, row: &mut Value) {
        row["phase"] = match self {
            Self::Turn => "turn",
            Self::Background => "background",
            Self::Awaiting(_) => "awaiting",
            Self::Settling => "settling",
        }
        .into();
        row["next"] = json!(self.next());
        if let Self::Awaiting(on) = self {
            row["awaiting"] = json!(on);
        }
    }
}

/// What a thread's runtime says, for [`decide`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Facts {
    pub settling: bool,
    pub needs_user: bool,
    /// Its question to its bot (`ask_chat`) waits for the answer.
    pub asked: bool,
    pub resend: bool,
    pub turn: bool,
    pub background: bool,
    /// Another bot's answer is still to come: a run may go on working meanwhile, so its own work comes first.
    pub bot: bool,
}

/// The phase `facts` make, the first that holds: the report asked for (its turn reports), a resend (a usage limit's
/// wait shows as needing the user too), the user, the chat, a turn, background work, another bot's answer. None:
/// nothing would move it.
pub fn decide(f: Facts) -> Option<Phase> {
    Some(if f.settling {
        Phase::Settling
    } else if f.resend {
        Phase::Awaiting(Await::Resend)
    } else if f.needs_user {
        Phase::Awaiting(Await::User)
    } else if f.asked {
        Phase::Awaiting(Await::Chat)
    } else if f.turn {
        Phase::Turn
    } else if f.background {
        Phase::Background
    } else if f.bot {
        Phase::Awaiting(Await::Bot)
    } else {
        return None;
    })
}

/// What `task`'s thread does now: none for a task that isn't working, or (a bug) whose thread does nothing.
pub(super) fn of(hub: &Hub, task: &Task) -> Option<Phase> {
    among(hub, task, &rounds::waiting(hub))
}

/// [`of`] one of many tasks, by what every thread waits for ([`rounds::waiting`]).
pub(super) fn among(hub: &Hub, task: &Task, waiting: &HashMap<String, Vec<Via>>) -> Option<Phase> {
    if task.status != Status::Working {
        return None;
    }
    let thread = task.thread.as_deref()?;
    let rt = hub.runtime(thread);
    let waited = waiting.get(thread).map_or(&[][..], Vec::as_slice);
    let from_chat = |via: &Via| *via == Via::AskChat;
    decide(Facts {
        settling: task.settling.is_some(),
        needs_user: super::tasks::thread_asks_user(hub, thread),
        asked: waited.iter().any(from_chat),
        resend: crate::agent::fallback::resend::waits(&hub.store, thread),
        // A message waiting for its turn (the user's, the host's request) starts one next.
        turn: rt.status == BotStatus::Working || super::thread::unheard(&hub.store, thread),
        background: !rt.background.is_empty(),
        bot: !waited.iter().all(from_chat),
    })
}

/// Whether something of `thread` runs or waits on someone (a turn, a card or a sign-in, a resend, an answer to its
/// question): a settling thread's deadline holds while it does ([`Settling::overdue`]).
pub(super) fn busy(hub: &Hub, thread: &str) -> bool {
    matches!(hub.runtime(thread).status, BotStatus::Working | BotStatus::NeedsYou)
        || crate::agent::fallback::resend::waits(&hub.store, thread)
        || rounds::waits(hub, thread)
}

/// Whether the turn `thread` was asked for its report with runs, waiting on no one: what can hang. While a limit, the
/// network, a card, a question or a message of the user's holds it, it isn't its own move.
pub(super) fn reporting(hub: &Hub, thread: &str) -> bool {
    hub.runtime(thread).status == BotStatus::Working
        && !crate::agent::fallback::resend::waits(&hub.store, thread)
        && !rounds::waits(hub, thread)
        && !super::thread::unheard(&hub.store, thread)
}

/// `thread_phase_invalid`: a working task's thread `thread` is in no phase, as `found_by` found it.
pub(super) fn invalid(hub: &Hub, thread: &str, found_by: &str) {
    let agent = hub.store.bot(thread).ok().flatten().map(|row| row.config.backend).unwrap_or_default();
    crate::analytics::thread_phase_invalid(hub, &agent, found_by);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_fact_that_holds_is_the_phase() {
        let asked = true;
        let all =
            Facts { settling: true, needs_user: true, asked, resend: true, turn: true, background: true, bot: true };
        assert_eq!(decide(all), Some(Phase::Settling), "the turn asked for the report reports");
        assert_eq!(decide(Facts { settling: false, ..all }), Some(Phase::Awaiting(Await::Resend)), "a limit's wait");
        let card = Facts { needs_user: true, asked, turn: true, ..Facts::default() };
        assert_eq!(decide(card), Some(Phase::Awaiting(Await::User)), "a card mid-turn");
        let turn = Facts { turn: true, background: true, bot: true, ..Facts::default() };
        assert_eq!(decide(turn), Some(Phase::Turn), "work running beside a turn is the turn's");
        assert_eq!(decide(Facts { background: true, ..Facts::default() }), Some(Phase::Background));
        let bot = Facts { bot: true, ..Facts::default() };
        assert_eq!(decide(bot), Some(Phase::Awaiting(Await::Bot)), "a run between turns waits for another bot");
        assert_eq!(decide(Facts::default()), None, "nothing would move it");
    }

    #[test]
    fn each_phase_says_whose_move_it_is() {
        assert_eq!(Phase::Background.next(), Next::Thread);
        assert_eq!(Phase::Awaiting(Await::User).next(), Next::User);
        assert_eq!(Phase::Awaiting(Await::Chat).next(), Next::Chat);
        assert_eq!(Phase::Awaiting(Await::Bot).next(), Next::OtherBot);
        assert_eq!(Phase::Settling.next(), Next::Host);
        let mut row = json!({});
        Phase::Awaiting(Await::Resend).put(&mut row);
        assert_eq!(row, json!({"phase": "awaiting", "awaiting": "resend", "next": "host"}));
    }

    #[test]
    fn a_report_is_overdue_only_while_nothing_runs_or_waits() {
        let s = Settling { at: 0, why: SettleWhy::NoText };
        assert!(!s.overdue(false, SETTLE_DEADLINE_MS - 1));
        assert!(s.overdue(false, SETTLE_DEADLINE_MS));
        assert!(!s.overdue(true, SETTLE_DEADLINE_MS * 4), "its turn is writing the report, or waits on someone");
    }
}
