//! An agent left running across a host restart (`agent::shim`): as this host stops, the agent stays in its shim, mid-turn
//! or idle with what it runs in the background; the next host takes it over where it is, the agent never stopped. A
//! turn it can't take over is resumed as before (`resume_interrupted`), with the kept agent stopped first, so no
//! session ever has two.

use super::{Actor, Conn, Done, HostTurn, Inflight, Seg, TurnRelease};
use crate::agent::shim::{self, Keeping, Kept, OpenSeg, ReplayRecovery, Tie, Unkept};
use crate::chat::work;
use crate::hub::{BotStatus, Hub};
use crate::store::{Lane, now_ms};
use codync_agent::acp::{Acp, Answer, Attached, Incoming, StopReason};
use codync_agent::events::{Event, TaskChange, TaskKind, Update};
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const LIVE_HANDOFF_BATCH: usize = 64;

#[derive(Default)]
pub(super) struct HandoffEnd {
    /// The frame's turn result, and whether it completed an automatic reply of its own.
    pub(super) done: Option<(Done, bool)>,
}

enum KeptFrames {
    Replay,
    BufferedLive(usize),
    One(Option<Incoming>),
}

impl KeptFrames {
    fn next(&mut self, conn: &mut Conn) -> Option<Incoming> {
        match self {
            Self::Replay if !conn.acp.replaying(&conn.rx) => return None,
            Self::Replay => {}
            Self::BufferedLive(left) => *left = left.checked_sub(1)?,
            Self::One(incoming) => return incoming.take(),
        }
        conn.rx.try_recv().ok()
    }
}

#[derive(Default)]
struct KeptTurns {
    release: Option<TurnRelease>,
    failure: Option<anyhow::Error>,
    recovery: ReplayRecovery,
}

pub(super) struct KeptLive {
    link: Weak<Acp>,
    left: usize,
    late_budget: usize,
    handoff: KeptHandoff,
}

struct KeptHandoff {
    idle: bool,
    crash: bool,
    backend: String,
    side: Option<super::SideTurn>,
    dispatch: Option<work::ReplayDispatch>,
    turns: KeptTurns,
}

impl KeptHandoff {
    fn report(&self, hub: &Hub, deferred: bool) {
        let replay = ReplayRecovery { task_dispatch_deferred_by_replay: deferred, ..self.turns.recovery };
        shim::report_turn(
            hub,
            Keeping::Adopted { idle: self.idle, crash: self.crash, replay },
            Some(&self.backend),
            self.side.as_ref(),
        );
    }

    fn resume(mut self, hub: &Hub) -> Option<TurnRelease> {
        let deferred = self.dispatch.take().is_some_and(work::ReplayDispatch::resume);
        self.report(hub, deferred);
        self.turns.release
    }
}

impl KeptLive {
    fn on_link(&self, conn: Option<&Conn>) -> bool {
        conn.is_some_and(|conn| self.link.ptr_eq(&Arc::downgrade(&conn.acp)))
    }

    fn rearm(&mut self, conn: Option<&Conn>) -> bool {
        let Some(conn) = conn.filter(|conn| self.on_link(Some(conn))) else { return false };
        if self.left == 0 {
            self.left = conn.rx.len().min(self.late_budget);
            self.late_budget -= self.left;
            self.left = self.left.max(conn.acp.queued_turn_start_prefix(&conn.rx));
        }
        self.left > 0
    }
}

impl Actor {
    /// The previous host stopped mid-turn in `lane`: takes over the turn it left running in `kept`, or resumes it.
    pub(super) async fn take_over(&mut self, lane: Lane, kept: Option<Kept>, done_tx: &mpsc::UnboundedSender<Done>) {
        let Some(kept) = kept else { return self.resume_interrupted(lane, done_tx).await };
        if let Err(why) = self.adopt_turn(&lane, &kept, done_tx).await {
            tracing::warn!(bot = %self.cfg.id, ?why, "couldn't take over a kept turn");
            let lowered = matches!(why, Unkept::RowLowered);
            self.drop_kept(&kept, why).await;
            // A turn stopped for the row alone resumes even if it is past the usual cutoff.
            if lowered || super::inflight::resumable(&self.hub.store, &self.cfg.id) {
                self.resume_interrupted(lane, done_tx).await;
            }
        }
    }

    /// The last host left the bot's agent idle: it is the bot's again, with what it runs in the background; or, when it
    /// can't be, stopped.
    pub(super) async fn take_idle(&mut self, kept: &Kept) {
        if let Err(why) = self.adopt_idle(kept).await {
            tracing::warn!(bot = %self.cfg.id, ?why, "couldn't take over a kept agent");
            self.drop_kept(kept, why).await;
        }
    }

    async fn adopt_idle(&mut self, kept: &Kept) -> Result<(), Unkept> {
        if kept.backend != self.cfg.backend {
            return Err(Unkept::AgentChanged);
        }
        if self.cfg.plan {
            return Err(Unkept::PlanThread);
        }
        let Attached { acp, inbox, .. } = attach(kept, None, &self.cfg.id).await?;
        self.restore_conn(Conn::new(acp, inbox, kept.init.clone(), &kept.command), kept);
        self.keep_cards(&kept.cards);
        self.apply_kept_replay(kept).await;
        Ok(())
    }

    /// Stops the agent of a turn the last host left running, which isn't taken over: `why`.
    pub(super) async fn drop_kept(&mut self, kept: &Kept, why: Unkept) {
        shim::report_turn(&self.hub, Keeping::Failed(why), Some(&self.cfg.backend), kept.side.as_ref());
        // Their calls and requests end with the agent.
        crate::actions::turn_ended(&self.hub, &self.cfg.id, true);
        super::kept_cards::expire_kept_cards(&self.hub, &kept.cards);
        self.conn = None;
        shim::stop(&self.hub, kept).await;
        shim::forget(&self.hub.store, &self.cfg.id);
    }

    pub(super) async fn take_side(&mut self, kept: &Kept, done_tx: &mpsc::UnboundedSender<Done>) {
        use super::Delivery;
        let side = kept.side.as_ref().expect("only a conversation turn comes here");
        let lane = Lane::main(&side.group);
        match self.adopt_turn(&lane, kept, done_tx).await {
            Ok(()) => {
                if let Delivery::Reply(entry) = &side.delivery {
                    crate::chat::team::delivered(&self.hub, entry);
                }
            }
            Err(why) => {
                self.drop_kept(kept, why).await;
                match &side.delivery {
                    Delivery::Request(id) => {
                        if let Some(request) = self.hub.team.take(id) {
                            request.fail(&anyhow::anyhow!(crate::store::INTERRUPTED));
                        }
                    }
                    Delivery::Reply(entry) => crate::chat::team::restart::retry_reply(&self.hub, entry),
                }
            }
        }
    }

    async fn adopt_turn(
        &mut self,
        lane: &Lane,
        kept: &Kept,
        done_tx: &mpsc::UnboundedSender<Done>,
    ) -> Result<(), Unkept> {
        if kept.backend != self.cfg.backend {
            return Err(Unkept::AgentChanged);
        }
        if self.cfg.plan {
            return Err(Unkept::PlanThread);
        }
        let marked = kept
            .side
            .as_ref()
            .map(super::SideTurn::mark)
            .or_else(|| Inflight::load(&self.hub.store, &self.cfg.id))
            .ok_or(Unkept::NoMark)?;
        if marked.under_row_now(&self.hub.store).hold != marked.hold {
            // Its session still runs in the freer mode: stopped, the turn is resumed under the row as it is now.
            return Err(Unkept::RowLowered);
        }
        let (Some(prompt), Some(turn)) = (kept.prompt, kept.turn) else { return Err(Unkept::NoMark) };
        let Attached { acp, inbox, answer } = attach(kept, Some(prompt), &self.cfg.id).await?;
        // Rules can change while attach waits. Install exactly the hold checked after it returns.
        if let Some(saved) = &kept.side {
            let (side, hold) = self.restore_side(saved)?;
            self.active_group = Some(side);
            self.hub.ceilings.hold(&self.cfg.id, hold);
        }
        self.restore_conn(Conn::new(acp, inbox, kept.init.clone(), &kept.command), kept);
        self.restore_turn(lane, kept, (prompt, turn), &marked);
        self.keep_cards(&kept.cards);
        // Its calls waiting on Codync's own actions still wait: their cards are this turn's.
        let pending = crate::actions::pending_of(&self.hub, &self.cfg.id);
        self.action_cards = pending.into_iter().filter_map(|row| row.card).collect();
        self.apply_kept_replay(kept).await;
        await_answer(answer, done_tx);
        Ok(())
    }

    async fn apply_kept_replay(&mut self, kept: &Kept) {
        let mut handoff = KeptHandoff {
            idle: kept.prompt.is_none(),
            crash: kept.running,
            backend: kept.backend.clone(),
            side: kept.side.clone(),
            dispatch: work::hold_replay_dispatch(&self.hub, &self.cfg),
            turns: KeptTurns::default(),
        };
        self.apply_kept_frames(KeptFrames::Replay, &mut handoff.turns).await;
        let left = self.apply_buffered_live(&mut handoff.turns).await;
        if left > 0
            && let Some(conn) = &self.conn
        {
            self.kept_live =
                Some(KeptLive { link: Arc::downgrade(&conn.acp), left, late_budget: LIVE_HANDOFF_BATCH, handoff });
            return;
        }
        let fell_back = self.finish_kept_failure(&mut handoff.turns).await;
        self.resume_after_kept_frames(handoff, fell_back).await;
    }

    async fn resume_after_kept_frames(&mut self, handoff: KeptHandoff, fell_back: bool) {
        let release = handoff.resume(&self.hub);
        if !fell_back
            && let Some(release) = release
            && self.can_release_kept_turn()
            && self.conn.as_ref().is_none_or(|conn| conn.rx.is_empty())
        {
            self.release_finished_turn(release).await;
        }
    }

    // Save each completed turn before reading the following frame.
    async fn apply_kept_frames(&mut self, mut frames: KeptFrames, turns: &mut KeptTurns) {
        let replay = matches!(frames, KeptFrames::Replay);
        self.handoff_end = Some(HandoffEnd::default());
        while let Some(inc) = self.conn.as_mut().and_then(|conn| frames.next(conn)) {
            // A later reply supersedes a retry of the one that failed; finish the failed turn before starting it.
            if let Some(error) = turns.failure.take_if(|_| self.same_session_reply_starts(&inc)) {
                turns.release = self.finish_with_result(&Err(error), false).await;
            }
            let would_release = !replay
                && !turns.recovery.buffered_live_reply_preserved
                && turns.release.is_some()
                && self.can_release_kept_turn();
            self.checkpoint_incoming(Some(inc)).await;
            if would_release
                && self.conn.as_ref().is_some_and(|conn| self.turn.is_some() || !conn.independent_turns.is_empty())
            {
                turns.recovery.buffered_live_reply_preserved = true;
            }
            let Some((done, completed)) = self.handoff_end.as_mut().and_then(|end| end.done.take()) else {
                continue;
            };
            self.restore_locked(crate::analytics::LockRestoreReason::TurnEnded).await;
            match self.turn_result(done) {
                Err(error) => turns.failure = Some(error),
                Ok(result) => {
                    let queued_behind = self.queued_user_send();
                    turns.recovery.reply_finished_before_queued_send |= replay
                        && queued_behind
                        && completed
                        && !self.stop_requested
                        && StopReason::of(&result) == StopReason::EndTurn;
                    turns.release = self.finish_with_result(&Ok(result), queued_behind).await;
                }
            }
        }
        self.handoff_end = None;
    }

    async fn finish_kept_failure(&mut self, turns: &mut KeptTurns) -> bool {
        if let Some(error) = turns.failure.take() {
            if let Some(done_tx) = self.done_tx.clone()
                && Box::pin(self.fall_back(&error, &done_tx)).await
            {
                return true;
            }
            turns.release = self.finish_with_result(&Err(error), false).await;
        }
        false
    }

    fn can_release_kept_turn(&self) -> bool {
        self.turn.is_none() && !self.runs_in_background() && self.hub.runtime(&self.cfg.id).pending_report.is_none()
    }

    async fn apply_buffered_live(&mut self, turns: &mut KeptTurns) -> usize {
        let mut budget = LIVE_HANDOFF_BATCH;
        while budget > 0 {
            let buffered = self.conn.as_ref().map_or(0, |conn| conn.rx.len());
            // A failed turn still holds its slot until fallback or a buffered successor takes it.
            if buffered == 0 || (self.turn.is_some() && turns.failure.is_none()) {
                return 0;
            }
            let batch = buffered.min(budget);
            self.apply_kept_frames(KeptFrames::BufferedLive(batch), turns).await;
            budget -= batch;
            if budget == 0 {
                break;
            }
            // Frames can arrive while saving a reply, before releasing the link or asking for a report.
            let awaiting_report = self.hub.runtime(&self.cfg.id).pending_report.is_some();
            if turns.failure.is_none() && (self.runs_in_background() || (turns.release.is_none() && !awaiting_report)) {
                return 0;
            }
        }
        self.conn.as_ref().map_or(0, |conn| conn.rx.len())
    }

