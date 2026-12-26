//! What a bot's setup must hold before it's saved, whoever changes it (a client, a managing bot, the host).

use crate::store::BotConfig;
use anyhow::{Result, bail};
use codync_mem::compaction::Threshold;

pub(crate) fn validate(cfg: &BotConfig) -> Result<()> {
    if cfg.name.trim().is_empty() {
        bail!("name is required");
    }
    cfg.limits.check()?;
    if cfg.is_group() {
        return Ok(());
    }
    // The bot a call or shortcut that names none talks to stays in sight.
    if cfg.lead && cfg.hidden {
        bail!("the lead bot can't be hidden");
    }
    // An app from before threads without a bot lists it as a hidden bot of the user's: it stays out of its roster.
    if cfg.plain && !cfg.hidden {
        bail!("the box of threads without a bot stays hidden");
    }
    if !cfg.cwd.is_empty() && !std::path::Path::new(&cfg.cwd).is_dir() {
        bail!("There's no folder {} on this computer.", cfg.cwd);
    }
    if cfg.command.as_deref().map(str::trim).unwrap_or_default().is_empty()
        && !codync_agent::backends::is_known(&cfg.backend)
    {
        bail!("unknown backend {}", cfg.backend);
    }
    // An id the agent listed (`codync_agent::modes`), sent back to it as is.
    if cfg.mode.as_deref().is_some_and(|m| m.trim().is_empty() || m.len() > 64) {
        bail!("mode must be one of the agent's mode ids, or null for its default");
    }
    if cfg.max_threads.is_some_and(|n| !(1..=crate::store::MAX_THREADS).contains(&n)) {
        bail!("maxThreads is 1 to {}, or null for no limit", crate::store::MAX_THREADS);
    }
    let (brakes, step) = (crate::store::BRAKE_PERCENTS, crate::store::BRAKE_STEP);
    if [cfg.slow_near_limit_percent, cfg.pause_near_limit_percent].iter().any(|p| !brakes.contains(p) || p % step != 0)
    {
        bail!(
            "slowNearLimitPercent and pauseNearLimitPercent are {} to {} in steps of {step}",
            brakes.start(),
            brakes.end()
        );
    }
    let minutes = crate::agent::idle_compaction::MINUTES;
    if cfg.idle_compaction_after.is_some_and(|after| !minutes.contains(&after)) {
        let (least, most) = (minutes.start(), minutes.end());
        bail!("idleCompactionAfter is {least} to {most} minutes, or null for the recommended time");
    }
    for size in [Some(cfg.compaction), cfg.idle_compaction_size.map(Threshold::Tokens)].into_iter().flatten() {
        size.check().map_err(anyhow::Error::msg)?;
    }
    crate::agent::fallback::check(cfg)?;
    // Thread settings: the threads' agent and its fallbacks hold to the rules a bot's own do.
    known_step("threads' agent", cfg.thread_agent.as_ref())?;
    crate::agent::fallback::check(&crate::agent::fallback::threads(cfg))?;
    // Dreaming's own agent, and the agents its models are picked for (an agent gone from the computer was dropped,
    // `Hub::settle_config`).
    known_step("dreaming agent", cfg.dream_agent.as_ref())?;
    if let Some((agent, _)) = cfg
        .dream_models
        .iter()
        .find(|(agent, model)| codync_agent::backends::agent_id(agent) != agent.as_str() || model.trim().is_empty())
    {
        bail!("dreamModels maps a known agent's id to a model; {agent} isn't one, or its model is empty");
    }
    Ok(())
}

/// An extra agent (`what`) runs a custom command or one the computer knows.
fn known_step(what: &str, step: Option<&crate::store::Fallback>) -> Result<()> {
    if let Some(agent) = step
        && agent.command.as_deref().map(str::trim).unwrap_or_default().is_empty()
        && !codync_agent::backends::is_known(&agent.backend)
    {
        bail!("unknown {what} {}", agent.backend);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Fallback;

    #[test]
    fn a_time_and_a_size_for_compact_while_idle_are_ones_the_apps_offer() {
        crate::agent::init_runtime();
        let base: BotConfig =
            serde_json::from_value(serde_json::json!({"id": "b", "name": "B", "backend": "claude"})).expect("a bot");
        let after = |minutes| validate(&BotConfig { idle_compaction_after: minutes, ..base.clone() });
        for ok in [None, Some(5), Some(37), Some(1440)] {
            after(ok).unwrap_or_else(|e| panic!("{ok:?}: {e}"));
        }
        for bad in [0, 4, 1441] {
            assert!(after(Some(bad)).is_err(), "{bad} minutes");
        }
        let size = |tokens| validate(&BotConfig { idle_compaction_size: tokens, ..base.clone() });
        for ok in [None, Some(50_000), Some(400_000)] {
            size(ok).unwrap_or_else(|e| panic!("{ok:?}: {e}"));
        }
        for bad in [40_000, 125_000] {
            assert!(size(Some(bad)).is_err(), "{bad} tokens");
        }
    }

    #[test]
    fn dreamings_agent_and_models_must_be_known_and_named() {
        crate::agent::init_runtime();
        let base: BotConfig =
            serde_json::from_value(serde_json::json!({"id": "b", "name": "B", "backend": "claude"})).expect("a bot");
        validate(&base).expect("the bot as it is");
        let step = |backend: &str, command: Option<&str>| Fallback {
            backend: backend.into(),
            command: command.map(Into::into),
            ..Fallback::default()
        };
        let agent = |s| BotConfig { dream_agent: Some(s), ..base.clone() };
        assert!(validate(&agent(step("nope", None))).is_err(), "an unknown agent");
        validate(&agent(step("nope", Some("my-agent")))).expect("a custom command");
        let models = |agent: &str, model: &str| BotConfig {
            dream_models: [(agent.to_owned(), model.to_owned())].into(),
            ..base.clone()
        };
        validate(&models("claude", "haiku")).expect("a known agent's model");
        assert!(validate(&models("claude", " ")).is_err(), "an empty model");
        assert!(validate(&models("claude-acp", "haiku")).is_err(), "an alias, which dreaming wouldn't find");
    }
}
