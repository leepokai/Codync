//! The actor's side of *Resend when the limit resets* (`agent::fallback::resend`): a turn every agent of the chain
//! failed, each resting for a limit time alone ends, waits for the first to recover and goes out again then. So does a
//! turn that moved down the chain to an agent that needs a sign-in, while one above it comes back by time alone; and a
//! turn that failed offline waits for the network.

use super::super::Actor;
use super::super::held::Held;
use crate::agent::fallback::resend::Turn;
use crate::agent::fallback::{self, Reason, rest};
use crate::chat::work;
use crate::store::now_ms;
use serde_json::Value;

/// What a turn that failed offline says.
const OFFLINE: &str = "This computer is offline, so no other agent was tried.";
/// And what it does, when it has messages to send again, or is one the agent began by itself.
const OFFLINE_RESEND: &str = "Your messages go out again once it's back online.";
const OFFLINE_GO_ON: &str = "It goes on once it's back online.";

fn time_ends(r: &rest::Rest) -> bool {
    r.reason.ends_by_time()
}

impl Actor {
    /// What goes out again of this turn: its messages, and for one a thread's agent began by itself the host's request
    /// to go on with it. Empty for any other turn without messages: what started it (a routine, another bot's answer)
    /// sees to it.
    fn to_resend(&self) -> Turn {
        let Some(attempt) = &self.relay.attempt else { return Turn::default() };
        let own_turn = (self.cfg.is_thread() && attempt.own_turn()).then(|| work::go_on_request(&self.hub, &self.cfg));
        Turn { entries: attempt.entries.clone(), own_turn }
    }

    /// When this turn goes out again by itself, if *Resend when the limit resets* is on and it has something to send
    /// ([`Self::to_resend`]).
    pub(in crate::agent::bot) fn resend_at(&self) -> Option<i64> {
        self.chain_back_at().filter(|_| !self.to_resend().is_empty())
    }

    /// When an agent can take this turn again by time alone, with *Resend when the limit resets* on: every agent of the
    /// chain failed it and every one that rests, but for a sign-in, does so for a limit (the earliest of those rests'
    /// ends); or it moved down to an agent that needs a sign-in (`back_to_top`), and an agent above it recovers by time
    /// alone (`earlier_back_at`).
    pub(super) fn chain_back_at(&self) -> Option<i64> {
        if self.relay.attempt.is_none() || !self.hub.auto_resend() {
            return None;
        }
        let now = now_ms();
        if self.relay.back_to_top {
            return self.earlier_back_at(now);
        }
        if !self.relay.exhausted {
            return None;
        }
        let rests: Vec<rest::Rest> = (0..fallback::steps(&self.base))
            .filter_map(|s| fallback::step_rest(&self.hub.store, &self.base, s, now))
            .filter(|r| r.reason != Reason::SignedOut)
            .collect();
        rests.iter().all(time_ends).then(|| rests.iter().map(|r| r.until).min()).flatten()
    }

    /// When the first agent above the one this turn is on, resting for a limit, recovers.
    pub(super) fn earlier_back_at(&self, now: i64) -> Option<i64> {
        let step = self.step().filter(|s| *s > 0)?;
        (0..step)
            .filter_map(|s| fallback::step_rest(&self.hub.store, &self.base, s, now))
            .filter(time_ends)
            .map(|r| r.until)
            .min()
    }

    /// Keeps the turn to go out again at `at` and clears its running mark, before its notice says so: a host that dies
    /// now sends its messages again and doesn't resume it too. Whether it waits: not with nothing to send again
    /// ([`Self::to_resend`]).
    pub(super) fn hold_until(&self, at: i64) -> bool {
        let turn = self.to_resend();
        if turn.is_empty() {
            return false;
        }
        let held = fallback::resend::hold(
            &self.hub,
            &self.cfg.id,
            at,
            turn,
            self.refused_as_signed_out(),
            self.inflight_row(false),
        );
        if let Err(error) = &held {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't wait for a limit to reset");
        }
        held.is_ok()
    }

    /// The logins of the chain a sign-in would bring this turn to at once: those resting signed out, and the one it
    /// stopped on for that (`back_to_top`), which may not rest.
    fn refused_as_signed_out(&self) -> Vec<String> {
        let now = now_ms();
        let rests = |s: &usize| {
            fallback::step_rest(&self.hub.store, &self.base, *s, now).is_some_and(|r| r.reason == Reason::SignedOut)
        };
        let resting = (0..fallback::steps(&self.base)).filter(rests).map(|s| fallback::login(&self.base, s));
        resting.chain(self.relay.back_to_top.then(|| fallback::login::of(&self.cfg))).collect()
    }

    /// The turn, held by [`Self::hold_until`], waits until `at`, told by `notice`: its messages go out again then, and
    /// a thread's task waits too.
    pub(in crate::agent::bot) fn wait_for_reset(&mut self, at: i64, notice: Option<String>) {
        if let Err(error) = fallback::resend::told(&self.hub, &self.cfg.id, at, notice) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't tell of a wait for a limit");
            return;
        }
        // It stopped on a fallback that needs a sign-in, and waits for an agent above it (or one of the chain's
        // limits) instead of the user.
        let past_sign_in = self.relay.back_to_top || (self.relay.exhausted && !self.relay.signed_out.is_empty());
        crate::analytics::resend(&self.hub, crate::analytics::Resend::Scheduled { past_sign_in });
        self.relay.held = Some(Held::Resend { at });
    }

    /// Whether the turn failed because the computer is offline, which every agent would fail the same way: then the
    /// chain doesn't move on and nothing rests; the turn waits for the network (`offline_notice`). Only a failure that
    /// moves on and may be the network's (`Reason::may_be_network`) is checked; a hidden turn isn't sent again.
    pub(super) async fn went_offline(&mut self, reason: Option<Reason>) -> bool {
        let Some(reason) = reason.filter(|r| r.may_be_network()) else { return false };
        if self.relay.attempt.is_none() || fallback::network::online().await {
            return false;
        }
        self.relay.offline = true;
        let state = crate::analytics::NetworkWait::Waiting { agent: &self.cfg.backend, reason };
        crate::analytics::network_wait(&self.hub, state);
        true
    }

    /// The failure notice of a turn that failed offline (`data`, saying `text`): it says so, and that the turn waits
    /// for the network when it does.
    pub(super) fn offline_notice(&mut self, mut data: Value, text: &str) {
        let turn = self.to_resend();
        let then = if turn.entries.is_empty() { OFFLINE_GO_ON } else { OFFLINE_RESEND };
        let then = if self.wait_for_network(turn) { format!("\n{then}") } else { String::new() };
        data["text"] = format!("{text}\n\n{OFFLINE}{then}").into();
        self.line(data);
    }

    /// The turn failed offline: its messages go out again once the computer is back online, from the top of the
    /// chain, and a thread's task waits too. Whether it waits: not with nothing to send again ([`Self::to_resend`]).
    fn wait_for_network(&mut self, turn: Turn) -> bool {
        if turn.is_empty() {
            return false;
        }
        if let Err(error) = fallback::resend::for_network(&self.hub, &self.cfg.id, turn, self.inflight_row(false)) {
            crate::analytics::network_wait(&self.hub, crate::analytics::NetworkWait::SaveFailed);
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't wait for the network");
            return false;
        }
        self.relay.held = Some(Held::Network);
        true
    }
}
