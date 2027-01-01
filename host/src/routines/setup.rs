//! A routine whose agent needs the user (a sign-in, an install) waits for it. Running it again can't help until
//! the user acts, so its run isn't retried on its own, its scheduled fires are skipped (one goes through a day, to
//! notice a sign-in done outside Codync), and the user is told once. It runs again as soon as its login works: a
//! sign-in finished in Codync, any turn on that login that went through, the agent installed, the bot moved to
//! another agent, or the user running it or switching it back on. Also once an agent above that login in the bot's chain
//! answers, or could as the host starts, as its runs start there (`market::agent_sign_in::unneeded`, by the rule the
//! login's card goes by).
use super::{Arc, Hub, LockExt, Routine, Routines, State, Status, cancel_run, now_ms};
use crate::agent::login_profiles::Login;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// How long a waiting routine skips its scheduled fires before letting one through to look again.
pub const PROBE_EVERY_MS: i64 = 24 * 60 * 60 * 1000;

/// What the user has to do before the agent can run.
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Setup {
    SignIn,
    Install,
}

impl Setup {
    /// `error` stopped the agent until the user acts (`fallback::reason::needs_setup`): which of the two.
    pub fn of(error: &anyhow::Error) -> Option<Self> {
        if !crate::agent::fallback::reason::needs_setup(error) {
            return None;
        }
        let missing = error
            .downcast_ref::<codync_agent::acp::Failure>()
            .is_some_and(|f| f.kind == codync_agent::acp::FailureKind::NotSetUp);
        Some(if missing { Self::Install } else { Self::SignIn })
    }

    fn name(self) -> &'static str {
        match self {
            Self::SignIn => "sign_in",
            Self::Install => "install",
        }
    }
}

/// The agent a run's turn needed set up.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Need {
    pub agent: String,
    /// The login profile it ran on; none: the computer's own login.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    pub setup: Setup,
}

/// A routine waiting for its agent.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Wait {
    pub agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    pub setup: Setup,
    pub since: i64,
    /// When a scheduled fire last went through to look again.
    #[serde(default)]
    pub probed_at: Option<i64>,
    /// Scheduled fires skipped meanwhile.
    #[serde(default)]
    pub skipped: u32,
}

impl Wait {
    /// The login it waits for.
    fn login(&self) -> Login {
        Login { backend: self.agent.clone(), profile: self.profile.clone() }
    }
}

/// Why a waiting routine runs again (`routine_setup_resumed`'s `via`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Via {
    /// A sign-in finished in Codync.
    SignedIn,
    /// A turn of its agent went through, or of one above it in the bot's chain.
    Answered,
    /// The user ran it, or switched it back on.
    User,
    /// Its agent is installed now.
    Installed,
    /// Its bot moved to another agent, or no longer runs that one: also found as the host starts, its runs starting
    /// above that agent.
    AgentChanged,
}

impl Via {
    fn name(self) -> &'static str {
        match self {
            Self::SignedIn => "signed_in",
            Self::Answered => "answered",
            Self::User => "user",
            Self::AgentChanged => "agent_changed",
            Self::Installed => "installed",
        }
    }
}

/// A routine that stopped waiting, for its analytics event.
pub struct Resumed {
    pub(super) wait: Wait,
    pub(super) via: Via,
}

/// What the wire says of a waiting routine: `needsSetup` on the routine.
pub(super) fn public(wait: Option<&Wait>) -> serde_json::Value {
    wait.map_or(serde_json::Value::Null, |w| {
        json!({"agent": w.agent, "name": crate::agent::fallback::name(&w.agent), "setup": w.setup, "since": w.since})
    })
}

