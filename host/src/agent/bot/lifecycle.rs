//! Idle agents give their resources back. A session unused for the agent's [`IdleStop`] is closed (a thread's
//! as soon as its turn ends); once every session is idle, or a thread's turn ends with none other open
//! or with its session left open (an agent that can't close one), the agent stops with everything it started.
//! The next message starts the agent again and reopens the session, so the conversation carries on.
//! Agents that can't reopen a session keep everything: stopping them would lose the conversation.
//! An agent whose keeper grants are gone (a cloud computer's keeper started again) starts again too, and so does one
//! whose sign-in was replaced or whose connector was edited ([`Actor::restart_stale`]).

use super::adopt::HandoffEnd;
use super::background_tasks::AgentTurn;
use super::background_work::{background_work, holds_restart, what_holds};
use super::{Actor, Conn, Done, UnpreparedReopen};
use crate::analytics::{IdleStop, IdleTimer, LockRestoreReason, RebaseCause, Retired};
use crate::sandbox::{self, Ran};
use codync_agent::acp::{Incoming, Request};
use codync_mem::cache_ttl::CacheTtl;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a thread's agent, or a bot's own agent whose cache life isn't known, sits unused before it stops. Coming
/// back costs a relaunch plus reopening the session (seconds), so ordinary pauses in a chat stay warm. Tests shorten it
/// with `CODYNC_IDLE_STOP_SECS` ([`fixed_idle`]).
const IDLE: Duration = Duration::from_mins(30);
/// A bot's own agent whose reopened session reads the provider's cache stops this soon: the cache, not the process,
/// carries the next message, so waiting longer holds the agent and its MCP servers for nothing.
const RESUME_WARM: Duration = Duration::from_mins(10);
/// Past the cache life, so a message that still finds the cache warm finds the agent running.
const PAST_CACHE: Duration = Duration::from_mins(5);
/// How often an idle bot looks for something to give back.
const CHECK_EVERY: Duration = Duration::from_mins(1);
/// How long cleanup of a failed reopen may hold the actor.
const FAILED_REOPEN_CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) const REOPEN_BUSY: &str =
    "The agent couldn't prepare its session. Try again after its background work finishes.";

#[derive(Clone, Copy)]
pub(super) enum ReopenServerProbe {
    Live,
    #[cfg(all(test, unix))]
    Fixed(anyhow::Result<bool, &'static str>),
}

pub(super) enum ReopenBlocker {
    Busy,
    ServerCheckFailed,
}

#[derive(Default)]
struct ReopenInbox {
    requests: Vec<Request>,
    completed_reply: Option<Done>,
}

impl ReopenBlocker {
    pub(super) fn message(self) -> &'static str {
        match self {
            Self::Busy => REOPEN_BUSY,
            Self::ServerCheckFailed => {
                "The agent couldn't prepare its session because the shell server check failed. Try again. \
                 If it keeps failing, restart the Codync host when it is safe to stop any running work."
            }
        }
    }
}

type LockRepair = (Arc<codync_sandbox::Snapshot>, LockRestoreReason);

fn deferred_repair(retry: Arc<codync_sandbox::Snapshot>) -> Option<LockRepair> {
    (!retry.is_empty()).then_some((retry, LockRestoreReason::FailedReopen))
}

#[cfg(any(windows, test))]
fn report_server_deferral(hub: &crate::hub::Hub, reopen: &mut UnpreparedReopen) {
    if let UnpreparedReopen::Retire { server_deferral_reported, .. } = reopen
        && !std::mem::replace(server_deferral_reported, true)
    {
        crate::analytics::capture(hub, crate::analytics::Event::SessionReopenDeferredForServer, serde_json::Map::new());
    }
}

/// What a keeper restart does to an agent, whose grants went with the keeper that gave them.
#[derive(Debug, PartialEq)]
enum AfterKeeper {
    /// It holds none.
    Nothing,
    /// It starts again before its next turn, resuming its session.
    BeforeNextTurn,
    /// It can't resume a session, so it starts fresh (its keys would fail anyway) once its turn ends,
    AfterTurn,
    /// or now, between turns.
    Now,
}

/// [`IDLE`], or what `CODYNC_IDLE_STOP_SECS` sets for a test, which also looks every second ([`check_every`]).
fn fixed_idle() -> Duration {
    test_idle().unwrap_or(IDLE)
}

fn check_every() -> Duration {
    test_idle().map_or(CHECK_EVERY, |_| Duration::from_secs(1))
}

fn test_idle() -> Option<Duration> {
    static SET: std::sync::LazyLock<Option<Duration>> = std::sync::LazyLock::new(|| {
        std::env::var("CODYNC_IDLE_STOP_SECS").ok().and_then(|s| s.parse().ok()).map(Duration::from_secs)
    });
    *SET
}

/// How long an agent waits unused before it stops: a bot's own (`main`) by its prompt cache's lower bound (`life`,
/// where it is exact or learned from turns: a provider's guess never holds a process), a thread's as before, since its
/// task's end already stops it.
fn idle_stop(main: bool, resume_reads_cache: bool, life: Option<CacheTtl>) -> IdleStop {
    let (timer, after) = match (main, resume_reads_cache, life) {
        (false, ..) | (true, false, None) => (IdleTimer::Fixed, fixed_idle()),
        (true, true, _) => (IdleTimer::ResumeWarm, RESUME_WARM),
        (true, false, Some(life)) => {
            (IdleTimer::CacheLife, Duration::from_millis(u64::try_from(life.warm_for).unwrap_or(0)) + PAST_CACHE)
        }
    };
    IdleStop { timer, after }
}

fn after_keeper(holds_grants: bool, can_reopen: bool, in_turn: bool) -> AfterKeeper {
    match (holds_grants, can_reopen, in_turn) {
        (false, ..) => AfterKeeper::Nothing,
        (true, true, _) => AfterKeeper::BeforeNextTurn,
        (true, false, true) => AfterKeeper::AfterTurn,
        (true, false, false) => AfterKeeper::Now,
    }
}

#[derive(Debug, PartialEq)]
enum Release {
    Nothing,
    /// These sessions; the agent keeps running the rest.
    Sessions(Vec<String>),
    /// The agent process, with everything it started (every process group in its session), and why.
    Agent(Retired),
}

/// `used`: each live session's last use (its last turn's end); `after`: how long a session may sit unused. Only an
/// agent that can close sessions releases them one by one; any agent that can reopen them is stopped once all are
/// idle, or while it holds a `spent` session ([`Actor::stop_spent`] stops it at a turn's end unless something runs
/// detached, then this tries again).
fn plan(
    used: &HashMap<String, Instant>,
    started: Instant,
    can_close: bool,
    spent: bool,
    after: Duration,
    now: Instant,
) -> Release {
    if spent {
        return Release::Agent(Retired::SessionNotClosed);
    }
    let mut idle: Vec<String> =
        used.iter().filter(|(_, at)| now.duration_since(**at) >= after).map(|(sid, _)| sid.clone()).collect();
    if idle.len() == used.len() && now.duration_since(started) >= after {
        Release::Agent(Retired::Idle)
    } else if can_close && !idle.is_empty() {
        idle.sort();
        Release::Sessions(idle)
    } else {
        Release::Nothing
    }
}

impl Actor {
    /// How long this bot's agent waits unused before it stops ([`idle_stop`]).
    fn idle_stop(&self) -> IdleStop {
        let ttl = Some(self.held_ttl()).filter(|t| t.known());
        idle_stop(!self.cfg.is_thread(), self.adapter().resume_reads_cache(), ttl)
    }

