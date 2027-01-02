//! The bot's side of its fallback chain (`agent::fallback`). Each turn starts on the first agent, in order, that
//! isn't resting; when the agent fails for a reason that moves on, the same turn starts again on the next one, told
//! what the agents before it did. Each agent keeps its own session (`park`), so going back resumes it, with a
//! catch-up of what was said meanwhile.

mod handoff;
mod home;
mod model;
mod park;
mod resend;
mod tried;
mod view;

use view::Destination;

pub(super) use handoff::carries_session;
pub(crate) use handoff::{owe_move, owe_switch};
pub(super) use park::resume_step;
pub(crate) use park::{kept_step, leave_fallback, lost_step, on_fallback};
pub(super) use tried::{Turn as KeptTurn, unsent};

use super::background_work::background_work;
use super::held::Held;
use super::{Actor, Done, NoticeStyle};
use crate::LockExt;
use crate::agent::fallback::carry::Change;
use crate::agent::fallback::failed::Failing;
use crate::agent::fallback::{self, Reason, carry, rest};
use crate::agent::login_profiles::Login;
use crate::analytics::{Carried, Retired};
use crate::chat::memory::section;
use crate::prompt::{self, NoteKind};
use crate::store::{BotConfig, Entry, EntryKind, Lane, Store, now_ms};
use codync_agent::acp;
use codync_agent::models_chain::Family;
use serde_json::{Value, json};
use tokio::sync::mpsc;

/// What a chat line carries of a handoff for the apps to unfold, in bytes (`carry::excerpt`).
const LINE_CARRIED: usize = 8_000;
/// What a thread's next agent hears when the one before failed in a turn it began by itself.
// interface-text-ok: the agent reads it
const OWN_TURN_NOTE: &str = "The work run in the background ended, and the agent before you stopped while answering it. Check what it left and finish the task; your last message is the report.";
/// The same in a bot's own chat, whose agent also begins one for a message of another of the user's sessions.
// interface-text-ok: the agent reads it
const CHAT_OWN_TURN_NOTE: &str = "The agent before you began a turn by itself, about work it had left in the background or a message from another session, and stopped during it. Check what came of it and tell the user; your last message is the reply. If there is nothing worth telling them, return exactly (pass).";
/// The two for a turn in which that agent went on towards a goal of its session's, which the next one has no part in.
// interface-text-ok: the agent reads it
const GOAL_NOTE: &str = "The agent before you went on by itself towards a goal it had been given, and stopped during it. Check what it left and finish the task; your last message is the report.";
// interface-text-ok: the agent reads it
const CHAT_GOAL_NOTE: &str = "The agent before you went on by itself towards a goal it had been given, and stopped during it. Check what came of it and tell the user how far it got; your last message is the reply.";

/// The context window the agent on `login` last reported in `bot`'s own chat, in tokens (`note_agent_window`).
/// Deleted with the bot's other `fallback.` records.
fn agent_window_key(bot: &str, login: &str) -> String {
    format!("fallback.window.{bot}.{login}")
}

fn window(store: &Store, bot: &str, login: &str) -> Option<u64> {
    store.kv_get(&agent_window_key(bot, login)).and_then(|v| v.parse().ok())
}

/// The context window the bot's own agent (its own login, not a fallback's) last reported in its own chat.
pub(crate) fn context_window(store: &Store, cfg: &BotConfig) -> Option<u64> {
    window(store, &cfg.id, &fallback::login::of(cfg))
}

/// Records [`context_window`] as if the bot's own agent had reported it.
#[cfg(test)]
pub(crate) fn set_context_window(store: &Store, cfg: &BotConfig, size: u64) {
    store.kv_set(&agent_window_key(&cfg.id, &fallback::login::of(cfg)), &size.to_string()).expect("a test store");
}

/// What a turn needs to start again on the next agent.
#[derive(Clone)]
struct Attempt {
    lane: Lane,
    entries: Vec<String>,
    text: String,
    /// What an app wrote in `entries` is marked as read ([`Actor::agent_spoke`]).
    read: bool,
}

impl Attempt {
    fn new(lane: Lane, entries: Vec<String>, text: String) -> Self {
        Self { lane, entries, text, read: false }
    }

    /// Whether it is a turn the agent began by itself (`relay_own_turn`), also once a message joined it.
    fn own_turn(&self) -> bool {
        [OWN_TURN_NOTE, CHAT_OWN_TURN_NOTE, GOAL_NOTE, CHAT_GOAL_NOTE]
            .iter()
            .any(|note| self.text.starts_with(&own_turn_text(note)))
    }
}

fn own_turn_text(note: &str) -> String {
    prompt::note(NoteKind::ReportDue, note)
}

/// The running turn's place in the chain.
#[derive(Default)]
pub(super) struct Relay {
    /// The turn, to start again elsewhere; `None` for a hidden turn (a compaction, a resume).
    attempt: Option<Attempt>,
    /// Agents this turn already failed on, once for each time: their login (`login::of`), or a step on it
    /// (`fallback::step_key`) when the failure was its model's alone (`fallback::failed`).
    tried: Vec<String>,
    /// Agents that can't run their step as set up (no such model: that step, `fallback::step_key`; no such mode: the
    /// login): skipped, and the turn moves on, without resting them.
    skipped: Vec<String>,
    /// Agents the user had this turn leave, as nothing came from them (`silence`): it goes back to none of them.
    given_up: Vec<String>,
    /// Agents this turn left signed out, in order, whose sign-in cards are in the chat. When no agent can answer, the
    /// first one's card holds the turn's messages, of those the user hasn't signed in to since (`forget_signed_in`).
    signed_out: Vec<Login>,
    /// The next `start_turn` is this turn again, on the next agent.
    retrying: bool,
    /// The same, but on the agent the turn has (`resend_attempt`), also when one before it can answer again by now.
    stays: bool,
    /// The turn's prompt went out to one of them ([`Actor::prompt_goes_out`]).
    sent: bool,
    /// This turn's agent was already started again for it (`retry_refused_as_busy`): never twice.
    restarted: bool,
    /// This turn goes on from where it was stopped, and why (`go_on`): what is asked again is to go on, not its messages.
    pub(super) goes_on: Option<carry::Cut>,
    /// The session that agent has to reopen: without it the message fails, where any other session that can't be
    /// reopened gives way to a new one.
    pub(super) must_reopen: Option<String>,
    /// The agents that failed this turn, in order: why, and what each had done.
    failed: Vec<carry::Failed>,
    /// Evidence from the matching interrupted turn only.
    recovered: Option<String>,
    /// Why the agent just left stopped and when it comes back, for the chat line.
    stopped: Option<(Reason, Option<i64>)>,
    /// Every agent of the chain failed this turn: its failure notice says how each one is.
    exhausted: bool,
    /// The attempt failed while the computer was offline: the chain stays, and the turn waits for the network.
    offline: bool,
    /// The agent the turn moved down to needs a sign-in while one above it comes back by time alone: the turn goes
    /// back to the top then (`resend_at`), its sign-in card holding nothing.
    back_to_top: bool,
    /// The main session moved off this agent (and its session): its next turn there starts with a recap or a
    /// catch-up. Kept until the main session comes up on an agent.
    recap: Option<(String, Option<String>)>,
    /// What this chat's new session, not a fork, hears first of its home's chat (`home`), until a message carries it.
    home: Option<String>,
    /// The turn's move down the chain, told in the chat once the agent it moved to is up (`tell_moved`): a start that
    /// fails moves on again or reports the failure, and no line says an agent carried on that never started (#783). A
    /// move a failed start left untold goes on to the next turn.
    moved: Option<Moved>,
    /// This attempt's move in the chat, which shows what the agent was told once its session is up.
    line: Option<String>,
    /// This attempt carries in the user's switch (`handoff`): its line stops being pending once the prompt is out.
    pub(super) handing_off: bool,
    /// What this attempt's agent hears first after the user's handoff (`carry_in`); this turn's only.
    pub(super) carried: Option<String>,
    /// The turn's messages, held for a sign-in or sent again: a thread's task goes on past the turn (`task_goes_on`).
    pub(super) held: Option<Held>,
}

/// Whether what `carry_in` carried already tells the agent the chat's earlier messages: a thread then doesn't tell
/// them again through `work::picked_up` or `work::went_on`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum History {
    Carried,
    Untold,
}

/// A move of the turn not yet in the chat: the agent it left, why that one stopped, and the step it is on now.
struct Moved {
    from: BotConfig,
    stopped: Option<(Reason, Option<i64>)>,
    target: usize,
}

impl Relay {
    /// What the turn before knew is forgotten: a new one starts, whose messages failed on the agents `tried` already.
    fn new_turn(&mut self, tried: Vec<String>) {
        self.tried = tried;
        self.recovered = None;
        self.given_up.clear();
        self.failed.clear();
        self.signed_out.clear();
        self.stopped = None;
        self.held = None;
        self.sent = false;
        self.restarted = false;
        self.must_reopen = None;
    }

