//! A model picked in a thread (`setThreadModel`) and its bot's Thread settings, as a pick in a bot's chat makes the
//! bot's own (`chat::chat_model`): with them on, the pick becomes the threads' agent, first of their chain, with the
//! settings picked (a step the chain has keeps its command), and the agent that led them first behind it, the rest
//! after, without the pick's login (`chain::behind_step`), at most [`MAX_FALLBACKS`]; new threads start on it. While
//! Thread settings are off a pick stays the thread's own: no default or chain changes, and the bot's chat's never does.
//! Either way a pick that runs out of usage falls back along the chain as any thread does.

use crate::agent::fallback::{MAX_FALLBACKS, chain, step_login};
use crate::hub::Hub;
use crate::store::{BotConfig, Fallback};
use anyhow::Result;
use serde_json::json;
use std::sync::Arc;

/// With Thread settings on, puts `head` (a thread's new head) first of `bot`'s threads' chain, with its model settings.
/// Whether it changed the chain.
pub fn lead(hub: &Arc<Hub>, bot: &str, head: &BotConfig) -> Result<bool> {
    let Some(owner) = hub.store.bot(bot)?.filter(|row| !row.deleted).map(|row| row.config) else { return Ok(false) };
    let Some((agent, fallbacks)) = led(&owner, head) else { return Ok(false) };
    hub.update_bot(&json!({"id": bot, "threadAgent": agent, "threadFallbacks": fallbacks}))?;
    Ok(true)
}

/// The threads' agent and fallbacks of `owner` once `head`'s step leads them; none with Thread settings off, or when it
/// leads them already with the same settings.
fn led(owner: &BotConfig, head: &BotConfig) -> Option<(Fallback, Vec<Fallback>)> {
    let first = owner.thread_agent.clone()?;
    let steps: Vec<Fallback> = std::iter::once(first).chain(owner.thread_fallbacks.iter().cloned()).collect();
    let picked = chain::own_step(head);
    // A step the chain has keeps its own command; a new one runs as the pick does.
    let same = |f: &&Fallback| step_login(f) == step_login(&picked) && f.model == picked.model;
    let agent = match steps.iter().find(same) {
        Some(step) => Fallback { model_options: picked.model_options, ..step.clone() },
        None => picked,
    };
    if agent == steps[0] {
        return None;
    }
    let mut behind = chain::behind_step(steps, &agent);
    behind.truncate(MAX_FALLBACKS);
    Some((agent, behind))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(backend: &str, model: &str) -> Fallback {
        Fallback { backend: backend.into(), model: Some(model.into()), ..Fallback::default() }
    }

    fn owner(threads: bool) -> BotConfig {
        let mut cfg: BotConfig =
            serde_json::from_value(json!({"id": "b", "name": "B", "backend": "claude", "model": "opus"}))
                .expect("a bot");
        if threads {
            cfg.thread_agent = Some(step("claude", "sonnet"));
            cfg.thread_fallbacks = vec![step("codex", "gpt-5"), step("claude", "haiku")];
        }
        cfg
    }

    fn head(backend: &str, model: &str, effort: &str) -> BotConfig {
        let mut cfg = owner(false);
        cfg.backend = backend.into();
        cfg.model = Some(model.into());
        cfg.model_options = [("effort".to_owned(), effort.to_owned())].into();
        cfg
    }

    fn models(steps: &[Fallback]) -> Vec<String> {
        steps.iter().map(|f| format!("{}/{}", f.backend, f.model.as_deref().unwrap_or(""))).collect()
    }

    #[test]
    fn a_pick_the_threads_chain_has_leads_it_with_its_settings_and_nothing_is_dropped() {
        let (agent, behind) = led(&owner(true), &head("codex", "gpt-5", "high")).expect("led");
        assert_eq!(models(std::slice::from_ref(&agent)), ["codex/gpt-5"]);
        assert_eq!(agent.model_options.get("effort").map(String::as_str), Some("high"));
        assert_eq!(models(&behind), ["claude/sonnet", "claude/haiku"]);
        // Another model on a login the chain has twice: the one picked leads, the other stays behind.
        let (agent, behind) = led(&owner(true), &head("claude", "haiku", "low")).expect("led");
        assert_eq!(models(&[agent]), ["claude/haiku"]);
        assert_eq!(models(&behind), ["claude/sonnet", "codex/gpt-5"]);
    }

    #[test]
    fn any_pick_leads_with_thread_settings_on_and_nothing_changes_with_them_off() {
        // A model the chain lacks leads it as a pick in a bot's chat does, the old lead first behind it.
        let (agent, behind) = led(&owner(true), &head("gemini", "g", "high")).expect("led");
        assert_eq!(models(&[agent]), ["gemini/g"]);
        assert_eq!(models(&behind), ["claude/sonnet", "codex/gpt-5", "claude/haiku"]);
        let (agent, behind) = led(&owner(true), &head("claude", "opus", "high")).expect("led");
        assert_eq!(models(&[agent]), ["claude/opus"]);
        assert_eq!(models(&behind), ["claude/sonnet", "codex/gpt-5", "claude/haiku"], "other models of its login stay");
        assert!(led(&owner(false), &head("claude", "opus", "high")).is_none(), "Thread settings off");
        let mut same = owner(true);
        same.thread_agent =
            Some(Fallback { model_options: [("effort".into(), "high".into())].into(), ..step("claude", "sonnet") });
        assert!(led(&same, &head("claude", "sonnet", "high")).is_none(), "it leads already");
        let (agent, _) = led(&owner(true), &head("claude", "sonnet", "max")).expect("its settings change");
        assert_eq!(agent.model_options.get("effort").map(String::as_str), Some("max"));
    }
}