/// The failed run at `failed` needed `need`: its routine waits for the agent, and its scheduled work still queued
/// leaves. Whether the routine started waiting just now (else a fire let through to look again failed the same way).
pub(super) fn wait(s: &mut State, failed: usize, need: &Need, now: i64) -> bool {
    let routine_id = s.runs[failed].routine_id.clone();
    let Some(routine) = s.routines.iter_mut().find(|r| r.id == routine_id && !r.deleted) else { return false };
    let newly = match &mut routine.setup_wait {
        Some(wait) if wait.agent == need.agent && wait.profile == need.profile => {
            wait.setup = need.setup;
            false
        }
        _ => {
            routine.setup_wait = Some(Wait {
                agent: need.agent.clone(),
                profile: need.profile.clone(),
                setup: need.setup,
                since: now,
                probed_at: None,
                skipped: 0,
            });
            true
        }
    };
    // Only scheduled fires: a delivery, an MCP request or a run by hand was asked for and is still tried.
    for run in s
        .runs
        .iter_mut()
        .filter(|r| r.routine_id == routine_id && r.status == Status::Pending && r.event["source"] == "schedule")
    {
        cancel_run(run);
    }
    newly
}

/// Whether a step of the bot `cfg` (its own agent, its threads' agent, or a fallback of either) still runs the login
/// `wait` waits for: that agent, on that profile.
fn runs_login(store: &crate::store::Store, cfg: &crate::store::BotConfig, wait: &Wait) -> bool {
    use crate::agent::fallback;
    let login = wait.login();
    let runs = |chain: &crate::store::BotConfig| fallback::sign_ins(store, chain).any(|on| on == login);
    runs(cfg) || runs(&fallback::threads(cfg))
}

/// A scheduled fire of `routine` came: whether it runs. A waiting routine skips it, except once a day.
pub(super) fn lets_fire(routine: &mut Routine, now: i64) -> bool {
    let Some(wait) = &mut routine.setup_wait else { return true };
    if now - wait.probed_at.unwrap_or(wait.since) >= PROBE_EVERY_MS {
        wait.probed_at = Some(now);
        return true;
    }
    wait.skipped += 1;
    false
}

/// The notice a run that left its routine waiting posts, and its alert.
pub(super) fn notice(need: &Need) -> String {
    let agent = crate::agent::fallback::name(&need.agent);
    match need.setup {
        Setup::SignIn => format!("Routine paused: {agent} needs you to sign in. It runs again once you have."),
        Setup::Install => {
            format!("Routine paused: {agent} isn't installed on this computer. It runs again once it is.")
        }
    }
}

/// The quiet notice of a delivery that failed the same way while its routine already waits: it carries the retry
/// of that delivery, without telling the user again.
pub(super) fn waiting_notice(need: &Need) -> String {
    let agent = crate::agent::fallback::name(&need.agent);
    match need.setup {
        Setup::SignIn => format!("Routine could not finish: {agent} needs you to sign in."),
        Setup::Install => format!("Routine could not finish: {agent} isn't installed on this computer."),
    }
}

impl Routines {
    /// Run `run`'s turn failed because its agent needs `need`: the run's end reads it (`complete`). Whether its
    /// routine already waits for that login, so the user was asked already.
    pub fn needs_setup(&self, store: &crate::store::Store, run: &str, need: Need) -> bool {
        let noted = self.change(store, |s| {
            let Some(r) = s.runs.iter_mut().find(|r| r.id == run && r.status.active()) else { return Ok(false) };
            let asked = s.routines.iter().any(|routine| {
                routine.id == r.routine_id
                    && routine.setup_wait.as_ref().is_some_and(|w| w.agent == need.agent && w.profile == need.profile)
            });
            r.setup = Some(need);
            Ok(asked)
        });
        noted.unwrap_or_else(|error| {
            tracing::warn!(run, error = format!("{error:#}"), "couldn't note that a run's agent needs setup");
            false
        })
    }

    /// Agent `agent` works now on login profile `profile` (none: the computer's own login), as `via` shows:
    /// routines waiting for that login run again from their next fire.
    pub fn agent_ready(&self, store: &crate::store::Store, agent: &str, profile: Option<&str>, via: Via) {
        self.stop_waiting(store, via, |r| {
            r.setup_wait.as_ref().is_some_and(|w| w.agent == agent && w.profile.as_deref() == profile)
        });
    }