    /// What this attempt alone knew is forgotten: a new attempt, or a hidden turn, starts.
    fn new_attempt(&mut self) {
        self.exhausted = false;
        self.offline = false;
        self.back_to_top = false;
        self.carried = None;
        self.handing_off = false;
    }

    /// The attempt failed while the computer was offline (`went_offline`).
    pub(super) fn offline(&self) -> bool {
        self.offline
    }

    /// Keeps what an attempt `stopped` to go on did, for the next agent to hear (`carry_in`).
    pub(super) fn note_stopped(&mut self, stopped: carry::Failed) {
        if stopped.done.is_some() {
            self.failed.push(stopped);
        }
    }

    /// This attempt is a fallback retry of a turn that already failed on an earlier agent.
    pub(super) fn retrying_turn(&self) -> bool {
        !self.failed.is_empty()
    }
}

/// The bot as it runs on `current`'s agent with `base`'s settings, also when that agent is no longer in its chain.
pub(super) fn running(base: &BotConfig, current: &BotConfig) -> BotConfig {
    match fallback::step_of(base, &fallback::key_of(current)) {
        Some(step) => fallback::effective(base, step),
        None => fallback::on(base, &fallback::chain::own_step(current)),
    }
}

/// A settings change from `old` to `base` while the bot runs as `current`, to run as `next`: a model `settle_model`
/// put its step on (its own model resting) stays, unless the step's own model is what changed.
pub(super) fn keep_settled_model(old: &BotConfig, base: &BotConfig, current: &BotConfig, next: &mut BotConfig) {
    let login = fallback::login::of(current);
    if fallback::login::of(next) != login {
        return;
    }
    let key = fallback::key_of(current);
    let (Some(was), Some(is)) = (fallback::step_of(old, &key), fallback::step_of(base, &key)) else { return };
    let (was, is) = (fallback::effective(old, was), fallback::effective(base, is));
    if was.model == is.model && was.model_options == is.model_options {
        next.model.clone_from(&current.model);
        next.model_options.clone_from(&current.model_options);
    }
}

impl Actor {
    /// The step of the agent the bot is on (its own: 0).
    pub(super) fn step(&self) -> Option<usize> {
        fallback::step_of(&self.base, &fallback::key_of(&self.cfg))
    }

    /// Whether this turn passes over `key`, a login or a step on one (`fallback::step_key`), at `now`: it is ruled out,
    /// or failed this turn. One whose rest ended since (its limit reset, the user signed in to it) can take the turn
    /// again, but only once, so the turn ends however often agents come back.
    fn passed(&self, key: &str, now: i64) -> bool {
        let failed = self.relay.tried.iter().filter(|tried| *tried == key).count();
        self.ruled_out(key) || failed > 1 || (failed == 1 && fallback::rests(&self.hub.store, key, now))
    }

    /// Whether this turn never goes to `key`'s agent, rested or not: it can't run its step as set up (`Relay::skipped`),
    /// or the user gave it up (`Relay::given_up`).
    fn ruled_out(&self, key: &str) -> bool {
        self.relay.skipped.iter().chain(&self.relay.given_up).any(|out| out == key)
    }

    /// The first step, in order, that this turn doesn't pass over and that isn't resting. A signed-out agent rests too:
    /// the sign-in state an app last checked can be stale.
    fn next_step(&self, now: i64) -> Option<usize> {
        fallback::first_step(&self.hub.store, &self.base, now, |key| self.passed(key, now))
    }

    /// A turn the agent began by itself: no prompt of its own to send again, so the next agent is asked to check what
    /// was left and report instead. It stays this turn, so what holds it (`turn_carried`) holds the next agent too.
    pub(super) fn relay_own_turn(&mut self, towards_goal: bool) {
        self.relay.new_turn(Vec::new());
        self.relay.sent = true;
        self.relay.new_attempt();
        self.relay.line = None;
        let note = match (self.cfg.is_thread(), towards_goal) {
            (true, false) => OWN_TURN_NOTE,
            (false, false) => CHAT_OWN_TURN_NOTE,
            (true, true) => GOAL_NOTE,
            (false, true) => CHAT_GOAL_NOTE,
        };
        self.relay.attempt = Some(Attempt::new(self.lane.clone(), Vec::new(), own_turn_text(note)));
        self.keep_turn();
    }

    /// Only a cold restart lost the tool map. A live mode change or an adopted
    /// connection already carries these calls in its own attempt.
    pub(super) fn restart_prompt(&mut self, lane: &Lane, turn: Option<&tried::Turn>, prompt: String) -> String {
        self.relay.recovered = turn.and_then(|prior| prior.recover(&self.hub, lane));
        match &self.relay.recovered {
            Some(work) => format!("{work}\n\n{prompt}"),
            None => prompt,
        }
    }

    /// A turn of before the host restarted, taken over or resumed: as it was, so it can still move on.
    pub(super) fn relay_restored(&mut self, lane: &Lane, turn: Option<tried::Turn>) {
        let Some(turn) = turn else { return };
        self.turn_entries.clone_from(&turn.entries);
        self.relay.tried = turn.tried;
        self.relay.sent = !turn.unsent;
        self.relay.attempt = Some(Attempt::new(lane.clone(), turn.entries, turn.text));
    }

    /// `start_turn`, once the turn has its lane and number: picks the agent. Not for hidden turns.
    pub(super) async fn relay_turn(&mut self, lane: &Lane, entries: &[String], text: &str) {
        if !std::mem::take(&mut self.relay.retrying) {
            // The same messages again after a host restart: what they already failed on still counts (`passed`).
            let prior = tried::kept(&self.hub.store, &self.cfg.id, entries);
            let recovered = prior.as_ref().and_then(|turn| turn.recover(&self.hub, lane));
            self.relay.new_turn(prior.map(|turn| turn.tried).unwrap_or_default());
            self.relay.recovered = recovered;
        }
        self.relay.goes_on = None;
        self.relay.new_attempt();
        self.relay.line = None;
        self.relay.attempt = Some(Attempt::new(lane.clone(), entries.to_vec(), text.to_owned()));
        self.keep_turn();
        let now = now_ms();
        let stays = std::mem::take(&mut self.relay.stays);
        let target = self.step().filter(|_| stays).unwrap_or_else(|| self.pick_step(now));
        self.left_signed_out_before(target, now);
        let from = self.cfg.clone();
        let was = self.step();
        // Why it leaves that agent, read as the step is picked: its rest can end while the next one starts, and the
        // line is told only then (`tell_moved`).
        let stopped = self.relay.stopped.or_else(|| self.resting(&from, now));
        let switched = fallback::login(&self.base, target) != fallback::login::of(&from);
        if switched {
            self.switch_to(target).await;
        }
        // A move after an agent that never started (a retry, or the next turn) tells the whole move, from the agent
        // the turn first left.
        if let Some(moved) = &mut self.relay.moved {
            moved.target = target;
        } else if switched {
            self.relay.moved = Some(Moved { from, stopped, target });
        }
        // Another step on the same login is another model in the same session.
        self.settle_model(target, now).await;
        // Back up the chain, its rest over: the agent heading it, or one nearer it.
        if was.is_some_and(|w| target < w) {
            crate::analytics::agent_returned(&self.hub, &self.cfg.backend, crate::analytics::Returned::Auto);
        }
    }

    /// The step this turn starts on: the first, from the top of the chain, that isn't resting and this turn doesn't
    /// pass over. Going back to an agent whose rest ended, its usage is read again first: one still used up rests
    /// until its reset instead. When every step rests, the one that recovers first (the bot's own agent when none is
    /// left).
    fn pick_step(&mut self, now: i64) -> usize {
        while let Some(step) = self.next_step(now) {
            let login = fallback::login(&self.base, step);
            if !rest::returning(&self.hub.store, &login, now) {
                return step;
            }
            let on = fallback::effective(&self.base, step);
            let profile = Login::of(&self.hub.store, &on).profile;
            // The model it would run: another model's own limit doesn't hold the login back.
            let model = fallback::model_for(&self.hub.store, &self.base, step, now);
            let family = Family::of(&on.backend, model.as_deref());
            let resets = rest::reset_time(&self.hub.usage.locked(), &on.backend, profile.as_deref(), family, now);
            let Some(resets) = resets else {
                rest::note_return(&self.hub.store, &login, now);
                return step;
            };
            rest::record_for(&self.hub.store, &login, Reason::UsageLimit, now, Some(resets), family);
            fallback::tell_bots(&self.hub, &login);
        }
        fallback::earliest_step(&self.hub.store, &self.base, now, |key| self.passed(key, now)).unwrap_or(0)
    }

    /// Why the agent `cfg` runs on rests at `now` and until when: its login, else the model its step runs.
    fn resting(&self, cfg: &BotConfig, now: i64) -> Option<(Reason, Option<i64>)> {
        let store = &self.hub.store;
        let rest = match fallback::step_of(&self.base, &fallback::key_of(cfg)) {
            Some(step) => fallback::step_rest(store, &self.base, step, now),
            None => rest::get(store, &fallback::login::of(cfg), now),
        };
        rest.map(|r| (r.reason, Some(r.until)))
    }

