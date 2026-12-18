//! What a working task's thread is doing, and so whose move it is (docs/plans/thread-lifecycle-and-mailbox.md §1):
//! a turn runs, work the turn left runs in the background, it waits on someone, or nothing runs and the host has asked
//! for its report (`settling`). Derived from the thread's runtime each time it is read, except `settling`, which the
//! task keeps (`Task::settling`) because the host holds a deadline on it across restarts. A working task with none of
//! these is a bug: nothing would ever move it (`thread_phase_invalid`).

use super::ask_chat::On;
use super::tasks::{Status, Task};
use crate::LockExt;
use crate::hub::{BotStatus, Hub};
use crate::store::BotConfig;
use codync_network::Access;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Instant;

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
    /// Another thread's answer to its message (`tell_thread`'s `reply`).
    Thread,
    /// Another bot's answer to a routine run's `message_bot` (`thread_reply`).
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
    /// Another thread's: a message to send back.
    OtherThread,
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
    /// Its agent came to its idle stop with no other phase: a bug, settled rather than left working.
    Invalid,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PendingReport {
    task: String,
    started_at: Option<i64>,
    #[serde(with = "deadline")]
    pub(crate) due: Instant,
    pub(crate) why: SettleWhy,
    pub(super) deferred_by_workflow: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) carried: Option<Access>,
}

// Keep the live timer monotonic, but record its deadline as Unix milliseconds for the next host.
mod deadline {
    use crate::store::now_ms;
    use serde::{Deserialize, Deserializer, Serializer};
    use std::time::{Duration, Instant};

    pub(super) fn serialize<S: Serializer>(due: &Instant, serializer: S) -> Result<S::Ok, S::Error> {
        let now = Instant::now();
        let millis = |duration: Duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX);
        let offset = if *due >= now { millis(*due - now) } else { -millis(now - *due) };
        serializer.serialize_i64(now_ms().saturating_add(offset))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Instant, D::Error> {
        let offset = i64::deserialize(deserializer)?.saturating_sub(now_ms());
        let duration = Duration::from_millis(offset.unsigned_abs());
        let now = Instant::now();
        Ok(if offset < 0 { now.checked_sub(duration) } else { now.checked_add(duration) }.unwrap_or(now))
    }
}

impl PendingReport {
    pub(super) fn new(task: &Task, why: SettleWhy, due: Instant, deferred_by_workflow: bool, carried: Access) -> Self {
        let carried = carried.is_ceiling().then_some(carried);
        Self { task: task.id.clone(), started_at: task.started_at, due, why, deferred_by_workflow, carried }
    }

    pub(super) fn matches(&self, task: &Task) -> bool {
        self.is_attempt(&task.id, task.started_at)
    }

    pub(crate) fn same_attempt(&self, other: &Self) -> bool {
        self.is_attempt(&other.task, other.started_at)
    }

    pub(crate) fn can_request(&self, hub: &Hub, cfg: &BotConfig) -> bool {
        if !cfg.in_box() {
            return false;
        }
        let _box = super::tasks::lock(hub);
        super::task_of(&hub.store, cfg).is_some_and(|task| self.matches(&task) && task.settling.is_none())
            && hub
                .store
                .queued_messages(&cfg.id)
                .inspect_err(|error| {
                    tracing::warn!(
                        thread = %cfg.id,
                        error = format!("{error:#}"),
                        "couldn't read a thread's waiting messages"
                    );
                })
                .is_ok_and(|messages| messages.is_empty())
    }

    fn is_attempt(&self, id: &str, started_at: Option<i64>) -> bool {
        self.task == id && self.started_at == started_at
    }
}

/// The host asked a task's thread for its report at `at` (Unix ms), for `why`.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Settling {
    pub at: i64,
    pub why: SettleWhy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) carried: Option<Access>,
}

impl Settling {
    pub fn now(why: SettleWhy, carried: Access) -> Self {
        Self { at: crate::store::now_ms(), why, carried: carried.is_ceiling().then_some(carried) }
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
            Self::Awaiting(Await::Thread) => Next::OtherThread,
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
    /// Whom its open question went to: its bot's chat, or another thread.
    pub asked: Option<Await>,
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
    } else if let Some(on) = f.asked {
        Phase::Awaiting(on)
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
    if task.status != Status::Working {
        return None;
    }
    let thread = task.thread.as_deref()?;
    let rt = hub.runtime(thread);
    let asked = hub.work.questions.locked().get(thread).map(|w| match w.on {
        On::Chat(_) => Await::Chat,
        On::Thread { .. } => Await::Thread,
    });
    decide(Facts {
        settling: task.settling.is_some(),
        needs_user: rt.status == BotStatus::NeedsYou,
        asked,
        resend: crate::agent::fallback::resend::waits(&hub.store, thread),
        // A message waiting for its turn (the user's, the host's request) starts one next.
        turn: rt.status == BotStatus::Working || super::thread::unheard(&hub.store, thread),
        background: !rt.background.is_empty() || rt.pending_report.is_some_and(|report| report.matches(task)),
        bot: super::thread_reply::waits(hub, thread),
    })
}

/// Whether something of `thread` runs or waits on someone (a turn, a card or a sign-in, a resend, an answer to its
/// question): a settling thread's deadline holds while it does ([`Settling::overdue`]).
pub(super) fn busy(hub: &Hub, thread: &str) -> bool {
    matches!(hub.runtime(thread).status, BotStatus::Working | BotStatus::NeedsYou)
        || crate::agent::fallback::resend::waits(&hub.store, thread)
        || super::ask_chat::waits(hub, thread)
}

/// Whether the turn `thread` was asked for its report with runs, waiting on no one: what can hang. While a limit, the
/// network, a card, a question or a message of the user's holds it, it isn't its own move.
pub(super) fn reporting(hub: &Hub, thread: &str) -> bool {
    hub.runtime(thread).status == BotStatus::Working
        && !crate::agent::fallback::resend::waits(&hub.store, thread)
        && !super::ask_chat::waits(hub, thread)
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
    use crate::store::now_ms;
    use std::time::Duration;

    #[test]
    fn a_pending_report_keeps_its_round_and_deadline_across_a_restart() {
        let now = Instant::now();
        let report = PendingReport {
            task: "i1".into(),
            started_at: Some(42),
            due: now + Duration::from_secs(60),
            why: SettleWhy::BackgroundEnded,
            deferred_by_workflow: true,
            carried: Some(Access::Ask),
        };
        let mut saved = serde_json::to_value(&report).unwrap();
        let restored: PendingReport = serde_json::from_value(saved.clone()).unwrap();
        let (before, after) = (report.due, restored.due);
        assert!(before.max(after) - before.min(after) < Duration::from_secs(1));
        assert_eq!(PendingReport { due: report.due, ..restored }, report);

        saved.as_object_mut().unwrap().remove("carried");
        let legacy: PendingReport = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(legacy.carried, None);

        saved["due"] = (now_ms() - 1_000).into();
        let restored: PendingReport = serde_json::from_value(saved).unwrap();
        assert!(restored.due <= Instant::now(), "time spent stopped counts towards the deadline");
    }

    #[test]
    fn the_first_fact_that_holds_is_the_phase() {
        let asked = Some(Await::Chat);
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
        let s = Settling { at: 0, why: SettleWhy::NoText, carried: None };
        assert!(!s.overdue(false, SETTLE_DEADLINE_MS - 1));
        assert!(s.overdue(false, SETTLE_DEADLINE_MS));
        assert!(!s.overdue(true, SETTLE_DEADLINE_MS * 4), "its turn is writing the report, or waits on someone");
    }
}