    /// Runs on the actor's tick: at most every [`CHECK_EVERY`], and only while the bot has nothing
    /// running, queued or waiting on the user. A failed reopen is cleaned up first; otherwise a rebase due goes first (`rebase::check_rebase`).
    pub(super) async fn release_idle(&mut self) {
        if self.idle_checked.elapsed() < check_every() || !self.at_rest() {
            return;
        }
        if let Some(conn) = &self.conn
            && let Some(UnpreparedReopen::Close(sid)) = &conn.unprepared_reopen
        {
            if !self.reopen_session_has_work(conn, sid) {
                self.idle_checked = Instant::now();
                self.retire_unprepared_reopen().await;
            }
            return;
        }
        if self.runs_in_background() {
            return;
        }
        self.idle_checked = Instant::now();
        self.tend_idle();
        // The rebase due while the bot rests goes first (the tick then starts it), its agent kept for it.
        if self.queue.is_empty() {
            self.check_rebase(RebaseCause::IdleTick).await;
        }
        if !self.queue.is_empty() {
            return;
        }
        if self.hub.runtime(&self.cfg.id).pending_report.is_some() && !self.held() {
            return;
        }
        let Some(conn) = &self.conn else { return };
        if conn.sessions.reopen().is_none() {
            return;
        }
        if conn.unprepared_reopen.is_some() {
            self.retire_unprepared_reopen().await;
            return;
        }
        let after = self.idle_stop().after;
        let release = plan(&conn.loaded, conn.started, conn.sessions.close, conn.spent, after, Instant::now());
        if release == Release::Nothing {
            return;
        }
        if background_work(&conn.acp).await {
            self.report_idle_held().await;
            return;
        }
        if release == Release::Agent(Retired::Idle) && self.task_works() && !self.held() {
            return self.settle_at_idle();
        }
        match release {
            Release::Agent(reason) => self.retire(reason).await,
            Release::Sessions(sessions) => {
                for sid in sessions {
                    self.close_session(&sid).await;
                }
            }
            Release::Nothing => {}
        }
    }

    async fn report_idle_held(&mut self) {
        let Some(conn) = self.conn.as_mut() else { return };
        if !std::mem::replace(&mut conn.idle_held, true) {
            let what = what_holds(&conn.acp).await;
            crate::analytics::agent_idle_held(&self.hub, &self.cfg.backend, what);
        }
    }

    /// A thread's agent came to its idle stop while its task still works, with nothing running, waiting or asked for:
    /// a task with no phase, which no turn's end put in one (`thread_phase_invalid`). Stopping it would leave the task
    /// working with nothing behind it, so the thread is asked for its report instead, in the same agent and session.
    fn settle_at_idle(&self) {
        tracing::warn!(bot = %self.cfg.id, "a thread's task still works at its idle stop, in no phase");
        crate::analytics::thread_phase_invalid(&self.hub, &self.cfg.backend, "idle");
        crate::chat::work::settle(&self.hub, &self.cfg, crate::chat::work::SettleWhy::Invalid);
    }

    /// Whether the thread's task waits on something other than its agent: a turn to go out again (a usage limit's
    /// reset, the network), a sign-in or an answer (its card's, its chat's). Asking it for its report then would only
    /// fail again, or report work that never ran.
    pub(super) fn held(&self) -> bool {
        crate::agent::fallback::resend::waits(&self.hub.store, &self.cfg.id)
            || crate::chat::work::ask_chat::waits(&self.hub, &self.cfg.id)
            || self.hub.runtime(&self.id()).status == crate::hub::BotStatus::NeedsYou
    }

    /// Work the agent ran in the background just ended (`background_tasks`): its idle stop counts from now, not from
    /// its last turn's end, which may be long past, so it never comes before the turn the agent begins by itself to
    /// answer that work.
    pub(super) fn idle_from_now(&mut self) {
        let now = Instant::now();
        if let Some(conn) = self.conn.as_mut() {
            conn.loaded.values_mut().for_each(|used| *used = now);
            conn.started = now;
        }
    }

    /// A cloud computer's keeper started again (`Cmd::KeeperRestarted`), so the grants the agent started with are gone.
    pub(super) async fn keeper_restarted(&mut self) {
        let Some(conn) = &self.conn else { return };
        match after_keeper(conn.acp.holds(), conn.sessions.reopen().is_some(), self.turn.is_some()) {
            AfterKeeper::Nothing => {}
            AfterKeeper::BeforeNextTurn => self.restart_before_turn = true,
            AfterKeeper::AfterTurn => self.restart_after_turn = true,
            AfterKeeper::Now => self.restart_agent().await,
        }
    }

    /// The process is stale (the sign-in it started with was replaced, or a connector it runs was edited and its old
    /// proxy refuses): the next turn starts a new one. An agent that can reopen its session goes on in it, so a thread
    /// keeps its brief and what it did; one that can't starts a new session, told the conversation so far as after a
    /// move to another agent (a thread, of its own work alone). With no process (it quit, or couldn't
    /// start), the next turn starts one and reopens the session where it can, as after any exit.
    pub(super) fn restart_stale(&mut self) {
        let Some(conn) = &self.conn else { return };
        if conn.sessions.reopen().is_some() {
            self.restart_before_turn = true;
        } else {
            self.restart_after_turn = true;
            self.owe_recap();
        }
    }

    fn at_rest(&self) -> bool {
        self.turn.is_none()
            && self.queue.is_empty()
            && self.perms.is_empty()
            && self.asked.is_empty()
            && self.active_group.is_none()
            && self.active_workflow.is_none()
            && self.cancel_deadline.is_none()
    }

    /// A thread's session is spent once its turn is. When it was the only session open and nothing waits, the agent
    /// ran just for that turn and stops with it, with everything it started; otherwise the session alone closes, so a
    /// thread doesn't hold a set of MCP servers per session until its idle stop. One the agent couldn't close (Cursor
    /// can't) goes with the agent instead, once nothing runs or waits ([`Self::stop_spent`]).
    pub(super) async fn release_spent(&mut self, sid: &str) {
        let Some(conn) = &mut self.conn else { return };
        if conn.sessions.reopen().is_none() {
            return;
        }
        let independent = !conn.independent_turns.is_empty();
        if independent
            && (conn.has_lock_snapshot()
                || conn.independent_turns.iter().any(|(session, _)| session.as_deref().is_none_or(|s| s == sid)))
        {
            conn.spent = true;
            return;
        }
        // Settings the sandbox only puts back after a turn are taken as they are when the process starts: one that
        // lived on between turns could leave a change there the next baseline would keep.
        if conn.has_lock_snapshot() {
            self.retire(Retired::SandboxTurnEnded).await;
            return;
        }
        let alone = !independent && conn.loaded.keys().all(|s| s == sid) && self.queue.is_empty();
        if alone && !background_work(&conn.acp).await {
            self.retire(Retired::RoutineFinished).await;
            return;
        }
        self.close_reopenable(sid).await;
        if let Some(conn) = self.conn.as_mut()
            && conn.loaded.contains_key(sid)
        {
            conn.spent = true;
        }
    }

    /// Stops an agent holding a spent session (`release_spent`) once nothing runs or waits, unless something runs
    /// detached under it: then the idle check tries again.
    pub(super) async fn stop_spent(&mut self) {
        let Some(conn) = &self.conn else { return };
        if conn.spent
            && self.turn.is_none()
            && self.queue.is_empty()
            && conn.independent_turns.is_empty()
            && !background_work(&conn.acp).await
        {
            self.retire(Retired::SessionNotClosed).await;
        }
    }

    /// Cleans up an unprepared reopen and says whether the caller can proceed.
    pub(super) async fn retire_unprepared_reopen(&mut self) -> bool {
        self.try_retire_unprepared_reopen(ReopenServerProbe::Live).await.is_ok()
    }

    pub(super) async fn try_retire_unprepared_reopen(&mut self, probe: ReopenServerProbe) -> Result<(), ReopenBlocker> {
        let mut inbox = ReopenInbox::default();
        let result = self.cleanup_failed_reopen(probe, &mut inbox).await;
        self.finish_reopen_inbox(inbox).await;
        result
    }

    async fn finish_reopen_inbox(&mut self, mut inbox: ReopenInbox) {
        // Closing the session or answering a request can queue a successor before the actor gets Done.
        loop {
            if inbox.completed_reply.is_some() {
                self.drain_failed_reopen_inbox(&mut inbox).await;
            }
            if self.conn.is_none() || inbox.requests.is_empty() {
                break;
            }
            for request in inbox.requests.drain(..) {
                self.answer_outside_turn(request).await;
            }
        }
        if let Some(done) = inbox.completed_reply
            && let Some(done_tx) = &self.done_tx
        {
            let _ = done_tx.send(done);
        }
    }