    /// `bot`'s routines that wait for a login they no longer need (`over`) run again from their next fire.
    pub fn stop_waiting_for(&self, store: &crate::store::Store, bot: &str, via: Via, over: impl Fn(&Login) -> bool) {
        self.stop_waiting(store, via, |r| r.bot_id == bot && r.setup_wait.as_ref().is_some_and(|w| over(&w.login())));
    }

    /// The bots with a routine that waits for its agent.
    pub fn waiting_bots(&self) -> std::collections::BTreeSet<String> {
        let state = self.state.locked();
        state.routines.iter().filter(|r| r.setup_wait.is_some()).map(|r| r.bot_id.clone()).collect()
    }

    /// Whether a routine of `bot`'s that is on waits for `login`.
    pub fn wait_for(&self, bot: &str, login: &Login) -> bool {
        let waits = |r: &Routine| r.setup_wait.as_ref().is_some_and(|w| w.login() == *login);
        self.state.locked().routines.iter().any(|r| r.bot_id == bot && r.enabled && !r.deleted && waits(r))
    }

    /// Ends the waits of the routines `matches` picks.
    pub(super) fn stop_waiting(&self, store: &crate::store::Store, via: Via, matches: impl Fn(&Routine) -> bool) {
        if !self.state.locked().routines.iter().any(|r| r.setup_wait.is_some() && matches(r)) {
            return;
        }
        let ended = self.change(store, |s| Ok(resume(&mut s.routines, via, &matches)));
        match ended {
            Ok(ended) => self.resumed.locked().extend(ended),
            Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't resume routines waiting for setup"),
        }
    }

    /// Waiting routines whose bot runs none of the agent they wait for any more run again, and so do those waiting
    /// for an agent that is installed now. Looked at once a minute.
    pub(super) fn check_agents(&self, hub: &Arc<Hub>, now: i64) {
        let last = self.agents_checked_at.load(std::sync::atomic::Ordering::Relaxed);
        if now - last < 60_000 {
            return;
        }
        self.agents_checked_at.store(now, std::sync::atomic::Ordering::Relaxed);
        let waiting: Vec<(String, Wait)> = self
            .state
            .locked()
            .routines
            .iter()
            .filter_map(|r| r.setup_wait.clone().map(|w| (r.bot_id.clone(), w)))
            .collect();
        let mut missing = Vec::new();
        for (bot, wait) in waiting {
            let runs_it = hub.store.bot(&bot).ok().flatten().is_some_and(|b| runs_login(&hub.store, &b.config, &wait));
            if !runs_it {
                self.stop_waiting(&hub.store, Via::AgentChanged, |r| {
                    r.bot_id == bot
                        && r.setup_wait.as_ref().is_some_and(|w| w.agent == wait.agent && w.profile == wait.profile)
                });
            } else if wait.setup == Setup::Install && !missing.contains(&wait.agent) {
                missing.push(wait.agent);
            }
        }
        if missing.is_empty() {
            return;
        }
        // Finding an agent's CLI looks through the disk.
        let hub = Arc::clone(hub);
        tokio::spawn(async move {
            for agent in missing {
                let id = agent.clone();
                if tokio::task::spawn_blocking(move || codync_agent::backends::installed(&id)).await.unwrap_or(false) {
                    hub.routines.stop_waiting(&hub.store, Via::Installed, |r| {
                        r.setup_wait.as_ref().is_some_and(|w| w.agent == agent && w.setup == Setup::Install)
                    });
                }
            }
        });
    }

    /// Reports the waits that ended since the last call.
    pub(super) fn report_resumed(&self, hub: &Hub) {
        let ended = std::mem::take(&mut *self.resumed.locked());
        for Resumed { wait, via } in ended {
            let hours = (now_ms() - wait.since) / 3_600_000;
            let p = json!({"agent": wait.agent, "setup": wait.setup.name(), "via": via.name(), "hours": hours,
                "skipped": wait.skipped});
            crate::analytics::capture(
                hub,
                crate::analytics::Event::RoutineSetupResumed,
                p.as_object().cloned().unwrap_or_default(),
            );
        }
    }
}