    /// A message that joined the running turn (`steer`) goes with it to the next agent.
    pub(super) fn relay_joined(&mut self, entry_id: &str, text: &str) {
        if let Some(attempt) = &mut self.relay.attempt {
            attempt.entries.push(entry_id.to_owned());
            attempt.text = format!("{}\n\n{text}", attempt.text);
            attempt.read = false;
            self.keep_turn();
        }
    }

    /// The message that joined the running turn last waits as its own again (`requeue_unheard`): whoever goes on with the
    /// turn doesn't get it too.
    pub(super) fn relay_left(&mut self, entry_id: &str, text: &str) {
        let Some(attempt) = &mut self.relay.attempt else { return };
        if attempt.entries.last().is_none_or(|last| last != entry_id) {
            return;
        }
        attempt.entries.pop();
        if let Some(before) = attempt.text.strip_suffix(text).and_then(|before| before.strip_suffix("\n\n")) {
            attempt.text = before.to_owned();
        }
        // A turn that is over was let go already (`finish_turn`).
        if self.kept_turn().is_some() {
            self.keep_turn();
        }
    }

    /// The agent says or does something in this turn: it heard what the turn has, and what an app wrote there was read
    /// at the level that holds it. A turn that never gets so far may not have reached it.
    pub(super) fn agent_spoke(&mut self) {
        self.unheard.clear();
        if let Some(attempt) = self.relay.attempt.as_mut().filter(|attempt| self.cfg.is_thread() && !attempt.read) {
            attempt.read = true;
            crate::chat::work::read_apps_words(&self.hub, &attempt.entries);
        }
    }

    /// A turn (or its retry) starting on step `target`: the agents before it that rest because a bot found them
    /// signed out ask to be signed in here too.
    fn left_signed_out_before(&mut self, target: usize, now: i64) {
        let signed_out = |s: &usize| {
            rest::get(&self.hub.store, &fallback::login(&self.base, *s), now)
                .is_some_and(|r| r.reason == Reason::SignedOut)
        };
        let login = |s| Login::of(&self.hub.store, &fallback::effective(&self.base, s));
        let skipped: Vec<Login> = (0..target).filter(signed_out).map(login).collect();
        for login in skipped {
            // Asked once per turn, not at each of its attempts.
            if !self.relay.signed_out.contains(&login) {
                self.left_signed_out(&login);
            }
        }
    }

    /// `start_turn`, once the agent the turn moved to has its session: the move goes in the chat.
    pub(super) fn tell_moved(&mut self) {
        let Some(moved) = self.relay.moved.take() else { return };
        // The chain came back round to the agent the turn first left.
        if fallback::login::of(&moved.from) != fallback::login::of(&self.cfg) {
            self.relay.line = self.tell_switch(&moved.from, moved.target, moved.stopped);
        }
    }

    /// `start_turn`, once the session is up (a new one, or the agent's own resumed): sets what the agent should hear
    /// first, and puts it on the chat line of the move. The main session gets a recap of the chat in a new session or
    /// a catch-up in its own; a retried turn gets what the agents before did. Not for hidden turns.
    /// Returns whether that already told the chat's earlier messages.
    #[must_use]
    pub(super) fn carry_in(&mut self) -> History {
        let mut carried = Vec::new();
        let mut owed = None;
        let mut resumed = false;
        let mut history = History::Untold;
        if self.slot().is_none() {
            // A host restart drops `relay.recap`; what the user's switch or move owes is kept.
            let kept = self.owed();
            let recap = self.relay.recap.take().or_else(|| kept.as_ref().map(|o| (o.from.clone(), o.session.clone())));
            if let Some((agent, session)) = recap {
                // Another login of the agent reopened the session it left (the main session is still that one, not one
                // opened for this message or since): it knows the conversation already.
                let resume = kept.as_ref().filter(|o| o.resume).and_then(|o| o.session.as_deref());
                let destination = self.destination(resume);
                resumed = destination == Destination::Continuing;
                let change = kept.as_ref().map_or(Change::Agent, |o| o.change(&fallback::login::of(&self.cfg)));
                if let Some((text, told)) = self.recap(&agent, session.as_deref(), change, destination) {
                    history = told;
                    carried.push(text);
                }
                owed = kept;
            }
        }
        let user_switch = owed.as_ref().and_then(|o| o.line.clone());
        carried.extend(self.relay.recovered.clone());
        carried.extend(carry::takeover(&self.relay.failed));
        let text = (!carried.is_empty()).then(|| carried.join("\n\n"));
        let excerpt = text.as_deref().map(|t| carry::excerpt(t, LINE_CARRIED));
        // A move of the chain shows what it carried; the user's switch shows that or nothing (`handed_off`).
        let moved = self.relay.line.take().filter(|_| excerpt.is_some());
        for id in moved.iter().chain(&user_switch) {
            if let Some(mut line) = self.hub.store.entry(id) {
                line.data["agentSwitch"]["carried"] = excerpt.clone().into();
                if resumed && user_switch.as_ref() == Some(id) {
                    line.data["agentSwitch"]["resumed"] = true.into();
                }
                self.hub.set_entry(id, &line.data);
            }
        }
        // What was kept for this message is let go once the prompt went (`handed_off`).
        self.relay.handing_off = owed.is_some();
        // Not in the chat's line of what was handed over: that is this chat's own.
        let home = if self.slot().is_none() { self.relay.home.take() } else { None };
        self.relay.carried = home.into_iter().chain(text).reduce(|home, own| format!("{home}\n\n{own}"));
        history
    }

    /// What the chat calls the agent `cfg` runs, a step of the bot's chain (`fallback::called`).
    pub(super) fn called(&self, cfg: &BotConfig) -> String {
        fallback::called(&self.hub.store, &self.base, cfg)
    }

    /// What the chat calls agent `backend` on `login_profile` (the computer's own login: none).
    pub(super) fn named(&self, backend: &str, login_profile: Option<&str>) -> String {
        fallback::named(&self.hub.store, backend, login_profile)
    }

    /// The chat line for a move from the agent `from` ran on to step `target`'s, `from` having stopped for `stopped`
    /// (`carry_in` adds what the new agent was told).
    fn tell_switch(&self, from: &BotConfig, target: usize, stopped: Option<(Reason, Option<i64>)>) -> Option<String> {
        let to = self.cfg.backend.clone();
        let (from_name, to_name) = (self.called(from), self.called(&self.cfg));
        // Toward the bot's own agent, or away from one it no longer uses.
        let back = fallback::step_of(&self.base, &fallback::key_of(from)).is_none_or(|s| target < s);
        let (reason, until) = stopped.or_else(|| self.resting(from, now_ms())).unzip();
        let from = from.backend.as_str();
        let until = until.flatten();
        if !back && reason.is_none() {
            crate::analytics::fallback_reason_missing(&self.hub, from);
        }
        let label = if back { "Switched back" } else { reason.map_or("Can't answer", Reason::switch_label) };
        // interface-text-ok: only an app from before `agentSwitch` shows it, the others word the switch themselves
        let text = if back {
            format!("Back on {to_name}.")
        } else {
            let why = reason.map_or("can't answer right now", Reason::phrase);
            let when = until
                .filter(|_| reason == Some(Reason::UsageLimit))
                .map(|t| format!(" (resets {})", carry::in_words(t - now_ms())))
                .unwrap_or_default();
            format!("{from_name} {why}{when}. {to_name} carried on.")
        };
        let data = json!({
            "text": text,
            "style": "info",
            "agentSwitch": {
                "fromName": from_name, "toName": to_name, "label": label,
                "from": from, "to": to, "back": back, "reason": reason, "resetsAt": until, "carried": null,
            },
        });
        self.line(data)
    }

    /// A notice with its own fields in the running turn's lane (or the bot's own chat between turns).
    fn line(&self, data: Value) -> Option<String> {
        match self.turn {
            Some(turn) => self.add(EntryKind::Notice, turn, data).map(|e| e.id),
            None => self.main_line(&data),
        }
    }

    /// A notice with its own fields in the bot's own chat.
    fn main_line(&self, data: &Value) -> Option<String> {
        let main = Lane::main(&self.base.id);
        let entry = self.hub.add_entry(&main, EntryKind::Notice, self.hub.store.max_turn(&self.base.id), data);
        entry.map(|e| e.id)
    }

    /// The main session is left (a move to another agent, or its agent starts again and can't reopen it): the next
    /// one hears the conversation so far with this agent. A recap still owed is of an agent before it, which this one
    /// never got to answer.
    pub(super) fn owe_recap(&mut self) {
        if self.relay.recap.is_none() {
            self.relay.recap = Some((self.cfg.backend.clone(), self.session_id.clone()));
        }
    }