    pub(super) fn discard_kept_live_on_old_link(&mut self) -> bool {
        let conn = self.conn.as_ref();
        let Some(mut kept) = self.kept_live.take_if(|kept| !kept.on_link(conn)) else { return false };
        if self.conn.is_none()
            && self.stop_requested
            && let Some(error) = kept.handoff.turns.failure.take()
        {
            self.finish_turn(&Err(error), None, false);
        }
        kept.handoff.resume(&self.hub);
        true
    }

    pub(super) async fn receive_live(&mut self, inc: Option<Incoming>, done_tx: &mpsc::UnboundedSender<Done>) {
        let discarded = self.discard_kept_live_on_old_link();
        let Some(mut kept) = self.kept_live.take() else {
            self.checkpoint_incoming(inc).await;
            if discarded {
                self.next_in_queue(done_tx).await;
            }
            return;
        };
        if let Some(inc) = inc {
            self.apply_kept_frames(KeptFrames::One(Some(inc)), &mut kept.handoff.turns).await;
            kept.left -= 1;
        } else {
            self.checkpoint_incoming(None).await;
        }
        // Saving the last frame can yield to the reader. Recheck for queued starts even past the remaining budget.
        if kept.rearm(self.conn.as_ref()) {
            self.kept_live = Some(kept);
            return;
        }
        if self.conn.is_none() || kept.on_link(self.conn.as_ref()) {
            let fell_back = self.finish_kept_failure(&mut kept.handoff.turns).await;
            if !fell_back && kept.rearm(self.conn.as_ref()) {
                self.kept_live = Some(kept);
                return;
            }
            self.resume_after_kept_frames(kept.handoff, fell_back).await;
        } else {
            kept.handoff.resume(&self.hub);
        }
        self.next_in_queue(done_tx).await;
    }

    async fn checkpoint_incoming(&mut self, inc: Option<Incoming>) {
        let shape = self.row_shape();
        self.on_incoming(inc).await;
        if self.row_shape() != shape {
            self.keep_row().await;
        }
    }

    pub(super) fn same_session_reply_starts(&self, inc: &Incoming) -> bool {
        let Incoming::Update(Update { session, event: Event::Task(task), .. }) = inc else { return false };
        matches!(task.change, TaskChange::Started { kind: TaskKind::Turn, .. })
            && session.as_deref().is_some_and(|sid| !sid.is_empty() && Some(sid) == self.session_id.as_deref())
            && self.conn.as_ref().is_some_and(|conn| {
                !conn.independent_turns.contains(&(session.clone(), task.id.clone()))
                    && !matches!(&conn.unprepared_reopen, Some(super::UnpreparedReopen::Close(sid)) if Some(sid) == session.as_ref())
            })
    }

    pub(super) fn queued_user_send(&self) -> bool {
        self.hub
            .store
            .queued_messages(&self.cfg.id)
            .inspect_err(|error| tracing::warn!(error = format!("{error:#}"), "couldn't read queued messages"))
            .is_ok_and(|entries| entries.iter().any(|entry| entry.data["removed"] != true))
    }

    /// The kept agent becomes the bot's, its session loaded as the last host left it, with what it runs in the
    /// background. Its process was set up by the last host: a new one, set up by this one, takes the next turn, unless
    /// that would end work it still runs in the background.
    fn restore_conn(&mut self, mut conn: Conn, kept: &Kept) {
        // Its idle stop goes on from the last turn's end: a host restart doesn't give an idle agent a new wait.
        let last_turn = last_turn_at(self.conversation(&kept.session).last_turn, now_ms(), Instant::now());
        conn.loaded.insert(kept.session.clone(), last_turn);
        conn.started = last_turn;
        if let Some(renamed) = &kept.renamed {
            conn.renamed.insert(kept.session.clone(), renamed.clone());
        }
        hold_session_options(&mut conn, kept, self.cfg.mode.as_deref());
        // Its login profile isn't removed under it while it runs, as when this host starts one.
        conn.on_profile = kept.profile.as_deref().map(crate::agent::login_profiles::Running::on);
        conn.took_over(kept.under.clone());
        conn.independent_turns.clone_from(&kept.independent_turns);
        let independent_reply = !conn.independent_turns.is_empty();
        let due_report_awaits_replay = kept.pending_report.as_ref().is_some_and(|report| report.due <= Instant::now())
            && conn.acp.replaying(&conn.rx);
        self.hub.dev_servers.agent_started(&self.cfg, &conn.acp, &kept.command);
        self.conn = Some(conn);
        // The last host left its actor row in the database until this one writes over it or forgets it.
        self.row = Some(String::new());
        self.restart_when_free = true;
        self.hub.set_runtime(&self.cfg.id, |r| {
            r.background.clone_from(&kept.background);
            r.pending_report.clone_from(&kept.pending_report);
            r.independent_reply = independent_reply;
        });
        if independent_reply || kept.pending_report.is_some() {
            crate::analytics::capture(
                &self.hub,
                crate::analytics::Event::ThreadBackgroundStateRestored,
                json!({"due_report_awaits_replay": due_report_awaits_replay}).as_object().cloned().unwrap_or_default(),
            );
        }
    }

    /// The turn as the last host left it, for what the agent says next to land on it.
    fn restore_turn(&mut self, lane: &Lane, kept: &Kept, (prompt, turn): (i64, i64), marked: &Inflight) {
        self.turn_carried = marked.hold;
        self.own_row = marked.own_row;
        if self.active_group.is_none() {
            self.begin_task_source();
        }
        if let Some(chain) = marked.follow_up {
            // Still the follow-up's turn, as `resume_interrupted` keeps it.
            self.host_turn = Some(HostTurn::FollowUp);
            self.hub.routines.resume_follow_up(&self.cfg.id, chain);
        }
        self.lane = lane.clone();
        self.turn = Some(turn);
        self.turn_session = Some(kept.session.clone());
        self.reset_turn_state();
        self.turn_turbo = self.conn.as_ref().is_some_and(|c| c.turbo);
        self.hidden_turn();
        self.relay_restored(lane, self.kept_turn());
        self.tools.clone_from(&kept.tools);
        self.plan_entry.clone_from(&kept.plan_entry);
        self.sent.clone_from(&kept.sent);
        self.last_text.clone_from(&kept.last_text);
        self.turn_notes.clone_from(&kept.turn_notes);
        self.agent_text.clone_from(&kept.agent_text);
        self.pending_limit_notice.clone_from(&kept.pending_limit_notice);
        self.last_chunk_unrecognized_limit = kept.last_chunk_unrecognized_limit;
        self.turn_text.clone_from(&kept.turn_text);
        self.turn_entries.clone_from(&kept.turn_entries);
        self.turn_all_entries.clone_from(&kept.turn_all_entries);
        self.turn_call.clone_from(&kept.turn_call);
        if let Some(open) = kept.seg.clone() {
            self.seg = Seg::Open {
                kind: open.kind,
                entry_id: open.entry,
                buf: open.text,
                flushed: Instant::now(),
                // Restored text may be ahead of the entry if the previous host crashed before flushing it.
                dirty: true,
            };
        }
        self.prompt_id = Some(prompt);
        let hops = self.active_group.as_ref().map_or(0, |turn| turn.asked.hops);
        self.hub.team.start_turn(&self.cfg.id, hops);
        if self.active_group.is_some() {
            self.hub.work.answering(&self.cfg.id, hops);
        }
        // What its memory folders change from here is this turn's, as `start_turn` marks it.
        let asked = kept.message.clone().filter(|_| !self.cfg.is_thread());
        crate::chat::memory::turns::begin_turn(&self.cfg, &kept.session, asked);
        let (session, message, started) = (kept.session.clone(), kept.message.clone(), marked.started);
        self.hub.set_runtime(&self.id(), |r| {
            r.status = BotStatus::Working;
            r.activity = "Working…".into();
            r.started_at = Some(started);
            r.lane = Some(lane.clone());
            r.message = message;
            r.session = Some(session);
        });
    }

    /// As the host stops: leaves the agent running in its shim for the next host to take over, mid-turn or idle
    /// (with what it runs in the background), when nothing tying it to this process is lost. Whether it did; if not,
    /// the agent is stopped as before, and why is logged and reported (`turn_kept` `failed`).
    pub(super) async fn leave_running(&mut self) -> bool {
        if let Some(KeptLive { handoff, .. }) = self.kept_live.take() {
            handoff.report(&self.hub, false);
        }
        if self.turn.is_some() && (self.stop_requested || self.cancel_deadline.is_some()) {
            // What the user stopped (or a rewind did) ends with this host, whether its agent runs in a shim or not:
            // the next one doesn't resume it.
            self.set_inflight(false);
        }
        let Some(conn) = &self.conn else { return false };
        if !self.hub.is_stopping() {
            return false;
        }
        // Without shims on this host every agent stops with it, as it always did: nothing to report per bot.
        if conn.acp.socket().is_none() && shim::shim().is_none() {
            return false;
        }
        let idle = self.turn.is_none();
        let left = match self.tie(conn) {
            Err(why) => Err(why),
            Ok(()) if idle => self.leave_idle().await,
            Ok(()) => self.leave_turn().await,
        };
        let Err(why) = left else { return true };
        // A thread whose task still works loses it with the agent (`work::pick_up` fails it as cut off).
        let task = self.task_works();
        tracing::info!(bot = %self.cfg.id, why = why.name(), idle, task, "the agent stops with the host");
        self.report_kept(Keeping::Stopped { why, idle, task });
        false
    }

    /// What ties the agent to this process, mid-turn or idle: what of its state the next host would lose. While one
    /// does, it has no actor row, and a clean stop stops it.
    fn tie(&self, conn: &Conn) -> Result<(), Unkept> {
        let tie = if conn.acp.socket().is_none() {
            // It should run under a shim but doesn't (`shim::started`): it ends with this host.
            return Err(Unkept::Unshimmed);
        } else if conn.acp.holds() {
            // A cloud computer's keeper grants end with this process.
            Some(Tie::Grants)
        } else if self.cfg.plan || conn.has_lock_snapshot() {
            // What its sandbox can't block (Linux) is put back by this process.
            Some(Tie::Sandbox)
        } else if conn.proxy.is_some() {
            // Its connections out go through this process.
            Some(Tie::Network)
        } else if self.turn.is_some() {
            self.turn_tie()
        } else {
            self.idle_tie(conn).or_else(|| self.idle_session(conn).is_none().then_some(Tie::NoSession))
        };
        tie.map_or(Ok(()), |tie| Err(Unkept::Tied(tie)))
    }

    /// What ties the running turn to this process, if anything.
    fn turn_tie(&self) -> Option<Tie> {
        if !self.resumes() && self.local_delivery().is_none() {
            Some(Tie::NotResumable)
        } else if self.stop_requested || self.cancel_deadline.is_some() {
            // The user stopped it (or a rewind did): the next host would let it go on.
            Some(Tie::Cancel)
        } else if self.compacting.is_some() {
            Some(Tie::Compaction)
        } else if self.agent_turn.is_some() {
            Some(Tie::AgentTurn)
        } else if self.held_done.is_some() || !self.steers_in_flight.is_empty() {
            Some(Tie::Steer)
        } else if self.restart_after_turn {
            // A switch waiting for the turn to end leaves this process no longer the bot's.
            Some(Tie::Restart)
        } else if self.prompt_id.is_none() || self.turn_session.is_none() {
            // Its prompt hasn't gone out yet.
            Some(Tie::Opening)
        } else {
            None
        }
    }

    /// Leaves the running turn, when the next host would resume it anyway.
    async fn leave_turn(&mut self) -> Result<(), Unkept> {
        if self.active_group.is_none() {
            Inflight::load(&self.hub.store, &self.cfg.id).ok_or(Unkept::NoMark)?;
        }
        // What it said that this host already took in is in the chat before the next host adds to it.
        self.flush(true);
        self.leave().await
    }

    /// What ties an agent no turn runs on to this process ([`Self::leave_idle`]), if anything.
    fn idle_tie(&self, conn: &Conn) -> Option<Tie> {
        idle_tie(&IdleWaits {
            request: self.active_group.is_some() || self.active_workflow.is_some(),
            ceiling: self.hub.ceilings.holds(&self.cfg.id),
            compaction: self.compacting.is_some(),
            agent_turn: self.agent_turn.is_some(),
            steer: self.held_done.is_some() || !self.steers_in_flight.is_empty(),
            cancel: self.cancel_deadline.is_some(),
            restart: self.restart_after_turn || self.restart_before_turn || conn.spent,
            opening: conn.opening,
        })
    }

    /// The bot's own session, when the agent has it open: the one an idle agent is left in.
    fn idle_session(&self, conn: &Conn) -> Option<String> {
        self.session_id.clone().filter(|sid| conn.loaded.contains_key(sid))
    }

    /// Leaves an agent no turn runs on, in the bot's own session, unless something waits on this process: a card, a
    /// request, a switch it starts again for. A thread's only while its task still works, whether on what it runs in
    /// the background (a server among it too, unlike at a turn's end: the restart is the host's, not the end of the
    /// work) or on the report it hasn't begun yet: the next host takes up the thread through it (`work::pick_up`).
    /// After a crash such a thread's row is let go at the next start instead, unclaimed (`Adoptions`).
    async fn leave_idle(&mut self) -> Result<(), Unkept> {
        if self.cfg.is_thread() && !self.task_works() {
            return Err(Unkept::Tied(Tie::NoTask));
        }
        self.leave().await
    }

