//! A bot whose actor broke gets a new one. A panic ends an actor's task wherever it comes from (a Windows computer out
//! of memory can't start a thread, and `spawn_blocking` panics), and with nothing behind it the bot would read as
//! working for ever: its messages would reach no one, and whoever waits for its turn, the user or a thread's bot, would
//! never hear. So the bot's task outlives its actor ([`live`]): it stops the agent, and starts another actor on the same
//! inbox and queue, which goes on with the turn as after a host restart (`Actor::resume_interrupted`). A turn that broke
//! twice failed.

use super::{Actor, Cmd, Inflight, Queued, at_rest};
use crate::agent::fallback::{carry::Cut, resend};
use crate::agent::shim::{Kept, Unkept};
use crate::analytics::{self, BrokenTurn};
use crate::chat::team::RequestStatus;
use crate::chat::work::{self, SettleWhy};
use crate::hub::{BotStatus, Runtime};
use crate::store::{Entry, Lane};
use anyhow::anyhow;
use futures::FutureExt as _;
use std::panic::AssertUnwindSafe;
use std::time::Duration;

/// How long the next actor waits after one broke, twice as long each time until a turn ends: what broke it (no memory
/// left) may need a moment to pass.
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 50 } else { 5_000 });
/// The longest of those: a minute.
const LONGEST: Duration = PAUSE.saturating_mul(12);

/// Codync itself broke in a turn, which ended with it.
#[derive(Debug)]
pub struct Broke;

impl std::fmt::Display for Broke {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Something went wrong in Codync, so this turn stopped. Send a message to go on.")
    }
}

impl std::error::Error for Broke {}

/// How often a bot's actors broke since a turn of it last ended.
#[derive(Default)]
struct Breaks {
    /// When the turn that ended last began ([`Runtime::ended`]), as the last one broke.
    ended: Option<i64>,
    times: u32,
    /// Those that broke with a turn under way.
    in_turn: u32,
}

impl Breaks {
    /// One more. Whether its turn broke one before it already.
    fn add(&mut self, ended: Option<i64>, in_turn: bool) -> bool {
        if ended != self.ended {
            *self = Self { ended, ..Self::default() };
        }
        self.times += 1;
        self.in_turn += u32::from(in_turn);
        in_turn && self.in_turn > 1
    }

    fn pause(&self) -> Duration {
        PAUSE.saturating_mul(1 << self.times.saturating_sub(1).min(8)).min(LONGEST)
    }
}

/// A bot's task: runs `actor`, then the next one each time one breaks, until the bot is told to stop. `interrupted` and
/// `kept`: what the first takes up ([`Actor::run`]).
pub(super) async fn live(mut actor: Box<Actor>, interrupted: Option<Lane>, kept: Option<Kept>) {
    let mut breaks = Breaks::default();
    let mut broken = broke(Box::pin(actor.run(interrupted, kept))).await;
    while broken {
        let in_turn = actor.broke_in_turn();
        let again = breaks.add(actor.hub.runtime(&actor.cfg.id).ended, in_turn);
        let goes_on = actor.wind_up(again).await;
        let turn = match (in_turn, goes_on) {
            (false, _) => BrokenTurn::None,
            (true, true) => BrokenTurn::GoesOn,
            (true, false) => BrokenTurn::Failed,
        };
        tracing::error!(bot = %actor.cfg.id, times = breaks.times, ?turn, "a bot's actor broke; another takes its place");
        analytics::bot_actor_died(&actor.hub, &actor.cfg.backend, actor.cfg.chat_kind(), turn);
        let stops = actor.inbox.until(|cmd| matches!(cmd, Cmd::Shutdown));
        if tokio::time::timeout(breaks.pause(), stops).await.is_ok() {
            // Again, as its bot is let go of only now (a thread's runtime goes with it).
            broke(Box::pin(actor.shut_down())).await;
            return;
        }
        broken = broke(Box::pin(actor.start_over(goes_on))).await;
    }
}

/// Runs `work`. Whether it broke: the host's panic hook has logged and reported how (`analytics::errors`).
async fn broke(work: impl Future<Output = ()>) -> bool {
    AssertUnwindSafe(work).catch_unwind().await.is_err()
}

impl Actor {
    /// Whether the turn in the bot's chat is marked as running, for the next actor to go on with.
    fn is_marked(&self) -> bool {
        Inflight::load(&self.hub.store, &self.cfg.id).is_some()
    }

