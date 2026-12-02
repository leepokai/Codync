//! Model-level fallback on one login: when the model a step runs has used up its own limit (Claude Code's weekly Fable
//! or Opus limit, `codync_agent::models_chain`) while the login has room, that model rests (`rest::record_model`) and
//! the same login goes on with its next model (Fable → Opus → Sonnet), back on its own once that rest is over.

use super::super::{Actor, NoticeStyle};
use crate::LockExt;
use crate::agent::fallback::{self, carry, rest};
use crate::agent::login_profiles::Login;
use crate::store::BotConfig;
use codync_agent::models_chain::{self, Family};
use serde_json::json;

impl Actor {
    /// The model this step runs: its own, unless that model's own limit is used up on this login (`model_rests`),
    /// then the next of the agent's models that isn't, with a line in the chat. Another model starts the agent again
    /// on it.
    pub(in crate::agent::bot) async fn settle_model(&mut self, now: i64) -> anyhow::Result<()> {
        let Some(step) = self.step() else { return Ok(()) };
        let own = fallback::effective(&self.base, step);
        let wanted = self.model_for(&own, now);
        if wanted == self.cfg.model {
            return Ok(());
        }
        if !self.retire_unprepared_reopen().await {
            anyhow::bail!(super::super::lifecycle::REOPEN_BUSY);
        }
        let from = self.cfg.model.clone().or_else(|| own.model.clone());
        self.cfg.model.clone_from(&wanted);
        if wanted == own.model {
            self.cfg.model_options.clone_from(&own.model_options);
        } else {
            self.cfg.model_options.clear();
            self.model_line(from.as_deref(), wanted.as_deref(), now);
        }
        self.restart_agent().await;
        self.mark_step();
        Ok(())
    }

    /// The model `own` (a step as set up) runs at `now`: its own, or the first of its agent's next models that isn't
    /// resting on its login when its own is.
    pub(in crate::agent::bot) fn model_for(&self, own: &BotConfig, now: i64) -> Option<String> {
        let login = fallback::login::of(own);
        let resting = |family: Family| rest::model_resting(&self.hub.store, &login, family, now).is_some();
        match Family::of(&own.backend, own.model.as_deref()) {
            Some(family) if resting(family) => family
                .next()
                .iter()
                .find(|m| !resting(**m))
                .map(|m| m.as_str().to_owned())
                .or_else(|| own.model.clone()),
            _ => own.model.clone(),
        }
    }

    /// "Fable reached its weekly limit; Opus carries on (resets in 2 d)." in the chat, `modelFallback` for the apps.
    fn model_line(&self, from: Option<&str>, to: Option<&str>, now: i64) {
        let backend = &self.cfg.backend;
        let (from_family, to_family) = (Family::of(backend, from), Family::of(backend, to));
        let name = |f: Option<Family>, m: Option<&str>| {
            f.map_or_else(|| m.unwrap_or("its model").to_owned(), |f| f.name().to_owned())
        };
        let (from_name, to_name) = (name(from_family, from), name(to_family, to));
        let login = fallback::login::of(&self.cfg);
        let resets = from_family.and_then(|f| rest::model_resting(&self.hub.store, &login, f, now)).map(|r| r.until);
        let when = resets.map(|t| format!(" (resets in {})", carry::in_words(t - now))).unwrap_or_default();
        self.notice_data(json!({
            "text": format!("{from_name} reached its weekly limit; {to_name} carries on{when}."),
            "style": NoticeStyle::Info,
            "modelFallback": {"agent": backend, "from": from_name, "to": to_name, "resetsAt": resets},
        }));
        if let (Some(f), Some(t)) = (from_family, to_family) {
            crate::analytics::model_fell_back(&self.hub, backend, f, t);
        }
    }

    /// When the turn failed on its model's own limit (its usage window used up, the login's others not) and the agent
    /// has another model that isn't resting on this login: that model rests, and whether it did.
    pub(in crate::agent::bot) fn rest_model(&self, now: i64) -> bool {
        let Some(family) = Family::of(&self.cfg.backend, self.cfg.model.as_deref()) else { return false };
        let login = fallback::login::of(&self.cfg);
        let profile = Login::of(&self.hub.store, &self.cfg).profile;
        let resets = {
            let usage = self.hub.usage.locked();
            let Some(windows) = usage.windows(&self.cfg.backend, profile.as_deref()) else { return false };
            if !models_chain::model_limited(family, windows) {
                return false;
            }
            windows.iter().find(|w| Some(w.id.as_str()) == family.scoped_window()).and_then(|w| w.resets_at)
        };
        let free = |m: &Family| rest::model_resting(&self.hub.store, &login, *m, now).is_none();
        if !family.next().iter().any(free) {
            return false;
        }
        rest::record_model(&self.hub.store, &login, family, now, resets);
        fallback::tell_bots(&self.hub, &login);
        true
    }

    /// The user asked for the bot's own agent again: its own model's rest is over too.
    pub(in crate::agent::bot) fn clear_own_model(&self) {
        if let Some(family) = Family::of(&self.base.backend, self.base.model.as_deref()) {
            rest::clear_model(&self.hub.store, &fallback::login(&self.base, 0), family);
        }
    }
}
