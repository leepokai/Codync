//! The actor's side of *Resend when the limit resets* (`agent::fallback::resend`): a turn every agent of the chain
//! failed, each resting for a limit time alone ends, waits for the first to recover and goes out again then.

use super::super::Actor;
use super::super::sign_in::Held;
use crate::agent::fallback::{self, Reason, rest};
use crate::store::now_ms;

impl Actor {
    /// When this turn's messages go out again, if they wait for a limit to reset: every agent of the chain failed it,
    /// every one that rests does so for a limit (usage, rate, overload), *Resend when the limit resets* is on and the
    /// turn has messages (no sign-in card holds them). The earliest of those rests' ends.
    pub(in crate::agent::bot) fn resend_at(&self) -> Option<i64> {
        let entries = self.relay.attempt.as_ref().map_or(0, |a| a.entries.len());
        if !self.relay.exhausted || !self.relay.signed_out.is_empty() || entries == 0 || !self.hub.auto_resend() {
            return None;
        }
        // Only what time alone fixes: a usage limit, a rate limit, an overload. A sign-in, credits or an agent that
        // won't start need the user.
        let now = now_ms();
        let rests: Vec<rest::Rest> = (0..fallback::steps(&self.base))
            .filter_map(|s| rest::get(&self.hub.store, &fallback::login(&self.base, s), now))
            .collect();
        let waits = |r: &rest::Rest| matches!(r.reason, Reason::UsageLimit | Reason::RateLimited | Reason::Overloaded);
        rests.iter().all(waits).then(|| rests.iter().map(|r| r.until).min()).flatten()
    }

    /// The turn waits until `at`, told by `notice`: its messages go out again then, and a thread's task waits too.
    pub(in crate::agent::bot) fn wait_for_reset(&mut self, at: i64, notice: Option<String>) {
        let entries = self.relay.attempt.as_ref().map(|a| a.entries.clone()).unwrap_or_default();
        if let Err(error) = fallback::resend::schedule(&self.hub, &self.cfg.id, at, entries, notice) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't wait for a limit to reset");
            return;
        }
        self.relay.held = Some(Held::Resend { at });
    }
}
