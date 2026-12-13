//! The user switches what a thread of theirs runs on (`setThreadModel`), as they switch a bot's in its chat: the model
//! and its settings, and the agent and login with them. What they pick heads the thread's chain, with its bot's chain
//! behind it (`fallback::chain`): a pick that hits a limit falls back along the bot's chain and comes back to the pick
//! once it recovers. The task's setup keeps it (across a host restart too), so a thread still waiting starts on it, and
//! a thread already there is reconfigured, which starts its agent again on it (after a turn that runs). A thread on a
//! fallback takes the pick too: a model alone is a pick of the login it runs on. A pick of a login that rests ends the
//! rest, as Switch back does: the user asked for it. **Follow the bot** (`follow`) drops the pick, so the bot's own agent
//! heads the chain again. The conversation goes on: another login of the same agent reopens the session it was in where
//! its logins share their sessions, anything else starts a new session that hears a recap of the thread so far
//! (`agent::bot`'s handoff). Only that thread changes: its bot's setup stays as it is. An agent that isn't installed or a
//! login known to be signed out is refused, and nothing changes.

use super::archive;
use super::tasks::{self, Model, Setup, Task};
use super::thread::{Refused, writable};
use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::agent::fallback::login;
use crate::hub::Hub;
use crate::store::BotConfig;
use anyhow::Result;
use serde_json::Value;
use std::sync::Arc;

/// An agent and the login it runs on (none: its default one), as the user picks them.
pub struct Agent {
    pub backend: String,
    pub login_profile: Option<String>,
}

/// What the user picks for a thread.
pub enum Pick {
    /// A model, on `Agent` when given (none: the login the thread runs on now).
    Model(Model, Option<Agent>),
    /// Follow the bot: its own agent, login and model head the thread's chain again.
    Follow,
}

/// What a switch changed, for analytics.
#[derive(Clone, Copy, Default, Debug)]
pub struct Switched {
    /// It runs on another agent now.
    pub agent: bool,
    /// It runs on another login now: another agent, or another login profile of the same one.
    pub login: bool,
    /// What the switch did to a fallback its thread was on.
    pub on_fallback: OnFallback,
    /// With Thread settings on, the pick leads the threads' chain now (`thread_chain::lead`).
    pub thread_settings: bool,
}

/// What a switch did to the fallback its thread was on (`onFallback` in analytics).
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum OnFallback {
    /// It wasn't on one.
    #[default]
    No,
    /// It picked a model of the fallback's login, which heads its chain now.
    StepModel,
    /// It picked another agent or login, or followed the bot, and the thread moves to it.
    Left,
}

impl OnFallback {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::No => "no",
            Self::StepModel => "stepModel",
            Self::Left => "left",
        }
    }
}

/// Puts `bot`'s task `id` on `pick`; its thread, if it has one, runs on it from now on.
pub fn set_model(hub: &Arc<Hub>, bot: &str, id: &str, pick: &Pick) -> Result<Switched> {
    // Read once, before the box's lock: whether the agent is installed and its logins signed in (a model alone stays
    // on the login the thread runs on).
    let agents = if matches!(pick, Pick::Model(_, None)) { Vec::new() } else { codync_agent::backends::list() };
    let (mut switched, head) = set_on(hub, bot, id, pick, &agents)?;
    if let Some(head) = head {
        switched.thread_settings = super::thread_chain::lead(hub, bot, &head)?;
    }
    Ok(switched)
}

/// [`set_model`] with the computer's `agents` (`backends::list`): what changed, and the head of the thread's chain now
/// for a model picked (none for Follow the bot).
fn set_on(hub: &Hub, bot: &str, id: &str, pick: &Pick, agents: &[Value]) -> Result<(Switched, Option<BotConfig>)> {
    if let Pick::Model(model, _) = pick {
        model.check()?;
    }
    let owner = hub.store.bot(bot)?.filter(|row| !row.deleted).map(|row| row.config);
    let Some(owner) = owner else { anyhow::bail!("unknown bot") };
    // As its threads start (`dispatch`): with Thread settings on on the threads' agent and chain.
    let chain = crate::agent::fallback::threads(&owner);
    // A thread that ended a while ago comes back into the box first, as a message to it does.
    archive::bring_back(hub, bot, id)?;
    // Under the box's lock, which a thread starts under from its row as saved then (`dispatch::begin`): the switch
    // reaches either that row or the actor it started.
    let switched = tasks::change(hub, bot, |tasks| {
        let task = tasks::find(tasks, id)?;
        writable(task)?;
        let thread = task.thread.as_deref().and_then(|t| hub.store.bot(t).ok().flatten()).filter(|row| !row.deleted);
        // What it runs on now: on a fallback, that step.
        let running = thread.as_ref().map(|row| running(hub, &row.config));
        let setup = picked(&task.setup, pick, running.as_ref());
        // A plan thread in the user's own folder takes only an agent that can be held read only there.
        let plan_in_place = task.kind == tasks::Kind::Plan && task.copy_of.is_none();
        let backend = setup.over(&chain).backend;
        if plan_in_place
            && !crate::chat::work::plan::hold_of(&backend, thread.as_ref().map_or("", |row| row.config.cwd.as_str()))
                .in_place()
        {
            anyhow::bail!(
                "{} can't be held read only in this folder: pick another agent for this plan thread",
                crate::agent::fallback::name(&backend)
            );
        }
        let switched = if let Some(row) = thread {
            switch(hub, &owner, &chain, row, &setup, agents, task)?
        } else {
            check(hub, &task.setup.over(&chain), &setup.over(&chain), agents)?
        };
        let head = matches!(pick, Pick::Model(..)).then(|| setup.over(&chain));
        task.setup = setup;
        Ok((switched, head))
    })?;
    hub.emit_bot(bot);
    Ok(switched)
}