    /// What the agent the main session just moved to should hear first: a catch-up when it resumed its own
    /// session, a recap of the conversation when it started a new one. Only the user's messages and the bot's
    /// replies count, never from before the user last started a new session. `change`: what the user changed.
    /// Also returns whether it tells earlier messages.
    fn recap(
        &self,
        from: &str,
        from_session: Option<&str>,
        change: Change,
        destination: Destination,
    ) -> Option<(String, History)> {
        let (kind, room, text, history) = match destination {
            Destination::Continuing => return None,
            Destination::Returning(left) => {
                let room = self.agent_window().map(carry::room);
                (Carried::CatchUp, room, self.catch_up_text(left, room)?, History::Carried)
            }
            Destination::Fresh => {
                let room = match change {
                    Change::Rewind => Some(carry::rewind_room(self.agent_window())),
                    _ => self.agent_window().map(carry::room),
                };
                let kind = match change {
                    Change::Agent => Carried::Recap,
                    Change::Folder => Carried::Move,
                    Change::Model => Carried::Model,
                    Change::Mode => Carried::Mode,
                    Change::Rewind => Carried::Rewind,
                    Change::Rebase => Carried::Rebase,
                    Change::Chat => Carried::Chat,
                };
                let (text, history) = self.recap_text(&self.base.id, from, from_session, room, change, None)?;
                (kind, room, text, history)
            }
        };
        let on_profile = Login::of(&self.hub.store, &self.cfg).profile.is_some();
        crate::analytics::handoff_carried(&self.hub, &self.cfg.backend, on_profile, kind, text.len(), room.is_some());
        Some((text, history))
    }

    /// The last entry of `chat`, this bot's main chat or its home's, when the user last started a new session: no agent
    /// hears what came before it.
    fn fresh(&self, chat: &str) -> i64 {
        section::boundary(&self.hub.store, chat).unwrap_or(i64::MAX)
    }

    /// For an agent back in the session it had: what was said, and what the other agents did, since it `left`.
    fn catch_up_text(&self, left: i64, room: Option<usize>) -> Option<String> {
        let bot = &self.base.id;
        let view = self.history_view(bot, left)?;
        let ledger = self.ledger(bot, view.after);
        let bookmark = section::bookmark(&self.hub.store, &self.base, &view.entries[..view.history_len]);
        carry::catch_up(&carry::said(&view.entries), ledger.as_ref(), bookmark.as_deref(), room)
    }

    /// For an agent in a new session: the conversation so far in `chat` with agent `from` (in its session
    /// `from_session`), within `room` bytes, told as what the user `change`d. `doing`: the last progress note of a turn
    /// that goes on there. Even on a thread's first turn (no earlier completed
    /// messages yet), still emits `<handoff>` when the failing attempt left a compaction summary, open plan or ledger.
    fn recap_text(
        &self,
        chat: &str,
        from: &str,
        from_session: Option<&str>,
        room: Option<usize>,
        change: Change,
        doing: Option<&str>,
    ) -> Option<(String, History)> {
        let view::View { after: fresh, entries, history_len } = self.history_view(chat, 0)?;
        let said = carry::said(&entries);
        // The open plan and the ledger, as far back as the messages read (or since fresh on the first turn).
        let oldest = entries.first().map_or(fresh, |e| e.seq).max(fresh);
        let from = fallback::name(from);
        let summary = from_session
            .and_then(|s| self.hub.store.kv_get(&crate::chat::handoff::summary_key(chat, s)))
            .filter(|s| !s.trim().is_empty());
        let plan = self
            .hub
            .store
            .last_of_kind(&Lane::main(chat), EntryKind::Plan, oldest)
            .map(|e| crate::chat::handoff::plan_text(&e.data))
            .filter(|p| !p.trim().is_empty());
        let ledger = self.ledger(chat, oldest);
        if said.is_empty() && summary.is_none() && plan.is_none() && ledger.is_none() {
            return None;
        }
        let bookmark = section::bookmark(&self.hub.store, &self.base, &entries[..history_len]);
        let recap = carry::Recap {
            from: &from,
            summary: summary.as_deref(),
            said: &said,
            plan: plan.as_deref(),
            bookmark: bookmark.as_deref(),
            ledger: ledger.as_ref(),
            room,
            change,
            doing,
        };
        let history = if said.is_empty() { History::Untold } else { History::Carried };
        Some((recap.text(), history))
    }

    /// The ledger of what agents did in `bot`'s main chat after `after`, before this turn (`carry::ledger`).
    fn ledger(&self, bot: &str, after: i64) -> Option<prompt::Element> {
        // This turn's own calls go with the takeover (`so_far`). A room's turns are numbered apart from the main
        // chat's, and their calls aren't in it.
        let running = self.turn.filter(|_| self.lane.chat == *bot);
        let tools = self.hub.store.tools_after(&Lane::main(bot), after, running, carry::ledger::READS);
        let tools = tools.unwrap_or_else(|error| {
            tracing::warn!(bot = %bot, error = format!("{error:#}"), "couldn't read the tool calls for a handoff");
            Vec::new()
        });
        carry::ledger::Ledger::of(&tools, &self.hub.dev_servers.active(bot)).render()
    }

    /// The window this agent last reported in the bot's own chat, in tokens.
    fn agent_window(&self) -> Option<u64> {
        window(&self.hub.store, &self.base.id, &fallback::login::of(&self.cfg))
    }

    /// Keeps the window this agent reports, in tokens: what a recap for it may fill a share of (`carry::room`). The
    /// agent's last, so a model changed since counts from its next turn. Returns whether it changed.
    pub(super) fn note_agent_window(&self, size: u64) -> bool {
        if size == 0 || self.agent_window() == Some(size) {
            return false;
        }
        let key = agent_window_key(&self.base.id, &fallback::login::of(&self.cfg));
        if let Err(error) = self.hub.store.kv_set(&key, &size.to_string()) {
            tracing::warn!(bot = %self.base.id, error = format!("{error:#}"), "couldn't record the agent's window");
            return false;
        }
        true
    }

    /// What the failing attempt did (`carry::so_far`): files it changed, commands it ran, other actions, messages it
    /// sent the user and its last progress notes. Call once its streamed text is flushed (`end_seg`).
    fn so_far(&self) -> Option<String> {
        let mut tools: Vec<_> = self.tools.values().filter_map(|id| self.hub.store.entry(id)).collect();
        tools.sort_by_key(|e| e.seq);
        let notes: Vec<String> = self
            .turn_notes
            .iter()
            .filter_map(|id| self.hub.store.entry(id))
            .filter_map(|e| e.data["text"].as_str().map(str::to_owned))
            .collect();
        carry::so_far(&tools, &self.sent, &notes)
    }

    /// The turn failed with `error`: when it may move on and another agent can take it, starts it again there.
    /// Whether the turn is handled (running again, or its failure reported).
    pub(super) async fn fall_back(&mut self, error: &anyhow::Error, done_tx: &mpsc::UnboundedSender<Done>) -> bool {
        if self.stop_requested || self.routine_timed_out || self.compacting.is_some() || self.turn.is_none() {
            return false;
        }
        let reason = fallback::reason::of(error);
        if self.went_offline(reason).await {
            return false;
        }
        let Some(mut reason) = reason else {
            if !self.base.fallbacks.is_empty()
                && let Some(unread) = fallback::reason::unread(error)
            {
                crate::analytics::fallback_unread(&self.hub, &self.cfg.backend, unread);
            }
            return false;
        };
        let Some(attempt) = self.relay.attempt.clone() else {
            if !self.base.fallbacks.is_empty() {
                crate::analytics::fallback_missed(&self.hub, &self.cfg.backend, crate::analytics::Missed::NoAttempt);
            }
            return false;
        };
        let mut start_error: Option<anyhow::Error> = None;
        loop {
            let now = now_ms();
            let agent = self.cfg.backend.clone();
            let login = Login::of(&self.hub.store, &self.cfg);
            if reason == Reason::SignedOut {
                self.note_signed_out(&login);
            }
            let failed = start_error.as_ref().unwrap_or(error);
            // A model's own limit (Fable's weekly one, the login's others left; or one the chain has another model on
            // this login for): the same login goes on with its next model (`settle_model`), the login itself doesn't
            // rest.
            let on = Failing { hub: &self.hub, chain: &self.base, on: &self.cfg };
            let (passed, rest) = on.rest(reason, failed, now, |key| self.passed(key, now));
            if matches!(reason, Reason::ModelMissing | Reason::OptionRefused | Reason::ModeMissing) {
                self.relay.skipped.push(passed.clone());
            } else if reason == Reason::Silent {
                self.relay.given_up.push(passed.clone());
            }
            self.relay.tried.push(passed);
            self.keep_turn();
            let Some(next) = self.next_step(now) else {
                self.relay.exhausted = true;
                self.forget_signed_in();
                if fallback::first_step(&self.hub.store, &self.base, now, |key| self.ruled_out(key)).is_some() {
                    crate::analytics::fallback_missed(&self.hub, &agent, crate::analytics::Missed::CameBack);
                }
                // No agent answers the turn's messages: they go out again once the first one left signed out is
                // signed in (the last agent's own card holds them only when there is none, `held_for_sign_in`).
                // Unless they go out again by themselves once an agent's limit ends (`resend_at`).
                let held = self.relay.signed_out.first().filter(|_| !self.turn_entries.is_empty());
                if let Some(first) = held.filter(|_| self.resend_at().is_none()).cloned() {
                    let entries = self.turn_entries.clone();
                    self.sign_in_card(&first, &entries);
                }
                return match start_error {
                    Some(e) => {
                        self.start_failed(&e);
                        true
                    }
                    None => false,
                };
            };
            if reason == Reason::SignedOut {
                self.left_signed_out(&login);
            }
            self.report_turn(false, Some(failed), "error");
            let to = Login::of(&self.hub.store, &fallback::effective(&self.base, next));
            let on_profile = login.profile.is_some() || to.profile.is_some();
            let kind = if fallback::login(&self.base, next) == fallback::login::of(&self.cfg) {
                crate::analytics::StepKind::Model
            } else {
                crate::analytics::StepKind::Login
            };
            // Its streamed text is flushed first, so the summary holds its last note; a tool still open reads
            // "didn't finish" there, before `close_attempt` marks it failed.
            self.close_seg();
            let done = self.so_far();
            let done_bytes = done.as_ref().map_or(0, String::len);
            crate::analytics::agent_fell_back(&self.hub, &agent, on_profile, reason, kind, done_bytes);
            self.relay.failed.push(carry::Failed {
                agent: self.called(&self.cfg),
                cut: carry::Cut::Failed(reason),
                done,
            });
            self.relay.stopped = Some((reason, rest.map(|r| r.until)));
            self.close_attempt(true);
            self.relay.retrying = true;
            match self.start_turn(attempt.lane.clone(), &attempt.entries, &attempt.text, false, done_tx).await {
                Ok(()) => {
                    // No messages: what goes out is the host's note, never the user's words for memory. A room
                    // turn's are the room's, as `start_turn` reads them.
                    if attempt.entries.is_empty() {
                        self.turn_text = self.room_words();
                    }
                    return true;
                }
                Err(e) => {
                    let Some(r) = fallback::reason::of(&e) else {
                        self.start_failed(&e);
                        return true;
                    };
                    // The previous failure may have been a quota, but this startup can fail offline.
                    if self.went_offline(Some(r)).await {
                        self.start_failed(&e);
                        return true;
                    }
                    reason = r;
                    start_error = Some(e);
                }
            }
        }
    }

