//! The actor's side of *Resend when the limit resets* (`agent::fallback::resend`): a turn every agent of the chain
//! failed, each resting for a limit time alone ends, waits for the first to recover and goes out again then. So does a
//! turn that moved down the chain to an agent that needs a sign-in, while one above it comes back by time alone; and a
//! turn that failed offline waits for the network.

use super::super::Actor;
use super::super::held::Held;
use crate::agent::fallback::{self, Reason, rest};
use crate::store::now_ms;
use serde_json::Value;

/// What a turn that failed offline says.
const OFFLINE: &str = "This computer is offline, so no other agent was tried.";
/// And what it does, when it has messages to send again.
const OFFLINE_RESEND: &str = "Your messages go out again once it's back online.";

fn time_ends(r: &rest::Rest) -> bool {
    r.reason.ends_by_time()
}

impl Actor {
    /// When this turn's messages go out again by themselves, if *Resend when the limit resets* is on and the turn has
    /// messages: every agent of the chain failed it and every one that rests, but for a sign-in, does so for a limit
    /// (the earliest of those rests' ends); or it moved down to an agent that needs a sign-in (`back_to_top`), and an
    /// agent above it recovers by time alone (`earlier_back_at`).
    pub(in crate::agent::bot) fn resend_at(&self) -> Option<i64> {
        let entries = self.relay.attempt.as_ref().map_or(0, |a| a.entries.len());
        if entries == 0 || !self.hub.auto_resend() {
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

    /// The turn is about to say it waits until `at`: kept first, with its running mark gone, so a host that dies now
    /// sends its messages again and doesn't resume it too.
    pub(super) fn hold_until(&self, at: i64) {
        let entries = self.relay.attempt.as_ref().map(|a| a.entries.clone()).unwrap_or_default();
        let over = self.inflight_row(false);
        if let Err(error) = fallback::resend::hold(&self.hub, &self.cfg.id, at, entries, over) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't keep a turn for a limit's reset");
        }
    }

    /// The turn waits until `at`, told by `notice`: its messages go out again then, and a thread's task waits too.
    pub(in crate::agent::bot) fn wait_for_reset(&mut self, at: i64, notice: Option<String>) {
        let entries = self.relay.attempt.as_ref().map(|a| a.entries.clone()).unwrap_or_default();
        if let Err(error) = fallback::resend::schedule(&self.hub, &self.cfg.id, at, entries, notice) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't wait for a limit to reset");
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
        let then = if self.wait_for_network() { format!(" {OFFLINE_RESEND}") } else { String::new() };
        data["text"] = format!("{text}\n\n{OFFLINE}{then}").into();
        self.line(data);
    }

    /// The turn failed offline: its messages go out again once the computer is back online, from the top of the
    /// chain, and a thread's task waits too.
    /// Whether it waits: a turn without messages has nothing to send again.
    fn wait_for_network(&mut self) -> bool {
        let entries = self.relay.attempt.as_ref().map(|a| a.entries.clone()).unwrap_or_default();
        if entries.is_empty() {
            return false;
        }
        if let Err(error) = fallback::resend::for_network(&self.hub, &self.cfg.id, entries, self.inflight_row(false)) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't wait for the network");
            return false;
        }
        self.relay.held = Some(Held::Network);
        true
    }
}