    /// Whether it broke with a turn under way: also one it was only taking up, or had just taken the messages of.
    fn broke_in_turn(&mut self) -> bool {
        if self.is_marked() {
            self.turn.get_or_insert_with(|| self.hub.store.max_turn(&self.cfg.id));
        }
        self.turn.is_some() || !self.taken().is_empty()
    }

    /// Lets go of what this actor held when it broke: its agent first, so no two ever work in one session, then its
    /// turn. Each step on its own, as what broke it may break one of them too. Whether the turn goes on in the next
    /// actor: one marked as running, unless it broke twice (`again`) or was being stopped.
    async fn wind_up(&mut self, again: bool) -> bool {
        // What a turn that is over came to was told already, though its status still shows it.
        let over = self.hub.runtime(&self.cfg.id).turn_ended();
        let goes_on = self.is_marked() && !again && !over && !self.is_stopped();
        broke(Box::pin(self.stop_agent())).await;
        broke(async { self.end_broken(goes_on, again, over) }).await;
        broke(Box::pin(self.shut_down())).await;
        goes_on
    }

    /// Its agent, or the one the last host left that it was only taking over.
    async fn stop_agent(&mut self) {
        let left = self.hub.store.get::<Kept>(&self.cfg.id).unwrap_or_else(|failed| {
            analytics::handoff_restore_failed(&self.hub, &failed);
            None
        });
        match left.filter(|_| self.conn.is_none()) {
            Some(kept) => self.drop_kept(&kept, Unkept::NotResumed).await,
            None => self.kill_agent().await,
        }
    }

    fn end_broken(&mut self, goes_on: bool, again: bool, over: bool) {
        for id in self.steers_in_flight.keys().cloned().collect::<Vec<_>>() {
            self.steered(&id, &Err(anyhow!("its agent was stopped")));
        }
        if goes_on {
            return self.close_attempt(true);
        }
        let taken = self.taken();
        if again && !taken.is_empty() {
            // Not a third time: the turn they were taken for failed.
            self.reset_turn_state();
            for mut e in taken {
                self.turn = Some(e.turn);
                e.data["status"] = serde_json::json!(RequestStatus::Sent);
                self.hub.set_entry(&e.id, &e.data);
            }
        } else {
            for e in taken.into_iter().rev() {
                let text = crate::chat::prompt::of_entry(&self.hub, &self.cfg, &e);
                self.put_first(Queued::User { lane: Lane::main(&self.cfg.id), entry_id: e.id, text });
            }
        }
        if !over {
            self.finish_turn(&Err(Broke.into()), None);
        }
        self.settle_step(None, Some(&Broke.to_string()), false, None);
    }

    /// The messages it took from its queue and began no turn with yet.
    fn taken(&self) -> Vec<Entry> {
        let ids = self.turn_all_entries.iter().filter(|id| self.queued_at(id).is_none());
        ids.filter_map(|id| self.hub.store.entry(id)).filter(|e| e.data["status"] == "queued").collect()
    }

    /// A new actor in this broken one's place, on the same inbox and with what waits in its queue. `goes_on`: with the
    /// turn it broke in.
    async fn start_over(&mut self, goes_on: bool) {
        let mut next = at_rest(self.hub.clone(), self.base.clone(), self.inbox.clone(), self.dreamer.clone());
        next.queue = std::mem::take(&mut self.queue);
        next.goes_on = self.turn.filter(|_| goes_on).map(|turn| (turn, Cut::Broke));
        *self = next;
        if !goes_on {
            self.come_to_rest();
        }
        self.run(goes_on.then(|| Lane::main(&self.cfg.id)), None).await;
    }

    /// Nothing of the broken actor's goes on, and nothing says so any more. A thread whose task still works, with
    /// nothing left to move it, is asked for its report.
    fn come_to_rest(&self) {
        self.set_inflight(false);
        self.forget_tried();
        let id = &self.cfg.id;
        if self.hub.runtime(id).status == BotStatus::Working && !resend::waits(&self.hub.store, id) {
            self.hub.set_runtime(id, Runtime::rest);
        }
        if self.cfg.is_thread() && self.queue.is_empty() && !self.held() {
            work::settle(&self.hub, &self.cfg, SettleWhy::Invalid);
        }
    }
}

#[cfg(all(test, unix))]
mod tests;
