//! What rests once an agent of a chain couldn't answer: its login, or one model on it. One rule for a bot's turn
//! (`agent::bot::fallback`) and a one-shot job (`agent::fallback::jobs`).

use super::{Reason, login, reason, rest};
use crate::LockExt;
use crate::agent::login_profiles::Login;
use crate::hub::Hub;
use crate::store::BotConfig;
use codync_agent::acp::provider_auth::on_a_providers_account;
use codync_agent::models_chain::{self, Family};

/// A usage window this full is used up (`models_chain::model_limited`'s).
const USED_UP: f64 = 99.5;

/// An agent that just failed: `on`, the bot as it ran, a step of `chain`.
pub struct Failing<'a> {
    pub hub: &'a Hub,
    pub chain: &'a BotConfig,
    pub on: &'a BotConfig,
}

impl Failing<'_> {
    /// What a failure for `reason` at `now` passes over from here, with nothing rested: the login, or its step when the
    /// failure is its model's alone. `passed`: what was passed over before.
    pub fn passes_over(&self, reason: Reason, now: i64, passed: impl Fn(&str) -> bool) -> String {
        if self.model_scoped(reason, now, passed) { super::key_of(self.on) } else { login::of(self.on) }
    }

    /// Rests what failed for `reason` at `now`, and what the turn passes over from here ([`Self::passes_over`]). No
    /// rest for a reason that rests nothing. A request the login has too little credit for (`reason::unaffordable`) rests
    /// its model alone: a cheaper one on the login may still answer.
    pub fn rest(
        &self,
        reason: Reason,
        error: &anyhow::Error,
        now: i64,
        passed: impl Fn(&str) -> bool,
    ) -> (String, Option<rest::Rest>) {
        if reason::unaffordable(error) || self.model_scoped(reason, now, passed) {
            let resets = reason::resets_at(error, now).or_else(|| self.model_window_reset());
            return (super::key_of(self.on), self.rest_model(reason, now, resets));
        }
        (login::of(self.on), self.rest_login(reason, error, now))
    }

    /// The login rests for `reason` (until its usage resets, from the error's own `Resets in …` clause when present or
    /// else the model's usage window); every bot on it shows that.
    fn rest_login(&self, reason: Reason, error: &anyhow::Error, now: i64) -> Option<rest::Rest> {
        let key = login::of(self.on);
        let backend = &self.on.backend;
        // With another model of the chain on this login, the login rests until its own windows reset, and the model's
        // own used-up window (Opus's weekly one) rests that model alone: the next model there comes back first.
        let shared = super::on_shared_login(self.chain, self.on);
        if shared && let Some(until) = self.model_window_reset() {
            self.rest_model(reason, now, Some(until));
        }
        let family = if shared { None } else { self.family() };
        let profile = self.profile();
        let usage_resets = rest::reset_time(&self.hub.usage.locked(), backend, profile.as_deref(), family, now);
        let resets = reason::resets_at(error, now).or(usage_resets);
        let rest = rest::record(&self.hub.store, &key, reason, now, resets)?;
        super::tell_bots(self.hub, &key);
        if rest.flapped {
            crate::analytics::fallback_flapped(self.hub, backend, reason);
        }
        Some(rest)
    }

    /// The model rests on its login for `reason`, until `resets` when known; every bot on it shows it.
    fn rest_model(&self, reason: Reason, now: i64, resets: Option<i64>) -> Option<rest::Rest> {
        let login = login::of(self.on);
        let model = rest::model_key(&self.on.backend, self.on.model.as_deref());
        let rest = rest::record_model(&self.hub.store, &login, &model, reason, now, resets)?;
        super::tell_bots(self.hub, &login);
        Some(rest)
    }

    /// Whether the failure for `reason` is the model's alone, so the login goes on with another of its models rather
    /// than resting as a whole. A sign-in, credits, a start, a silence or a mode are the login's; a model the agent
    /// lacks or whose provider refused it, the model's. A limit is the model's when its provider has an account of its
    /// own on this login (OpenCode, `on_a_providers_account`: its credit and its silence too), or when the login's
    /// usage says so (Claude Code: that model's own window used up, the login's not), the login's when the login's own
    /// window is used up. When its usage doesn't say (most agents count no window per model), the model's while the
    /// chain has another model on this login to try, as some providers count usage per model: a limit of the whole
    /// login then fails there too and rests the login.
    fn model_scoped(&self, reason: Reason, now: i64, passed: impl Fn(&str) -> bool) -> bool {
        match reason {
            Reason::ModelMissing | Reason::OptionRefused | Reason::ProviderAuth => return true,
            Reason::UsageLimit | Reason::OutOfCredits | Reason::RateLimited | Reason::Overloaded | Reason::Silent
                if on_a_providers_account(&self.on.backend, self.on.model.as_deref()) =>
            {
                return true;
            }
            Reason::UsageLimit | Reason::RateLimited | Reason::Overloaded => {}
            Reason::OutOfCredits | Reason::SignedOut | Reason::NotStarting | Reason::Silent | Reason::ModeMissing => {
                return false;
            }
        }
        let family = self.family();
        let profile = self.profile();
        let read = self.hub.usage.locked().windows(&self.on.backend, profile.as_deref()).map(|windows| {
            let login_used_up =
                windows.iter().any(|w| w.text.is_none() && w.percent >= USED_UP && !models_chain::is_scoped(&w.id));
            (family.is_some_and(|f| models_chain::model_limited(f, windows)), login_used_up)
        });
        match read {
            Some((true, _)) => {
                (reason == Reason::UsageLimit && self.next_family_free(now)) || self.other_step_free(now, passed)
            }
            Some((false, true)) => false,
            _ => self.other_step_free(now, passed),
        }
    }

    /// The login profile it ran on; `None` for the agent's own login.
    fn profile(&self) -> Option<String> {
        Login::of(&self.hub.store, self.on).profile
    }

    fn family(&self) -> Option<Family> {
        Family::of(&self.on.backend, self.on.model.as_deref())
    }

    /// Whether Claude Code's next models (`Family::next`) has one that isn't resting on this login, for a login the
    /// chain has one step on (`fallback::model_for`).
    fn next_family_free(&self, now: i64) -> bool {
        let Some(family) = self.family() else { return false };
        let login = login::of(self.on);
        !super::on_shared_login(self.chain, self.on)
            && family.next().iter().any(|m| rest::model_resting(&self.hub.store, &login, m.as_str(), now).is_none())
    }

    /// Whether the chain has another step on this login, on another model, that wasn't `passed` over and isn't resting.
    fn other_step_free(&self, now: i64, passed: impl Fn(&str) -> bool) -> bool {
        let (login, current) = (login::of(self.on), super::key_of(self.on));
        (0..super::steps(self.chain)).any(|s| {
            let key = super::key(self.chain, s);
            super::login(self.chain, s) == login
                && key != current
                && !passed(&key)
                && super::step_rest(&self.hub.store, self.chain, s, now).is_none()
        })
    }

    /// When the window of the model it ran (Claude Code's weekly Opus one) is used up: when it resets.
    fn model_window_reset(&self) -> Option<i64> {
        let own = self.family().and_then(Family::scoped_window)?;
        let profile = self.profile();
        let usage = self.hub.usage.locked();
        let windows = usage.windows(&self.on.backend, profile.as_deref())?;
        windows.iter().find(|w| w.id == own && w.percent >= USED_UP).and_then(|w| w.resets_at)
    }
}
