//! Model-level fallback on one login. A failure can be one model's alone (`fallback::failed`): Claude Code's weekly
//! Fable or Opus limit (`codync_agent::models_chain`), or a limit of a model the chain has another step on the same
//! login for. Then only that model rests (`rest::record_model`), and the login goes on with its next model: the chain's
//! next step on it, or, with none, Claude Code's next model (Fable → Opus → Sonnet, `fallback::model_for`). Moving to
//! another model on the login the bot is on keeps its session: the agent starts again in it on that model.

use super::super::{Actor, NoticeStyle};
use crate::agent::fallback::{self, Reason, carry, rest};
use codync_agent::models_chain::Family;
use serde_json::json;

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
        // interface-text-ok: only an app from before `agentSwitch` shows it, the others word the switch themselves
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

    /// The user asked for the bot's own agent again: its own model's rest is over too.
    pub(in crate::agent::bot) fn clear_own_model(&self) {
        let model = rest::model_key(&self.base.backend, self.base.model.as_deref());
        rest::clear_model(&self.hub.store, &fallback::login(&self.base, 0), &model);
    }
}