/// Reports a run that left its routine waiting (`probe`: a fire let through to look again, which failed the same).
pub(super) fn report_wait(hub: &Hub, need: &Need, probe: bool, attempt: u32) {
    let p = json!({"agent": need.agent, "setup": need.setup.name(), "probe": probe, "attempt": attempt});
    crate::analytics::capture(
        hub,
        crate::analytics::Event::RoutineWaitingForSetup,
        p.as_object().cloned().unwrap_or_default(),
    );
}

/// Leaves `bot` one routine, which waits for the user to sign in to `login`.
#[cfg(test)]
pub fn wait_for_test(hub: &Hub, bot: &str, login: &Login) {
    let Login { backend: agent, profile } = login.clone();
    let wait = Wait { agent, profile, setup: Setup::SignIn, since: 0, probed_at: None, skipped: 0 };
    let routine = Routine { bot_id: bot.to_owned(), setup_wait: Some(wait), ..super::tests::routine() };
    hub.routines.state.locked().routines = vec![routine];
}

/// Ends the waits of `routines` that `matches` picks.
pub(super) fn resume(routines: &mut [Routine], via: Via, matches: impl Fn(&Routine) -> bool) -> Vec<Resumed> {
    let mut ended = Vec::new();
    for routine in routines.iter_mut().filter(|r| matches(r)) {
        if let Some(wait) = routine.setup_wait.take() {
            ended.push(Resumed { wait, via });
        }
    }
    ended
}

#[cfg(test)]
mod tests {
    use super::super::{new_run, tests::routine};
    use super::*;

    fn need() -> Need {
        Need { agent: "claude".into(), profile: None, setup: Setup::SignIn }
    }

    fn failed_with_queued_fire() -> State {
        let r = routine();
        let mut failed = new_run(&r, json!({"source": "schedule"}), None);
        failed.status = Status::Failed;
        let queued = new_run(&r, json!({"source": "schedule"}), None);
        let delivery = new_run(&r, json!({"source": "webhook"}), Some("d1".into()));
        let asked = new_run(&r, json!({"source": "mcp"}), None);
        State { routines: vec![r], runs: vec![failed, queued, delivery, asked], follow_ups: Vec::new() }
    }

    #[test]
    fn a_routine_waits_once_and_its_queued_fires_leave_but_a_delivery_or_a_request_stays() {
        let mut s = failed_with_queued_fire();
        assert!(wait(&mut s, 0, &need(), 1_000), "it starts waiting");
        assert!(s.runs[1].status == Status::Cancelled, "the queued fire leaves");
        assert!(s.runs[2].status == Status::Pending, "a webhook delivery still runs its own event");
        assert!(s.runs[3].status == Status::Pending, "a run an agent asked for over MCP is still tried");
        assert!(!wait(&mut s, 0, &need(), 2_000), "failing the same way again says nothing new");
        assert_eq!(s.routines[0].setup_wait.as_ref().map(|w| w.since), Some(1_000));
    }

    #[test]
    fn a_waiting_routine_skips_its_fires_but_one_a_day() {
        let mut s = failed_with_queued_fire();
        wait(&mut s, 0, &need(), 0);
        let r = &mut s.routines[0];
        assert!(!lets_fire(r, 60_000));
        assert!(!lets_fire(r, PROBE_EVERY_MS - 1));
        assert!(lets_fire(r, PROBE_EVERY_MS), "a day on, one looks again");
        assert!(!lets_fire(r, PROBE_EVERY_MS + 60_000), "and the day counts from there");
        assert_eq!(r.setup_wait.as_ref().map(|w| w.skipped), Some(3));
        let ended =
            resume(&mut s.routines, Via::Answered, |r| r.setup_wait.as_ref().is_some_and(|w| w.agent == "claude"));
        assert_eq!(ended.len(), 1);
        assert!(lets_fire(&mut s.routines[0], PROBE_EVERY_MS + 120_000), "running again, every fire goes");
    }

