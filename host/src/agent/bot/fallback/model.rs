//! Model-level fallback on one login. A failure can be one model's alone (`model_scoped`): Claude Code's weekly Fable
//! or Opus limit (`codync_agent::models_chain`), or a limit of a model the chain has another step on the same login
//! for. Then only that model rests (`rest::record_model`), and the login goes on with its next model: the chain's next
//! step on it, or, with none, Claude Code's next model (Fable → Opus → Sonnet, `fallback::model_for`). Moving to
//! another model on the login the bot is on keeps its session: the agent starts again in it on that model.

use super::super::{Actor, NoticeStyle};
use crate::LockExt;
use crate::agent::fallback::{self, Reason, carry, rest};
use crate::agent::login_profiles::Login;
use codync_agent::models_chain::{self, Family};
use serde_json::json;

/// A usage window this full is used up (`models_chain::model_limited`'s).
const USED_UP: f64 = 99.5;

impl Actor {
    /// Puts the bot on the model step `step` runs (`fallback::model_for`), on the login it is on already: its own, or
    /// the agent's next one while its own rests. A move down says so in the chat. The session stays (`change_model`).
    pub(in crate::agent::bot) async fn settle_model(&mut self, step: usize, now: i64) {
        let own = fallback::effective(&self.base, step);
        let wanted = fallback::model_for(&self.hub.store, &self.base, step, now);
        if wanted == self.cfg.model {
            return;
        }
        let down = wanted != own.model || self.step().is_some_and(|was| step > was);
        let from = self.cfg.model.clone();
        self.cfg.model.clone_from(&wanted);
        if wanted == own.model {
            self.cfg.model_options.clone_from(&own.model_options);
        } else {
            self.cfg.model_options.clear();
        }
        if down {
            self.model_line(from.as_deref(), wanted.as_deref(), now);
        }
        self.change_model().await;
        self.mark_step();
    }

    /// The bot moved to another model on the login it is on: the agent starts again in the same session, which takes
    /// the model as it reopens (`select_model`). Only an agent that can't reopen it starts a new one, told the
    /// conversation so far as a change of model (`Change::Model`).
    async fn change_model(&mut self) {
        // A move to another login just now owes its recap already.
        if self.relay.recap.is_none() {
            self.changed_model_in_place();
        }
        self.model_moved = true;
        self.kill_agent().await;
    }

    /// "Opus reached its weekly limit; Sonnet carries on (resets in 2 d)." in the chat, `modelFallback` for the apps.
    fn model_line(&self, from: Option<&str>, to: Option<&str>, now: i64) {
        let backend = &self.cfg.backend;
        let name = |m: Option<&str>| {
            Family::of(backend, m).map_or_else(|| m.unwrap_or("the default model").to_owned(), |f| f.name().to_owned())
        };
        let (from_name, to_name) = (name(from), name(to));
        let login = fallback::login::of(&self.cfg);
        let from_key = rest::model_key(backend, from);
        let rested = rest::model_resting(&self.hub.store, &login, &from_key, now);
        let reason = self.relay.stopped.map(|(r, _)| r).or(rested.map(|r| r.reason));
        // Claude Code's model with a weekly window of its own: that is the limit it reached.
        let weekly =
            reason == Some(Reason::UsageLimit) && Family::of(backend, from).and_then(Family::scoped_window).is_some();
        let why =
            if weekly { "reached its weekly limit" } else { reason.map_or("can't answer right now", Reason::phrase) };
        let resets = rested.filter(|r| r.reason == Reason::UsageLimit).map(|r| r.until);
        let when = resets.map(|t| format!(" (resets {})", carry::in_words(t - now))).unwrap_or_default();
        let text = format!("{from_name} {why}; {to_name} carries on{when}.");
        let agent = self.named(backend, self.cfg.login_profile.as_deref());
        let label = if weekly { "Weekly limit" } else { reason.map_or("Can't answer", Reason::switch_label) };
        let mut data = json!({
            "text": text,
            "style": NoticeStyle::Info,
            "agentSwitch": {
                "from": backend, "to": backend, "back": false, "reason": reason, "resetsAt": resets,
                "fromName": format!("{agent} · {from_name}"), "toName": format!("{agent} · {to_name}"),
                "label": label, "carried": null,
            },
        });
        if weekly {
            data["modelFallback"] = json!({"agent": backend, "from": from_name, "to": to_name, "resetsAt": resets});
        }
        self.notice_data(data);
        crate::analytics::model_fell_back(&self.hub, backend, &from_key, &rest::model_key(backend, to));
    }

