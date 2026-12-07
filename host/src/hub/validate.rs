//! What a bot's setup must hold before it's saved, whoever changes it (a client, a managing bot, the host).

use crate::store::BotConfig;
use anyhow::{Result, bail};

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
        bail!("workspace folder does not exist: {}", cfg.cwd);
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
    cfg.compaction.check().map_err(anyhow::Error::msg)?;
    crate::agent::fallback::check(cfg)?;
    // Thread settings: the threads' agent and its fallbacks hold to the rules a bot's own do.
    if let Some(agent) = &cfg.thread_agent
        && agent.command.as_deref().map(str::trim).unwrap_or_default().is_empty()
        && !codync_agent::backends::is_known(&agent.backend)
    {
        bail!("unknown threads' agent {}", agent.backend);
    }
    crate::agent::fallback::check(&crate::agent::fallback::threads(cfg))?;
    // Dreaming's own agent, and the agents its models are picked for.
    if let Some(agent) = &cfg.dream_agent
        && agent.command.as_deref().map(str::trim).unwrap_or_default().is_empty()
        && !codync_agent::backends::is_known(&agent.backend)
    {
        bail!("unknown dreaming agent {}", agent.backend);
    }
    if let Some((agent, _)) = cfg.dream_models.iter().find(|(agent, model)| {
        codync_agent::backends::agent_id(agent) != agent.as_str()
            || !codync_agent::backends::is_known(agent)
            || model.trim().is_empty()
    }) {
        bail!("dreamModels maps a known agent's id to a model; {agent} isn't one, or its model is empty");
    }
    Ok(())
}
