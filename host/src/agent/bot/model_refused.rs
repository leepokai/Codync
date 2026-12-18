//! A model the agent no longer offers: a session the agent refuses the bot's stored model on, and whose model list
//! doesn't have it any more, opens on the agent's default model instead, the stored model is cleared and the chat says
//! so. Before 2.65.0 every turn failed to start (`turn_finished` `no_model`) until the user picked another model.
//! Only the bot's own model on its own agent: a fallback step's model, or one the chain moved to, moves the turn on
//! as before (`fallback::reason`).

use super::Actor;
use super::launch::select_model;
use crate::store::BotConfig;
use anyhow::Result;
use codync_agent::acp::{self, Acp, Failure, FailureKind};
use serde_json::{Value, json};

/// The model a session was put on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Picked {
    /// The bot's own (or none was set).
    Own,
    /// The agent's default, the bot's `model` being one the agent no longer lists.
    AgentsDefault { refused: String },
}

/// [`select_model`]; where `may_drop` and the agent refused the bot's model because it no longer lists it, the
/// session stays on the agent's default model, without the refused model's options.
pub(super) async fn select_or_default(
    acp: &Acp,
    res: &Value,
    sid: &str,
    cfg: &BotConfig,
    may_drop: bool,
) -> Result<(Value, Picked)> {
    match select_model(acp, res, sid, cfg).await {
        Ok(selected) => Ok((selected, Picked::Own)),
        Err(error) => {
            let Some(refused) = cfg.model.as_deref().filter(|m| may_drop && unlisted_refused(res, m, &error)) else {
                return Err(error);
            };
            let default = BotConfig { model: None, model_options: std::collections::BTreeMap::new(), ..cfg.clone() };
            let selected = select_model(acp, res, sid, &default).await?;
            Ok((selected, Picked::AgentsDefault { refused: refused.to_owned() }))
        }
    }
}

/// Whether `error` is the agent refusing `model` itself (not one of its options) and the session's model list
/// (`res`) doesn't have it: an agent that lists no models, or still lists it, may refuse it for another reason.
fn unlisted_refused(res: &Value, model: &str, error: &anyhow::Error) -> bool {
    let refused = error.downcast_ref::<Failure>().is_some_and(|f| f.kind == FailureKind::NoModel);
    let listed = acp::models::model_ids(res);
    let base = acp::models::cursor_variant(model).map_or(model, |(name, _)| name);
    refused && !listed.is_empty() && !listed.iter().any(|id| id == model || id == base)
}

impl Actor {
    /// Whether a session may open on the agent's default when it refuses the bot's model: on the bot's own agent and
    /// model, not a fallback step's nor one the chain moved it to.
    pub(super) fn may_drop_model(&self, moved: bool) -> bool {
        !moved && self.step().is_none_or(|step| step == 0)
    }

    /// The session opened on the agent's default for lack of `picked`'s refused model: the bot's stored model and its
    /// options are cleared, unless the user picked another meanwhile, and the chat says so. A thread's or group chat's
    /// model comes from its bot (or the user's pick for it), which gives it back, so only its session gives way.
    pub(super) fn settle_picked(&mut self, picked: Picked) {
        let Picked::AgentsDefault { refused } = picked else { return };
        let stored = self.hub.store.bot(&self.cfg.id).ok().flatten().and_then(|row| row.config.model);
        let clear = !self.cfg.is_thread() && stored.as_deref() == Some(refused.as_str());
        crate::analytics::bot_model_dropped(&self.hub, &self.cfg.backend, clear);
        if clear {
            // Already so here, so the save's `Reconfigure` sees no new model: the session it just opened stays.
            for cfg in [&mut self.cfg, &mut self.base] {
                cfg.model = None;
                cfg.model_options.clear();
            }
            let patch = json!({"id": self.cfg.id, "model": null, "modelOptions": {}});
            if let Err(error) = self.hub.update_bot(&patch) {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't clear a refused model");
            }
        }
        let agent = crate::agent::fallback::name(&self.cfg.backend);
        self.notice(
            &format!(
                "{agent} no longer offers {refused}, the model set here, so this works on {agent}'s default model \
                 now. Pick another under Model."
            ),
            super::NoticeStyle::Info,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(ids: &[&str]) -> Value {
        let options: Vec<Value> = ids.iter().map(|id| json!({"value": id, "name": id})).collect();
        json!({"configOptions": [{"id": "model", "category": "model", "type": "select", "options": options}]})
    }

    #[test]
    fn only_a_refused_model_the_agent_no_longer_lists_is_dropped() {
        let refused = Failure::error(FailureKind::NoModel, "Couldn't select model gpt-old: invalid value");
        assert!(unlisted_refused(&listing(&["gpt-5.5"]), "gpt-old", &refused));
        assert!(
            !unlisted_refused(&listing(&["gpt-old"]), "gpt-old", &refused),
            "still listed: refused for another reason"
        );
        assert!(!unlisted_refused(&json!({}), "gpt-old", &refused), "an agent that lists none can't tell");
        let option = super::super::StartFailure::error(super::super::StartKind::OptionRefused, "effort=max");
        assert!(!unlisted_refused(&listing(&["gpt-5.5"]), "gpt-old", &option), "an option, not the model");
    }
}
