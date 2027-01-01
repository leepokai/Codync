//! A model the agent no longer offers: a session the agent refuses the bot's stored model on, and whose model list
//! doesn't have it any more, opens on the agent's default model instead, the stored model is cleared and the chat says
//! so. Before 2.65.0 every turn failed to start (`turn_finished` `no_model`) until the user picked another model.
//! Only the bot's own model on its own agent: a fallback step's model, or one the chain moved to, moves the turn on
//! as before (`fallback::reason`).

use super::Actor;
use super::launch::{Asks, select_model};
use super::opening::TurnedDown;
use crate::agent::project_settings;
use crate::store::BotConfig;
use anyhow::Result;
use codync_agent::acp::{self, Failure, FailureKind};
use serde_json::{Value, json};

/// The model a session was put on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Picked {
    /// The bot's own (or none was set).
    Own,
    /// The agent's default, the bot's `model` being one the agent no longer lists; `has_provider`: it lists others of
    /// that model's provider (`openai` of `openai/gpt-old`).
    AgentsDefault { refused: String, has_provider: bool },
    /// The one the agent opened it on (`current`, where it says so): the agent asked before it switched to the bot's
    /// `wanted` model, and the user turned that down.
    Kept { wanted: String, current: Option<String> },
}

/// [`select_model`]; where `may_drop` and the agent refused the bot's model because it no longer lists it, the
/// session stays on the agent's default model, without the refused model's options. A model the user turned down
/// leaves it on the one it opened on.
pub(crate) async fn select_or_default(
    asks: &mut impl Asks,
    res: &Value,
    sid: &str,
    cfg: &BotConfig,
    may_drop: bool,
) -> Result<(Value, Picked)> {
    match select_model(asks, res, sid, cfg).await {
        Ok(selected) => Ok((selected, Picked::Own)),
        Err(error) if error.is::<TurnedDown>() => {
            let wanted = cfg.model.clone().unwrap_or_default();
            Ok((res.clone(), Picked::Kept { wanted, current: acp::models::current(res) }))
        }
        Err(error) => {
            let Some(refused) = cfg.model.as_deref().filter(|m| may_drop && unlisted_refused(res, m, &error)) else {
                return Err(error);
            };
            let default = BotConfig { model: None, model_options: std::collections::BTreeMap::new(), ..cfg.clone() };
            let selected = select_model(asks, res, sid, &default).await?;
            let has_provider = lists_provider_of(res, refused);
            Ok((selected, Picked::AgentsDefault { refused: refused.to_owned(), has_provider }))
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

/// Whether the session's model list (`res`) has a model of the provider `model` names (`openai` of `openai/gpt-old`).
fn lists_provider_of(res: &Value, model: &str) -> bool {
    let Some((provider, _)) = model.split_once('/') else { return false };
    let listed = acp::models::model_ids(res);
    listed.iter().any(|id| id.split_once('/').is_some_and(|(other, _)| other == provider))
}

/// Whether `model` names a family whose version the agent picks (`fable`, `opus[1m]`), not one version
/// (`claude-fable-5-2`): the agent dropping one it still runs is a fault of ours or of its list (#1407).
fn is_alias(model: &str) -> bool {
    let name = model.split('[').next().unwrap_or(model);
    !name.contains(|c: char| c.is_ascii_digit())
}

/// Whether the live row still holds `refused` on the agent and login the session (`opened`) was opened on: if not, the
/// user picked something else since, which is theirs to keep.
fn still_refused(live: &BotConfig, opened: &BotConfig, refused: &str) -> bool {
    live.model.as_deref() == Some(refused)
        && live.backend == opened.backend
        && live.login_profile == opened.login_profile
}

impl Actor {
    /// Whether a session may open on the agent's default when it refuses the bot's model: on the bot's own agent and
    /// model, not a fallback step's nor one the chain moved it to.
    pub(super) fn may_drop_model(&self, moved: bool) -> bool {
        !moved && self.step().is_none_or(|step| step == 0)
    }

    /// Clears the bot's stored `refused` model and its options, checked on the live row under the save's lock: a
    /// model, agent or login the user saved since the session opened is theirs and stays. Whether it was cleared.
    fn clear_refused(&mut self, refused: &str) -> bool {
        let opened = self.cfg.clone();
        let patch = json!({"id": self.cfg.id, "model": null, "modelOptions": {}});
        let mut changed = false;
        let saved = self.hub.update_bot_if(&patch, |row| {
            changed = !still_refused(&row.config, &opened, refused);
            if changed {
                anyhow::bail!("the bot's model changed since its session opened")
            }
            Ok(())
        });
        match saved {
            Ok(_) => {
                // The save's `Reconfigure` reaches this actor after this returns and sees no new model, so the session
                // it just opened stays.
                for cfg in [&mut self.cfg, &mut self.base] {
                    cfg.model = None;
                    cfg.model_options.clear();
                }
                true
            }
            Err(_) if changed => false,
            Err(error) => {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't clear a refused model");
                false
            }
        }
    }

    /// The project that sets `model` up in its own agent settings, which the chat doesn't use
    /// (`project_settings::kept_from_chat`).
    async fn project_with(&self, model: &str, has_provider: bool) -> Option<String> {
        let (cfg, model) = (self.cfg.clone(), model.to_owned());
        let read = tokio::task::spawn_blocking(move || project_settings::kept_from_chat(&cfg, &model, has_provider));
        read.await.unwrap_or_else(|error| {
            tracing::warn!(error = format!("{error:#}"), "couldn't read the project's agent settings");
            None
        })
    }

    /// Says in the chat when the session opened on another model than the bot's.
    pub(super) async fn settle_picked(&mut self, picked: Picked) {
        match picked {
            Picked::Own => {}
            Picked::AgentsDefault { refused, has_provider } => self.settle_refused(refused, has_provider).await,
            Picked::Kept { wanted, current } => {
                let text = match current {
                    Some(current) => format!(
                        "You turned down the switch to {wanted}, so this conversation stays on {current}. To stop being \
                         asked, pick that one under Model."
                    ),
                    None => format!(
                        "You turned down the switch to {wanted}, so this conversation stays on the model it was on. To \
                         stop being asked, pick another under Model."
                    ),
                };
                self.notice(&text, super::NoticeStyle::Info);
            }
        }
    }

    /// The session opened on the agent's default for lack of the `refused` model: the bot's stored model and its
    /// options are cleared, unless the user picked another meanwhile, and the chat says so, and where the model is when
    /// the bot's project sets it up. A thread's or group chat's model comes from its bot (or the user's pick for it),
    /// which gives it back, so only its session gives way.
    async fn settle_refused(&mut self, refused: String, has_provider: bool) {
        let clear = !self.cfg.is_thread() && self.clear_refused(&refused);
        let project = self.project_with(&refused, has_provider).await;
        crate::analytics::bot_model_dropped(&self.hub, &self.cfg.backend, clear, is_alias(&refused), project.is_some());
        let agent = crate::agent::fallback::name(&self.cfg.backend);
        let text = match project {
            Some(project) => format!(
                "{agent} doesn't have {refused} in this chat: the project {project} sets it up in its own agent \
                 settings, which the chat doesn't use. Turn on “Use the project's agent settings in the chat” in this \
                 bot's settings, then set the model again. Until then this works on the agent's default model."
            ),
            None => format!(
                "{agent} no longer offers {refused}, the model set here, so this works on {agent}'s default model \
                 now. Pick another under Model."
            ),
        };
        self.notice(&text, super::NoticeStyle::Info);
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

    #[test]
    fn a_refused_models_provider_is_there_when_another_of_its_models_is_listed() {
        assert!(lists_provider_of(&listing(&["opencode/big-pickle", "openai/gpt-new"]), "openai/gpt-old"));
        for list in [listing(&["opencode/big-pickle", "openai-eu/gpt-new", "openai"]), json!({})] {
            assert!(!lists_provider_of(&list, "openai/gpt-old"), "{list}");
        }
        assert!(!lists_provider_of(&listing(&["gpt-new"]), "gpt-old"), "an agent whose models name no provider");
    }

    #[test]
    fn an_alias_is_a_model_named_without_a_version() {
        for alias in ["fable", "opus[1m]", "opusplan"] {
            assert!(is_alias(alias), "{alias}");
        }
        for version in ["claude-fable-5-2", "gpt-5.5", "claude-opus-5-6[1m]"] {
            assert!(!is_alias(version), "{version}");
        }
    }

    #[test]
    fn a_model_the_user_picked_since_the_session_opened_is_not_cleared() {
        let mut opened: BotConfig =
            serde_json::from_value(json!({"id": "b", "name": "B", "backend": "codex"})).expect("a bot config");
        opened.model = Some("gpt-old".into());
        assert!(still_refused(&opened, &opened, "gpt-old"));
        let mut picked = opened.clone();
        picked.model = Some("gpt-5.5".into());
        assert!(!still_refused(&picked, &opened, "gpt-old"), "the user's new model stays");
        let mut moved = opened.clone();
        moved.backend = "claude".into();
        assert!(!still_refused(&moved, &opened, "gpt-old"), "another agent's same-named model stays");
        let mut login = opened.clone();
        login.login_profile = Some("work".into());
        assert!(!still_refused(&login, &opened, "gpt-old"), "another login stays");
    }

    /// The *Bug fixes* insight of #1690 tells a model only the project sets up from one the agent dropped.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_dropped_model_is_reported_with_whether_the_bots_project_sets_it_up() {
        use crate::agent::bot::test_support::{turbo_cfg, turbo_test_actor};

        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-dropped-model-{}", uuid::Uuid::new_v4()));
        let project = dir.join("app");
        std::fs::create_dir_all(&project).expect("create the project");
        std::fs::write(project.join("opencode.jsonc"), r#"{"providers": {"company": {}}}"#).expect("write its config");
        let mut cfg = turbo_cfg("dropped", &dir, None, false);
        cfg.backend = "opencode".into();
        cfg.projects = vec![project.to_string_lossy().into_owned()];
        let hub = crate::chat::calls::context::tests::hub();
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, codync_network::Access::Allow, None).await;
        for (model, has_provider) in [("company/coder", false), ("other/coder", false), ("company/coder", true)] {
            fixture.actor.settle_picked(Picked::AgentsDefault { refused: model.into(), has_provider }).await;
        }

        let events = hub.analytics.take_events();
        let dropped = events.iter().filter(|e| e["event"] == "bot_model_dropped");
        let in_project: Vec<&Value> = dropped.map(|e| &e["properties"]["in_project"]).collect();
        assert_eq!(in_project, [true, false, false]);
        assert!(!json!(events).to_string().contains("coder"), "never which model");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