/// Thread `thread` as it runs now: the fallback step it is on, else its own agent.
pub(super) fn running(hub: &Hub, thread: &BotConfig) -> BotConfig {
    crate::agent::fallback::effective(thread, crate::agent::bot::kept_step(&hub.store, thread))
}

/// `setup` with `pick`: a model with its agent and login (none named: the login of `running`, what the thread runs on
/// now, else the setup's own), or none of them to follow the bot.
fn picked(setup: &Setup, pick: &Pick, running: Option<&BotConfig>) -> Setup {
    let mut setup = setup.clone();
    match pick {
        Pick::Follow => setup.unpin(),
        Pick::Model(model, agent) => {
            let on = match (agent, running) {
                (Some(agent), _) => Some((agent.backend.clone(), agent.login_profile.clone())),
                (None, Some(run)) => Some((run.backend.clone(), run.login_profile.clone())),
                (None, None) => None,
            };
            if let Some((backend, profile)) = on {
                setup.backend = Some(backend);
                setup.login_profile = Some(profile.unwrap_or_default());
            }
            setup.model = Some(model.clone());
        }
    }
    setup
}

/// Puts thread `row` of `task` (of bot `owner`, whose threads' chain is `chain`) on `setup`, and its actor while it
/// runs: the thread moves to its new head now when idle, else on its next turn, and the head's rest ends.
fn switch(
    hub: &Hub,
    owner: &BotConfig,
    chain: &BotConfig,
    row: crate::store::BotRow,
    setup: &Setup,
    agents: &[Value],
    task: &Task,
) -> Result<Switched> {
    let (from, cfg, step, switched) = {
        // Saved and sent under one lock, as `fallbacks_changed` does, so a later change reaches the thread after this
        // one.
        let _g = hub.emit_lock.locked();
        let step = crate::agent::bot::kept_step(&hub.store, &row.config);
        let from = crate::agent::fallback::effective(&row.config, step);
        let mut cfg = head(&row.config, setup, chain);
        // A thread that ended may have lost the worktree it worked in: it goes back to its task's folder, as a message
        // to it does (`thread::back_to_folder`).
        if !std::path::Path::new(&cfg.cwd).is_dir() {
            cfg.cwd = task.folder(owner);
        }
        let mut switched = check(hub, &from, &cfg, agents)?;
        if step > 0 {
            switched.on_fallback = if switched.login { OnFallback::Left } else { OnFallback::StepModel };
        }
        hub.store.save_bot(&cfg)?;
        if hub.has_actor(&cfg.id) {
            hub.send_cmd(&cfg.id, Cmd::Reconfigure(Box::new(cfg.clone())))?;
            // The user picked it: its rest is over, and the thread goes to it now when idle (`switch_back`).
            if step > 0 || resting(hub, &cfg) {
                hub.send_cmd(&cfg.id, Cmd::SwitchBack)?;
            }
            return Ok(switched);
        }
        (from, cfg, step, switched)
    };
    // No actor runs it (under the box's lock, which a thread starts under): its line is written outside the emit lock,
    // which writing an entry takes.
    leave_offline(hub, &from, &cfg, row.session_id, step, switched.login)?;
    Ok(switched)
}

/// A thread no actor runs, which ran as `from` on step `step`, starts again on the head of `cfg`'s chain, whose rest
/// ends: it leaves the fallback it was on, and with `owe`, its next turn hears a recap of the conversation (session
/// `session` was `from`'s).
fn leave_offline(
    hub: &Hub,
    from: &BotConfig,
    cfg: &BotConfig,
    session: Option<String>,
    step: usize,
    owe: bool,
) -> Result<()> {
    crate::agent::fallback::end_rest(hub, &login(cfg, 0));
    if step > 0 {
        crate::agent::bot::leave_fallback(hub, cfg)?;
    }
    if owe {
        crate::agent::bot::owe_switch(hub, from, cfg, session)?;
    }
    Ok(())
}

