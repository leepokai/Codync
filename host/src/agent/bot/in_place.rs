//! A compaction in place ([what it does](../../../../docs/features/context-and-memory/compact-beside-work.md)): a chat
//! or a thread waits for work its agent still runs, and its cache is about to go. A rebase would stop the agent, and
//! that work with it, so only the first half of one runs: the agent's own compact command, sent beside the work. It is
//! no turn of the chat's: the process goes on, and the work keeps its ids. What ends meanwhile waits in the agent for
//! the summary, and the turn it then begins about that answers in the compacted session. What changed since the session
//! opened waits on, until the agent can start again with nothing running.

use super::background_tasks::own_turn_wait;
use super::compaction::{AGENT_COMPACTS, SUMMARIZING};
use super::rebase::Rebase;
use super::{Actor, CANCEL_GRACE, Done};
use crate::analytics::{RebaseCause, RebaseHeld, RebaseOutcome, RebaseVia, WorkBeside};
use crate::chat::{memory, work};
use crate::hub::BotStatus;
use crate::store::{Lane, now_ms};
use anyhow::anyhow;
use codync_agent::acp;
use codync_mem::compaction::Due;
use serde_json::json;
use std::time::Instant;
use tokio::sync::{mpsc, oneshot};

/// The compaction that runs in place.
pub(super) struct InPlace {
    rebase: Rebase,
    /// The session it compacts.
    sid: String,
    answer: Answer,
    /// Its user stopped it.
    stopped: bool,
    /// The host waits for its answer no longer than this.
    until: Instant,
    /// The work its agent reported running as it began, and what of it was lost since.
    beside: WorkBeside,
}

enum Answer {
    Awaited(oneshot::Receiver<Done>),
    Came(Done),
}

impl InPlace {
    /// The rebase it stands for, where it compacts session `sid`.
    pub(super) fn of(&mut self, sid: &str) -> Option<&mut Rebase> {
        (self.sid == sid).then_some(&mut self.rebase)
    }

    /// `count` more pieces of the work beside it were lost.
    pub(super) fn lost(&mut self, count: usize) {
        self.beside.lost += count;
    }

    /// Takes its answer: an error where none came.
    fn take_answer(&mut self) -> Done {
        let missing = || Err(anyhow!("it wasn't answered"));
        match &mut self.answer {
            Answer::Awaited(answer) => answer.try_recv().unwrap_or_else(|_| missing()),
            Answer::Came(done) => std::mem::replace(done, missing()),
        }
    }
}

/// The answer of the compaction in place once it comes; never while none runs.
pub(super) async fn answer(in_place: &mut Option<InPlace>) -> Done {
    match in_place.as_mut().map(|running| &mut running.answer) {
        Some(Answer::Awaited(answer)) => answer.await.unwrap_or_else(|_| Err(anyhow!("its answer went missing"))),
        _ => std::future::pending().await,
    }
}

impl Actor {
    /// [`Self::check_rebase`] in a thread, which is never rebased: its session is spent with its task, and the stop
    /// would end the work that task waits on. Between turns, while it waits on that work and on nothing else, it is
    /// compacted in place, by its own idle time and size, and again only as a chat is.
    pub(super) async fn check_waiting_thread(&mut self, cause: RebaseCause) -> bool {
        let looks = matches!(cause, RebaseCause::IdleTick | RebaseCause::Wake) && self.cfg.in_box();
        if !looks || !self.at_rest() || self.held() {
            return false;
        }
        let Some(sid) = self.session_id.clone().filter(|sid| self.compacts_in_place(sid)) else { return false };
        let (c, idle, now) = (self.conversation(&sid), self.idle(), now_ms());
        let due = idle.due_for_size(&c, false, now);
        // What it waits on is asked last: telling a command from a server reads every port that listens.
        if due == Due::No || !self.waits_on_background().await {
            return false;
        }
        let rebase = Rebase::due(cause, &c, &idle, true, now);
        if due == Due::LittleNew {
            self.report_little_new(&sid, &rebase, RebaseVia::InPlace(self.work_beside()));
            return false;
        }
        self.compact_in_place(rebase, &sid).await
    }

    /// The work the agent reports running now, which a compaction in place runs beside.
    fn work_beside(&self) -> WorkBeside {
        WorkBeside { jobs: self.hub.runtime(&self.cfg.id).background.len(), lost: 0 }
    }

    /// Whether the agent can compact session `sid` beside the work it runs: with a command of its own whose answer says
    /// that it is done, as what waited goes out then, in a process that has the session open and isn't due to be
    /// replaced. Not while a thread of the bot's works, whose end the chat waits for all the same.
    pub(super) fn compacts_in_place(&self, sid: &str) -> bool {
        !self.restart_before_turn
            && self.conn.as_ref().is_some_and(|c| c.loaded.contains_key(sid))
            && self.compact_command().is_some()
            && codync_agent::compaction::done_when_answered(&self.cfg.backend)
            && !work::threads_working(&self.hub.store, &self.cfg.id)
    }