    #[test]
    fn a_wait_on_a_fallback_steps_profile_holds_while_that_step_runs_it() {
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).expect("store");
        crate::agent::login_profiles::tests::insert(&store, &[("p1", "codex")]);
        let bot = |profile: Option<&str>| -> crate::store::BotConfig {
            serde_json::from_value(json!({"id": "b", "name": "B", "backend": "claude",
                "fallbacks": [{"backend": "codex", "loginProfile": profile}]}))
            .expect("bot")
        };
        let wait = Wait {
            agent: "codex".into(),
            profile: Some("p1".into()),
            setup: Setup::SignIn,
            since: 0,
            probed_at: None,
            skipped: 0,
        };
        assert!(runs_login(&store, &bot(Some("p1")), &wait), "the fallback still runs that login");
        assert!(!runs_login(&store, &bot(None), &wait), "the fallback moved to the computer's own login");
    }

    /// A routine kept waiting for an agent its runs no longer start on: its bot was moved to another (#1861), or one above
    /// it answered again.
    #[tokio::test]
    async fn a_wait_ends_once_its_bot_moves_to_another_agent_or_one_above_it_answers() {
        use crate::market::agent_sign_in::{agent_changed, answered};
        let hub = crate::chat::calls::context::tests::hub();
        let bot = |backend: &str, fallbacks: &[&str]| -> crate::store::BotConfig {
            let fallbacks: Vec<_> = fallbacks.iter().map(|agent| json!({"backend": agent})).collect();
            serde_json::from_value(json!({"id": "bot", "name": "B", "backend": backend, "fallbacks": fallbacks}))
                .expect("bot")
        };
        // Agents Codync doesn't know, so an answer changes no sign-in state, which is the process's.
        let signed_out = Login { backend: "signed-out".into(), profile: None };
        let waits_after = |change: &dyn Fn()| {
            wait_for_test(&hub, "bot", &signed_out);
            change();
            hub.routines.wait_for("bot", &signed_out)
        };
        let moved = |before: &crate::store::BotConfig, after: &crate::store::BotConfig| {
            hub.store.save_bot(after).expect("saved");
            waits_after(&|| drop(agent_changed(&hub, before, after)))
        };
        let (own, behind) = (bot("signed-out", &["last"]), bot("working", &["signed-out", "last"]));
        assert!(moved(&own, &bot("signed-out", &[])), "a change that keeps its agent");
        assert!(!moved(&own, &behind), "moved to another agent, the old one behind it");
        assert!(waits_after(&|| answered(&hub, &bot("last", &[]))), "an agent below it took the turn");
        assert!(!waits_after(&|| answered(&hub, &behind)), "the agent above it answers");
    }

    #[tokio::test]
    async fn the_look_each_minute_ends_only_waits_for_a_login_the_bot_no_longer_runs() {
        let hub = crate::chat::calls::context::tests::hub();
        let bot = json!({"id": "bot", "name": "B", "backend": "signed-out"});
        hub.store.save_bot(&serde_json::from_value(bot).expect("bot")).expect("saved");
        let waits_after_a_look = |agent: &str, now: i64| {
            let login = Login { backend: agent.into(), profile: None };
            wait_for_test(&hub, "bot", &login);
            hub.routines.check_agents(&hub, now);
            hub.routines.wait_for("bot", &login)
        };
        assert!(waits_after_a_look("signed-out", 60_000), "the bot's own agent");
        assert!(!waits_after_a_look("gone", 120_000));
    }

    #[test]
    fn a_sign_in_and_a_missing_agent_read_apart() {
        use codync_agent::acp::{Failure, FailureKind, RpcError};
        let signed_out: anyhow::Error =
            RpcError { code: codync_agent::acp::AUTH_REQUIRED, message: "x".into(), kind: None }.into();
        assert_eq!(Setup::of(&signed_out), Some(Setup::SignIn));
        assert_eq!(Setup::of(&Failure::error(FailureKind::NotSetUp, "Codex isn't set up")), Some(Setup::Install));
        assert_eq!(Setup::of(&Failure::error(FailureKind::Exited, "agent process exited")), None);
        assert_eq!(notice(&need()), "Routine paused: Claude Code needs you to sign in. It runs again once you have.");
    }
}