/// Thread `thread` headed by `setup`'s pick (or, with none, by its bot's own agent, login and model from `chain`),
/// with `chain` behind it.
fn head(thread: &BotConfig, setup: &Setup, chain: &BotConfig) -> BotConfig {
    let mut cfg = if setup.pinned() {
        // Over the thread's own setup, so another agent's mode and Fast mode settle as it starts there, and an agent
        // its chain runs on a command of the user's starts on that command (`Setup::over`).
        let base = thread.clone();
        let picked = Setup {
            backend: setup.backend.clone(),
            login_profile: setup.login_profile.clone(),
            model: setup.model.clone(),
            ..Setup::default()
        };
        picked.over(&base)
    } else {
        let own = crate::agent::fallback::chain::own_step(chain);
        BotConfig { fast_mode: chain.fast_mode, ..crate::agent::fallback::on(thread, &own) }
    };
    crate::agent::fallback::chain::follow(&mut cfg, chain);
    cfg
}

/// Whether the login heading `cfg`'s chain rests now.
fn resting(hub: &Hub, cfg: &BotConfig) -> bool {
    crate::agent::fallback::rest::get(&hub.store, &login(cfg, 0), crate::store::now_ms()).is_some()
}

/// Switch back for `bot`'s task `id`: its thread goes back to the agent heading its chain, whose rest ends, now when
/// idle (else on its next turn); one no actor runs starts there next time.
pub fn switch_back(hub: &Hub, bot: &str, id: &str) -> Result<()> {
    let Some(thread) = tasks::thread_of_task(&hub.store, bot, id) else { anyhow::bail!("this task has no thread") };
    if hub.has_actor(&thread) {
        return hub.send_cmd(&thread, Cmd::SwitchBack);
    }
    let Some(row) = hub.store.bot(&thread)?.filter(|row| !row.deleted) else { return Ok(()) };
    let step = crate::agent::bot::kept_step(&hub.store, &row.config);
    if step == 0 {
        crate::agent::fallback::end_rest(hub, &login(&row.config, 0));
        return Ok(());
    }
    let from = crate::agent::fallback::effective(&row.config, step);
    leave_offline(hub, &from, &row.config, row.session_id, step, true)?;
    crate::analytics::agent_returned(hub, &row.config.backend, crate::analytics::Returned::Manual);
    hub.emit_bot(bot);
    Ok(())
}

/// Whether a thread moving from `was` to `run` may: its login profile is its agent's, and on another login, the agent
/// is installed and that login isn't known to be signed out. What changes.
fn check(hub: &Hub, was: &BotConfig, run: &BotConfig, agents: &[Value]) -> Result<Switched> {
    let switched = Switched {
        agent: run.backend != was.backend,
        login: login::of(run) != login::of(was),
        on_fallback: OnFallback::No,
        thread_settings: false,
    };
    if switched.login {
        let profile = crate::agent::login_profiles::of_bot(&hub.store, &run.backend, run);
        anyhow::ensure!(run.login_profile.as_deref() == profile, "unknown login profile");
        crate::hub::validate(run)?;
        ready(hub, run, agents)?;
    }
    Ok(switched)
}

/// Whether `run` can start here now: its login profile is its agent's, the agent is installed and the login isn't
/// known to be signed out.
pub(super) fn runs_here(hub: &Hub, run: &BotConfig, agents: &[Value]) -> bool {
    crate::agent::login_profiles::of_bot(&hub.store, &run.backend, run) == run.login_profile.as_deref()
        && ready(hub, run, agents).is_ok()
}

/// Refused unless `run`'s agent is installed and its login isn't known to be signed out (a check can be stale: only a
/// known "no" refuses). A custom command is the user's to run.
fn ready(hub: &Hub, run: &BotConfig, agents: &[Value]) -> Result<()> {
    if run.command.is_some() {
        return Ok(());
    }
    let name = crate::agent::fallback::name(&run.backend);
    let Some(agent) = agents.iter().find(|a| a["id"] == run.backend.as_str()).filter(|a| a["available"] == true) else {
        return Err(Refused::error("not_installed", format!("{name} isn't installed on this computer")));
    };
    let signed_out = match &run.login_profile {
        Some(id) => !crate::agent::login_profiles::find(&hub.store, id)?.account.signed_in,
        None => agent["signedIn"] == false,
    };
    if signed_out {
        let who = crate::agent::fallback::named(&hub.store, &run.backend, run.login_profile.as_deref());
        return Err(Refused::error("signed_out", format!("{who} is signed out: sign in to it first")));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