    /// Whether the turn's failure for `reason` is the model's alone, so the login goes on with another of its models
    /// rather than resting as a whole. A sign-in, credits, a start or a mode are the login's; a model the agent lacks
    /// or whose provider refused it, the model's. A limit is the model's when the login's usage says so (Claude Code:
    /// that model's own window used up, the login's not), the login's when the login's own window is used up. When its
    /// usage doesn't say (most agents count no window per model), the model's while the chain has another model on this
    /// login to try, as some providers count usage per model: a limit of the whole login then fails there too and
    /// rests the login.
    pub(super) fn model_scoped(&self, reason: Reason, now: i64) -> bool {
        match reason {
            Reason::ModelMissing | Reason::ProviderAuth => return true,
            Reason::UsageLimit | Reason::RateLimited | Reason::Overloaded => {}
            Reason::OutOfCredits | Reason::SignedOut | Reason::NotStarting | Reason::ModeMissing => return false,
        }
        let family = Family::of(&self.cfg.backend, self.cfg.model.as_deref());
        let profile = Login::of(&self.hub.store, &self.cfg).profile;
        let read = self.hub.usage.locked().windows(&self.cfg.backend, profile.as_deref()).map(|windows| {
            let login_used_up =
                windows.iter().any(|w| w.text.is_none() && w.percent >= USED_UP && !models_chain::is_scoped(&w.id));
            (family.is_some_and(|f| models_chain::model_limited(f, windows)), login_used_up)
        });
        match read {
            Some((true, _)) => {
                (reason == Reason::UsageLimit && self.next_family_free(now)) || self.other_step_free(now)
            }
            Some((false, true)) => false,
            _ => self.other_step_free(now),
        }
    }

    /// Whether Claude Code's next models (`Family::next`) has one that isn't resting on this login, for a login the
    /// chain has one step on (`fallback::model_for`).
    fn next_family_free(&self, now: i64) -> bool {
        let Some(family) = Family::of(&self.cfg.backend, self.cfg.model.as_deref()) else { return false };
        let login = fallback::login::of(&self.cfg);
        let shared = self.step().is_some_and(|s| fallback::shares_login(&self.base, s));
        !shared && family.next().iter().any(|m| rest::model_resting(&self.hub.store, &login, m.as_str(), now).is_none())
    }

    /// Whether the chain has another step on this login, on another model, that this turn hasn't passed over and that
    /// isn't resting.
    fn other_step_free(&self, now: i64) -> bool {
        let (login, current) = (fallback::login::of(&self.cfg), fallback::key_of(&self.cfg));
        (0..fallback::steps(&self.base)).any(|s| {
            let key = fallback::key(&self.base, s);
            fallback::login(&self.base, s) == login
                && key != current
                && !self.passed(&key)
                && fallback::step_rest(&self.hub.store, &self.base, s, now).is_none()
        })
    }

    /// The model the turn just failed on rests on its login for `reason` (a usage limit until the error's own
    /// `Resets in …` wait or that model's own window resets, when reported); every bot on that login shows it. Its
    /// rest, unless the reason doesn't rest it.
    pub(super) fn rest_model(&self, reason: Reason, error: &anyhow::Error, now: i64) -> Option<rest::Rest> {
        let resets = fallback::reason::resets_at(error, now).or_else(|| self.model_window_reset());
        self.record_model_rest(reason, now, resets)
    }

    /// When the window of the model the bot runs (Claude Code's weekly Opus one) is used up: when it resets.
    pub(super) fn model_window_reset(&self) -> Option<i64> {
        let family = Family::of(&self.cfg.backend, self.cfg.model.as_deref());
        let profile = Login::of(&self.hub.store, &self.cfg).profile;
        family.and_then(Family::scoped_window).and_then(|own| {
            let usage = self.hub.usage.locked();
            let windows = usage.windows(&self.cfg.backend, profile.as_deref())?;
            windows.iter().find(|w| w.id == own && w.percent >= USED_UP).and_then(|w| w.resets_at)
        })
    }

    /// The model the bot runs rests on its login for `reason`, until `resets` when known; every bot on it shows it.
    pub(super) fn record_model_rest(&self, reason: Reason, now: i64, resets: Option<i64>) -> Option<rest::Rest> {
        let login = fallback::login::of(&self.cfg);
        let model = rest::model_key(&self.cfg.backend, self.cfg.model.as_deref());
        let rest = rest::record_model(&self.hub.store, &login, &model, reason, now, resets)?;
        fallback::tell_bots(&self.hub, &login);
        Some(rest)
    }

    /// The user asked for the bot's own agent again: its own model's rest is over too.
    pub(in crate::agent::bot) fn clear_own_model(&self) {
        let model = rest::model_key(&self.base.backend, self.base.model.as_deref());
        rest::clear_model(&self.hub.store, &fallback::login(&self.base, 0), &model);
    }
}
