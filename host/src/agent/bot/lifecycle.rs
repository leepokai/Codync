//! Idle agents give their resources back. A session unused for the agent's [`IdleStop`] is closed (a thread's
//! as soon as its turn ends); once every session is idle, or a thread's turn ends with none other open
//! or with its session left open (an agent that can't close one), the agent stops with everything it started.
//! The next message starts the agent again and reopens the session, so the conversation carries on.
//! Agents that can't reopen a session keep everything: stopping them would lose the conversation.
//! An agent whose keeper grants are gone (a cloud computer's keeper started again) starts again too, and so does one
//! whose sign-in was replaced or whose connector was edited ([`Actor::restart_stale`]).

use super::background_work::{background_work, what_holds};
use super::{Actor, Conn};
use crate::analytics::{IdleHold, IdleStop, IdleTimer, RebaseCause, Retired};
use crate::chat::work::SettleWhy;
use codync_mem::cache_ttl::CacheTtl;
use serde_json::json;
use std::collections::HashMap;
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

pub(super) fn check_every() -> Duration {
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

    /// Runs on the actor's tick: at most every [`CHECK_EVERY`], and only while the bot has no turn, nothing queued and
    /// nothing waiting on the user. A rebase due goes first (`rebase::check_rebase`). What the agent still runs keeps it.
    pub(super) async fn release_idle(&mut self) {
        if self.idle_checked.elapsed() < check_every() || !self.at_rest() {
            return;
        }
        self.idle_checked = Instant::now();
        self.tend_idle();
        // The rebase due while the bot rests goes first (the tick then starts one it queued), its agent kept for it.
        if self.check_rebase(RebaseCause::IdleTick).await {
            return;
        }
        let Some(conn) = &self.conn else { return };
        if conn.sessions.reopen().is_none() {
            return;
        }
        let after = self.idle_stop().after;
        let release = plan(&conn.loaded, conn.started, conn.sessions.close, conn.spent, after, Instant::now());
        if release == Release::Nothing {
            return;
        }
        let detached = background_work(&conn.acp).await;
        let reported = self.runs_in_background();
        if detached || reported {
            self.report_idle_held(detached).await;
        }
        let idle = release == Release::Agent(Retired::Idle);
        if idle && self.task_works() && !self.held() && !self.awaits_background().await {
            return self.settle_at_idle(reported);
        }
        if detached || reported {
            return;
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

    /// `detached`: by processes of its own, else by what it reports running inside its own.
    async fn report_idle_held(&mut self, detached: bool) {
        let Some(conn) = self.conn.as_mut() else { return };
        if !std::mem::replace(&mut conn.idle_held, true) {
            let what = if detached { what_holds(&conn.acp).await } else { IdleHold::Reported };
            crate::analytics::agent_idle_held(&self.hub, &self.cfg.backend, what);
        }
    }

    /// A thread's agent came to its idle stop while its task still works, though it waits on nothing. Either the agent
    /// stays for a server (`serves`) that began to listen only after the thread's turn ended, or the task is in no
    /// phase, which no turn's end put it in (`thread_phase_invalid`): stopping it would leave the task working with
    /// nothing behind it. The thread is asked for its report, in the same agent and session.
    fn settle_at_idle(&self, serves: bool) {
        let why = if serves {
            SettleWhy::Serving
        } else {
            tracing::warn!(bot = %self.cfg.id, "a thread's task still works at its idle stop, in no phase");
            crate::analytics::thread_phase_invalid(&self.hub, &self.cfg.backend, "idle");
            SettleWhy::Invalid
        };
        crate::chat::work::settle(&self.hub, &self.cfg, why);
    }

    /// Whether the thread's task waits on something other than its agent: a turn to go out again (a usage limit's
    /// reset, the network), a sign-in or an answer (its card's, its chat's). Asking it for its report then would only
    /// fail again, or report work that never ran.
    pub(super) fn held(&self) -> bool {
        crate::agent::fallback::resend::waits(&self.hub.store, &self.cfg.id)
            || crate::chat::rounds::waits(&self.hub, &self.cfg.id)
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

    /// Scoped agent access was turned on or off (`Cmd::ScopeChanged`): the MCP servers and tokens the agent started
    /// with are those of the other mode. With no turn in progress (even while the agent still runs work in the
    /// background after its foreground turn ended) the process stops now, so no idle process keeps the old authority:
    /// what it ran in the background goes with it (`background_lost`), an agent that can reopen its session resumes it on
    /// its next turn, and one that can't starts a new session, told the conversation so far. A turn in progress
    /// finishes under the old mode; then an agent that can reopen its session stops its process (`stop_after_turn`) and
    /// resumes the session on its next turn, and one that can't restarts as for any stale process
    /// ([`Self::restart_stale`]).
    pub(super) async fn scope_changed(&mut self) {
        let Some(conn) = &self.conn else { return };
        let reopens = conn.sessions.reopen().is_some();
        if self.turn.is_some() {
            if reopens {
                self.stop_after_turn = true;
            } else {
                self.restart_stale();
            }
        } else if reopens {
            self.kill_agent().await;
        } else {
            self.owe_recap();
            self.restart_agent().await;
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

    /// Whether the bot has no turn, nothing queued and nothing waiting on the user, and isn't being compacted; its agent
    /// may still run work.
    pub(super) fn at_rest(&self) -> bool {
        self.turn.is_none()
            && self.in_place.is_none()
            && self.queue.is_empty()
            && self.perms.is_empty()
            && self.asked.is_empty()
            && self.active_group.is_none()
            && self.active_workflow.is_none()
            && self.cancel_deadline.is_none()
            && !self.agent_compacts()
    }

    /// A thread's session is spent once its turn is. When it was the only session open and nothing waits, the agent
    /// ran just for that turn and stops with it, with everything it started; otherwise the session alone closes, so a
    /// thread doesn't hold a set of MCP servers per session until its idle stop. One the agent couldn't close (Cursor
    /// can't) goes with the agent instead, once nothing runs or waits ([`Self::stop_spent`]).
    pub(super) async fn release_spent(&mut self, sid: &str) {
        let Some(conn) = &self.conn else { return };
        if conn.sessions.reopen().is_none() {
            return;
        }
        // Settings the sandbox only puts back after a turn are taken as they are when the process starts: one that
        // lived on between turns could leave a change there the next baseline would keep.
        if conn.locks.as_ref().is_some_and(|l| !l.is_empty()) {
            self.retire(Retired::SandboxTurnEnded).await;
            return;
        }
        let alone = conn.loaded.keys().all(|s| s == sid) && self.queue.is_empty();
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
        if conn.spent && self.turn.is_none() && self.queue.is_empty() && !background_work(&conn.acp).await {
            self.retire(Retired::SessionNotClosed).await;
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
        // A server it left running keeps it (`release_idle`): any that ends with it here is a bug.
        let servers = if idle.is_some() { self.hub.dev_servers.agent_serving_commands(&self.cfg.id).await } else { 0 };
        crate::analytics::agent_retired(&self.hub, &self.cfg.backend, reason, idle.map(|stop| (stop, servers)));
        self.kill_agent().await;
    }

    /// Stops the agent's process: what it ran in the background goes with it (`background_lost`).
    pub(super) async fn kill_agent(&mut self) {
        let Some(conn) = self.conn.take() else { return };
        self.forget_row();
        conn.acp.kill().await;
        self.background_lost();
        if let Some(locks) = conn.locks {
            crate::sandbox::restore(&self.hub, &self.cfg, locks, crate::sandbox::Ran::Thread).await;
        }
    }

    /// Puts back the locked paths the agent's sandbox couldn't block (Linux) after a turn.
    pub(super) async fn restore_locked(&self) {
        if let Some(locks) = self.conn.as_ref().and_then(|c| c.locks.clone()) {
            crate::sandbox::restore(&self.hub, &self.cfg, locks, crate::sandbox::Ran::Thread).await;
        }
    }

    /// Stops an agent whose sandbox can't block writes to its locked paths (Linux without bubblewrap) after its turn:
    /// one that lived on would undo, at each turn's end, what the user changed in them since it started.
    pub(super) async fn retire_locked(&mut self) {
        if self.turn.is_none() && self.conn.as_ref().is_some_and(|c| c.puts_back() && c.sessions.reopen().is_some()) {
            self.retire(Retired::SandboxTurnEnded).await;
        }
    }

    /// Closes a session the agent can reopen when it's next needed, like one a turn failed in (see
    /// `acp::may_end_session`): the next turn reopens it instead of finding it dead.
    pub(super) async fn close_reopenable(&mut self, sid: &str) {
        if self
            .conn
            .as_ref()
            .is_some_and(|c| c.sessions.close && c.sessions.reopen().is_some() && c.loaded.contains_key(sid))
        {
            self.close_session(sid).await;
        }
    }

    /// The round this side's session was for is over (`Cmd::RoundOver`), once none of its turns runs: the session goes,
    /// out of its agent's history where that can take it out, and the agent stops, for the next round starts from new
    /// forks. One that something still runs under (a server it left) stops once that ends.
    pub(super) async fn end_round(&mut self) {
        if self.turn.is_some() {
            return;
        }
        let Some(over) = self.round_over.take() else { return };
        // The next round's first turn found the session here and started a new one.
        if self.round.is_some_and(|round| round > over) {
            return;
        }
        let session = self.session_id.clone();
        self.start_afresh();
        if let Some(sid) = session
            && self.conn.as_ref().is_some_and(Conn::deletes_sessions)
        {
            self.end_session(&sid, "session/delete").await;
        }
        let Some(conn) = self.conn.as_mut() else { return };
        if background_work(&conn.acp).await {
            conn.spent = true;
        } else {
            self.retire(Retired::RoundOver).await;
        }
    }

    /// This side's next turn starts a new session, which begins as a copy of its home's (`fork`).
    pub(super) fn start_afresh(&mut self) {
        self.forget_session();
        self.network.forget();
        self.forget_parked();
        self.drop_handoff();
    }

    async fn close_session(&mut self, sid: &str) {
        self.end_session(sid, "session/close").await;
    }

    /// Ends session `sid` by `method`, which its agent takes.
    async fn end_session(&mut self, sid: &str, method: &str) {
        let closed = self.session_request(method, json!({ "sessionId": sid })).await;
        let Some(conn) = self.conn.as_mut() else { return };
        match closed {
            Ok(_) => {
                tracing::info!(bot = %self.cfg.id, session = sid, method, "ended a session");
                conn.loaded.remove(sid);
                conn.fast_options.remove(sid);
                conn.current_model.remove(sid);
                conn.modes.remove(sid);
                conn.mode_set.remove(sid);
                conn.usage.remove(sid);
                conn.renamed.remove(sid);
                self.goal_disarmed(Some(sid));
            }
            Err(error) => {
                tracing::warn!(bot = %self.cfg.id, session = sid, method, error = format!("{error:#}"), "couldn't end a session");
                // Try again after another idle period rather than every check.
                conn.loaded.insert(sid.to_owned(), Instant::now());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codync_mem::cache_ttl::Source;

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

    /// Until 2.65.0 ten idle minutes ended a workflow, or a subagent, that a bot's own chat waited for.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_idle_chats_agent_stays_while_it_runs_work_inside_its_own_process() {
        use crate::agent::bot::queue::turbo_tests::{hears, rested};
        use crate::agent::bot::test_support::SID;
        let mut fixture = Box::pin(rested("idle-works")).await;
        let actor = &mut fixture.actor;
        let hours_ago = Instant::now().checked_sub(Duration::from_hours(3)).expect("a time");
        let idle = |actor: &mut Actor| {
            actor.idle_checked = hours_ago;
            let conn = actor.conn.as_mut().expect("the agent runs");
            conn.loaded.insert(SID.to_owned(), hours_ago);
            conn.started = hours_ago;
        };
        let review = json!({"sessionUpdate": "async_task_spawned", "asyncTaskId": "w1", "taskType": "workflow",
            "name": "review"});
        hears(actor, review).await;
        idle(actor);
        actor.release_idle().await;
        assert!(actor.conn.is_some(), "stopping it would end the workflow");

        actor.hub.set_runtime(&actor.cfg.id, |r| r.background.clear());
        idle(actor);
        actor.release_idle().await;
        assert!(actor.conn.is_none(), "nothing left to run");
        let sent = actor.hub.analytics.take_events();
        let held = sent.iter().find(|e| e["event"] == "agent_idle_held").expect("told");
        assert_eq!(held["properties"]["what"], "reported");
    }

    #[test]
    fn a_keeper_restart_restarts_only_agents_with_grants() {
        assert_eq!(after_keeper(false, false, false), AfterKeeper::Nothing);
        assert_eq!(after_keeper(true, true, true), AfterKeeper::BeforeNextTurn, "resumes its session");
        assert_eq!(after_keeper(true, false, true), AfterKeeper::AfterTurn, "the running turn ends first");
        assert_eq!(after_keeper(true, false, false), AfterKeeper::Now);
    }
}