    /// The agent refused the turn's message as busy right after a turn that was stopped: it lost track of that one
    /// (docs/upstream-agents/kimi-code.md), and would refuse every message until it starts again. It read nothing of
    /// this one, so the same turn goes out once more, to a new process in the same session. Not where that ends work
    /// it runs or a turn it began by itself, which may be what keeps it busy, or a chat it can't reopen. Whether the
    /// turn is handled.
    pub(super) async fn retry_refused_as_busy(
        &mut self,
        error: &anyhow::Error,
        done_tx: &mpsc::UnboundedSender<Done>,
    ) -> bool {
        if !acp::refused_as_busy(error) || self.stop_requested || self.routine_timed_out || self.relay.restarted {
            return false;
        }
        let Some(conn) = self.conn.as_ref().filter(|_| self.relay.attempt.is_some()) else { return false };
        if !conn.stopped_last
            || conn.sessions.reopen().is_none()
            || self.runs_in_background()
            || background_work(&conn.acp).await
        {
            return false;
        }
        tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "the agent refused a message as busy; starting it again");
        self.relay.must_reopen.clone_from(&self.turn_session);
        let goes_on = self.relay.goes_on;
        self.close_attempt(true);
        self.retire(Retired::PromptRefused).await;
        self.relay.restarted = true;
        if let Some(cut) = goes_on {
            self.go_on(cut, done_tx).await;
        } else {
            self.resend_attempt(done_tx).await;
        }
        true
    }

    /// The turn moves past the agent on `login`, signed out: its sign-in card goes in the chat, holding no message (the
    /// next agent answers them, unless none can: `fall_back`). Signing in there brings the bot back
    /// (`fallback::signed_in`). Also when it refuses the turn again: the card of the first time is done by then.
    fn left_signed_out(&mut self, login: &Login) {
        if codync_agent::backends::harness(&login.backend).is_none() {
            return;
        }
        if !self.relay.signed_out.contains(login) {
            self.relay.signed_out.push(login.clone());
        }
        self.sign_in_card(login, &[]);
    }

    /// The agents this turn left signed out that the user signed in to since hold none of its messages: a card for one
    /// would wait for a sign-in that came already.
    fn forget_signed_in(&mut self) {
        let store = &self.hub.store;
        self.relay
            .signed_out
            .retain(|login| !rest::signed_out(store, &login.backend, login.profile.as_deref()).is_empty());
    }

    /// The messages the sign-in card of the agent this turn ended on holds: none when the card of an agent the turn
    /// left signed out holds them already (`fall_back` ran out of agents), so they go out again once.
    pub(super) fn held_for_sign_in(&self) -> &[String] {
        if self.relay.exhausted && !self.relay.signed_out.is_empty() { &[] } else { &self.turn_entries }
    }

    /// The agent this turn is on needs a sign-in (`invite_sign_in`): its messages go back to the top of the chain once
    /// an agent above it recovers by time (`back_to_top`, read by `resend_at`). Whether they do, so its card holds none.
    pub(super) fn go_back_to_top_when_ready(&mut self) -> bool {
        self.relay.back_to_top = !self.relay.exhausted && self.earlier_back_at(now_ms()).is_some();
        self.resend_at().is_some()
    }

    /// A hidden turn (a compaction, a resume) stays on its agent and isn't started again elsewhere.
    pub(super) fn hidden_turn(&mut self) {
        self.relay.attempt = None;
        self.relay.moved = None;
        self.relay.retrying = false;
        self.relay.goes_on = None;
        self.relay.new_attempt();
        self.relay.held = None;
    }

    /// The turn, stopped for another mode, goes on in a new session of the same agent, as its own keeps the mode it
    /// began in: its messages go out again with what was already done.
    pub(super) async fn hand_to_new_session(&mut self, done_tx: &mpsc::UnboundedSender<Done>) -> bool {
        let stopped = self.stopped_attempt(carry::Cut::NewMode);
        self.relay.failed.push(stopped);
        self.resend_attempt(done_tx).await
    }

    /// What the attempt stopped for `cut` did, read before it is closed (`so_far`).
    pub(super) fn stopped_attempt(&mut self, cut: carry::Cut) -> carry::Failed {
        self.close_seg();
        carry::Failed { agent: self.called(&self.cfg), cut, done: self.so_far() }
    }

    /// What the chat calls the agent that takes the running turn once this one fails for `reason`; `None` when none does.
    pub(super) fn next_agent_after(&self, reason: Reason) -> Option<String> {
        self.relay.attempt.as_ref()?;
        let now = now_ms();
        let on = Failing { hub: &self.hub, chain: &self.base, on: &self.cfg };
        let failed = on.passes_over(reason, now, |key| self.passed(key, now));
        let passed = |key: &str| key == failed || self.passed(key, now);
        let next = fallback::first_step(&self.hub.store, &self.base, now, passed)?;
        Some(self.called(&fallback::effective(&self.base, next)))
    }

    /// The running turn's messages go out again as they were, to the same agent: it did nothing with them yet. False
    /// for a hidden turn, which has none.
    pub(super) async fn resend_attempt(&mut self, done_tx: &mpsc::UnboundedSender<Done>) -> bool {
        let Some(attempt) = self.relay.attempt.clone() else { return false };
        self.close_attempt(true);
        self.relay.retrying = true;
        self.relay.stays = true;
        match self.start_turn(attempt.lane, &attempt.entries, &attempt.text, false, done_tx).await {
            Ok(()) if attempt.entries.is_empty() => self.turn_text = self.room_words(),
            Ok(()) => {}
            Err(error) => self.start_error(error, done_tx).await,
        }
        true
    }

    /// The failure notice: with a failure that moves on, a bot without fallbacks offers to add one, and a bot whose
    /// agents all failed this turn (`fall_back` ran out of them) says how each one is. It carries the turn's stop
    /// `reason` (see `stop_notice`).
    pub(super) fn failure_notice(&mut self, error: &anyhow::Error, text: &str, reason: &str) {
        let mut data = json!({"text": text, "style": NoticeStyle::Error, "stopReason": reason});
        if self.relay.offline {
            return self.offline_notice(data, text);
        }
        if crate::sandbox::fixed_in_settings(error) {
            data["sandboxSettings"] = true.into();
        }
        // Every agent rests: the turn waits for the first to recover and goes out again then (`fallback::resend`).
        // The notice says so once it joins the wait (`wait_for_reset`): one a dead host left out of it says nothing.
        let back_at = self.chain_back_at();
        let resend = back_at.filter(|at| self.hold_until(*at));
        if back_at.is_some() && resend.is_none() {
            crate::analytics::fallback_missed(&self.hub, &self.cfg.backend, crate::analytics::Missed::NotResent);
        }
        match fallback::reason::of(error) {
            Some(Reason::UsageLimit | Reason::OutOfCredits | Reason::RateLimited | Reason::Overloaded)
                if self.base.fallbacks.is_empty() =>
            {
                data["addFallback"] = true.into();
            }
            Some(_) if self.relay.exhausted && !self.base.fallbacks.is_empty() => {
                data["text"] = format!("{text}\n\n{}", self.chain_note()).into();
            }
            _ => {}
        }
        // A thread's offer to add a fallback is the user's to take, in its bot's chat; its own transcript keeps the
        // failure.
        // There it ends no turn of the bot's own: no `stopReason` (`codync-host send --wait` reads one as its end).
        if self.cfg.in_box()
            && let Some(offer) = data.as_object_mut().and_then(|d| d.remove("addFallback"))
        {
            self.add_for_user(
                EntryKind::Notice,
                json!({"text": data["text"], "style": data["style"], "addFallback": offer}),
            );
        }
        let notice = if self.active_workflow.is_some() && !self.cfg.in_box() {
            self.add_for_user(EntryKind::Notice, data).map(|entry| entry.id)
        } else {
            self.line(data)
        };
        if let Some(at) = resend {
            self.wait_for_reset(at, notice);
        }
    }

    /// How each agent of the chain is, on a line of its own, for the apps translate line by line: "No agent in this
    /// bot's list could answer:", "Claude Code: Usage limit (resets in 2 hours)", "Codex: Rate limited (back in 4 min)".
    fn chain_note(&self) -> String {
        let now = now_ms();
        let mut lines = vec!["No agent in this bot's list could answer:".to_owned()];
        lines.extend((0..fallback::steps(&self.base)).map(|s| {
            let agent = self.called(&fallback::effective(&self.base, s));
            let Some(rest) = fallback::step_rest(&self.hub.store, &self.base, s, now) else {
                return format!("{agent}: couldn't answer");
            };
            let (reason, when) = (rest.reason.switch_label(), carry::in_words(rest.until - now));
            if rest.reason == Reason::UsageLimit {
                format!("{agent}: {reason} (resets {when})")
            } else {
                format!("{agent}: {reason} (back {when})")
            }
        }));
        lines.join("\n")
    }

    /// A turn that couldn't start: on the next agent if one can take it, otherwise the failure as usual.
    pub(super) async fn start_error(&mut self, error: anyhow::Error, done_tx: &mpsc::UnboundedSender<Done>) {
        if !self.fall_back(&error, done_tx).await {
            self.start_failed(&error);
        }
    }

    /// The agent answered a turn: whatever rest it had is over, its model's too.
    pub(super) fn agent_answered(&mut self) {
        fallback::end_rest(&self.hub, &self.cfg);
    }

    /// `switchBack`: the bot's own agent again, now when idle, or for its next turn.
    pub(super) async fn switch_back(&mut self) {
        let had_room = fallback::rests_with_room(&self.hub, &self.base);
        // The user asked for it.
        fallback::end_rest(&self.hub, &self.base);
        if self.turn.is_some() {
            return;
        }
        let own = fallback::login(&self.base, 0);
        let was = self.step();
        if fallback::login::of(&self.cfg) != own {
            let from = self.cfg.clone();
            self.idle_relay();
            self.switch_to(0).await;
            self.tell_switch(&from, 0, None);
        }
        // Another model on its own login, a step of the chain or the one its own model's limit put it on.
        self.settle_model(0, now_ms()).await;
        if was != Some(0) {
            let trigger = crate::analytics::Returned::Manual { had_room };
            crate::analytics::agent_returned(&self.hub, &self.cfg.backend, trigger);
        }
    }

    /// After a settings change: forgets parked sessions of agents whose step changed or left the chain, and moves an
    /// idle bot off an agent it no longer uses.
    pub(super) async fn settle_chain(&mut self, old: &BotConfig) {
        self.forget_changed(old);
        // A model or mode the agent lacked may be one the bot no longer asks for.
        self.relay.skipped.clear();
        if self.step().is_none() && self.turn.is_none() {
            let from = self.cfg.clone();
            self.idle_relay();
            let target = self.next_step(now_ms()).unwrap_or(0);
            self.switch_to(target).await;
            self.tell_switch(&from, target, None);
        } else {
            self.mark_step();
        }
    }

    /// Between turns: the last turn's place in the chain is over, not the recap the main session still owes.
    fn idle_relay(&mut self) {
        self.relay = Relay { recap: self.relay.recap.take(), home: self.relay.home.take(), ..Relay::default() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bot_keeps_running_an_agent_that_left_its_chain_until_it_moves_off() {
        let mut base: BotConfig =
            serde_json::from_value(json!({"id": "b", "name": "B", "backend": "claude", "model": "opus"})).expect("bot");
        let mut on_codex = base.clone();
        on_codex.backend = "codex".into();
        on_codex.model = Some("gpt-5.5".into());
        base.description = "new instructions".into();
        let cfg = running(&base, &on_codex);
        assert_eq!((cfg.backend.as_str(), cfg.model.as_deref()), ("codex", Some("gpt-5.5")));
        assert_eq!(cfg.description, "new instructions");
        assert_eq!(running(&base, &base).backend, "claude");
    }

    #[test]
    fn a_settings_change_keeps_the_model_a_models_limit_moved_to() {
        let old: BotConfig =
            serde_json::from_value(json!({"id": "b", "name": "B", "backend": "claude", "model": "fable"}))
                .expect("bot");
        let on_opus = BotConfig { model: Some("opus".into()), ..old.clone() };
        let renamed = BotConfig { name: "Renamed".into(), ..old.clone() };
        let mut next = fallback::effective(&renamed, 0);
        keep_settled_model(&old, &renamed, &on_opus, &mut next);
        assert_eq!(next.model.as_deref(), Some("opus"), "Fable still rests");
        assert_eq!(next.name, "Renamed");

        let sonnet = BotConfig { model: Some("sonnet".into()), ..old.clone() };
        let mut next = fallback::effective(&sonnet, 0);
        keep_settled_model(&old, &sonnet, &on_opus, &mut next);
        assert_eq!(next.model.as_deref(), Some("sonnet"), "the user picked another model");
    }

    /// A message still waiting used to be told in a recap and then again in its own turn.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_recap_leaves_out_messages_no_agent_has_heard() {
        use super::super::test_support::{turbo_cfg, turbo_test_actor};
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-recap-{}", uuid::Uuid::new_v4()));
        let hub = crate::chat::calls::context::tests::hub();
        let cfg = turbo_cfg("recaps", &dir, None, false);
        let fixture = turbo_test_actor(hub.clone(), cfg, &dir, codync_network::Access::Allow, None).await;
        for status in ["sent", "queued", "cancelled", "failed"] {
            let data = json!({"text": format!("message {status}"), "status": status});
            hub.add_entry(&fixture.actor.lane, EntryKind::User, 1, &data).expect("a message");
        }
        let (recap, _) =
            fixture.actor.recap_text("recaps", "claude", None, None, Change::Agent, None).expect("a recap");
        assert!(recap.contains("message sent"), "{recap}");
        for status in ["queued", "cancelled", "failed"] {
            assert!(!recap.contains(&format!("message {status}")), "{recap}");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_recap_bookmark_stops_before_live_input_even_after_a_mid_turn_reply() {
        use super::super::test_support::{turbo_cfg, turbo_test_actor};
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-recap-{}", uuid::Uuid::new_v4()));
        let hub = crate::chat::calls::context::tests::hub();
        let cfg = turbo_cfg("recaps", &dir, None, false);
        hub.store.save_bot(&cfg).unwrap();
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, codync_network::Access::Allow, None).await;
        let actor = &mut fixture.actor;
        let say =
            |kind, turn, text| hub.add_entry(&actor.lane, kind, turn, &json!({"text":text,"final":true})).unwrap();
        let seen = say(EntryKind::User, 0, "already seen");
        let prior = say(EntryKind::User, 1, "earlier");
        let live = say(EntryKind::User, 2, "live input");
        say(EntryKind::Agent, 2, "mid-turn reply");
        actor.relay.attempt = Some(Attempt::new(actor.lane.clone(), vec![live.id], "live input".into()));
        let (recap, _) = actor.recap_text("recaps", "claude", None, None, Change::Agent, None).unwrap();
        assert!(recap.contains("mid-turn reply") && !recap.contains("live input"));
        let delta = actor.catch_up_text(prior.seq, None).unwrap();
        assert!(delta.contains("mid-turn reply") && !delta.contains("live input") && !delta.contains("earlier"));
        let returning = Destination::Returning(prior.seq);
        actor.recap("claude", None, Change::Agent, returning).unwrap();
        assert!(actor.note_agent_window(32_000));
        actor.recap("claude", None, Change::Agent, returning).unwrap();
        let events = crate::analytics::tests::drained(&hub);
        let windows: Vec<_> = events
            .iter()
            .filter(|e| e["event"] == "handoff_carried" && e["properties"]["kind"] == "catch_up")
            .map(|e| e["properties"]["window_known"].as_bool())
            .collect();
        assert_eq!(windows, [Some(false), Some(true)]);
        let full = section::bookmark(&hub.store, &actor.base, &[seen.clone(), prior.clone()]).unwrap();
        assert!(recap.contains(&full), "{recap}");
        let key = section::bookmark(&hub.store, &actor.base, &[prior]).unwrap();
        let missed = actor.catch_up_text(seen.seq, None).unwrap();
        assert!(missed.contains(&key) && !missed.contains(&full) && !missed.contains("already seen"));
        assert!(!delta.contains("search_history"));
        let page =
            crate::chat::memory::tool_call(&hub, "recaps", "search_history", &json!({"from":key})).await.unwrap();
        assert_eq!(page["results"].as_array().unwrap().len(), 1);
        assert_eq!(page["results"][0]["text"], "earlier");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_restarted_batch_checks_work_on_the_last_inputs_turn_before_continuing() {
        use super::super::test_support::{turbo_cfg, turbo_test_actor};
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-batch-{}", uuid::Uuid::new_v4()));
        let hub = crate::chat::calls::context::tests::hub();
        let cfg = turbo_cfg("batch", &dir, None, false);
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, codync_network::Access::Allow, None).await;
        let actor = &mut fixture.actor;
        let lane = actor.lane.clone();
        let add = |turn| hub.add_entry(&lane, EntryKind::User, turn, &json!({"text":"go"})).unwrap().id;
        let older = add(3);
        let first = add(2);
        let last = add(3);
        hub.add_entry(
            &lane,
            EntryKind::Tool,
            3,
            &json!({"toolKind":"execute","title":"submit once","status":"running"}),
        )
        .unwrap();
        let batch = [first.clone(), last.clone()];
        actor.mark_inputs_sent(&batch);
        let revision = hub.store.current_rev();
        for _ in 0..2 {
            actor.mark_inputs_sent(&batch);
            assert!(!hub.store.revised_before(&lane.chat, hub.store.last_seq(&lane.chat), revision).unwrap());
        }
        let joined = add(3);
        for ids in [vec![&first, &last], vec![&first, &last, &joined], vec![&last, &older]] {
            let turn = serde_json::from_value(json!({"entries":ids,"tried":[],"text":"go"})).unwrap();
            let text = actor.restart_prompt(&lane, Some(&turn), "resume".into());
            assert!(text.starts_with(&prompt::Tag::DoneSoFar.open()) && text.ends_with("resume"), "{text}");
            assert_eq!(text.matches("submit once").count(), 1);
            assert!(text.contains("outcome is unknown"));
        }
        for status in ["cancelled", "queued", "failed"] {
            let excluded = hub.add_entry(&lane, EntryKind::User, 3, &json!({"text":"stop","status":status})).unwrap();
            let turn =
                serde_json::from_value(json!({"entries":[first,excluded.id,joined],"tried":[],"text":"go"})).unwrap();
            let text = actor.restart_prompt(&lane, Some(&turn), "resume".into());
            assert!(text.contains("outcome is unknown") && text.ends_with("resume"), "{status}");
            assert!(!text.contains("submit once") && !text.contains("stop"));
            assert!(actor.relay.recovered.as_ref().unwrap().contains("read-only"));
        }
        actor.relay.attempt = Some(Attempt::new(lane.clone(), batch.to_vec(), "go".into()));
        actor.prompt_goes_out();
        actor.relay.recovered = None;
        actor.relay_turn(&lane, &batch, "go").await;
        let _ = actor.carry_in();
        let carried = actor.relay.carried.take().unwrap();
        assert_eq!(carried.matches("submit once").count(), 1);
        assert!(carried.contains("outcome is unknown"));
        actor.relay_turn(&lane, &[joined], "next").await;
        let _ = actor.carry_in();
        assert!(actor.relay.carried.is_none());
        let boundary = hub.store.entry(&older).unwrap().seq;
        hub.store.kv_set(&section::fresh_key(&lane.chat), &boundary.to_string()).unwrap();
        for ids in [[&last, &older], [&older, &last]] {
            let turn = serde_json::from_value(json!({"entries":ids,"tried":[],"text":"go"})).unwrap();
            assert_eq!(actor.restart_prompt(&lane, Some(&turn), "resume".into()), "resume");
            assert!(actor.relay.recovered.is_none());
        }
        assert_eq!(actor.restart_prompt(&lane, None, "next".into()), "next");
        assert!(actor.relay.recovered.is_none());
    }

    /// A host killed between a failed turn's notice and the turn's end used to resume the turn and send it again too.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_turn_that_waits_to_go_out_again_is_not_resumed_by_a_restart_too() {
        use super::super::test_support::{turbo_cfg, turbo_test_actor};
        crate::agent::init_runtime();
        for offline in [false, true] {
            let dir = std::env::temp_dir().join(format!("codync-resend-{}", uuid::Uuid::new_v4()));
            let cfg = turbo_cfg("resends", &dir, None, false);
            let hub = crate::chat::calls::context::tests::hub();
            let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, codync_network::Access::Allow, None).await;
            let actor = &mut fixture.actor;
            actor.turn = Some(1);
            actor.relay.attempt = Some(Attempt::new(actor.lane.clone(), vec!["e1".into()], "go".into()));
            actor.relay.exhausted = !offline;
            actor.relay.offline = offline;
            let (store, id) = (&hub.store, actor.cfg.id.clone());
            let login = fallback::login::of(&actor.cfg);
            rest::record(store, &login, Reason::UsageLimit, now_ms(), Some(now_ms() + 3_600_000));
            actor.set_inflight(true);
            assert!(crate::agent::bot::resumable(store, &id), "the turn runs");

            actor.failure_notice(&anyhow::anyhow!("out of usage"), "The agent failed", "error");
            let notices = hub.store.history(&id, i64::MAX, 10).expect("the chat reads");
            let state = notices.iter().find_map(|e| e.data["resend"]["state"].as_str());
            assert_eq!(state, (!offline).then_some("pending"), "its notice says when a limit's wait ends");
            assert!(fallback::resend::waits(store, &id), "its messages go out again");
            assert!(!crate::agent::bot::resumable(store, &id), "so a restart doesn't resume it as well");
        }
    }

    /// An agent whose rest ended since it failed a turn takes it once more, and never a third time: a turn ends however
    /// often its agents come back.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_agent_comes_back_to_a_turn_only_once() {
        use super::super::test_support::{turbo_cfg, turbo_test_actor};
        crate::agent::init_runtime();
        for (failed, takes_it) in [(1, true), (2, false)] {
            let dir = std::env::temp_dir().join(format!("codync-comes-back-{}", uuid::Uuid::new_v4()));
            let mut cfg = turbo_cfg("comes-back", &dir, None, false);
            cfg.fallbacks = vec![crate::store::Fallback {
                backend: cfg.backend.clone(),
                command: Some(format!("python3 -X utf8 -u '{}'", dir.join("turbo_acp.py").display())),
                ..Default::default()
            }];
            let hub = crate::chat::calls::context::tests::hub();
            let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, codync_network::Access::Allow, None).await;
            let actor = &mut fixture.actor;
            actor.turn = Some(1);
            actor.relay.attempt = Some(Attempt::new(actor.lane.clone(), Vec::new(), "go".into()));
            actor.relay.tried = vec![fallback::login(&actor.base, 1); failed];

            let limit = acp::RpcError { code: -32603, message: "out of usage".into(), kind: Some("rate_limit".into()) };
            let (done_tx, _done_rx) = mpsc::unbounded_channel();
            assert_eq!(actor.fall_back(&limit.into(), &done_tx).await, takes_it, "it failed {failed} times before");
            let events = hub.analytics.take_events();
            let missed = |e: &Value| e["event"] == "fallback_missed" && e["properties"]["cause"] == "cameBack";
            assert_eq!(events.iter().any(missed), !takes_it, "{events:?}");
        }
    }

    /// The next agent takes a while to start: a rest that ended meanwhile (a sign-in, Switch back) left
    /// the line saying "can't answer right now", with no reason and no reset time.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_move_past_a_resting_agent_says_why_though_its_rest_ends_while_the_next_one_starts() {
        use super::super::test_support::{turbo_cfg, turbo_test_actor};
        crate::agent::init_runtime();
        // The login rests, then only the model it runs, with another model of the chain on that login resting too.
        for model_only in [false, true] {
            let dir = std::env::temp_dir().join(format!("codync-moved-{}", uuid::Uuid::new_v4()));
            let hub = crate::chat::calls::context::tests::hub();
            let mut cfg = turbo_cfg("moves", &dir, None, false);
            cfg.model = Some("opus".into());
            let step = |backend: &str, model: Option<&str>| crate::store::Fallback {
                backend: backend.into(),
                model: model.map(str::to_owned),
                ..Default::default()
            };
            let own = cfg.backend.clone();
            cfg.fallbacks = if model_only { vec![step(&own, Some("sonnet"))] } else { Vec::new() };
            cfg.fallbacks.push(step("codex", None));
            let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, codync_network::Access::Allow, None).await;
            let actor = &mut fixture.actor;
            let (store, login, now) = (&hub.store, fallback::login::of(&actor.cfg), now_ms());
            let resets = now + 3_600_000;
            let until = if model_only {
                let rests = |model| rest::record_model(store, &login, model, Reason::UsageLimit, now, Some(resets));
                rests("sonnet").expect("rests");
                rests("opus").expect("rests").until
            } else {
                rest::record(store, &login, Reason::UsageLimit, now, Some(resets)).expect("rests").until
            };

            let lane = actor.lane.clone();
            actor.relay_turn(&lane, &[], "go").await;
            assert_eq!(actor.cfg.backend, "codex", "the turn starts on the next agent");
            rest::clear(store, &login);
            rest::clear_model(store, &login, "opus");
            actor.tell_moved();

            let chat = store.history("moves", i64::MAX, 10).expect("the chat reads");
            let line = chat.iter().find(|e| e.data["agentSwitch"].is_object()).expect("the move is in the chat");
            let switch = &line.data["agentSwitch"];
            assert_eq!(switch["label"], "Usage limit");
            assert_eq!(switch["fromName"].as_str().unwrap().contains(" · "), model_only);
            assert_eq!(switch["toName"], "Codex");
            assert_eq!((&switch["reason"], &switch["resetsAt"]), (&json!("usageLimit"), &json!(until)), "{switch}");
            let text = line.data["text"].as_str().expect("text");
            assert!(text.contains("reached its usage limit (resets in"), "{text}");
            let events = hub.analytics.take_events();
            assert!(!events.iter().any(|e| e["event"] == "fallback_reason_missing"), "{events:?}");
        }
    }

    /// `fallback_reason_missing` is a line that can't say why the bot left its agent, not a move back up the chain.
    #[cfg(unix)]
    #[tokio::test]
    async fn only_a_move_down_the_chain_without_a_reason_is_reported() {
        use super::super::test_support::{turbo_cfg, turbo_test_actor};
        crate::agent::init_runtime();
        for (down, reported) in [(true, 1), (false, 0)] {
            let dir = std::env::temp_dir().join(format!("codync-moved-{}", uuid::Uuid::new_v4()));
            let hub = crate::chat::calls::context::tests::hub();
            let mut cfg = turbo_cfg("moves", &dir, None, false);
            cfg.fallbacks = vec![crate::store::Fallback { backend: "codex".into(), ..Default::default() }];
            let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, codync_network::Access::Allow, None).await;
            let actor = &mut fixture.actor;
            let (own, codex) = (actor.base.clone(), fallback::effective(&actor.base, 1));
            let (from, target) = if down { (own, 1) } else { (codex, 0) };
            actor.cfg = fallback::effective(&actor.base, target);
            actor.tell_switch(&from, target, None);
            let events = hub.analytics.take_events();
            let missing = events.iter().filter(|e| e["event"] == "fallback_reason_missing").count();
            assert_eq!(missing, reported, "{events:?}");
        }
    }

    /// #1793: an error whose words the host doesn't know keeps the bot on its agent. It is reported where the bot had
    /// another one, with what the words seem to be about, unless it asks for a sign-in.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_error_nothing_explains_is_reported_where_another_agent_was_left() {
        use super::super::test_support::{turbo_cfg, turbo_test_actor};
        crate::agent::init_runtime();
        for (words, fallbacks, reported) in [
            ("Internal error: no quota for you", 1, vec!["quota"]),
            ("Internal error: no quota for you", 0, vec![]),
            ("Authentication failed", 1, vec![]),
        ] {
            let dir = std::env::temp_dir().join(format!("codync-unread-{}", uuid::Uuid::new_v4()));
            let hub = crate::chat::calls::context::tests::hub();
            let mut cfg = turbo_cfg("unread", &dir, None, false);
            cfg.fallbacks = vec![crate::store::Fallback { backend: "codex".into(), ..Default::default() }; fallbacks];
            let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, codync_network::Access::Allow, None).await;
            let actor = &mut fixture.actor;
            actor.turn = Some(1);
            let error = acp::RpcError { code: acp::INTERNAL_ERROR, message: words.into(), kind: None };
            let (done_tx, _done) = mpsc::unbounded_channel();
            assert!(!Box::pin(actor.fall_back(&error.into(), &done_tx)).await, "it stays on its agent");
            let events = hub.analytics.take_events();
            let missed = events.iter().map(|e| &e["properties"]).filter(|p| p["cause"] == "unread");
            let about: Vec<&str> = missed.filter_map(|p| p["agent_reason"].as_str()).collect();
            assert_eq!(about, reported, "{words}: {events:?}");
        }
    }

    /// A sign-in that sends the turn just before its notice joins the wait used to make it wait, and go out, again.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_turn_sent_before_its_notice_joined_the_wait_doesnt_wait_again() {
        use super::super::test_support::{turbo_cfg, turbo_test_actor};
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-resend-{}", uuid::Uuid::new_v4()));
        let hub = crate::chat::calls::context::tests::hub();
        let cfg = turbo_cfg("resends", &dir, None, false);
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, codync_network::Access::Allow, None).await;
        let actor = &mut fixture.actor;
        actor.relay.attempt = Some(Attempt::new(actor.lane.clone(), vec!["e1".into()], "go".into()));
        let notice = hub.add_entry(&actor.lane, EntryKind::Notice, 1, &json!({"text": "out of usage"}));
        let notice = notice.expect("a notice").id;

        // Nothing waits any more: the sign-in took the waiting turn and sent it.
        actor.wait_for_reset(now_ms() + 3_600_000, Some(notice.clone()));
        assert!(!fallback::resend::waits(&hub.store, &actor.cfg.id), "its messages went out already");
        assert_eq!(hub.store.entry(&notice).expect("kept").data["resend"]["state"], "sent");
    }

    /// What an app wrote counts as read once the agent speaks in the turn that has it: not as it goes out or joins, and
    /// also in a turn the next host resumes, whose messages are only in its record.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_apps_words_are_read_once_the_agent_speaks() {
        use super::super::test_support::{turbo_cfg, turbo_test_actor};
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-read-{}", uuid::Uuid::new_v4()));
        let hub = crate::chat::calls::context::tests::hub();
        let cfg = BotConfig { thread_of: Some("b1".into()), ..turbo_cfg("reads", &dir, None, false) };
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, codync_network::Access::Allow, None).await;
        let actor = &mut fixture.actor;
        let lane = actor.lane.clone();
        let says = |mcp: Value| {
            let data = json!({"text": "only read", "status": "sent", "mcp": mcp});
            hub.add_entry(&lane, EntryKind::User, 1, &data).expect("saved").id
        };
        let read = |id: &str| hub.store.entry(id).expect("kept").data["readByAgent"] == true;
        let (first, joins, users) = (says(json!({"client": "a"})), says(json!({"client": "a"})), says(json!(null)));
        let turn = json!({"entries": [first, users], "tried": [], "text": "go"});
        let turn: tried::Turn = serde_json::from_value(turn).expect("a kept turn");
        actor.relay_restored(&lane, Some(turn));
        assert!(!read(&first), "its agent said nothing yet");
        actor.agent_spoke();
        assert!(read(&first) && !read(&users));
        actor.record_joined_input(&joins, "only read");
        assert!(!read(&joins), "the agent may drop it");
        actor.agent_spoke();
        assert!(read(&joins));
    }

    /// `resumed_too` is the bug of one turn both resumed and sent again, not a newer turn cut off while one waits.
    #[tokio::test]
    async fn only_a_waiting_turn_that_is_also_resumed_is_reported() {
        crate::agent::init_runtime();
        for (started_after, reported) in [(-1, 1), (1, 0)] {
            let hub = crate::chat::calls::context::tests::hub();
            let cfg = crate::chat::calls::context::tests::bot("b", "B", "/nowhere");
            hub.store.save_bot(&cfg).expect("saved");
            let notice = hub.add_entry(&Lane::main("b"), EntryKind::Notice, 1, &json!({"text": "out of usage"}));
            let notice = notice.expect("a notice");
            let wait = json!({"at": now_ms() + 3_600_000, "entries": ["e1"], "notices": [notice.id]});
            hub.store.kv_set_json("fallback.resend.b", &wait).expect("it waits");
            let started = crate::agent::bot::running_row("b", notice.created_at + started_after);
            hub.store.update_entries_kv(&[], &[], &[], &[started]).expect("a turn runs");

            crate::agent::bot::spawn(hub.clone(), cfg).task.abort();
            let events = hub.analytics.take_events();
            let twice = |e: &&Value| e["event"] == "resend" && e["properties"]["outcome"] == "resumed_too";
            assert_eq!(events.iter().filter(twice).count(), reported, "{events:?}");
        }
    }
}