    async fn cleanup_failed_reopen(
        &mut self,
        probe: ReopenServerProbe,
        inbox: &mut ReopenInbox,
    ) -> Result<(), ReopenBlocker> {
        let Some(reopen) = self.conn.as_ref().and_then(|c| c.unprepared_reopen.as_ref()) else { return Ok(()) };
        let may_own_reply = self.turn.is_none() || self.agent_turn.is_some();
        let (reason, restore_if_held) = match reopen {
            UnpreparedReopen::Close(sid) => {
                let sid = sid.clone();
                self.drain_failed_reopen_inbox(inbox).await;
                let Some(conn) = &self.conn else { return Ok(()) };
                if self.reopen_session_has_work(conn, &sid) {
                    return Err(ReopenBlocker::Busy);
                }
                let reason = match tokio::time::timeout(FAILED_REOPEN_CLOSE_TIMEOUT, self.close_session(&sid)).await {
                    Ok(true) => {
                        self.conn.as_ref().is_some_and(Conn::has_lock_snapshot).then_some(Retired::SandboxReopenClosed)
                    }
                    Ok(false) => Some(Retired::SessionNotClosed),
                    Err(elapsed) => {
                        tracing::warn!(bot = %self.cfg.id, session = %sid, %elapsed, "timed out closing a failed session reopen");
                        Some(Retired::SessionCloseTimeout)
                    }
                };
                if let Some(conn) = self.conn.as_mut() {
                    conn.unprepared_reopen = reason.map(|reason| UnpreparedReopen::Retire {
                        reason,
                        deferred_lock_retry: None,
                        #[cfg(any(windows, test))]
                        server_deferral_reported: false,
                    });
                }
                (reason, reason == Some(Retired::SandboxReopenClosed))
            }
            UnpreparedReopen::Retire { reason, deferred_lock_retry, .. } => {
                (Some(*reason), *reason == Retired::SandboxReopenClosed && deferred_lock_retry.is_none())
            }
        };
        let Some(reason) = reason else {
            return if may_own_reply && self.has_ready_turn() { Err(ReopenBlocker::Busy) } else { Ok(()) };
        };
        // A reply can start and end in the drain; its turn still needs to finish before the agent stops.
        let blocker = self
            .failed_reopen_blocker(inbox, probe)
            .await
            .or_else(|| (may_own_reply && self.has_ready_turn()).then_some(ReopenBlocker::Busy));
        if let Some(blocker) = blocker {
            if restore_if_held {
                self.restore_deferred_reopen_locks(LockRestoreReason::FailedReopen).await;
            }
            return Err(blocker);
        }
        self.retire(reason).await;
        Ok(())
    }

    fn reopen_session_has_work(&self, conn: &Conn, sid: &str) -> bool {
        conn.independent_turns.iter().any(|(session, _)| session.as_deref() == Some(sid))
            || self.hub.runtime(&self.cfg.id).background.iter().any(|job| job.session() == Some(sid))
    }

    fn has_ready_turn(&self) -> bool {
        self.turn.is_some()
            && self
                .conn
                .as_ref()
                .zip(self.turn_session.as_ref())
                .is_some_and(|(conn, sid)| conn.loaded.contains_key(sid))
    }