    /// Compacts session `sid` beside the work its agent runs ([`Self::compacts_in_place`]), as `rebase` says it is due.
    /// Whether it began: work that ended a moment ago may have the agent begin a turn by itself, which goes first.
    pub(super) async fn compact_in_place(&mut self, rebase: Rebase, sid: &str) -> bool {
        let (Some(conn), Some(command)) = (&self.conn, self.compact_command()) else { return false };
        let quiet = conn.loaded.get(sid).is_some_and(|used| used.elapsed() >= own_turn_wait());
        if !quiet || self.owes_own_turn() {
            return false;
        }
        // Recorded before it starts: one a wait, whether it goes through or not.
        self.rebase_attempted(sid);
        let _ = self.dreamer.send(memory::DreamEvent::Flush);
        self.compaction_notice = None;
        let beside = self.work_beside();
        let sent = conn.acp.session(sid).prompt(json!([{"type": "text", "text": command}])).await;
        let (tx, answer) = oneshot::channel();
        match sent {
            Ok(sent) => {
                tokio::spawn(async move {
                    let _ = tx.send(sent.response().await.and_then(acp::codebuddy::prompt_result));
                });
            }
            Err(error) => {
                let _ = tx.send(Err(error));
            }
        }
        tracing::info!(bot = %self.cfg.id, session = sid, jobs = beside.jobs, "compacting beside the work that runs");
        self.in_place = Some(InPlace {
            rebase,
            sid: sid.to_owned(),
            answer: Answer::Awaited(answer),
            stopped: false,
            until: Instant::now() + AGENT_COMPACTS,
            beside,
        });
        let lane = Lane::main(&self.cfg.id);
        self.hub.set_runtime(&self.cfg.id, |r| {
            r.status = BotStatus::Working;
            r.activity = SUMMARIZING.into();
            r.started_at = Some(now_ms());
            // No turn: who asks whether one runs hears that it is over.
            r.ended = r.started_at;
            r.lane = Some(lane);
        });
        true
    }

    /// The agent answered the compaction in place: what it said before counts first, then what waited goes out.
    pub(super) async fn in_place_answered(&mut self, done: Done, done_tx: &mpsc::UnboundedSender<Done>) {
        if let Some(running) = &mut self.in_place {
            running.answer = Answer::Came(done);
        }
        while self.in_place.is_some()
            && let Some(said) = self.conn.as_mut().and_then(|c| c.rx.try_recv().ok())
        {
            self.on_incoming(Some(said)).await;
        }
        self.end_in_place();
        self.next_in_queue(done_tx).await;
    }

    /// The compaction in place is over: as its answer says, or failed where none came. The agent and its work go on, and
    /// the chat waits for them as it did.
    pub(super) fn end_in_place(&mut self) {
        let Some(running) = &mut self.in_place else { return };
        let (sid, told, stopped) = (running.sid.clone(), running.rebase.told, running.stopped);
        let done = running.take_answer();
        if let Err(error) = &done {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't compact beside the work that runs");
        }
        // Settled before it is taken, as a turn's is: one counted only now is found as Codync's own (`asked_in`).
        let ok = self.settle_asked(&sid, told, &done, stopped);
        self.settle_summary(&done);
        if let Some(conn) = self.conn.as_mut() {
            conn.own_compaction = None;
        }
        self.hub.set_runtime(&self.cfg.id, |r| {
            r.status = BotStatus::Idle;
            r.activity.clear();
            r.started_at = None;
            r.lane = None;
        });
        let outcome = if ok { RebaseOutcome::Done } else { RebaseOutcome::Failed };
        if let Some(InPlace { rebase, beside, .. }) = self.in_place.take() {
            self.report(&rebase, RebaseVia::InPlace(beside), outcome);
        }
    }

    /// The agent begins a turn by itself: the compaction in place is over, though its answer may still be on its way.
    /// One the agent hasn't begun waits behind that turn, and is then one the agent runs by itself.
    pub(super) fn own_turn_ends_in_place(&mut self) {
        let Some(running) = &mut self.in_place else { return };
        if let Answer::Awaited(answer) = &mut running.answer {
            match answer.try_recv() {
                Ok(done) => running.answer = Answer::Came(done),
                // The agent is past it.
                Err(_) if running.rebase.told.is_some() => {
                    running.answer = Answer::Came(Ok(json!({"stopReason": "end_turn"})));
                }
                Err(_) => {
                    if let Some(InPlace { rebase, beside, .. }) = self.in_place.take() {
                        self.report(&rebase, RebaseVia::InPlace(beside), RebaseOutcome::Skipped(RebaseHeld::Turn));
                    }
                    return;
                }
            }
        }
        self.end_in_place();
    }

    /// The user stops the compaction in place (Stop, a new session, a rewind): what waits goes out once the agent has
    /// let it go, or after [`CANCEL_GRACE`].
    pub(super) async fn stop_in_place(&mut self) {
        let Some(running) = self.in_place.as_mut().filter(|running| !running.stopped) else { return };
        running.stopped = true;
        running.until = running.until.min(Instant::now() + CANCEL_GRACE);
        if let Some(conn) = &self.conn {
            let _ = conn.acp.session(&running.sid).cancel().await;
        }
    }

    /// On the actor's tick: a compaction in place its agent never answers isn't waited for any longer.
    pub(super) fn tend_in_place(&mut self) {
        if self.in_place.as_ref().is_some_and(|running| Instant::now() >= running.until) {
            self.end_in_place();
        }
    }
}

#[cfg(all(test, unix))]
#[path = "in_place_tests.rs"]
mod tests;