    /// Detaches from the agent and records it for the next host, with the last line it handled.
    async fn leave(&mut self) -> Result<(), Unkept> {
        let conn = self.conn.as_mut().expect("leave_running checked the agent is connected");
        let prompt = self.turn.and(self.prompt_id);
        // A prompt answered already ends the turn here: the answer isn't kept for the next host.
        let Some((socket, ack)) = conn.acp.detach(&mut conn.rx, prompt).await else {
            return Err(Unkept::Tied(Tie::Detach));
        };
        let conn = self.conn.as_ref().expect("still connected");
        let kept =
            Kept { running: false, ..self.kept(conn, socket, ack).expect("leave_running checked its turn or session") };
        let idle = kept.turn.is_none();
        if let Err(error) = shim::save(&self.hub.store, &self.cfg.id, &kept) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record a kept agent");
            self.conn = None;
            shim::stop(&self.hub, &kept).await;
            return Err(Unkept::NotSaved);
        }
        self.conn = None;
        tracing::info!(bot = %self.cfg.id, idle, "left the agent running for the next host");
        self.report_kept(Keeping::Left { idle });
        Ok(())
    }

    /// The actor row as things stand: the agent on `socket`, every line up to `ack` handled. None while its turn's
    /// prompt hasn't gone out, or an idle agent doesn't hold the bot's session.
    fn kept(&self, conn: &Conn, socket: PathBuf, ack: u64) -> Option<Kept> {
        let (prompt, turn, session, seg) = match self.turn {
            Some(turn) => {
                let seg = match &self.seg {
                    Seg::Open { kind, entry_id, buf, .. } => {
                        Some(OpenSeg { kind: *kind, entry: entry_id.clone(), text: buf.clone() })
                    }
                    Seg::None => None,
                };
                (Some(self.prompt_id?), Some(turn), self.turn_session.clone()?, seg)
            }
            None => (None, None, self.idle_session(conn)?, None),
        };
        let runtime = self.hub.runtime(&self.cfg.id);
        Some(Kept {
            side: if self.active_group.is_some() { Some(self.side_turn()?) } else { None },
            socket,
            ack,
            running: true,
            prompt,
            turn,
            backend: self.cfg.backend.clone(),
            profile: conn.on_profile.as_ref().map(|running| running.id().to_owned()),
            command: conn.command.clone(),
            under: conn.under.clone(),
            init: conn.init.clone(),
            tools: self.tools.clone(),
            plan_entry: self.plan_entry.clone(),
            sent: self.sent.clone(),
            last_text: self.last_text.clone(),
            turn_notes: self.turn_notes.clone(),
            agent_text: self.agent_text.clone(),
            pending_limit_notice: self.pending_limit_notice.clone(),
            last_chunk_unrecognized_limit: self.last_chunk_unrecognized_limit,
            seg,
            message: runtime.message,
            turn_text: self.turn_text.clone(),
            turn_entries: self.turn_entries.clone(),
            turn_all_entries: self.turn_all_entries.clone(),
            turn_call: self.turn_call.clone(),
            renamed: conn.renamed.get(&session).cloned(),
            background: runtime.background,
            independent_turns: conn.independent_turns.clone(),
            pending_report: runtime.pending_report,
            modes: conn.modes.get(&session).cloned(),
            mode_set: conn.mode_set.contains(&session),
            bot_mode: self.cfg.mode.clone(),
            fast_option: conn.fast_options.get(&session).cloned(),
            model: conn.current_model.get(&session).cloned(),
            cards: self.agents_cards(),
            session,
        })
    }

    /// Writes (or forgets) the actor row synchronously, returning the last line number it recorded so [`Self::keep_row`]
    /// can acknowledge it to the shim. `None` when nothing should be acknowledged yet.
    pub(super) fn sync_row(&mut self) -> Option<u64> {
        let hold = self.turn.and(self.prompt_id);
        let (handled, socket, tied) = {
            let Some(conn) = &self.conn else {
                self.forget_row();
                return None;
            };
            let Some(handled) = conn.acp.handled(&conn.rx, hold) else {
                self.forget_row();
                return None;
            };
            let socket = conn.acp.socket().expect("a link that counts lines has a shim").to_owned();
            (handled, socket, self.row_tied(conn))
        };
        if tied {
            self.forget_row();
            return Some(handled);
        }
        // Any buffered text this row records and acknowledges must be in its chat entry too.
        self.flush(true);
        let kept = self.conn.as_ref().and_then(|conn| self.kept(conn, socket, handled));
        match kept {
            Some(kept) => {
                let row = serde_json::to_string(&kept).expect("the actor row is plain JSON");
                if self.row.as_deref() != Some(row.as_str()) {
                    if let Err(error) = shim::save(&self.hub.store, &self.cfg.id, &kept) {
                        tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't keep the actor row");
                        return None;
                    }
                    self.row = Some(row);
                }
            }
            None => self.forget_row(),
        }
        Some(handled)
    }

    /// Keeps the actor row as things stand, so the next host takes the agent over however this one ends (decision 1
    /// of docs/plans/host-handoff-state.md): written when it changed, then the shim is told the lines it records were
    /// handled, never before. While something ties the agent to this host there is none. At the flush points, before
    /// and after a prompt or before a steer goes out, as a turn ends, and as a line or command changes its shape
    /// ([`Self::row_shape`]).
    pub(super) async fn keep_row(&mut self) {
        let Some(handled) = self.sync_row() else { return };
        if let Some(conn) = &self.conn {
            conn.acp.ack(handled).await;
        }
    }

    /// Deletes the actor row this host wrote: the agent is gone, or tied to this host.
    pub(super) fn forget_row(&mut self) {
        if self.row.take().is_some() {
            shim::forget(&self.hub.store, &self.cfg.id);
        }
    }

    fn row_tied(&self, conn: &Conn) -> bool {
        // Crash take-over cannot restore the guard on a session whose reopen hasn't been cleaned up.
        conn.unprepared_reopen.is_some() || self.tie(conn).is_err()
    }

    /// What a line can change that makes an entry or a card, or ties the agent to this host: the row is written as
    /// it changes ([`Self::keep_row`]), so a line the shim replays after a crash finds what it made.
    pub(super) fn row_shape(&self) -> RowShape {
        let seg = match &self.seg {
            Seg::Open { entry_id, .. } => Some(entry_id.clone()),
            Seg::None => None,
        };
        let tied = self.conn.as_ref().is_some_and(|conn| self.row_tied(conn));
        let cards = self.perms.len() + self.asked.len();
        (tied, self.tools.len(), seg, self.plan_entry.clone(), cards, self.sent.len(), self.last_text.clone())
    }

    /// The cards waiting on the agent's own requests: its permission requests and its questions.
    fn agents_cards(&self) -> Vec<String> {
        self.perms.keys().chain(self.asked.keys()).chain(self.unbound_kept()).cloned().collect()
    }

    /// Whether this is a thread whose task still works.
    pub(super) fn task_works(&self) -> bool {
        self.cfg.is_thread() && work::works_on(&self.hub.store, &self.cfg)
    }

    fn report_kept(&self, keeping: Keeping) {
        shim::report_turn(&self.hub, keeping, Some(&self.cfg.backend), self.side_turn().as_ref());
    }
}

/// What [`Actor::row_shape`] compares: whether the agent is tied, its tool entries, open segment, plan, cards, sent
/// messages and last text.
pub(super) type RowShape = (bool, usize, Option<String>, Option<String>, usize, usize, Option<String>);

/// What waits on this process for an agent no turn runs on ([`idle_tie`]).
#[derive(Default)]
struct IdleWaits {
    /// A group turn or a workflow step it answers.
    request: bool,
    /// A network rule's ceiling over the work it goes on with: memory only, so the next host would answer its requests
    /// under the bot's own mode.
    ceiling: bool,
    compaction: bool,
    agent_turn: bool,
    steer: bool,
    cancel: bool,
    restart: bool,
    opening: bool,
}

/// What of `w` ties the agent to this process, if anything; the first that does.
fn idle_tie(w: &IdleWaits) -> Option<Tie> {
    [
        (w.request, Tie::Request),
        (w.ceiling, Tie::Ceiling),
        (w.compaction, Tie::Compaction),
        (w.agent_turn, Tie::AgentTurn),
        (w.steer, Tie::Steer),
        (w.cancel, Tie::Cancel),
        (w.restart, Tie::Restart),
        (w.opening, Tie::Opening),
    ]
    .into_iter()
    .find_map(|(holds, tie)| holds.then_some(tie))
}

/// The kept session's modes, Fast mode option and model, as the last host held them: the agent doesn't list them again.
/// The bot's mode counts as set on it only while it is still `mode`, the one the bot works in now.
fn hold_session_options(conn: &mut Conn, kept: &Kept, mode: Option<&str>) {
    let sid = &kept.session;
    if let Some(modes) = &kept.modes {
        conn.modes.insert(sid.clone(), modes.clone());
    }
    if kept.mode_set && kept.bot_mode.as_deref() == mode {
        conn.mode_set.insert(sid.clone());
    }
    if let Some(option) = &kept.fast_option {
        conn.fast_options.insert(sid.clone(), option.clone());
    }
    if let Some(model) = &kept.model {
        conn.current_model.insert(sid.clone(), model.clone());
    }
}

/// Attaches to `kept`'s agent for `bot`, waiting on `prompt`'s answer.
async fn attach(kept: &Kept, prompt: Option<i64>, bot: &str) -> Result<Attached, Unkept> {
    Acp::attach_with_replay(&kept.socket, kept.ack, prompt).await.map_err(|error| {
        tracing::warn!(bot, error = format!("{error:#}"), "couldn't reach a kept agent");
        Unkept::ShimGone
    })
}

/// When a turn that ended at `last_turn_ms` (wall clock; 0: none recorded) ended, on this process's clock: `now` at
/// the latest.
fn last_turn_at(last_turn_ms: i64, now_ms: i64, now: Instant) -> Instant {
    if last_turn_ms == 0 {
        return now;
    }
    let ago = Duration::from_millis(u64::try_from(now_ms - last_turn_ms).unwrap_or(0));
    now.checked_sub(ago).unwrap_or(now)
}

