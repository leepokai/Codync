//! What the user picks in a bot's chat, from its message box (`setChatModel`): an agent, login and model. The chat is
//! the bot, so the pick is the bot's own setting, step 0 of its chain, as its settings would make it. Two things make
//! it fit a bot on a fallback: the agent it ran on before keeps a place, first of its fallbacks (nothing the user set
//! up is dropped by a pick), and the login picked stops resting and the bot moves to it now when idle (as Switch back),
//! else on its next turn: the user asked for it.

use crate::agent::bot::Cmd;
use crate::agent::fallback::{self, MAX_FALLBACKS};
use crate::hub::Hub;
use crate::store::{BotConfig, Fallback};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

/// An agent, login and model the user picks for a bot's chat.
pub struct Pick {
    pub backend: String,
    /// None: the agent's default login.
    pub login_profile: Option<String>,
    /// None: the agent's default model.
    pub model: Option<String>,
    pub options: BTreeMap<String, String>,
}

/// Puts bot `id`'s chat on `pick`: the bot's own agent, login and model. Its updated wire shape.
pub fn set(hub: &Arc<Hub>, id: &str, pick: &Pick) -> Result<Value> {
    let Some(row) = hub.store.bot(id)?.filter(|row| !row.deleted) else { bail!("unknown bot") };
    if row.config.is_group() {
        bail!("a group has no agent of its own");
    }
    let fallbacks = with_own_behind(&row.config, pick);
    let mut patch = json!({
        "id": id, "backend": pick.backend, "loginProfile": pick.login_profile, "model": pick.model,
        "modelOptions": pick.options, "fallbacks": fallbacks,
    });
    // Another agent: no command of the old one's, but the one the chain's step on that login runs, if any (a pick of
    // a fallback on a command of the user's runs on that command, not on the computer's own CLI of that agent); the
    // bot's mode carries as it is (the agent runs its stand-in).
    let command = head_command(&row.config, pick);
    let other_agent = pick.backend != row.config.backend;
    if other_agent {
        patch["command"] = command.clone().map_or(Value::Null, Value::String);
    }
    let bot = hub.update_bot(&patch)?;
    let saved = hub.store.bot(id)?.map(|row| row.config).unwrap_or(row.config);
    // The user asked for it: its rest is over, and the bot goes to it now when idle.
    let on_fallback = hub.runtime(id).agent_step.is_some();
    fallback::end_rest(hub, &fallback::login(&saved, 0));
    if on_fallback {
        hub.send_cmd(id, Cmd::SwitchBack)?;
    }
    crate::analytics::chat_model_picked(hub, &saved.backend, on_fallback, other_agent && command.is_some());
    Ok(bot)
}

/// The command `pick` runs on as `cfg`'s own agent: the bot's own on its own agent, else the one `cfg`'s step on the
/// pick's login runs (None: the agent's own CLI).
fn head_command(cfg: &BotConfig, pick: &Pick) -> Option<String> {
    if pick.backend == cfg.backend {
        return cfg.command.clone();
    }
    fallback::chain::step_command(cfg, &pick.backend, pick.login_profile.as_deref())
}

/// `cfg`'s fallbacks once `pick` is its own agent: the agent it ran on before first (unless it is the pick's login),
/// then the rest, without the pick's login, at most [`MAX_FALLBACKS`].
fn with_own_behind(cfg: &BotConfig, pick: &Pick) -> Vec<Fallback> {
    let head = BotConfig {
        backend: pick.backend.clone(),
        login_profile: pick.login_profile.clone(),
        model: pick.model.clone(),
        command: head_command(cfg, pick),
        ..cfg.clone()
    };
    let mut steps = fallback::chain::behind(&head, cfg);
    steps.truncate(MAX_FALLBACKS);
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(backend: &str, profile: Option<&str>, model: &str) -> Pick {
        Pick {
            backend: backend.into(),
            login_profile: profile.map(str::to_owned),
            model: Some(model.into()),
            options: BTreeMap::new(),
        }
    }

    fn bot() -> BotConfig {
        serde_json::from_value(json!({"id": "b", "name": "B", "backend": "claude", "model": "opus",
            "fallbacks": [{"backend": "codex", "model": "gpt"}, {"backend": "claude", "loginProfile": "work"}]}))
        .expect("a bot")
    }

    #[test]
    fn the_agent_it_ran_on_moves_behind_the_pick_and_nothing_is_dropped() {
        let logins = |steps: Vec<Fallback>| steps.iter().map(fallback::step_login).collect::<Vec<_>>();
        // Codex picked (on its fallback): Claude Code first behind it, with its model, then the rest.
        let steps = with_own_behind(&bot(), &pick("codex", None, "gpt-5.5"));
        assert_eq!(logins(steps.clone()), ["claude", "claude#profile-work"]);
        assert_eq!(steps[0].model.as_deref(), Some("opus"));
        // Another model of its own login: the chain stays as it is.
        assert_eq!(logins(with_own_behind(&bot(), &pick("claude", None, "sonnet"))), ["codex", "claude#profile-work"]);
        // A login the chain doesn't have: the old own first, at most three behind it.
        let full = with_own_behind(&bot(), &pick("gemini", None, "g"));
        assert_eq!(logins(full), ["claude", "codex", "claude#profile-work"]);
        // A chain from one model to another on its own login: a pick of one of them keeps the others behind it.
        let mut models = bot();
        models.fallbacks[1] =
            Fallback { backend: "claude".into(), model: Some("sonnet".into()), ..Fallback::default() };
        let steps = with_own_behind(&models, &pick("claude", None, "sonnet"));
        let models_of = steps.iter().map(|f| (f.backend.as_str(), f.model.as_deref())).collect::<Vec<_>>();
        assert_eq!(models_of, [("claude", Some("opus")), ("codex", Some("gpt"))]);
    }

    #[test]
    fn a_pick_of_a_step_on_a_command_runs_on_that_command() {
        let mut cfg = bot();
        cfg.command = Some("own-claude".into());
        cfg.fallbacks[0].command = Some("wrapped-codex".into());
        assert_eq!(head_command(&cfg, &pick("codex", None, "gpt")).as_deref(), Some("wrapped-codex"));
        assert_eq!(head_command(&cfg, &pick("claude", None, "sonnet")).as_deref(), Some("own-claude"));
        assert_eq!(head_command(&cfg, &pick("gemini", None, "g")), None);
        // The agent it ran on keeps its own command behind the pick.
        let steps = with_own_behind(&cfg, &pick("codex", None, "gpt"));
        assert_eq!((steps[0].backend.as_str(), steps[0].command.as_deref()), ("claude", Some("own-claude")));
    }
}