    async fn failed_reopen_blocker(
        &mut self,
        inbox: &mut ReopenInbox,
        probe: ReopenServerProbe,
    ) -> Option<ReopenBlocker> {
        self.drain_failed_reopen_inbox(inbox).await;
        let conn = self.conn.as_ref()?;
        if self.runs_in_background() || holds_restart(&conn.acp).await {
            return Some(ReopenBlocker::Busy);
        }
        let checked: anyhow::Result<bool> = match probe {
            #[cfg(windows)]
            ReopenServerProbe::Live => {
                crate::dev_servers::agent_blocks_reopen(&conn.acp, &self.cfg.backend, &conn.command).await
            }
            #[cfg(not(windows))]
            ReopenServerProbe::Live => Ok(false),
            #[cfg(all(test, unix))]
            ReopenServerProbe::Fixed(result) => result.map_err(anyhow::Error::msg),
        };
        match checked {
            Ok(true) => {
                #[cfg(any(windows, test))]
                if let Some(reopen) = self.conn.as_mut().and_then(|conn| conn.unprepared_reopen.as_mut()) {
                    report_server_deferral(&self.hub, reopen);
                }
                return Some(ReopenBlocker::Busy);
            }
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(error = format!("{error:#}"), "keeping the agent because its shell server check failed");
                return Some(ReopenBlocker::ServerCheckFailed);
            }
        }
        // The process checks can yield while more live updates reach the inbox.
        self.drain_failed_reopen_inbox(inbox).await;
        self.runs_in_background().then_some(ReopenBlocker::Busy)
    }

    async fn drain_failed_reopen_inbox(&mut self, inbox: &mut ReopenInbox) {
        let already_running = self.runs_in_background();
        let queued = self.conn.as_ref().map_or(0, |conn| conn.rx.len());
        for _ in 0..queued {
            let Some(inc) = self.conn.as_mut().and_then(|conn| conn.rx.try_recv().ok()) else { break };
            if let Some(done) = inbox.completed_reply.take_if(|_| {
                self.turn_session == self.session_id && self.has_ready_turn() && self.same_session_reply_starts(&inc)
            }) {
                self.finish_before_reopen_reply(done, inc).await;
                continue;
            }

            let ready_reply = self.agent_turn.is_some() && self.has_ready_turn();
            let intercept = ready_reply
                && matches!(self.agent_turn, Some(AgentTurn::Own { .. }))
                && self.steers_in_flight.is_empty()
                && self.handoff_end.is_none();
            if intercept {
                self.handoff_end = Some(HandoffEnd::default());
            }
            // Buffered requests keep outside-turn handling, even if an update starts a reply.
            match inc {
                Incoming::Update(ref update) if !ready_reply => {
                    self.on_live_session_wide(update).await;
                }
                Incoming::Request(request) => inbox.requests.push(request),
                inc => self.on_incoming(Some(inc)).await,
            }
            if intercept && let Some((done, _)) = self.handoff_end.take().and_then(|end| end.done) {
                inbox.completed_reply = Some(done);
            }
        }
        if !already_running && self.runs_in_background() {
            crate::analytics::capture(
                &self.hub,
                crate::analytics::Event::SessionReopenBackgroundWorkPreserved,
                serde_json::Map::new(),
            );
        }
    }

    async fn finish_before_reopen_reply(&mut self, done: Done, next: Incoming) {
        use crate::chat::work;

        // Don't dispatch a dependent task or release the session before the buffered reply starts.
        let dispatch = if work::replay_holds_dispatch(&self.hub, &self.cfg.id) {
            None
        } else {
            work::hold_replay_dispatch(&self.hub, &self.cfg)
        };
        self.restore_locked(LockRestoreReason::TurnEnded).await;
        let done = self.turn_result(done);
        let _ = self.finish_with_result(&done, self.queued_user_send()).await;
        self.on_incoming(Some(next)).await;
        if let Some(dispatch) = dispatch {
            dispatch.resume();
        }
    }

    pub(super) fn tracks_deferred_background_repair(&self) -> bool {
        !(self.turn.is_some() && self.prompt_id.is_some())
            && self.agent_turn.is_none()
            && self.conn.as_ref().is_some_and(|conn| {
                !conn.opening
                    && matches!(
                        conn.unprepared_reopen,
                        Some(UnpreparedReopen::Retire { deferred_lock_retry: Some(_), .. })
                    )
            })
    }

    pub(super) async fn restore_deferred_reopen_locks(&mut self, reason: LockRestoreReason) {
        if let Some(conn) = self.conn.as_mut()
            && let Some(locks) = conn.locks.clone()
            && let Some(UnpreparedReopen::Retire { deferred_lock_retry, .. }) = conn.unprepared_reopen.as_mut()
        {
            *deferred_lock_retry = Some(sandbox::restore(&self.hub, &self.cfg, locks, Ran::Thread(reason)).await);
        }
    }

    /// Stops the agent with everything it started, to give that back; the next turn starts it again and reopens its
    /// session.
    pub(super) async fn retire(&mut self, reason: Retired) {
        if self.conn.is_none() {
            return;
        }
        let idle = (reason == Retired::Idle).then(|| self.idle_stop());
        let waited = idle.map(|stop| stop.after.as_secs() / 60);
        tracing::info!(bot = %self.cfg.id, ?reason, idle_minutes = ?waited, "stopping the agent");
        crate::analytics::agent_retired(&self.hub, &self.cfg.backend, reason, idle);
        self.stop_agent(Some(reason)).await;
    }

    /// Stops the agent's process: what it ran in the background goes with it (`background_lost`).
    pub(super) async fn kill_agent(&mut self) {
        self.stop_agent(None).await;
    }

    async fn stop_agent(&mut self, retirement: Option<Retired>) {
        let Some(conn) = self.conn.take() else { return };
        self.forget_row();
        conn.acp.kill().await;
        let repair = match (conn.unprepared_reopen, conn.locks) {
            (Some(UnpreparedReopen::Retire { deferred_lock_retry: Some(retry), .. }), _)
                if retirement == Some(Retired::SandboxReopenClosed) =>
            {
                // A process-only poll cannot distinguish a late agent write from a user's idle edit.
                deferred_repair(retry)
            }
            (Some(_), locks) => locks.map(|locks| (locks, LockRestoreReason::FailedReopen)),
            (None, locks) => locks.map(|locks| (locks, LockRestoreReason::AgentStopped)),
        };
        self.agent_disconnected(repair).await;
    }

    pub(super) async fn agent_exited(&mut self) {
        let background = self.runs_in_background();
        let selected_turn = self.turn.is_some() && self.turn_session.is_some();
        let repair = self.conn.take().and_then(|conn| {
            let locks = conn.locks?;
            let active = conn.opening || background;
            match conn.unprepared_reopen {
                Some(UnpreparedReopen::Retire { deferred_lock_retry: Some(retry), .. })
                    if !active && !selected_turn =>
                {
                    deferred_repair(retry)
                }
                Some(UnpreparedReopen::Retire { deferred_lock_retry: Some(_), .. }) => {
                    Some((locks, LockRestoreReason::AgentExit))
                }
                None => {
                    // A launch snapshot cannot tell a user's idle edit from an agent write.
                    (active || self.turn.is_some()).then_some((locks, LockRestoreReason::AgentExit))
                }
                Some(_) => Some((locks, LockRestoreReason::FailedReopen)),
            }
        });
        self.forget_row();
        self.agent_disconnected(repair).await;
    }

    async fn agent_disconnected(&mut self, repair: Option<LockRepair>) {
        self.background_lost();
        if let Some((locks, reason)) = repair {
            sandbox::restore(&self.hub, &self.cfg, locks, Ran::Thread(reason)).await;
        }
        self.sync_independent_reply();
    }

    /// Puts back the locked paths the agent's sandbox couldn't block.
    pub(super) async fn restore_locked(&self, reason: LockRestoreReason) {
        if let Some(locks) = self.conn.as_ref().and_then(|c| c.locks.clone()) {
            sandbox::restore(&self.hub, &self.cfg, locks, Ran::Thread(reason)).await;
        }
    }

    /// Retires a guarded agent after its turn for a fresh snapshot, unless work or reopen cleanup still holds it.
    pub(super) async fn retire_locked(&mut self) {
        if self.turn.is_none()
            && !self.runs_in_background()
            && let Some(conn) = self
                .conn
                .as_ref()
                .filter(|c| c.has_lock_snapshot() && c.sessions.reopen().is_some() && c.unprepared_reopen.is_none())
            && !background_work(&conn.acp).await
            && conn.rx.is_empty()
        {
            self.retire(Retired::SandboxTurnEnded).await;
        }
    }

    /// Closes a session the agent can reopen when it's next needed, like one a turn failed in (see
    /// `acp::may_end_session`): the next turn reopens it instead of finding it dead.
    pub(super) async fn close_reopenable(&mut self, sid: &str) {
        if self.conn.as_ref().is_some_and(|c| c.sessions.reopen().is_some() && c.loaded.contains_key(sid)) {
            self.close_session(sid).await;
        }
    }

    pub(super) async fn close_session(&mut self, sid: &str) -> bool {
        if !self.conn.as_ref().is_some_and(|c| c.sessions.close) {
            return false;
        }
        let closed = self.session_request("session/close", json!({ "sessionId": sid })).await;
        let Some(conn) = self.conn.as_mut() else { return false };
        match closed {
            Ok(_) => {
                tracing::info!(bot = %self.cfg.id, session = sid, "closed a session");
                conn.loaded.remove(sid);
                conn.independent_turns.retain(|(session, _)| session.as_deref() != Some(sid));
                conn.fast_options.remove(sid);
                conn.current_model.remove(sid);
                conn.modes.remove(sid);
                conn.mode_set.remove(sid);
                conn.usage.remove(sid);
                conn.renamed.remove(sid);
                self.sync_independent_reply();
                true
            }
            Err(error) => {
                tracing::warn!(bot = %self.cfg.id, session = sid, error = format!("{error:#}"), "couldn't close a session");
                // Try again after another idle period rather than every check.
                if let Some(used) = conn.loaded.get_mut(sid) {
                    *used = Instant::now();
                }
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::super::test_support::{SID, TurboFixture, turbo_cfg, turbo_test_actor};
    use super::*;
    use codync_mem::cache_ttl::Source;
    #[cfg(unix)]
    use std::{
        fs,
        path::{Path, PathBuf},
    };

    #[cfg(unix)]
    const SAVED_SETTINGS: &str = r#"{"theme":"system"}"#;
    #[cfg(unix)]
    const ACTIVE_SETTINGS: &str = r#"{"theme":"dark"}"#;
    #[cfg(unix)]
    const USER_SETTINGS: &str = r#"{"theme":"light"}"#;

    #[test]
    fn a_server_deferral_is_counted_once_for_a_failed_reopen() {
        let hub = crate::chat::calls::context::tests::hub();
        report_server_deferral(&hub, &mut UnpreparedReopen::Close("not retired".into()));
        let mut reopen = UnpreparedReopen::Retire {
            reason: Retired::SessionNotClosed,
            deferred_lock_retry: None,
            server_deferral_reported: false,
        };
        report_server_deferral(&hub, &mut reopen);
        report_server_deferral(&hub, &mut reopen);
        let events = hub.analytics.take_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["event"], "session_reopen_deferred_for_server");
    }

    #[cfg(unix)]
    async fn locked_settings() -> (TurboFixture, PathBuf) {
        crate::agent::init_runtime();
        let temp = std::env::temp_dir().join(format!("codync-test-locks-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&temp).unwrap();
        let dir = dunce::canonicalize(&temp).unwrap();
        let locked = dir.join("settings.json");
        fs::write(&locked, SAVED_SETTINGS).unwrap();
        (start_with_locked_settings(&locked).await, locked)
    }

    #[cfg(unix)]
    async fn start_with_locked_settings(locked: &Path) -> TurboFixture {
        use crate::chat::calls::context::tests::hub;
        use codync_network::Access;

        let dir = locked.parent().unwrap();
        let locks = codync_sandbox::Snapshot::take(&[locked.to_path_buf()], &[dir.to_path_buf()]).unwrap();
        let cfg = turbo_cfg("locked-settings", dir, Some("owner"), true);
        let mut fixture = turbo_test_actor(hub(), cfg, dir, Access::Ask, Some(false)).await;
        let conn = fixture.actor.conn.as_mut().unwrap();
        conn.locks = Some(Arc::new(locks));
        conn.fixture_lock_snapshot = true;
        fixture
    }

    #[cfg(unix)]
    fn assert_lock_repairs(events: &[serde_json::Value], expected: &[(&str, usize, usize)]) {
        let repairs: Vec<_> = events.iter().filter(|event| event["event"] == "sandbox_lock_restored").collect();
        assert_eq!(repairs.len(), expected.len());
        for (event, &(reason, restored, failed)) in repairs.into_iter().zip(expected) {
            let properties = &event["properties"];
            assert_eq!(properties["count"], restored);
            assert_eq!(properties["failed"], failed);
            assert_eq!(properties["backend"], codync_sandbox::backend().as_str());
            assert_eq!(properties["reason"], reason);
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_idle_exit_keeps_the_users_settings_edit_after_a_turn() {
        for done in [Ok(json!({"stopReason": "end_turn"})), Err(anyhow::anyhow!("turn failed"))] {
            let (mut fixture, locked) = locked_settings().await;
            let actor = &mut fixture.actor;
            let conn = actor.conn.as_mut().unwrap();
            conn.sessions.load = false;
            conn.sessions.resume = false;
            conn.sessions.tasks = true;
            actor.turn = Some(1);
            fs::write(&locked, ACTIVE_SETTINGS).unwrap();
            let (done_tx, _done_rx) = tokio::sync::mpsc::unbounded_channel();
            actor.turn_ended(done, &done_tx).await;

            assert!(actor.turn.is_none());
            assert!(actor.conn.is_some(), "the agent cannot reopen its session");
            assert_eq!(fs::read_to_string(&locked).unwrap(), SAVED_SETTINGS);
            fs::write(&locked, USER_SETTINGS).unwrap();
            actor.on_incoming(Some(Incoming::Closed { stderr_tail: String::new() })).await;

            assert!(actor.conn.is_none());
            assert_eq!(fs::read_to_string(&locked).unwrap(), USER_SETTINGS);
            assert_lock_repairs(&actor.hub.analytics.take_events(), &[("turn_ended", 1, 0)]);
            let entries = actor.hub.store.history(&actor.cfg.id, i64::MAX, 10).unwrap();
            let notices: Vec<_> = entries
                .iter()
                .filter(|e| {
                    e.kind == "notice" && e.data["text"].as_str().is_some_and(|t| t.starts_with("The sandbox "))
                })
                .collect();
            let [notice] = notices.as_slice() else { panic!("only turn cleanup posts a notice") };
            assert_eq!(notice.data["style"], "info");
            assert!(notice.data.get("side").is_none());
            let text = notice.data["text"].as_str().unwrap();
            assert!(text.contains("settings.json") && !text.contains(ACTIVE_SETTINGS));
            fs::remove_dir_all(locked.parent().unwrap()).unwrap();
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_exit_or_stop_during_a_turn_restores_locked_settings() {
        for (stop, reason) in [(false, "agent_exit"), (true, "agent_stopped")] {
            let (mut fixture, locked) = locked_settings().await;
            let actor = &mut fixture.actor;
            actor.turn = Some(1);
            fs::write(&locked, ACTIVE_SETTINGS).unwrap();
            if stop {
                actor.kill_agent().await;
            } else {
                actor.on_incoming(Some(Incoming::Closed { stderr_tail: String::new() })).await;
            }

            assert!(actor.conn.is_none());
            assert_eq!(fs::read_to_string(&locked).unwrap(), SAVED_SETTINGS);
            assert_lock_repairs(&actor.hub.analytics.take_events(), &[(reason, 1, 0)]);
            fs::remove_dir_all(locked.parent().unwrap()).unwrap();
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_exit_queued_after_a_failed_reopen_restores_locked_files() {
        let (mut fixture, locked) = locked_settings().await;
        let actor = &mut fixture.actor;
        let conn = actor.conn.as_mut().unwrap();
        fs::write(&locked, ACTIVE_SETTINGS).unwrap();
        conn.unprepared_reopen = Some(UnpreparedReopen::Retire {
            reason: Retired::SessionNotClosed,
            deferred_lock_retry: None,
            server_deferral_reported: false,
        });
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        conn.rx = rx;
        tx.send(Incoming::Closed { stderr_tail: "exited during close".into() }).unwrap();

        assert!(actor.retire_unprepared_reopen().await, "the dead agent no longer holds the reopen");
        assert!(actor.conn.is_none());
        assert_eq!(actor.exit_tail.as_deref(), Some("exited during close"), "the drain handled Closed");
        assert_eq!(actor.session_id.as_deref(), Some(SID), "the saved session remains available for a retry");
        assert_eq!(fs::read_to_string(&locked).unwrap(), SAVED_SETTINGS);
        assert!(actor.retire_unprepared_reopen().await);
        assert_lock_repairs(&actor.hub.analytics.take_events(), &[("failed_reopen", 1, 0)]);
        fs::remove_dir_all(locked.parent().unwrap()).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn settings_edited_between_guarded_attempts_survive_the_next_cleanup() {
        let (mut fixture, locked) = locked_settings().await;
        let actor = &mut fixture.actor;
        actor.conn.as_mut().unwrap().unprepared_reopen = Some(UnpreparedReopen::Close(SID.into()));
        fs::write(&locked, ACTIVE_SETTINGS).unwrap();

        assert!(actor.retire_unprepared_reopen().await);
        assert!(actor.conn.is_none(), "the repaired reopen must not leave a reusable guarded process");
        assert_eq!(actor.session_id.as_deref(), Some(SID));
        assert_eq!(fs::read_to_string(&locked).unwrap(), SAVED_SETTINGS);
        assert_lock_repairs(&actor.hub.analytics.take_events(), &[("failed_reopen", 1, 0)]);

        fs::write(&locked, USER_SETTINGS).unwrap();
        fixture.release_search_path();
        let mut retry = start_with_locked_settings(&locked).await;
        let actor = &mut retry.actor;
        actor.conn.as_mut().unwrap().unprepared_reopen = Some(UnpreparedReopen::Close(SID.into()));
        fs::write(&locked, ACTIVE_SETTINGS).unwrap();
        assert!(actor.retire_unprepared_reopen().await);
        assert!(actor.conn.is_none());
        assert_eq!(fs::read_to_string(&locked).unwrap(), USER_SETTINGS);
        assert_lock_repairs(&actor.hub.analytics.take_events(), &[("failed_reopen", 1, 0)]);
        fs::remove_dir_all(locked.parent().unwrap()).unwrap();
    }

    #[cfg(unix)]
    fn work_update(update: &serde_json::Value) -> Incoming {
        work_update_in("loaded", update)
    }

    #[cfg(unix)]
    fn work_update_in(session: &str, update: &serde_json::Value) -> Incoming {
        Incoming::Update(codync_agent::events::Update::parse(&json!({"sessionId": session, "update": update})))
    }

    #[cfg(unix)]
    fn work_started() -> Incoming {
        work_update(&json!({"sessionUpdate": "async_task_spawned", "asyncTaskId": "build", "taskType": "shell"}))
    }

    #[cfg(unix)]
    fn work_completed() -> Incoming {
        work_update(&json!({"sessionUpdate": "async_task_state_update", "asyncTaskId": "build", "state": "completed"}))
    }

    #[cfg(unix)]
    fn reply_started() -> Incoming {
        work_update(&json!({"sessionUpdate": "async_task_spawned", "asyncTaskId": "reply", "taskType": "turn"}))
    }

    #[cfg(unix)]
    fn reply_completed() -> Incoming {
        work_update(&json!({"sessionUpdate": "async_task_state_update", "asyncTaskId": "reply", "state": "completed"}))
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn guarded_retirement_keeps_a_sibling_reply_alive() {
        let (mut fixture, locked) = locked_settings().await;
        let actor = &mut fixture.actor;
        assert!(actor.conn.as_ref().unwrap().sessions.reopen().is_some());
        actor.on_incoming(Some(reply_started())).await;
        assert!(actor.turn.is_none() && actor.runs_in_background());

        actor.retire_locked().await;
        assert!(actor.conn.is_some(), "the independent reply still holds the agent");

        actor.on_incoming(Some(reply_completed())).await;
        assert!(!actor.runs_in_background());
        actor.retire_locked().await;
        assert!(actor.conn.is_none(), "the next turn needs a fresh launch snapshot");
        fs::remove_dir_all(locked.parent().unwrap()).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn failed_reopen_closes_after_its_own_work_and_reply_end_even_with_a_live_sibling() {
        let (mut fixture, locked) = locked_settings().await;
        let actor = &mut fixture.actor;
        let conn = actor.conn.as_mut().unwrap();
        conn.locks = None;
        conn.unprepared_reopen = Some(UnpreparedReopen::Close(SID.into()));
        conn.loaded.insert("loaded".into(), Instant::now());
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        conn.rx = rx;
        let started = json!({"sessionUpdate": "async_task_spawned", "asyncTaskId": "build", "taskType": "shell"});
        let ended = json!({"sessionUpdate": "async_task_state_update", "asyncTaskId": "build", "state": "completed"});
        tx.send(work_update_in(SID, &started)).unwrap();
        tx.send(work_started()).unwrap();
        assert!(!actor.retire_unprepared_reopen().await, "the buffered job holds its session open");
        assert!(!fs::read_to_string(&fixture.log).unwrap().contains("session/close"));

        let reply = json!({"sessionUpdate": "async_task_spawned", "asyncTaskId": "reply", "taskType": "turn"});
        actor.on_incoming(Some(work_update_in(SID, &reply))).await;
        assert!(actor.turn.is_none(), "the unprepared session's reply must not take the thread's turn");
        actor.on_incoming(Some(work_update_in(SID, &ended))).await;
        assert!(!actor.retire_unprepared_reopen().await, "the reply still holds the same session open");
        assert!(!fs::read_to_string(&fixture.log).unwrap().contains("session/close"));

        let reply_ended =
            json!({"sessionUpdate": "async_task_state_update", "asyncTaskId": "reply", "state": "completed"});
        actor.on_incoming(Some(work_update_in(SID, &reply_ended))).await;
        actor.idle_checked = Instant::now().checked_sub(check_every()).unwrap();
        actor.release_idle().await;
        let conn = actor.conn.as_ref().expect("keep the sibling job's agent");
        assert!(conn.unprepared_reopen.is_none());
        assert!(conn.loaded.contains_key("loaded"));
        let runtime = actor.hub.runtime(&actor.cfg.id);
        let [remaining] = runtime.background.as_slice() else { panic!("only the sibling job remains") };
        assert_eq!(remaining.session(), Some("loaded"));
        assert_eq!(remaining.task.id, "build");
        let calls = fs::read_to_string(&fixture.log).unwrap();
        let closes: Vec<serde_json::Value> = calls
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .filter(|call: &serde_json::Value| call["method"] == "session/close")
            .collect();
        let [close] = closes.as_slice() else { panic!("only one close is needed") };
        assert_eq!(close["params"]["sessionId"], SID);
        actor.kill_agent().await;
        fs::remove_dir_all(locked.parent().unwrap()).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn failed_reopen_cleanup_preserves_the_ready_threads_buffered_reply() {
        const FAILED: &str = "unprepared-workflow-session";
        for guarded in [false, true] {
            let (mut fixture, locked) = locked_settings().await;
            let actor = &mut fixture.actor;
            let conn = actor.conn.as_mut().unwrap();
            if !guarded {
                conn.locks = None;
            }
            conn.loaded.insert(SID.into(), Instant::now());
            conn.loaded.insert("loaded".into(), Instant::now());
            conn.unprepared_reopen = Some(UnpreparedReopen::Close(FAILED.into()));
            actor.turn_session = None;
            if guarded {
                actor.on_incoming(Some(work_started())).await;
                assert!(!actor.retire_unprepared_reopen().await, "the sibling job holds the guarded agent");
                actor.on_incoming(Some(work_completed())).await;
                assert!(matches!(
                    actor.conn.as_ref().unwrap().unprepared_reopen,
                    Some(UnpreparedReopen::Retire { reason: Retired::SandboxReopenClosed, .. })
                ));
                fs::write(&locked, ACTIVE_SETTINGS).unwrap();
            }

            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            actor.conn.as_mut().unwrap().rx = rx;
            let (done_tx, mut done_rx) = tokio::sync::mpsc::unbounded_channel();
            actor.done_tx = Some(done_tx.clone());
            let started = json!({"sessionUpdate": "async_task_spawned", "asyncTaskId": "reply", "taskType": "turn"});
            let ended =
                json!({"sessionUpdate": "async_task_state_update", "asyncTaskId": "reply", "state": "completed"});
            let chunk =
                |text: &str| json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}});
            for update in [
                work_update_in(SID, &started),
                reply_started(),
                work_update_in(SID, &chunk("Ready reply")),
                work_update_in("loaded", &chunk("sibling reply")),
                work_update_in(FAILED, &chunk("unprepared reply")),
                reply_completed(),
                work_update_in(SID, &chunk(" survived.")),
                work_update_in(SID, &ended),
            ] {
                tx.send(update).unwrap();
            }

            let cleanup_finished = actor.retire_unprepared_reopen().await;
            let still_connected = actor.conn.is_some();
            let done = done_rx.try_recv().expect("the ready session's end completes its own reply");
            assert!(done_rx.try_recv().is_err(), "the sibling end must not also complete the turn");
            let closes = fs::read_to_string(&fixture.log).unwrap();
            assert_eq!(closes.matches("session/close").count(), 1);
            assert!(closes.contains(FAILED));
            actor.turn_ended(done, &done_tx).await;

            let entries = actor.hub.store.history(&actor.cfg.id, i64::MAX, 10).unwrap();
            let replies: Vec<_> = entries.iter().filter(|e| e.kind == "agent").collect();
            let [reply] = replies.as_slice() else { panic!("only the ready thread's reply belongs here") };
            assert_eq!(reply.data["text"], "Ready reply survived.");
            assert_eq!(reply.data["final"], true);
            assert!(still_connected && !cleanup_finished, "let the ready turn finish before releasing its agent");
            assert!(actor.turn.is_none());
            if guarded {
                assert!(actor.conn.is_none());
                assert_eq!(fs::read_to_string(&locked).unwrap(), SAVED_SETTINGS);
            } else {
                assert!(actor.conn.is_some(), "the sibling session remains reusable");
                actor.kill_agent().await;
            }
            fs::remove_dir_all(locked.parent().unwrap()).unwrap();
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn failed_reopen_cleanup_saves_two_ready_replies_and_reports_only_the_first() {
        use super::super::test_support::hold_task_reports;
        use crate::chat::{calls::context::tests::bot, work};

        const FIRST: &str = "The task finished.";
        const SECOND: &str = "A separate update.";
        for (guarded, late) in [(false, false), (true, false), (false, true), (true, true)] {
            let (mut fixture, locked) = locked_settings().await;
            let actor = &mut fixture.actor;
            let hub = actor.hub.clone();
            hub.store.save_bot(&bot("owner", "Owner", &actor.cfg.cwd)).unwrap();
            hub.store.save_bot(&actor.cfg).unwrap();
            work::put_working_for_test(&hub.store, "owner", &actor.cfg.id);
            let talk = hold_task_reports(&hub, &actor.cfg);
            let _commands = hub.attach_bot_with_turn_for_test(&actor.cfg.id, actor.thread_turn.clone());

            let conn = actor.conn.as_mut().unwrap();
            if !guarded {
                conn.locks = None;
            }
            conn.sessions.tasks = true;
            conn.loaded.insert(SID.into(), Instant::now());
            conn.unprepared_reopen = Some(UnpreparedReopen::Close("unprepared".into()));
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            conn.rx = rx;
            let (done_tx, mut done_rx) = tokio::sync::mpsc::unbounded_channel();
            actor.done_tx = Some(done_tx.clone());

            let reply = |id: &str, text: &str| {
                for update in [
                    json!({"sessionUpdate": "async_task_spawned", "asyncTaskId": id, "taskType": "turn"}),
                    json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}),
                    json!({"sessionUpdate": "async_task_state_update", "asyncTaskId": id, "state": "completed"}),
                ] {
                    tx.send(work_update_in(SID, &update)).unwrap();
                }
            };
            reply("first", FIRST);
            let finished = if late {
                use codync_agent::acp::{Acp, ELICITATION};

                let (echo, mut requests) = Acp::spawn("cat", &actor.cfg.cwd, &[]).unwrap();
                let question = echo.send(ELICITATION, json!({"sessionId": SID})).await.unwrap();
                tx.send(requests.recv().await.unwrap()).unwrap();
                let mut inbox = ReopenInbox::default();
                let result = actor.cleanup_failed_reopen(ReopenServerProbe::Live, &mut inbox).await;
                assert!(inbox.completed_reply.is_some() && inbox.requests.len() == 1);
                assert!(actor.conn.as_ref().unwrap().rx.is_empty());
                let mut finish = std::pin::pin!(actor.finish_reopen_inbox(inbox));
                tokio::select! {
                    biased;
                    () = &mut finish => panic!("the answer must wait for the ACP writer"),
                    () = std::future::ready(()) => reply("second", SECOND),
                }
                finish.await;
                assert_eq!(question.response().await.unwrap(), crate::agent::elicitation::decline());
                echo.kill().await;
                result.is_ok()
            } else {
                reply("second", SECOND);
                actor.retire_unprepared_reopen().await
            };
            assert!(!finished, "the last reply still needs to finish normally");
            assert!(hub.has_actor(&actor.cfg.id), "finishing the first reply must not stop the thread");
            let first_reports = hub.groups.reports_for_test(&talk, "owner");
            let [first_report] = first_reports.as_slice() else { panic!("expected the first task report") };
            assert_eq!(first_report.task, "i1");
            assert_eq!(first_report.outcome.as_deref(), Ok(FIRST));
            let done = done_rx.try_recv().expect("the last completion follows the normal done path");
            actor.turn_ended(done, &done_tx).await;

            let entries = hub.store.history(&actor.cfg.id, i64::MAX, 10).unwrap();
            let replies: Vec<_> = entries.iter().filter(|e| e.kind == "agent" && e.data["final"] == true).collect();
            assert_eq!(replies.iter().map(|e| e.data["text"].as_str().unwrap()).collect::<Vec<_>>(), [FIRST, SECOND]);
            assert!(replies[0].turn < replies[1].turn);
            assert_eq!(hub.groups.reports_for_test(&talk, "owner").len(), 1, "the second reply is not a task report");
            assert!(done_rx.try_recv().is_err(), "neither completion is handled twice");
            actor.kill_agent().await;
            fs::remove_dir_all(locked.parent().unwrap()).unwrap();
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_closed_guarded_reopen_waits_for_live_work_without_reopening_any_session() {
        let (mut fixture, locked) = locked_settings().await;
        let actor = &mut fixture.actor;
        // The fixture models the launch snapshot without requiring a real OS sandbox.
        actor.cfg.plan = false;
        let conn = actor.conn.as_mut().unwrap();
        conn.unprepared_reopen = Some(UnpreparedReopen::Close(SID.into()));
        conn.loaded.insert("loaded".into(), Instant::now());
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        conn.rx = rx;
        tx.send(work_started()).unwrap();
        fs::write(&locked, ACTIVE_SETTINGS).unwrap();

        assert!(!actor.retire_unprepared_reopen().await);
        assert!(actor.runs_in_background());
        assert_eq!(fs::read_to_string(&locked).unwrap(), SAVED_SETTINGS, "repair even when the process stays");
        actor.set_session(Some("other"), Some("not loaded"));
        for slot in [None, Some("other")] {
            let error = actor.ensure_turn_session(slot).await.unwrap_err();
            assert_eq!(error.to_string(), REOPEN_BUSY);
        }
        actor.set_session(Some("open"), Some("loaded"));
        actor.ensure_turn_session(Some("open")).await.unwrap();
        assert_eq!(actor.turn_session.as_deref(), Some("loaded"), "loaded sessions still work");
        let calls = fs::read_to_string(&fixture.log).unwrap();
        assert_eq!(calls.matches("session/close").count(), 1);
        assert!(!calls.contains("session/load") && !calls.contains("session/resume"));

        fs::write(&locked, ACTIVE_SETTINGS).unwrap();
        actor.turn = Some(1); // The actor can drain the inbox during setup, before sending a prompt.
        tx.send(work_completed()).unwrap();
        assert!(actor.retire_unprepared_reopen().await);
        assert!(actor.conn.is_none());
        assert!(!actor.runs_in_background(), "the completion was applied before retirement");
        assert_eq!(fs::read_to_string(&locked).unwrap(), SAVED_SETTINGS);
        assert_lock_repairs(
            &actor.hub.analytics.take_events(),
            &[("failed_reopen", 1, 0), ("failed_reopen_work_ended", 1, 0)],
        );
        fs::remove_dir_all(locked.parent().unwrap()).unwrap();
    }

    #[cfg(unix)]
    async fn defer_reopen_with_work(actor: &mut Actor, locked: &Path) {
        actor.conn.as_mut().unwrap().unprepared_reopen = Some(UnpreparedReopen::Close(SID.into()));
        actor.on_incoming(Some(work_started())).await;
        fs::write(locked, ACTIVE_SETTINGS).unwrap();
        assert!(!actor.retire_unprepared_reopen().await);
        assert_eq!(fs::read_to_string(locked).unwrap(), SAVED_SETTINGS);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stopping_live_work_after_deferred_reopen_cleanup_still_restores_settings() {
        for force in [false, true] {
            let (mut fixture, locked) = locked_settings().await;
            let actor = &mut fixture.actor;
            defer_reopen_with_work(actor, &locked).await;
            assert!(actor.runs_in_background());
            fs::write(&locked, ACTIVE_SETTINGS).unwrap();
            if force {
                actor.kill_agent().await;
            } else {
                actor.stop(None).await;
            }

            assert!(actor.conn.is_none());
            assert!(!actor.runs_in_background());
            assert_eq!(fs::read_to_string(&locked).unwrap(), SAVED_SETTINGS);
            assert_lock_repairs(
                &actor.hub.analytics.take_events(),
                &[("failed_reopen", 1, 0), ("failed_reopen", 1, 0)],
            );
            fs::remove_dir_all(locked.parent().unwrap()).unwrap();
        }
    }

    #[cfg(unix)]
    async fn check_idle_retirement(actor: &mut Actor) {
        actor.idle_checked = Instant::now().checked_sub(check_every()).unwrap();
        actor.release_idle().await;
        assert!(actor.conn.is_none(), "the idle check retired the agent");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn idle_retirement_after_a_failed_reopen_preserves_the_users_edit() {
        let (mut fixture, locked) = locked_settings().await;
        let actor = &mut fixture.actor;
        // The fixture supplies the launch snapshot in place of an OS sandbox.
        actor.cfg.plan = false;
        actor.cfg.plain = true;
        actor.cfg.mode = Some("unlisted-mode".into());
        actor
            .hub
            .store
            .kv_set_json(
                "work.owner",
                &json!([{
                    "id": "prior", "title": "Prior task", "brief": "Prior task", "status": "stopped",
                    "order": 1, "createdAt": 1, "startedAt": 2, "thread": actor.cfg.id, "source": {"kind": "user"},
                    "startedBy": {"client": "test-app", "label": "Test app", "level": "ask"},
                }]),
            )
            .unwrap();
        assert_eq!(crate::chat::work::access_of(&actor.hub, &actor.cfg), codync_network::Access::Ask);
        let conn = actor.conn.as_mut().unwrap();
        let reopen = conn.sessions.reopen().unwrap().method();
        conn.loaded.insert("loaded".into(), Instant::now());
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        conn.rx = rx;
        tx.send(work_started()).unwrap();
        fs::write(&locked, ACTIVE_SETTINGS).unwrap();

        let error = actor.ensure_turn_session(None).await.unwrap_err();
        assert!(error.to_string().contains("no mode careful enough"));
        let calls = fs::read_to_string(&fixture.log).unwrap();
        assert_eq!(calls.matches(reopen).count(), 1);
        assert_eq!(calls.matches("session/close").count(), 1);
        assert!(actor.conn.is_some() && actor.runs_in_background(), "the sibling job still holds the agent");
        assert_eq!(fs::read_to_string(&locked).unwrap(), SAVED_SETTINGS);

        actor.on_incoming(Some(reply_started())).await;
        fs::write(&locked, ACTIVE_SETTINGS).unwrap();
        actor.on_incoming(Some(work_completed())).await;
        assert!(actor.runs_in_background(), "the sibling reply is still working");
        assert_eq!(fs::read_to_string(&locked).unwrap(), ACTIVE_SETTINGS);
        actor.on_incoming(Some(reply_completed())).await;
        assert!(!actor.runs_in_background());
        assert_eq!(fs::read_to_string(&locked).unwrap(), SAVED_SETTINGS);

        fs::write(&locked, USER_SETTINGS).unwrap();
        check_idle_retirement(actor).await;

        assert_eq!(actor.session_id.as_deref(), Some(SID));
        assert_eq!(fs::read_to_string(&locked).unwrap(), USER_SETTINGS);
        let events = actor.hub.analytics.take_events();
        assert_lock_repairs(&events, &[("failed_reopen", 1, 0), ("failed_reopen_work_ended", 1, 0)]);
        let retired: Vec<_> = events.iter().filter(|event| event["event"] == "agent_retired").collect();
        assert_eq!(retired.len(), 1);
        assert_eq!(retired[0]["properties"]["reason"], "sandbox_reopen_closed");
        fs::remove_dir_all(locked.parent().unwrap()).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_idle_exit_after_deferred_reopen_cleanup_does_not_restore_again() {
        let (mut fixture, locked) = locked_settings().await;
        let actor = &mut fixture.actor;
        defer_reopen_with_work(actor, &locked).await;

        fs::write(&locked, ACTIVE_SETTINGS).unwrap();
        actor.on_incoming(Some(work_completed())).await;
        assert!(!actor.runs_in_background());
        assert_eq!(fs::read_to_string(&locked).unwrap(), SAVED_SETTINGS);
        fs::write(&locked, USER_SETTINGS).unwrap();
        actor.turn = Some(1); // Setup hasn't selected a session or sent a prompt.
        actor.turn_session = None;
        actor.on_incoming(Some(Incoming::Closed { stderr_tail: String::new() })).await;
        assert!(actor.conn.is_none());
        assert_eq!(fs::read_to_string(&locked).unwrap(), USER_SETTINGS);
        assert_lock_repairs(
            &actor.hub.analytics.take_events(),
            &[("failed_reopen", 1, 0), ("failed_reopen_work_ended", 1, 0)],
        );
        fs::remove_dir_all(locked.parent().unwrap()).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn exiting_during_an_independent_reply_after_deferred_cleanup_restores_settings() {
        let (mut fixture, locked) = locked_settings().await;
        let actor = &mut fixture.actor;
        actor.conn.as_mut().unwrap().unprepared_reopen = Some(UnpreparedReopen::Close(SID.into()));
        actor.on_incoming(Some(reply_started())).await;
        fs::write(&locked, ACTIVE_SETTINGS).unwrap();
        assert!(!actor.retire_unprepared_reopen().await);
        assert!(actor.hub.runtime(&actor.cfg.id).independent_reply);
        assert_eq!(fs::read_to_string(&locked).unwrap(), SAVED_SETTINGS);

        fs::write(&locked, ACTIVE_SETTINGS).unwrap();
        actor.on_incoming(Some(Incoming::Closed { stderr_tail: String::new() })).await;
        assert!(actor.conn.is_none());
        assert!(!actor.runs_in_background());
        assert_eq!(fs::read_to_string(&locked).unwrap(), SAVED_SETTINGS);
        assert_lock_repairs(&actor.hub.analytics.take_events(), &[("failed_reopen", 1, 0), ("agent_exit", 1, 0)]);
        fs::remove_dir_all(locked.parent().unwrap()).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_idle_exit_retries_failed_settings_without_undoing_user_repairs() {
        idle_cleanup_retries_failed_settings(false).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn idle_retirement_retries_failed_settings_without_undoing_user_repairs() {
        idle_cleanup_retries_failed_settings(true).await;
    }

    #[cfg(unix)]
    async fn idle_cleanup_retries_failed_settings(proactive: bool) {
        use std::os::unix::fs::PermissionsExt;

        // SAFETY: geteuid takes no arguments and cannot fail.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }

        let (mut fixture, settings) = locked_settings().await;
        let actor = &mut fixture.actor;
        let root = settings.parent().unwrap();
        let appearance_folder = root.join("appearance");
        fs::create_dir(&appearance_folder).unwrap();
        let appearance = appearance_folder.join("theme.json");
        let repaired = appearance_folder.join("layout.json");
        fs::write(&appearance, SAVED_SETTINGS).unwrap();
        fs::write(&repaired, SAVED_SETTINGS).unwrap();
        let locks = codync_sandbox::Snapshot::take(
            &[settings.clone(), appearance.clone(), repaired.clone()],
            &[root.to_path_buf()],
        )
        .unwrap();
        let conn = actor.conn.as_mut().unwrap();
        conn.locks = Some(Arc::new(locks));
        conn.unprepared_reopen = Some(UnpreparedReopen::Close(SID.into()));
        actor.on_incoming(Some(work_started())).await;
        fs::write(&settings, ACTIVE_SETTINGS).unwrap();
        fs::write(&appearance, ACTIVE_SETTINGS).unwrap();
        fs::write(&repaired, ACTIVE_SETTINGS).unwrap();
        let mode = fs::metadata(&appearance_folder).unwrap().permissions();
        fs::set_permissions(&appearance_folder, fs::Permissions::from_mode(0o500)).unwrap();

        let retired = actor.retire_unprepared_reopen().await;
        actor.on_incoming(Some(work_completed())).await;
        fs::set_permissions(&appearance_folder, mode).unwrap();
        assert!(!retired);
        assert_eq!(fs::read_to_string(&settings).unwrap(), SAVED_SETTINGS);
        assert_eq!(fs::read_to_string(&appearance).unwrap(), ACTIVE_SETTINGS);
        assert_eq!(fs::read_to_string(&repaired).unwrap(), ACTIVE_SETTINGS);

        assert!(!actor.runs_in_background());
        fs::write(&settings, USER_SETTINGS).unwrap();
        fs::write(&repaired, USER_SETTINGS).unwrap();
        if proactive {
            check_idle_retirement(actor).await;
        } else {
            actor.on_incoming(Some(Incoming::Closed { stderr_tail: String::new() })).await;
        }
        assert_eq!(fs::read_to_string(&settings).unwrap(), USER_SETTINGS);
        assert_eq!(fs::read_to_string(&appearance).unwrap(), SAVED_SETTINGS);
        assert_eq!(fs::read_to_string(&repaired).unwrap(), USER_SETTINGS);
        assert_lock_repairs(
            &actor.hub.analytics.take_events(),
            &[("failed_reopen", 1, 2), ("failed_reopen_work_ended", 0, 2), ("failed_reopen", 1, 0)],
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn closing_a_failed_reopen_without_saved_locks_keeps_the_agent_reusable() {
        for locks in [None, Some(Arc::new(codync_sandbox::Snapshot::default()))] {
            let (mut fixture, locked) = locked_settings().await;
            let actor = &mut fixture.actor;
            let conn = actor.conn.as_mut().unwrap();
            conn.locks = locks;
            conn.unprepared_reopen = Some(UnpreparedReopen::Close(SID.into()));

            assert!(actor.retire_unprepared_reopen().await);
            assert!(actor.conn.as_ref().unwrap().unprepared_reopen.is_none());
            actor.kill_agent().await;
            fs::remove_dir_all(locked.parent().unwrap()).unwrap();
        }
    }

    #[test]
    fn idle_sessions_close_one_by_one_and_an_idle_agent_stops() {
        let started = Instant::now();
        let now = started + IDLE * 4;
        let (stale, fresh) = (started + IDLE * 2, now);
        let used =
            |rows: &[(&str, Instant)]| rows.iter().map(|(s, at)| ((*s).to_owned(), *at)).collect::<HashMap<_, _>>();
        assert_eq!(
            plan(&used(&[("main", fresh), ("t1", stale)]), started, true, false, IDLE, now),
            Release::Sessions(vec!["t1".into()])
        );
        assert_eq!(plan(&used(&[("main", fresh), ("t1", stale)]), started, false, false, IDLE, now), Release::Nothing);
        let idle = Release::Agent(Retired::Idle);
        assert_eq!(plan(&used(&[("main", stale), ("t1", stale)]), started, false, false, IDLE, now), idle);
        assert_eq!(plan(&used(&[]), started, true, false, IDLE, now), idle);
        // A just-started agent isn't stopped before it had a chance to be used.
        assert_eq!(plan(&used(&[]), now, true, false, IDLE, now), Release::Nothing);
        assert_eq!(plan(&used(&[("main", fresh)]), started, true, false, IDLE, now), Release::Nothing);
    }

    #[test]
    fn a_spent_session_stops_the_agent_however_fresh_its_chat() {
        let now = Instant::now();
        let used = HashMap::from([("main".to_owned(), now), ("run".to_owned(), now)]);
        assert_eq!(plan(&used, now, false, true, IDLE, now), Release::Agent(Retired::SessionNotClosed));
    }

    #[test]
    fn a_bots_own_agent_waits_by_its_cache_and_a_threads_as_before() {
        let wait = |main, warm, life| idle_stop(main, warm, life);
        let mins = |m| Duration::from_mins(m);
        let fixed = IdleStop { timer: IdleTimer::Fixed, after: IDLE };
        let hour = Some(CacheTtl::exact(CacheTtl::ONE_HOUR, Source::Usage));
        assert_eq!(wait(true, false, hour), IdleStop { timer: IdleTimer::CacheLife, after: mins(65) });
        assert_eq!(
            wait(true, false, Some(CacheTtl::exact(CacheTtl::FIVE_MINUTES, Source::Usage))),
            IdleStop { timer: IdleTimer::CacheLife, after: mins(10) }
        );
        assert_eq!(wait(true, false, None), fixed, "an unknown cache life keeps 30 minutes");
        let warm = IdleStop { timer: IdleTimer::ResumeWarm, after: mins(10) };
        assert_eq!(wait(true, true, hour), warm, "the cache carries the next message");
        assert_eq!(wait(true, true, None), warm);
        assert_eq!(wait(false, true, hour), fixed, "threads keep theirs");
    }

    #[test]
    fn the_idle_stop_counts_from_each_sessions_last_turn() {
        let started = Instant::now();
        let after = Duration::from_mins(10);
        let used = HashMap::from([("main".to_owned(), started + Duration::from_mins(5))]);
        let at = |m| plan(&used, started, true, false, after, started + Duration::from_mins(m));
        assert_eq!(at(14), Release::Nothing);
        assert_eq!(at(15), Release::Agent(Retired::Idle));
    }

    #[test]
    fn a_keeper_restart_restarts_only_agents_with_grants() {
        assert_eq!(after_keeper(false, false, false), AfterKeeper::Nothing);
        assert_eq!(after_keeper(true, true, true), AfterKeeper::BeforeNextTurn, "resumes its session");
        assert_eq!(after_keeper(true, false, true), AfterKeeper::AfterTurn, "the running turn ends first");
        assert_eq!(after_keeper(true, false, false), AfterKeeper::Now);
    }
}