/// The turn ends with the agent's answer to its prompt.
fn await_answer(answer: Option<Answer>, done_tx: &mpsc::UnboundedSender<Done>) {
    let done_tx = done_tx.clone();
    match answer {
        Some(answer) => {
            tokio::spawn(async move {
                let _ = done_tx.send(answer.response().await.and_then(codync_agent::acp::codebuddy::prompt_result));
            });
        }
        // The last host read the agent's answer, which ended the turn, but stopped before it ended it here
        // (`detach` leaves no turn whose answer arrived unhandled).
        None => {
            let _ = done_tx.send(Ok(json!({"stopReason": "end_turn"})));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    #[cfg(unix)]
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    #[cfg(unix)]
    use tokio::net::{UnixListener, UnixStream};

    #[cfg(unix)]
    fn kept_record(fields: Value) -> Kept {
        let Value::Object(mut fields) = fields else { panic!("expected record fields") };
        let mut record = json!({
            "turn_notes": [], "agent_text": "", "turn_entries": [], "turn_all_entries": [],
            "background": [], "independent_turns": [], "running": false, "mode_set": false, "cards": [],
            "last_chunk_unrecognized_limit": false,
        });
        record.as_object_mut().unwrap().append(&mut fields);
        serde_json::from_value(record).unwrap()
    }

    #[cfg(unix)]
    async fn write_frame(socket: &mut UnixStream, frame: &Value) {
        socket.write_all(format!("{frame}\n").as_bytes()).await.unwrap();
    }

    #[cfg(unix)]
    fn session_update(seq: u64, session: &str, update: &Value) -> Value {
        let line = json!({"jsonrpc": "2.0", "method": "session/update",
            "params": {"sessionId": session, "update": update}});
        json!({"t": "line", "seq": seq, "line": line.to_string()})
    }

    #[cfg(unix)]
    fn task_update(seq: u64, session: &str, id: &str, event: &str, field: &str, value: &str) -> Value {
        let mut update = json!({"sessionUpdate": event, "asyncTaskId": id});
        update[field] = value.into();
        session_update(seq, session, &update)
    }

    #[cfg(unix)]
    const FIRST_REPLY: &str = "Recovered task result";
    #[cfg(unix)]
    const SECOND_REPLY: &str = "Recovered follow-up result";
    #[cfg(unix)]
    const DEPENDENT: &str = "Read the dependent brief";

    #[cfg(unix)]
    enum Waiting {
        None,
        User,
        Dependent,
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_exited_legacy_shim_replays_its_reply_before_a_queued_send() {
        Box::pin(final_replies_before_send(true, Waiting::User, &[FIRST_REPLY])).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_explicit_replay_prefix_applies_its_reply_before_a_queued_send() {
        Box::pin(final_replies_before_send(false, Waiting::User, &[FIRST_REPLY])).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn two_automatic_replies_in_one_prefix_are_saved_separately_before_a_queued_send() {
        Box::pin(final_replies_before_send(false, Waiting::User, &[FIRST_REPLY, SECOND_REPLY])).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_exited_legacy_shim_saves_both_complete_replies_before_a_queued_send() {
        Box::pin(final_replies_before_send(true, Waiting::User, &[FIRST_REPLY, SECOND_REPLY])).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_exited_legacy_shim_replays_the_tasks_result_without_a_pending_report() {
        Box::pin(final_replies_before_send(true, Waiting::None, &[FIRST_REPLY])).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_dependent_task_gets_its_own_result_after_two_recovered_replies() {
        Box::pin(final_replies_before_send(false, Waiting::Dependent, &[FIRST_REPLY, SECOND_REPLY])).await;
    }

    #[cfg(unix)]
    fn reply_frames(seq: u64, id: &str, text: &str) -> [Value; 3] {
        use super::super::test_support::SID;
        [
            task_update(seq, SID, id, "async_task_spawned", "taskType", "turn"),
            session_update(
                seq + 1,
                SID,
                &json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}),
            ),
            task_update(seq + 2, SID, id, "async_task_state_update", "state", "completed"),
        ]
    }

    #[cfg(unix)]
    async fn final_replies_before_send(legacy: bool, waiting: Waiting, replies: &[&str]) {
        use super::super::test_support::{SID, hold_task_reports, turbo_cfg, turbo_test_actor};
        use crate::chat::calls::context::tests::{bot, hub};
        use crate::chat::{messages, work};
        use codync_network::Access;

        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("ca-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
        let hub = hub();
        let cfg = turbo_cfg("thread", &dir, Some("owner"), false);
        let owner = bot("owner", "Owner", &dir.to_string_lossy());
        hub.store.save_bot(&owner).unwrap();
        hub.store.save_bot(&cfg).unwrap();
        hub.set_runtime("owner", |r| r.status = BotStatus::Working);
        work::put_working_for_test(&hub.store, "owner", &cfg.id);
        let talk = hold_task_reports(&hub, &cfg);
        let mut fixture = turbo_test_actor(hub.clone(), cfg.clone(), &dir, Access::Allow, None).await;
        let actor = &mut fixture.actor;
        let mut requests = hub.attach_bot_with_turn_for_test(&cfg.id, actor.thread_turn.clone());
        let queued = matches!(waiting, Waiting::User);
        let message = queued.then(|| messages::post(&hub, &cfg, json!({"text": "next question"})).unwrap());
        if matches!(waiting, Waiting::Dependent) {
            let mut tasks = thread_tasks(&hub);
            tasks.push(json!({"id": "i2", "title": "Follow-up", "brief": DEPENDENT, "status": "waiting",
                "after": "i1", "order": 2, "createdAt": 1}));
            hub.store.kv_set_json("work.owner", &tasks).unwrap();
            work::dispatch(&hub, "owner");
            assert_eq!(thread_tasks(&hub)[1]["status"], "waiting");
            assert!(requests.try_recv().is_err(), "the dependency really holds the brief");
        } else if !queued {
            messages::save(&hub, &owner, json!({"text": "unrelated queued message"})).unwrap();
        }
        actor.session_id = Some(SID.into());
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        actor.done_tx = Some(done_tx.clone());

        let socket = dir.join("a.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let kept = kept_record(json!({
            "socket": socket, "ack": 3, "session": SID, "backend": actor.cfg.backend,
            "command": "fixture", "tools": {}, "sent": [],
            "init": {"agentCapabilities": {"loadSession": true},
                "_meta": {"jetbrains": {"air": {"capabilities": ["asyncTasks"]}}}},
        }));
        let replay: Vec<_> = (4..)
            .step_by(3)
            .zip(replies)
            .flat_map(|(seq, text)| reply_frames(seq, &format!("reply-{seq}"), text))
            .collect();
        let shim = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let attach = BufReader::new(&mut stream).lines().next_line().await.unwrap().unwrap();
            assert_eq!(serde_json::from_str::<Value>(&attach).unwrap()["ack"], 3);
            write_frame(
                &mut stream,
                &json!({"t": "hello", "version": 1, "pid": 0, "next_id": 1,
                "pending": [], "complete": true, "replay_boundary": !legacy}),
            )
            .await;
            for frame in replay {
                write_frame(&mut stream, &frame).await;
            }
            if !legacy {
                write_frame(&mut stream, &json!({"t": "replay_end"})).await;
            }
            write_frame(&mut stream, &json!({"t": "closed"})).await;
            stream.shutdown().await.unwrap();
        });

        actor.take_idle(&kept).await;
        let last_reply = assert_final_replies(&hub, replies);
        assert!(done_rx.try_recv().is_err(), "the replay completions were already committed");
        let (expected, prompt) = match waiting {
            Waiting::User => ("done", Some(("next question", message.unwrap().id))),
            Waiting::None => (FIRST_REPLY, None),
            Waiting::Dependent => {
                assert_task_reports(&hub, &talk, &[("i1", FIRST_REPLY)]);
                let tasks = thread_tasks(&hub);
                assert_eq!(tasks[0]["result"], FIRST_REPLY);
                assert_eq!(tasks[1]["status"], "working", "the dependent must not settle on replay");
                assert_eq!(tasks[1]["thread"], "thread");
                let over = requests.try_recv().unwrap();
                assert!(matches!(over, super::super::Cmd::TaskOver));
                assert!(actor.on_cmd(over, &done_tx).await);
                let send = requests.try_recv().unwrap();
                let super::super::Cmd::Send { entry_id, .. } = &send else { panic!("expected the dependent brief") };
                assert!(hub.store.entry(entry_id).unwrap().turn > last_reply.turn, "the brief was saved after replay");
                let entry_id = entry_id.clone();
                assert!(requests.try_recv().is_err(), "the dependent was handed on only once");
                Box::pin(run_prompt(actor, send, &entry_id, DEPENDENT, &fixture.log, &done_tx, &mut done_rx)).await;
                assert_eq!(thread_tasks(&hub)[1]["result"], "done");
                assert_task_reports(&hub, &talk, &[("i1", FIRST_REPLY), ("i2", "done")]);
                (FIRST_REPLY, None)
            }
        };
        if let Some((prompt, entry_id)) = prompt {
            assert!(work::thread_works(&hub.store, "owner", "thread"));
            Box::pin(run_prompt(
                actor,
                requests.try_recv().unwrap(),
                &entry_id,
                prompt,
                &fixture.log,
                &done_tx,
                &mut done_rx,
            ))
            .await;
        }
        let task = &thread_tasks(&hub)[0];
        assert_eq!(task["status"], "done", "{task}");
        assert_eq!(task["result"], expected, "{task}");
        let events = hub.analytics.take_events();
        assert_idle_adoption(&events, queued, true, false);
        let finished_before_adoption = events
            .iter()
            .take_while(|event| event["event"] != "turn_kept")
            .filter(|event| event["event"] == "work_finished")
            .count();
        assert_eq!(finished_before_adoption, usize::from(!queued));
        assert_eq!(
            events.iter().filter(|event| event["event"] == "work_finished").count(),
            if matches!(waiting, Waiting::Dependent) { 2 } else { 1 },
        );

        shim.await.unwrap();
        actor.kill_agent().await;
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    fn thread_tasks(hub: &Hub) -> Vec<Value> {
        serde_json::from_str(&hub.store.kv_get("work.owner").unwrap()).unwrap()
    }

    #[cfg(unix)]
    fn assert_task_reports(hub: &Hub, talk: &str, expected: &[(&str, &str)]) {
        let reports = hub.groups.reports_for_test(talk, "owner");
        let actual: Vec<_> = reports
            .iter()
            .map(|report| (report.task.as_str(), report.outcome.as_deref().expect("a completed task's report")))
            .collect();
        assert_eq!(actual.as_slice(), expected, "each completed task reports exactly once");
    }

    #[cfg(unix)]
    fn assert_final_replies(hub: &Hub, replies: &[&str]) -> crate::store::Entry {
        let history = hub.store.history("thread", i64::MAX, 20).unwrap();
        let finals: Vec<_> = history.iter().filter(|e| e.kind == "agent" && e.data["final"] == true).collect();
        assert_eq!(finals.iter().map(|e| e.data["text"].as_str().unwrap()).collect::<Vec<_>>(), replies);
        assert!(finals.windows(2).all(|pair| pair[0].turn < pair[1].turn));
        (*finals.last().unwrap()).clone()
    }

    #[cfg(unix)]
    async fn run_prompt(
        actor: &mut Actor,
        send: super::super::Cmd,
        entry_id: &str,
        prompt: &str,
        log: &std::path::Path,
        done_tx: &mpsc::UnboundedSender<Done>,
        done_rx: &mut mpsc::UnboundedReceiver<Done>,
    ) {
        assert_eq!(actor.hub.store.entry(entry_id).unwrap().data["status"], "queued");
        assert!(!log.exists(), "no prompt went out before replay ended");
        assert!(actor.on_cmd(send, done_tx).await);
        assert_eq!(actor.hub.store.entry(entry_id).unwrap().data["status"], "sent");
        let done = tokio::time::timeout(Duration::from_secs(5), done_rx.recv()).await.unwrap().unwrap();
        actor.turn_ended(done, done_tx).await;
        let calls = std::fs::read_to_string(log).unwrap();
        let mut prompts = calls.lines().filter(|line| line.contains("session/prompt"));
        assert!(prompts.next().unwrap().contains(prompt));
        assert!(prompts.next().is_none(), "the prompt went out once");
    }

    #[cfg(unix)]
    fn assert_idle_adoption(events: &[Value], recovered: bool, deferred: bool, buffered: bool) {
        let mut kept = events.iter().filter(|event| event["event"] == "turn_kept");
        let mut expected = json!({"outcome": "adopted", "idle": true, "crash": false, "backend": "antigravity"});
        if recovered {
            expected["reply_finished_before_queued_send"] = true.into();
        }
        if deferred {
            expected["task_dispatch_deferred_by_replay"] = true.into();
        }
        if buffered {
            expected["buffered_live_reply_preserved"] = true.into();
        }
        crate::analytics::assert_event_properties(kept.next().unwrap(), &expected);
        assert!(kept.next().is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_buffered_live_start_after_replay_keeps_the_agent_and_the_queued_message() {
        use super::super::test_support::{SID, turbo_cfg, turbo_test_actor};
        use crate::chat::calls::context::tests::{bot, hub};
        use crate::chat::messages;
        use codync_network::Access;

        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("ca-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
        let hub = hub();
        let cfg = turbo_cfg("thread", &dir, Some("owner"), false);
        hub.store.save_bot(&bot("owner", "Owner", &dir.to_string_lossy())).unwrap();
        hub.store.save_bot(&cfg).unwrap();
        work::put_working_for_test(&hub.store, "owner", &cfg.id);
        let mut requests = hub.attach_bot_for_test(&cfg.id);
        let message = messages::post(&hub, &cfg, json!({"text": "next question"})).unwrap();
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, Access::Allow, None).await;
        let actor = &mut fixture.actor;
        actor.session_id = Some(SID.into());
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        actor.done_tx = Some(done_tx.clone());

        let socket = dir.join("a.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let kept = kept_record(json!({
            "socket": socket, "ack": 3, "session": SID, "backend": actor.cfg.backend, "command": "fixture",
            "init": {"agentCapabilities": {"loadSession": true}}, "tools": {}, "sent": [],
        }));
        let (finish_live, finished) = tokio::sync::oneshot::channel();
        let [started, mut chunk, mut ended] = reply_frames(7, "live", "Live automatic reply");
        chunk["seq"] = 9.into();
        ended["seq"] = 10.into();
        let shim = tokio::spawn(buffered_live_shim(
            listener,
            reply_frames(4, "replayed", FIRST_REPLY),
            [vec![started]],
            Some(finished),
            false,
        ));
        let Attached { acp, inbox, .. } = attach(&kept, None, "thread").await.unwrap();
        // Its RPC answer is behind the live start on the same socket, so the frame is already in the inbox.
        tokio::time::timeout(Duration::from_secs(5), acp.request("test/barrier", json!({}))).await.unwrap().unwrap();
        assert!(acp.replaying(&inbox));
        assert_eq!(inbox.len(), 4);
        actor.restore_conn(Conn::new(acp.clone(), inbox, kept.init.clone(), &kept.command), &kept);

        tokio::time::timeout(Duration::from_secs(5), Box::pin(actor.apply_kept_replay(&kept)))
            .await
            .expect("adoption must not wait for the live turn to finish");
        let events = hub.analytics.take_events();
        let props = &events.iter().find(|event| event["event"] == "turn_kept").unwrap()["properties"];
        assert_eq!(props["reply_finished_before_queued_send"], true);
        assert_eq!(props["buffered_live_reply_preserved"], true);
        assert_final_replies(&hub, &[FIRST_REPLY]);
        assert!(actor.agent_turn.is_some(), "the live start ran as a normal turn, not as replay");
        assert!(Arc::ptr_eq(&actor.conn.as_ref().unwrap().acp, &acp), "the shim link stayed in use");
        assert!(done_rx.try_recv().is_err(), "the live turn isn't yet complete");

        assert!(actor.on_cmd(requests.try_recv().unwrap(), &done_tx).await);
        assert_eq!(hub.store.entry(&message.id).unwrap().data["status"], "queued");
        assert!(!fixture.log.exists(), "the queued message did not start a replacement agent");
        finish_live.send([chunk, ended]).unwrap();
        for _ in 0..2 {
            let inc = tokio::time::timeout(Duration::from_secs(5), actor.conn.as_mut().unwrap().rx.recv())
                .await
                .unwrap()
                .unwrap();
            actor.on_incoming(Some(inc)).await;
        }
        let done = tokio::time::timeout(Duration::from_secs(5), done_rx.recv()).await.unwrap().unwrap();
        actor.turn_ended(done, &done_tx).await;
        assert_final_replies(&hub, &[FIRST_REPLY, "Live automatic reply"]);
        assert_eq!(hub.store.entry(&message.id).unwrap().data["status"], "sent");
        let done = tokio::time::timeout(Duration::from_secs(5), done_rx.recv()).await.unwrap().unwrap();
        actor.turn_ended(done, &done_tx).await;
        assert_eq!(thread_tasks(&hub)[0]["result"], "done");
        tokio::time::timeout(Duration::from_secs(5), shim).await.unwrap().unwrap();
        actor.kill_agent().await;
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn two_buffered_live_replies_finish_in_order_before_a_queued_send() {
        Box::pin(two_buffered_live_replies(Waiting::User, false)).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_live_reply_arriving_while_saving_another_is_kept() {
        Box::pin(two_buffered_live_replies(Waiting::User, true)).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stop_can_run_before_a_kept_live_backlog_is_consumed() {
        Box::pin(kept_live_backlog(BacklogEnd::Stop)).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn unread_kept_live_replies_finish_separately_after_adoption() {
        Box::pin(kept_live_backlog(BacklogEnd::Drain)).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_reply_arriving_on_the_last_live_frame_waits_ahead_of_the_queue() {
        Box::pin(kept_live_backlog(BacklogEnd::LateReply)).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn queued_prompt_waits_for_reply_start_beyond_the_late_budget() {
        Box::pin(reply_starts_beyond_late_budget(Waiting::User)).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn dependent_task_waits_for_reply_start_beyond_the_late_budget() {
        Box::pin(reply_starts_beyond_late_budget(Waiting::Dependent)).await;
    }

    #[cfg(unix)]
    async fn reply_starts_beyond_late_budget(waiting: Waiting) {
        use super::super::test_support::{SID, hold_task_reports, turbo_cfg, turbo_test_actor};
        use crate::chat::calls::context::tests::{bot, hub};
        use crate::chat::messages;
        use codync_network::Access;

        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("ca-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
        let hub = hub();
        let cfg = turbo_cfg("thread", &dir, Some("owner"), false);
        hub.store.save_bot(&bot("owner", "Owner", &dir.to_string_lossy())).unwrap();
        hub.store.save_bot(&cfg).unwrap();
        work::put_working_for_test(&hub.store, "owner", &cfg.id);
        let talk = hold_task_reports(&hub, &cfg);
        let mut fixture = turbo_test_actor(hub.clone(), cfg.clone(), &dir, Access::Allow, None).await;
        let actor = &mut fixture.actor;
        let mut requests = hub.attach_bot_with_turn_for_test(&cfg.id, actor.thread_turn.clone());
        let message = matches!(waiting, Waiting::User)
            .then(|| messages::post(&hub, &cfg, json!({"text": "next question"})).unwrap());
        if matches!(waiting, Waiting::Dependent) {
            let mut tasks = thread_tasks(&hub);
            tasks.push(json!({"id": "i2", "title": "Follow-up", "brief": DEPENDENT, "status": "waiting",
                "after": "i1", "order": 2, "createdAt": 1}));
            hub.store.kv_set_json("work.owner", &tasks).unwrap();
        }
        actor.session_id = Some(SID.into());
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        actor.done_tx = Some(done_tx.clone());

        let socket = dir.join("a.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let kept = kept_record(json!({
            "socket": socket, "ack": 3, "session": SID, "backend": actor.cfg.backend, "command": "fixture",
            "init": {"agentCapabilities": {"loadSession": true},
                "_meta": {"jetbrains": {"air": {"capabilities": ["asyncTasks"]}}}}, "tools": {}, "sent": [],
        }));
        let progress = |seq| task_update(seq, SID, "job", "async_task_progress", "description", "Still working");
        let cap = u64::try_from(LIVE_HANDOFF_BATCH).unwrap();
        let mut initial = reply_frames(4, "first", FIRST_REPLY).to_vec();
        initial.extend((7..=4 + cap).map(progress));
        let late_at = 6 + cap; // The first RPC barrier occupies the preceding sequence number.
        let mut late = reply_frames(late_at, "second", SECOND_REPLY).to_vec();
        late.extend((late_at + 3..late_at + cap).map(progress));
        let third = "Last buffered automatic reply";
        late.extend(reply_frames(late_at + cap, "third", third));
        let shim = tokio::spawn(buffered_live_shim(listener, [], [initial, late], None, false));
        let Attached { acp, inbox, .. } = attach(&kept, None, "thread").await.unwrap();
        live_barrier(&acp).await;
        actor.restore_conn(Conn::new(acp.clone(), inbox, kept.init.clone(), &kept.command), &kept);
        actor.apply_kept_replay(&kept).await;
        assert_final_replies(&hub, &[FIRST_REPLY]);
        assert_eq!(actor.conn.as_ref().unwrap().rx.len(), 1, "one frame remains in the initial snapshot");
        if message.is_some() {
            assert!(actor.on_cmd(requests.try_recv().unwrap(), &done_tx).await);
        } else {
            assert_task_reports(&hub, &talk, &[("i1", FIRST_REPLY)]);
            work::dispatch(&hub, "owner");
            assert_eq!(thread_tasks(&hub)[1]["status"], "waiting");
        }

        live_barrier(&acp).await;
        for _ in 0..=LIVE_HANDOFF_BATCH {
            let inc = actor.conn.as_mut().unwrap().rx.try_recv().unwrap();
            actor.receive_live(Some(inc), &done_tx).await;
        }
        if let Some(message) = &message {
            assert_eq!(hub.store.entry(&message.id).unwrap().data["status"], "queued", "the reply start is next");
            assert!(!fixture.log.exists());
        } else {
            assert_eq!(thread_tasks(&hub)[1]["status"], "waiting", "the reply start is next");
        }
        assert_final_replies(&hub, &[FIRST_REPLY, SECOND_REPLY]);
        assert!(work::replay_holds_dispatch(&hub, "thread"));
        assert!(Arc::ptr_eq(&actor.conn.as_ref().unwrap().acp, &acp));
        assert_eq!(actor.conn.as_ref().unwrap().rx.len(), 3);

        let start = actor.conn.as_mut().unwrap().rx.try_recv().unwrap();
        actor.receive_live(Some(start), &done_tx).await;
        assert!(actor.kept_live.is_none(), "the handoff ends at the last start, not its completion");
        assert!(actor.agent_turn.is_some());
        assert!(!work::replay_holds_dispatch(&hub, "thread"));
        if let Some(message) = &message {
            assert_eq!(hub.store.entry(&message.id).unwrap().data["status"], "queued");
            assert!(!fixture.log.exists(), "the active own turn now holds the queued prompt");
        } else {
            assert_eq!(thread_tasks(&hub)[1]["status"], "waiting", "the active own turn now holds the thread");
        }
        drain_live_inbox(actor, &done_tx).await;
        let old_link_done = done_rx.try_recv().unwrap();
        assert_eq!(old_link_done.as_ref().unwrap()["stopReason"], "end_turn");
        assert!(Arc::ptr_eq(&actor.conn.as_ref().unwrap().acp, &acp));
        assert!(!fixture.log.exists(), "the old link has finished but no prompt went out");
        actor.turn_ended(old_link_done, &done_tx).await;
        let last_reply = assert_final_replies(&hub, &[FIRST_REPLY, SECOND_REPLY, third]);
        if let Some(message) = message {
            let sent = hub.store.entry(&message.id).unwrap();
            assert_eq!(sent.data["status"], "sent");
            assert!(sent.rev > last_reply.rev, "the old link's reply was saved before sending the queued message");
            let done = tokio::time::timeout(Duration::from_secs(5), done_rx.recv()).await.unwrap().unwrap();
            actor.turn_ended(done, &done_tx).await;
            let history = hub.store.history("thread", i64::MAX, 20).unwrap();
            let after_send: Vec<_> = history.iter().filter(|e| e.rev > sent.rev && e.data["final"] == true).collect();
            assert_eq!(after_send.len(), 1);
            assert_eq!(after_send[0].data["text"], "done");
            let calls = std::fs::read_to_string(&fixture.log).unwrap();
            assert_eq!(calls.lines().filter(|line| line.contains("session/prompt")).count(), 1);
            assert!(calls.contains("next question"));
            assert_eq!(thread_tasks(&hub)[0]["result"], "done");
            assert_task_reports(&hub, &talk, &[("i1", "done")]);
        } else {
            assert_eq!(thread_tasks(&hub)[0]["result"], FIRST_REPLY);
            assert_eq!(thread_tasks(&hub)[1]["status"], "working");
            let over = requests.try_recv().unwrap();
            assert!(matches!(over, super::super::Cmd::TaskOver));
            assert!(actor.on_cmd(over, &done_tx).await);
            let send = requests.try_recv().unwrap();
            let super::super::Cmd::Send { entry_id, .. } = &send else { panic!("expected the dependent brief") };
            assert!(hub.store.entry(entry_id).unwrap().rev > last_reply.rev, "the brief was saved after the old reply");
            let entry_id = entry_id.clone();
            assert!(requests.try_recv().is_err());
            Box::pin(run_prompt(actor, send, &entry_id, DEPENDENT, &fixture.log, &done_tx, &mut done_rx)).await;
            assert_eq!(thread_tasks(&hub)[1]["result"], "done");
            assert_task_reports(&hub, &talk, &[("i1", FIRST_REPLY), ("i2", "done")]);
        }
        let events = hub.analytics.take_events();
        assert_idle_adoption(&events, false, true, true);
        actor.kill_agent().await;
        tokio::time::timeout(Duration::from_secs(5), shim).await.unwrap().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn closing_a_kept_link_reports_the_handoff_once() {
        Box::pin(kept_live_backlog(BacklogEnd::Close)).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_replacement_links_reply_does_not_count_as_kept() {
        Box::pin(kept_live_backlog(BacklogEnd::Replace)).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_steady_live_backlog_releases_dispatch_before_the_inbox_empties() {
        Box::pin(kept_live_backlog(BacklogEnd::Busy)).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn shutdown_reports_adoption_without_resuming_deferred_dispatch() {
        Box::pin(kept_live_backlog(BacklogEnd::Shutdown)).await;
    }

    #[cfg(unix)]
    enum BacklogEnd {
        Stop,
        Close,
        Replace,
        Drain,
        LateReply,
        Busy,
        Shutdown,
    }

    #[cfg(unix)]
    async fn kept_live_backlog(end: BacklogEnd) {
        use super::super::test_support::{SID, turbo_cfg, turbo_test_actor};
        use crate::chat::calls::context::tests::{bot, hub};
        use crate::chat::messages;
        use codync_network::Access;

        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("ca-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
        let hub = hub();
        let cfg = turbo_cfg("thread", &dir, Some("owner"), false);
        let owner = crate::store::BotConfig { max_threads: Some(1), ..bot("owner", "Owner", &dir.to_string_lossy()) };
        hub.store.save_bot(&owner).unwrap();
        hub.store.save_bot(&cfg).unwrap();
        work::put_working_for_test(&hub.store, "owner", &cfg.id);
        let mut requests = hub.attach_bot_for_test(&cfg.id);
        let late = matches!(end, BacklogEnd::LateReply);
        let busy = matches!(end, BacklogEnd::Busy);
        let shutting_down = matches!(end, BacklogEnd::Shutdown);
        if busy || shutting_down {
            let mut tasks = thread_tasks(&hub);
            tasks.push(json!({"id": "i2", "title": "Follow-up", "brief": DEPENDENT, "status": "waiting",
                "after": "i1", "order": 2, "createdAt": 1}));
            hub.store.kv_set_json("work.owner", &tasks).unwrap();
        }
        let message = late.then(|| messages::post(&hub, &cfg, json!({"text": "next question"})).unwrap());
        let crossed = matches!(end, BacklogEnd::Stop)
            .then(|| messages::save(&hub, &cfg, json!({"text": "saved before Stop"})).unwrap());
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, Access::Allow, None).await;
        let actor = &mut fixture.actor;
        actor.session_id = Some(SID.into());
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        actor.done_tx = Some(done_tx.clone());

        let socket = dir.join("a.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let mut kept = kept_record(json!({
            "socket": socket, "ack": 3, "session": SID, "backend": actor.cfg.backend, "command": "fixture",
            "init": {"agentCapabilities": {"loadSession": true},
                "_meta": {"jetbrains": {"air": {"capabilities": ["asyncTasks"]}}}}, "tools": {}, "sent": [],
        }));
        let mut frames = Vec::new();
        if !late {
            frames.extend(reply_frames(4, "first", FIRST_REPLY));
        }
        if shutting_down {
            frames.extend(reply_frames(7, "second", SECOND_REPLY));
        }
        let commands_at = 4 + u64::try_from(frames.len()).unwrap();
        let commands = if busy { 129 } else { 65 };
        for seq in commands_at..commands_at + commands {
            frames.push(session_update(
                seq,
                SID,
                &json!({"sessionUpdate": "available_commands_update", "availableCommands": []}),
            ));
        }
        if late {
            kept.init.as_object_mut().unwrap().remove("_meta");
            frames.extend(reply_frames(69, "first", FIRST_REPLY));
        } else if !matches!(end, BacklogEnd::Close | BacklogEnd::Busy | BacklogEnd::Shutdown) {
            frames.extend(reply_frames(72, "second", SECOND_REPLY));
        }
        let mut batches = vec![frames];
        if busy {
            batches.push(ordinary_live_batch(commands_at + commands + 1));
        } else if late {
            // Keep the delayed updates on the numbered link, after the first barrier's response at 72.
            batches.push(reply_frames(73, "second", SECOND_REPLY).to_vec());
        }
        let shim = tokio::spawn(buffered_live_shim(listener, [], batches, None, false));
        let Attached { acp, inbox, .. } = attach(&kept, None, "thread").await.unwrap();
        live_barrier(&acp).await;
        actor.restore_conn(Conn::new(acp.clone(), inbox, kept.init.clone(), &kept.command), &kept);

        Box::pin(actor.apply_kept_replay(&kept)).await;
        let conn = actor.conn.as_ref().expect("the unread backlog must keep its connection");
        assert!(Arc::ptr_eq(&conn.acp, &acp) && !conn.rx.is_empty());
        assert!(work::replay_holds_dispatch(&hub, "thread"), "dispatch is still held after the first batch");
        if busy || shutting_down {
            work::dispatch(&hub, "owner");
            assert_eq!(thread_tasks(&hub)[1]["status"], "waiting", "the pass is deferred behind the handoff");
        } else {
            assert!(work::defer_replay_dispatch(&hub, "thread"));
        }

        if let Some(message) = message {
            assert!(actor.on_cmd(requests.try_recv().unwrap(), &done_tx).await);
            while actor.conn.as_ref().unwrap().rx.len() > 1 {
                let inc = actor.conn.as_mut().unwrap().rx.try_recv().unwrap();
                actor.receive_live(Some(inc), &done_tx).await;
            }
            Box::pin(deliver_while_saving(actor, &done_tx, &acp)).await;
            assert_final_replies(&hub, &[FIRST_REPLY]);
            assert_eq!(hub.store.entry(&message.id).unwrap().data["status"], "queued");
            assert!(work::replay_holds_dispatch(&hub, "thread"));
            assert!(Arc::ptr_eq(&actor.conn.as_ref().unwrap().acp, &acp));
            assert_eq!(actor.conn.as_ref().unwrap().rx.len(), 3, "the actor can run other duties before reading more");
            drain_live_inbox(actor, &done_tx).await;
            assert_final_replies(&hub, &[FIRST_REPLY, SECOND_REPLY]);
            assert_eq!(hub.store.entry(&message.id).unwrap().data["status"], "sent", "the drain releases the queue");
            let done = tokio::time::timeout(Duration::from_secs(5), done_rx.recv()).await.unwrap().unwrap();
            actor.turn_ended(done, &done_tx).await;
            assert_eq!(thread_tasks(&hub)[0]["result"], "done");
        } else {
            let replies: &[_] = if shutting_down { &[FIRST_REPLY, SECOND_REPLY] } else { &[FIRST_REPLY] };
            assert_final_replies(&hub, replies);
            match end {
                BacklogEnd::Stop => {
                    let crossed = crossed.expect("a saved message that hasn't reached the actor");
                    assert!(work::thread_works(&hub.store, "owner", "thread"));
                    hub.stop_bot(&actor.cfg.id).unwrap();
                    let stop = requests.try_recv().unwrap();
                    assert!(matches!(stop, super::super::Cmd::Stop { .. }));
                    assert!(actor.on_cmd(stop, &done_tx).await);
                    assert!(actor.conn.is_none());
                    assert!(actor.discard_kept_live_on_old_link());
                    assert_eq!(thread_tasks(&hub)[0]["status"], "stopped");
                    let send = super::super::Cmd::Send {
                        lane: Lane::main(&actor.cfg.id),
                        entry_id: crossed.id.clone(),
                        text: "saved before Stop".into(),
                    };
                    assert!(actor.on_cmd(send, &done_tx).await);
                    assert_eq!(hub.store.entry(&crossed.id).unwrap().data["status"], "cancelled");
                    assert!(actor.conn.is_none(), "the crossed send did not start a replacement agent");
                    assert_final_replies(&hub, &[FIRST_REPLY]);
                }
                BacklogEnd::Close => {
                    acp.kill().await;
                    drain_live_inbox(actor, &done_tx).await;
                    assert!(actor.conn.is_none());
                    assert_final_replies(&hub, &[FIRST_REPLY]);
                }
                BacklogEnd::Replace => {
                    actor.kill_agent().await;
                    actor.cfg.backend = "claude".into();
                    let (replacement, rx) = Acp::spawn("cat", &actor.cfg.cwd, &[]).expect("start a different link");
                    actor.conn = Some(Conn::new(replacement, rx, kept.init.clone(), "cat"));
                    let [started, ..] = reply_frames(80, "unrelated", "Not an adopted reply");
                    actor.receive_live(Some(incoming_update(&started)), &done_tx).await;
                    assert!(actor.agent_turn.is_some(), "the replacement's reply starts normally");
                }
                BacklogEnd::Drain => {
                    drain_live_inbox(actor, &done_tx).await;
                    assert_final_replies(&hub, &[FIRST_REPLY, SECOND_REPLY]);
                }
                BacklogEnd::Busy => {
                    Box::pin(leave_ordinary_updates_unread(actor, &done_tx, &acp)).await;
                    assert_eq!(thread_tasks(&hub)[1]["status"], "working", "dispatch resumed despite unread updates");
                    assert!(Arc::ptr_eq(&actor.conn.as_ref().unwrap().acp, &acp));
                    assert!(!actor.is_agent_command("/still-live"));
                    drain_live_inbox(actor, &done_tx).await;
                    assert!(actor.is_agent_command("/still-live"), "unread updates still have normal delivery");
                }
                BacklogEnd::Shutdown => {
                    hub.shutdown().await;
                    assert!(!actor.leave_running().await);
                    assert_eq!(thread_tasks(&hub)[1]["status"], "waiting", "shutdown didn't dispatch the follow-up");
                }
                BacklogEnd::LateReply => unreachable!("this case has a queued message"),
            }
        }
        assert!(!work::replay_holds_dispatch(&hub, "thread"));
        actor.kill_agent().await;
        tokio::time::timeout(Duration::from_secs(5), shim).await.unwrap().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        let mut events = hub.analytics.take_events();
        if shutting_down {
            events.retain(|event| event["event"] != "turn_kept" || event["properties"]["outcome"] == "adopted");
        }
        assert_idle_adoption(
            &events,
            false,
            !shutting_down,
            matches!(end, BacklogEnd::Drain | BacklogEnd::LateReply | BacklogEnd::Shutdown),
        );
    }

    #[cfg(unix)]
    fn ordinary_live_batch(seq: u64) -> Vec<Value> {
        use super::super::test_support::SID;

        let mut batch: Vec<_> = (seq..seq + LIVE_HANDOFF_BATCH as u64)
            .map(|seq| task_update(seq, SID, "job", "async_task_progress", "description", "Still working"))
            .collect();
        batch.push(session_update(
            seq + LIVE_HANDOFF_BATCH as u64,
            SID,
            &json!({"sessionUpdate": "available_commands_update",
                "availableCommands": [{"name": "still-live", "description": "delivered after handoff"}]}),
        ));
        batch
    }

    #[cfg(unix)]
    async fn leave_ordinary_updates_unread(actor: &mut Actor, done_tx: &mpsc::UnboundedSender<Done>, acp: &Acp) {
        let buffered = actor.conn.as_ref().unwrap().rx.len();
        assert!(buffered > LIVE_HANDOFF_BATCH, "the initial snapshot spans more than one batch");
        live_barrier(acp).await;
        let limit = buffered + LIVE_HANDOFF_BATCH;
        for i in 1..=limit {
            let inc = actor.conn.as_mut().unwrap().rx.try_recv().unwrap();
            actor.receive_live(Some(inc), done_tx).await;
            if i < limit {
                assert!(work::replay_holds_dispatch(&actor.hub, &actor.cfg.id));
            }
        }
        assert!(!work::replay_holds_dispatch(&actor.hub, &actor.cfg.id), "non-reply updates kept renewing the hold");
        assert_eq!(actor.conn.as_ref().unwrap().rx.len(), 1, "the inbox never emptied");
    }

    #[cfg(unix)]
    async fn drain_live_inbox(actor: &mut Actor, done_tx: &mpsc::UnboundedSender<Done>) {
        while let Some(inc) = actor.conn.as_mut().and_then(|conn| conn.rx.try_recv().ok()) {
            actor.receive_live(Some(inc), done_tx).await;
        }
    }

    #[cfg(unix)]
    fn incoming_update(frame: &Value) -> Incoming {
        let line: Value = serde_json::from_str(frame["line"].as_str().unwrap()).unwrap();
        Incoming::Update(Update::parse(&line["params"]))
    }

    #[cfg(unix)]
    async fn deliver_while_saving(actor: &mut Actor, done_tx: &mpsc::UnboundedSender<Done>, acp: &Acp) {
        use std::future::{Future, poll_fn};
        use std::task::Poll;

        let inc = actor.conn.as_mut().unwrap().rx.try_recv().unwrap();
        let mut last = Box::pin(actor.receive_live(Some(inc), done_tx));
        poll_fn(|cx| {
            assert!(last.as_mut().poll(cx).is_pending(), "the last frame is saving the reply");
            Poll::Ready(())
        })
        .await;
        live_barrier(acp).await;
        tokio::time::timeout(Duration::from_secs(5), last).await.unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_background_job_ending_after_buffered_live_replies_still_requests_its_report() {
        Box::pin(two_buffered_live_replies(Waiting::None, false)).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_buffered_reply_after_replay_supersedes_fallback() {
        Box::pin(replayed_failure(false, Some("owner"))).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_buffered_own_reply_in_the_bots_chat_is_separate_from_a_failed_reply() {
        Box::pin(replayed_failure(false, None)).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_forced_stop_finishes_the_failed_reply_held_behind_live_updates() {
        Box::pin(replayed_failure(true, Some("owner"))).await;
    }

    #[cfg(unix)]
    async fn replayed_failure(stop: bool, owner: Option<&str>) {
        use super::super::test_support::{SID, turbo_cfg, turbo_test_actor};
        use crate::chat::calls::context::tests::{bot, hub};
        use crate::store::Fallback;
        use codync_network::Access;

        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("ca-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
        let hub = hub();
        let mut cfg = turbo_cfg("thread", &dir, owner, false);
        cfg.fallbacks.push(Fallback {
            backend: "codex".into(),
            command: Some(format!("python3 -X utf8 -u '{}'", dir.join("turbo_acp.py").display())),
            ..Fallback::default()
        });
        if let Some(owner) = owner {
            hub.store.save_bot(&bot(owner, "Owner", &dir.to_string_lossy())).unwrap();
            work::put_working_for_test(&hub.store, owner, &cfg.id);
        }
        hub.store.save_bot(&cfg).unwrap();
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, Access::Allow, None).await;
        let actor = &mut fixture.actor;
        actor.session_id = Some(SID.into());
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        actor.done_tx = Some(done_tx.clone());

        let socket = dir.join("a.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let kept = kept_record(json!({
            "socket": socket, "ack": 3, "session": SID, "backend": actor.cfg.backend, "command": "fixture",
            "init": {"agentCapabilities": {"loadSession": true},
                "_meta": {"jetbrains": {"air": {"capabilities": ["asyncTasks"]}}}}, "tools": {}, "sent": [],
        }));
        let replay = [
            task_update(4, SID, "failed", "async_task_spawned", "taskType", "turn"),
            session_update(
                5,
                SID,
                &json!({"sessionUpdate": "async_task_state_update", "asyncTaskId": "failed", "state": "failed",
                    "error": {"code": -32603, "message": "You've hit your weekly limit", "data": {"errorKind": "rate_limit"}}}),
            ),
        ];
        let live = if stop { ordinary_live_batch(6) } else { Vec::from(reply_frames(6, "successor", SECOND_REPLY)) };
        let buffered = replay.len() + live.len();
        let shim = tokio::spawn(buffered_live_shim(listener, replay, [live], None, stop));
        let Attached { acp, inbox, .. } = attach(&kept, None, "thread").await.unwrap();
        live_barrier(&acp).await;
        assert_eq!(inbox.len(), buffered, "the live updates are already buffered beyond ReplayEnd");
        actor.restore_conn(Conn::new(acp, inbox, kept.init.clone(), &kept.command), &kept);
        tokio::time::timeout(Duration::from_secs(5), actor.apply_kept_replay(&kept)).await.unwrap();

        if stop {
            assert!(actor.kept_live.as_ref().unwrap().handoff.turns.failure.is_some());
            let seen = hub.store.last_seq(&actor.cfg.id);
            assert!(actor.on_cmd(super::super::Cmd::Stop { seen }, &done_tx).await);
            assert!(actor.cancel_deadline.take().is_some());
            actor.kill_agent().await;
            assert!(actor.discard_kept_live_on_old_link());
            assert!(!work::replay_holds_dispatch(&hub, "thread"));
            assert_eq!(thread_tasks(&hub)[0]["status"], "stopped");
            assert!(actor.turn.is_none(), "the next message can start");
            assert!(done_rx.try_recv().is_err(), "the stopped turn ended once");
        } else {
            assert_final_replies(&hub, &[SECOND_REPLY]);
            if owner.is_none() {
                assert_eq!(hub.runtime(&actor.cfg.id).status, BotStatus::Idle, "the successor ended successfully");
            }
            actor.kill_agent().await;
        }
        let fell_back = hub.analytics.take_events().iter().any(|event| event["event"] == "agent_fell_back");
        tokio::time::timeout(Duration::from_secs(5), shim).await.unwrap().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert!(!fell_back, "neither a user stop nor a successor needs a retry");
    }

    #[cfg(unix)]
    async fn two_buffered_live_replies(waiting: Waiting, late: bool) {
        use super::super::test_support::{SID, turbo_cfg, turbo_test_actor};
        use crate::chat::calls::context::tests::{bot, hub};
        use crate::chat::messages;
        use codync_network::Access;
        use std::future::{Future, poll_fn};
        use std::task::Poll;

        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("ca-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
        let hub = hub();
        let cfg = turbo_cfg("thread", &dir, Some("owner"), false);
        hub.store.save_bot(&bot("owner", "Owner", &dir.to_string_lossy())).unwrap();
        hub.store.save_bot(&cfg).unwrap();
        work::put_working_for_test(&hub.store, "owner", &cfg.id);
        let mut requests = hub.attach_bot_for_test(&cfg.id);
        let message = matches!(waiting, Waiting::User)
            .then(|| messages::post(&hub, &cfg, json!({"text": "next question"})).unwrap());
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, Access::Allow, None).await;
        let actor = &mut fixture.actor;
        actor.session_id = Some(SID.into());
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        actor.done_tx = Some(done_tx.clone());

        let socket = dir.join("a.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let mut kept = kept_record(json!({
            "socket": socket, "ack": 3, "session": SID, "backend": actor.cfg.backend, "command": "fixture",
            "init": {"agentCapabilities": {"loadSession": true},
                "_meta": {"jetbrains": {"air": {"capabilities": ["asyncTasks"]}}}}, "tools": {}, "sent": [],
        }));
        if late {
            kept.init.as_object_mut().unwrap().remove("_meta");
        }
        let mut buffered = Vec::new();
        if message.is_none() {
            buffered.push(task_update(4, SID, "job", "async_task_spawned", "taskType", "workflow"));
        }
        buffered.extend(reply_frames(5, "first", "First live reply"));
        let second = reply_frames(if late { 9 } else { 8 }, "second", "Second live reply");
        if !late {
            buffered.extend(second.iter().cloned());
        }
        if message.is_none() {
            buffered.push(task_update(11, SID, "job", "async_task_state_update", "state", "stopped"));
        }
        let buffered_len = buffered.len();
        let mut batches = vec![buffered];
        if late {
            batches.push(second.to_vec());
        }
        let shim = tokio::spawn(buffered_live_shim(listener, [], batches, None, false));
        let Attached { acp, inbox, .. } = attach(&kept, None, "thread").await.unwrap();
        live_barrier(&acp).await;
        assert!(!acp.replaying(&inbox), "the live input follows ReplayEnd");
        assert_eq!(inbox.len(), buffered_len);
        actor.restore_conn(Conn::new(acp.clone(), inbox, kept.init.clone(), &kept.command), &kept);

        let mut adoption = Box::pin(actor.apply_kept_replay(&kept));
        if late {
            poll_fn(|cx| {
                assert!(adoption.as_mut().poll(cx).is_pending(), "the first reply is checking for detached work");
                Poll::Ready(())
            })
            .await;
            assert_eq!(hub.runtime("thread").status, BotStatus::Working);
            live_barrier(&acp).await;
        }
        tokio::time::timeout(Duration::from_secs(5), adoption).await.unwrap();
        assert_final_replies(&hub, &["First live reply", "Second live reply"]);
        assert!(actor.turn.is_none());
        assert!(done_rx.try_recv().is_err(), "no reply was left to finish a second time");
        let events = hub.analytics.take_events();
        assert_eq!(events.iter().filter(|event| event["event"] == "turn_finished").count(), 2);
        let props = &events.iter().find(|event| event["event"] == "turn_kept").unwrap()["properties"];
        assert!(props["reply_finished_before_queued_send"].is_null(), "the replies were live, not replayed");
        assert_eq!(props["buffered_live_reply_preserved"] == true, message.is_some());

        if let Some(message) = message {
            assert!(actor.conn.is_none(), "the spent session released only after both replies finished");
            Box::pin(run_prompt(
                actor,
                requests.try_recv().unwrap(),
                &message.id,
                "next question",
                &fixture.log,
                &done_tx,
                &mut done_rx,
            ))
            .await;
            assert_eq!(thread_tasks(&hub)[0]["result"], "done", "the queued prompt reported for the task");
        } else {
            assert!(actor.conn.is_some(), "the background job's report still needs the kept session");
            assert_eq!(hub.runtime("thread").background.len(), 0);
            assert_eq!(hub.runtime("thread").pending_report.unwrap().why, work::SettleWhy::BackgroundStopped);
            assert!(requests.try_recv().is_err(), "no prompt was requested inside the handoff");
            actor.tend_own_turn().await;
            assert!(matches!(requests.try_recv(), Ok(super::super::Cmd::Send { .. })));
            actor.tend_own_turn().await;
            assert!(requests.try_recv().is_err(), "the report was requested once");
        }
        actor.kill_agent().await;
        tokio::time::timeout(Duration::from_secs(5), shim).await.unwrap().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    async fn live_barrier(acp: &Acp) {
        tokio::time::timeout(Duration::from_secs(5), acp.request("test/barrier", json!({}))).await.unwrap().unwrap();
    }

    #[cfg(unix)]
    async fn next_app_frame(reader: &mut BufReader<UnixStream>) -> Value {
        let mut line = String::new();
        loop {
            assert_ne!(reader.read_line(&mut line).await.unwrap(), 0, "the host sent another frame");
            let frame: Value = serde_json::from_str(&line).unwrap();
            if frame["t"] != "ack" {
                return frame;
            }
            line.clear();
        }
    }

    #[cfg(unix)]
    async fn buffered_live_shim(
        listener: UnixListener,
        replay: impl IntoIterator<Item = Value>,
        batches: impl IntoIterator<Item = Vec<Value>>,
        later: Option<tokio::sync::oneshot::Receiver<[Value; 2]>>,
        expect_cancel: bool,
    ) {
        let process =
            tokio::process::Command::new("cat").stdin(std::process::Stdio::piped()).kill_on_drop(true).spawn().unwrap();
        let (stream, _) = listener.accept().await.unwrap();
        let mut reader = BufReader::new(stream);
        assert_eq!(next_app_frame(&mut reader).await["t"], "attach");
        write_frame(
            reader.get_mut(),
            &json!({"t": "hello", "version": 1, "pid": process.id().unwrap(), "next_id": 1,
                "pending": [], "complete": true, "replay_boundary": true}),
        )
        .await;
        for frame in replay {
            write_frame(reader.get_mut(), &frame).await;
        }
        write_frame(reader.get_mut(), &json!({"t": "replay_end"})).await;
        for batch in batches {
            let request = next_app_frame(&mut reader).await;
            let request: Value = serde_json::from_str(request["line"].as_str().unwrap()).unwrap();
            assert_eq!(request["method"], "test/barrier");
            let last = batch.last().unwrap()["seq"].as_u64().unwrap();
            for frame in batch {
                write_frame(reader.get_mut(), &frame).await;
            }
            let answer = json!({"jsonrpc": "2.0", "id": request["id"], "result": {}});
            write_frame(reader.get_mut(), &json!({"t": "line", "seq": last + 1, "line": answer.to_string()})).await;
        }
        if let Some(later) = later {
            for frame in later.await.unwrap() {
                write_frame(reader.get_mut(), &frame).await;
            }
        }
        if expect_cancel {
            let frame = next_app_frame(&mut reader).await;
            let cancel: Value = serde_json::from_str(frame["line"].as_str().unwrap()).unwrap();
            assert_eq!(cancel["method"], "session/cancel");
        }
        assert_eq!(next_app_frame(&mut reader).await["t"], "kill", "it retires only after the live turn");
        write_frame(reader.get_mut(), &json!({"t": "closed"})).await;
        drop(process);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_replayed_own_reply_supersedes_an_overdue_report() {
        Box::pin(replay_before_report(super::super::test_support::SID, false)).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_replayed_independent_reply_defers_an_overdue_report() {
        Box::pin(replay_before_report("sibling-session", false)).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_legacy_shim_replays_before_the_pending_report_without_replacing_the_agent() {
        Box::pin(replay_before_report("sibling-session", true)).await;
    }

    #[cfg(unix)]
    async fn replay_before_report(reply_session: &'static str, legacy: bool) {
        use super::super::test_support::{SID, turbo_cfg, turbo_test_actor};
        use crate::chat::calls::context::tests::{bot, hub};
        use crate::chat::messages;
        use crate::chat::work::{self, SettleWhy};
        use codync_network::Access;

        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("ca-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
        let hub = hub();
        let cfg = turbo_cfg("thread", &dir, Some("owner"), false);
        hub.store.save_bot(&bot("owner", "Owner", &dir.to_string_lossy())).unwrap();
        hub.store.save_bot(&cfg).unwrap();
        hub.set_runtime("owner", |r| r.status = BotStatus::Working);
        work::put_working_for_test(&hub.store, "owner", &cfg.id);
        let mut requests = hub.attach_bot_for_test(&cfg.id);
        let report = work::pending_report(&hub, &cfg, SettleWhy::BackgroundEnded, Instant::now(), false);
        assert!(report.is_some());
        let independent = reply_session != SID;
        if !independent {
            messages::save(&hub, &cfg, json!({"text": "waiting for an unfinished reply"})).unwrap();
        }
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, Access::Allow, None).await;
        let actor = &mut fixture.actor;
        actor.session_id = Some(SID.into());

        let socket = dir.join("a.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let kept = kept_record(json!({
            "socket": socket, "ack": 3, "session": SID, "backend": actor.cfg.backend,
            "command": "fixture", "init": {}, "tools": {}, "sent": [], "pending_report": report,
        }));
        let shim = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let attach = BufReader::new(&mut stream).lines().next_line().await.unwrap().unwrap();
            assert_eq!(serde_json::from_str::<Value>(&attach).unwrap()["ack"], 3);
            let mut hello =
                json!({"t": "hello", "version": 1, "pid": 0, "next_id": 1, "pending": [], "complete": true});
            if !legacy {
                hello["replay_boundary"] = true.into();
            }
            let began = task_update(4, reply_session, "reply", "async_task_spawned", "taskType", "turn");
            write_frame(&mut stream, &hello).await;
            write_frame(&mut stream, &began).await;
            if legacy {
                let attach = BufReader::new(&mut stream).lines().next_line().await.unwrap().unwrap();
                assert_eq!(serde_json::from_str::<Value>(&attach).unwrap()["ack"], 3);
                write_frame(&mut stream, &hello).await;
                write_frame(&mut stream, &began).await;
            } else {
                write_frame(&mut stream, &json!({"t": "replay_end"})).await;
            }
            stream
        });

        actor.take_idle(&kept).await;
        let mut shim = shim.await.unwrap();
        assert!(actor.conn.is_some(), "the kept agent was adopted");
        actor.tend_own_turn().await;
        assert!(requests.try_recv().is_err(), "the scheduler must see the replayed reply");
        assert_idle_adoption(&hub.analytics.take_events(), false, false, false);
        assert_eq!(hub.runtime("thread").pending_report.is_some(), independent);
        assert_eq!(hub.runtime("thread").independent_reply, independent);
        assert_eq!(actor.agent_turn.is_some(), !independent);

        if independent {
            write_frame(
                &mut shim,
                &task_update(5, reply_session, "reply", "async_task_state_update", "state", "completed"),
            )
            .await;
            let ended = tokio::time::timeout(Duration::from_secs(5), actor.conn.as_mut().unwrap().rx.recv())
                .await
                .unwrap()
                .unwrap();
            actor.on_incoming(Some(ended)).await;
            actor.tend_own_turn().await;
            assert!(matches!(requests.try_recv(), Ok(super::super::Cmd::Send { .. })));
            actor.tend_own_turn().await;
            assert!(requests.try_recv().is_err(), "the report was requested once");
        }

        drop(shim);
        drop(actor.conn.take());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_adopted_agent_only_ends_a_legacy_job_without_a_competing_id() {
        use super::super::test_support::{SID, turbo_cfg, turbo_test_actor};
        use crate::chat::calls::context::tests::hub;
        use codync_network::Access;

        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-adopt-jobs-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("adopt-jobs", &dir, Some("owner"), false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(false)).await;
        let actor = &mut fixture.actor;
        let saved = json!({
            "socket": "/tmp/shim.sock",
            "ack": 3,
            "session": SID,
            "backend": actor.cfg.backend,
            "command": actor.conn.as_ref().unwrap().command,
            "init": {},
            "tools": {},
            "sent": [],
            "background": [
                {"id": "build", "kind": "shell", "name": "legacy", "startedAt": 1},
                {"id": "build", "kind": "shell", "name": "main", "startedAt": 2, "origin": {"session": SID}},
                {"id": "build", "kind": "shell", "name": "sibling", "startedAt": 3, "origin": {"session": "sibling-session"}},
                {"id": "detached", "kind": "other", "name": "detached", "startedAt": 4},
                {"id": "unscoped", "kind": "shell", "name": "unscoped", "startedAt": 5},
            ],
        });
        let kept = kept_record(saved.clone());
        let serialized = serde_json::to_value(&kept).unwrap();
        assert_eq!(serialized["background"], saved["background"], "keep each scope and the old record shape");
        let kept = serde_json::from_value(serialized).unwrap();
        let conn = actor.conn.take().unwrap();
        actor.restore_conn(conn, &kept);

        let end = |session, id| {
            Some(Incoming::Update(Update::parse(&json!({
                "sessionId": session,
                "update": {"sessionUpdate": "async_task_state_update", "asyncTaskId": id, "state": "completed"},
            }))))
        };
        let names = |actor: &Actor| {
            actor.hub.runtime(&actor.cfg.id).background.into_iter().map(|job| job.task.name).collect::<Vec<_>>()
        };
        actor.on_incoming(end(None, "unscoped")).await;
        actor.on_incoming(end(Some("old-session"), "build")).await;
        actor.on_incoming(end(Some("old-session"), "unrelated")).await;
        assert_eq!(names(actor), ["legacy", "main", "sibling", "detached"]);
        actor.on_incoming(end(Some("sibling-session"), "build")).await;
        assert_eq!(names(actor), ["legacy", "main", "detached"]);
        actor.on_incoming(end(Some(SID), "build")).await;
        assert_eq!(names(actor), ["legacy", "detached"]);
        let saved = serde_json::to_value(actor.hub.runtime(&actor.cfg.id).background).unwrap();
        actor.hub.set_runtime(&actor.cfg.id, |r| r.background = serde_json::from_value(saved).unwrap());
        actor.on_incoming(end(Some(SID), "build")).await;
        actor.on_incoming(end(Some("sibling-session"), "build")).await;
        assert_eq!(names(actor), ["legacy", "detached"], "repeated ends stay scoped after adoption");
        actor
            .on_incoming(Some(Incoming::Update(Update::parse(&json!({
                "sessionId": "old-session",
                "update": {"sessionUpdate": "async_task_progress", "asyncTaskId": "build", "description": "running"},
            })))))
            .await;
        assert_eq!(actor.hub.runtime(&actor.cfg.id).background[0].task.activity, None);
        actor.on_incoming(end(Some("old-session"), "build")).await;
        actor.on_incoming(end(Some("old-session"), "build")).await;
        actor.on_incoming(end(Some("old-session"), "detached")).await;
        assert_eq!(names(actor), ["detached"]);

        let events = actor.hub.analytics.take_events();
        let recovery = "thread_background_legacy_end_recovered";
        let mut ends =
            events.iter().filter(|event| event["event"] == "thread_background" || event["event"] == recovery);
        for _ in 0..4 {
            let event = ends.next().expect("an ordinary completion event");
            assert_eq!(event["event"], "thread_background");
            assert_eq!(event["properties"]["outcome"], "completed");
        }
        let event = ends.next().expect("the legacy fallback emits its own event");
        assert_eq!(event["event"], recovery);
        crate::analytics::assert_event_properties(event, &json!({}));
        assert!(ends.next().is_none());

        actor.kill_agent().await;
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_adopted_agent_is_idle_since_its_last_turn() {
        let now = Instant::now();
        let at = |last_turn_ms| last_turn_at(last_turn_ms, 1_000_000, now);
        assert_eq!(at(0), now, "no turn recorded");
        assert_eq!(now.duration_since(at(1_000_000 - 420_000)), Duration::from_mins(7));
        assert_eq!(at(1_000_000 + 60_000), now, "a turn in the future, from a clock that moved back");
    }

    /// Where each durable field of the actor and its connection is stored: a key of the actor row (`Kept`) or of the
    /// turn row (`Inflight`).
    const STORED: &[(&str, Row)] = &[
        ("init", Row::Actor("init")),
        ("command", Row::Actor("command")),
        ("under", Row::Actor("under")),
        ("independent_turns", Row::Actor("independent_turns")),
        ("fast_options", Row::Actor("fast_option")),
        ("current_model", Row::Actor("model")),
        ("modes", Row::Actor("modes")),
        ("mode_set", Row::Actor("mode_set")),
        ("renamed", Row::Actor("renamed")),
        ("on_profile", Row::Actor("profile")),
        ("turn_session", Row::Actor("session")),
        ("active_group", Row::Actor("side")),
        ("turn_text", Row::Actor("turn_text")),
        ("turn_entries", Row::Actor("turn_entries")),
        ("turn_all_entries", Row::Actor("turn_all_entries")),
        ("turn_call", Row::Actor("turn_call")),
        ("turn", Row::Actor("turn")),
        ("prompt_id", Row::Actor("prompt")),
        ("seg", Row::Actor("seg")),
        ("tools", Row::Actor("tools")),
        ("plan_entry", Row::Actor("plan_entry")),
        ("last_text", Row::Actor("last_text")),
        ("turn_notes", Row::Actor("turn_notes")),
        ("sent", Row::Actor("sent")),
        ("agent_text", Row::Actor("agent_text")),
        ("pending_limit_notice", Row::Actor("pending_limit_notice")),
        ("last_chunk_unrecognized_limit", Row::Actor("last_chunk_unrecognized_limit")),
        ("perms", Row::Actor("cards")),
        ("asked", Row::Actor("cards")),
        ("kept_cards", Row::Actor("cards")),
        ("turn_carried", Row::Turn("hold")),
        ("own_row", Row::Turn("own_row")),
        ("host_turn", Row::Turn("follow_up")),
    ];

    /// What the actor row holds that isn't an actor's field: the shim's checkpoints, and what it reads from the bot's
    /// row and its runtime as it is written.
    const NOT_FIELDS: &[&str] =
        &["socket", "ack", "running", "backend", "bot_mode", "message", "background", "pending_report"];

    #[derive(Clone, Copy)]
    enum Row {
        Actor(&'static str),
        Turn(&'static str),
    }

    fn keys(sample: &str) -> Vec<String> {
        let sample: Value = serde_json::from_str(sample).unwrap();
        sample.as_object().unwrap().keys().cloned().collect()
    }

    /// A field marked `#[handoff(durable)]` that no row stores, or a row key nothing fills, fails here.
    #[test]
    fn every_durable_field_has_its_place_in_a_row() {
        let actor = keys(include_str!("../../../tests/fixtures/durable/actor/v6.json"));
        let turn = keys(include_str!("../../../tests/fixtures/durable/turn/v2.json"));
        let mut durable: Vec<&str> = Actor::HANDOFF_DURABLE.iter().chain(Conn::HANDOFF_DURABLE).copied().collect();
        let mut mapped: Vec<&str> = STORED.iter().map(|(field, _)| *field).collect();
        durable.sort_unstable();
        mapped.sort_unstable();
        assert_eq!(durable, mapped, "every durable field, and only those, says where it is stored");
        for (field, row) in STORED {
            let (keys, key) = match row {
                Row::Actor(key) => (&actor, key),
                Row::Turn(key) => (&turn, key),
            };
            assert!(keys.iter().any(|k| k == key), "{field}: the row has no {key}");
        }
        let filled = |key: &String| {
            NOT_FIELDS.contains(&key.as_str()) || STORED.iter().any(|(_, row)| matches!(row, Row::Actor(k) if k == key))
        };
        assert!(actor.iter().all(filled), "every key of the actor row comes from somewhere");
    }

    /// What the turn was answering (its prompt's text, the messages, the call) goes on with the turn a host takes over.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_taken_over_turn_still_answers_what_it_was_answering() {
        use crate::agent::bot::test_support::{turbo_cfg, turbo_test_actor};
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-adopt-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("adopt-restore", &dir, None, false);
        let hub = crate::chat::calls::context::tests::hub();
        let mut fixture = turbo_test_actor(hub, cfg, &dir, codync_network::Access::Allow, None).await;
        let kept: Kept = serde_json::from_str(include_str!("../../../tests/fixtures/durable/actor/v6.json")).unwrap();
        let marked = Inflight { started: 1, follow_up: None, hold: None, own_row: false };
        let lane = fixture.actor.lane.clone();
        fixture.actor.restore_turn(&lane, &kept, (7, 3), &marked);
        let actor = &fixture.actor;
        assert_eq!(actor.turn_text.as_deref(), Some("Fix the tests"));
        assert_eq!(actor.turn_entries, ["entry-user-1"]);
        assert_eq!(actor.turn_all_entries, ["entry-user-1", "entry-run-1"]);
        assert_eq!(actor.turn_call.as_deref(), Some("call-1"));
        assert_eq!((actor.prompt_id, actor.turn), (Some(7), Some(3)));
    }

    /// A held turn a host takes over is held in this host too: its tools and cards are checked against the hold, whatever
    /// mode its agent still runs in. Once the user lowered the row that holds it, its agent isn't taken over at all.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_taken_over_turn_is_held_as_it_was_and_never_freer_than_the_row_now() {
        use crate::agent::bot::test_support::{turbo_cfg, turbo_test_actor};
        use crate::chat::team::Hold;
        use codync_network::Access;
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-adopt-held-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("adopt-held", &dir, None, false);
        let hub = crate::chat::calls::context::tests::hub();
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, Access::Allow, None).await;
        let actor = &mut fixture.actor;
        let mut kept: Kept =
            serde_json::from_str(include_str!("../../../tests/fixtures/durable/actor/v6.json")).unwrap();
        let lane = actor.lane.clone();
        let marked = Inflight { started: 1, follow_up: None, hold: Some(Hold::message(Access::Ask)), own_row: false };
        actor.restore_turn(&lane, &kept, (7, 3), &marked);
        assert_eq!(hub.ceilings.access(&actor.cfg.id), Access::Ask);

        kept.side = None; // This is an ordinary turn with its own inflight mark.
        kept.backend.clone_from(&actor.cfg.backend);
        let free = Inflight { hold: None, own_row: true, ..marked };
        hub.store.put(&actor.cfg.id, Some(&free)).expect("saved");
        crate::access::api::set(&hub, &Value::Null, &"ask".into()).await.expect("lowered");
        let (done_tx, _done) = mpsc::unbounded_channel();
        let refused = actor.adopt_turn(&lane, &kept, &done_tx).await;
        assert!(matches!(refused, Err(Unkept::RowLowered)), "{refused:?}");
    }

    #[test]
    fn an_idle_agent_under_a_network_rules_ceiling_stops_with_the_host() {
        assert_eq!(idle_tie(&IdleWaits::default()), None);
        assert_eq!(idle_tie(&IdleWaits { ceiling: true, ..IdleWaits::default() }), Some(Tie::Ceiling));
    }

    /// Taking over a kept agent leaves the previous host's actor row in the database until this host writes over it or
    /// forgets it: forgetting before this host's first write still clears that row.
    #[cfg(unix)]
    #[tokio::test]
    async fn forgetting_an_adopted_row_clears_it_before_the_first_write() {
        use crate::agent::bot::test_support::{turbo_cfg, turbo_test_actor};
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-adopt-forget-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("adopt-forget", &dir, None, false);
        let hub = crate::chat::calls::context::tests::hub();
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, codync_network::Access::Allow, Some(false)).await;
        let kept: Kept = serde_json::from_str(include_str!("../../../tests/fixtures/durable/actor/v6.json")).unwrap();
        shim::save(&hub.store, &fixture.actor.cfg.id, &kept).expect("saved");
        assert!(shim::left_running(&hub.store, &fixture.actor.cfg.id));
        let conn = fixture.actor.conn.take().expect("connected");
        fixture.actor.restore_conn(conn, &kept);
        fixture.actor.forget_row();
        assert!(!shim::left_running(&hub.store, &fixture.actor.cfg.id), "the previous host's row is gone");
    }

    /// Text checkpointed into `Kept::seg` before it reached the chat entry is flushed when the restored segment closes,
    /// even if the agent sends no further chunks before finishing the turn.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_restored_open_segment_flushes_its_text_before_the_turn_ends() {
        use crate::agent::bot::SegKind;
        use crate::agent::bot::test_support::{turbo_cfg, turbo_test_actor};
        use crate::store::EntryKind;
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-adopt-seg-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("adopt-seg", &dir, None, false);
        let hub = crate::chat::calls::context::tests::hub();
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, codync_network::Access::Allow, None).await;
        let lane = fixture.actor.lane.clone();
        let entry = hub
            .add_entry(&lane, EntryKind::Agent, 3, &json!({"text": "Half", "final": false, "author": "bot"}))
            .expect("entry created");
        let mut kept: Kept =
            serde_json::from_str(include_str!("../../../tests/fixtures/durable/actor/v6.json")).unwrap();
        kept.seg = Some(OpenSeg { kind: SegKind::Text, entry: entry.id.clone(), text: "Half a sentence".into() });
        let marked = Inflight { started: 1, follow_up: None, hold: None, own_row: false };
        fixture.actor.restore_turn(&lane, &kept, (7, 3), &marked);
        fixture.actor.close_seg();
        let stored = hub.store.entry(&entry.id).expect("entry exists");
        assert_eq!(stored.data["text"], "Half a sentence");
    }
}
