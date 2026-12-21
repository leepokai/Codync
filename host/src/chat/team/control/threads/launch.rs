//! `thread_launch`: what a new thread an app starts asks for, where it may work, and the start itself.

use super::{by, message, not_found, room};
use crate::chat::team::control::access::{ACT_DIRECTLY, Code, Level, Refusal, within};
use crate::chat::team::control::clients::{self, Principal};
use crate::chat::team::control::{Caller, calls, denied, invalid, reachable, usable};
use crate::chat::work::{self, external};
use crate::hub::Hub;
use crate::store::BotConfig;
use anyhow::Result;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What `folder` resolves to for a launch on `cfg` (`None`: a thread without a bot), if the caller may work there:
/// one of the bot's projects or its own folder, a project of a bot it may reach, or a folder its grant names.
pub(super) fn folder(hub: &Hub, p: &Principal, cfg: Option<&BotConfig>, folder: &str) -> Result<String> {
    // The bot's own folder is where it works anyway, even one Codync keeps in its data folder for it.
    let own = cfg.and_then(|cfg| std::fs::canonicalize(&cfg.cwd).ok());
    if let (Some(own), Ok(real)) = (own, std::fs::canonicalize(folder))
        && real == own
    {
        return Ok(real.to_string_lossy().into_owned());
    }
    let real = clients::allowed_folder(folder).map_err(|e| invalid(format!("{e:#}")))?;
    let real_path = Path::new(&real);
    let canonical = |f: &String| std::fs::canonicalize(f).ok();
    let mut allowed: Vec<PathBuf> = p.folders.clone();
    if let Some(cfg) = cfg {
        allowed.extend(cfg.projects.iter().chain([&cfg.cwd]).filter_map(canonical));
    }
    for bot in reachable(hub, p) {
        allowed.extend(bot.projects.iter().filter_map(canonical));
    }
    if !allowed.iter().any(|a| real_path.starts_with(a)) {
        return Err(denied(format!(
            "{folder} isn't a folder this app may work in: one of the bot's projects, or a folder the user gave it in \
             Codync's settings"
        )));
    }
    Ok(real)
}

/// What a launch asks for, before where it works: the level it runs at, and its setup (no folder yet), refused when
/// it asks for more than a caller under `ceiling` may.
fn setup_of(ceiling: Level, args: &Value) -> Result<(Level, work::Setup)> {
    let approval = match args["approval"].as_str() {
        None => Level::Ask,
        Some(word) => match Level::parse(word) {
            Some(level) if level >= Level::Ask => level,
            _ => return Err(invalid("approval: ask, auto or allow")),
        },
    };
    within(approval, ceiling, "A thread with that approval")?;
    let mode = args["mode"].as_str().filter(|m| !m.is_empty()).map(str::to_owned);
    let options: std::collections::BTreeMap<String, String> = match &args["modelOptions"] {
        Value::Null => std::collections::BTreeMap::default(),
        v => serde_json::from_value(v.clone()).map_err(|_| invalid("modelOptions: names and values, as text"))?,
    };
    // The agent's own mode, and model settings that may set it, are what only Full may pick.
    if (mode.is_some() || !options.is_empty()) && approval < Level::Allow {
        return Err(Refusal::err(
            Code::ModeEscalationDenied,
            format!(
                "mode and modelOptions can set how freely the agent works: only approval allow may pick them. \
                 {ACT_DIRECTLY}"
            ),
        ));
    }
    let place = match args["place"].as_str() {
        None => None,
        Some(word) => Some(serde_json::from_value(json!(word)).map_err(|_| invalid("place: here or worktree"))?),
    };
    let model = args["model"].as_str().map(|id| work::Model { id: Some(id.to_owned()), options: options.clone() });
    let model = model.or_else(|| (!options.is_empty()).then_some(work::Model { id: None, options }));
    let setup = work::Setup {
        backend: args["agent"].as_str().map(str::to_owned),
        login_profile: args["loginProfile"].as_str().map(str::to_owned),
        cwd: None,
        model,
        // Allow without a mode approves every request, in the mode its session opens in; below Allow it works in its
        // bot's mode, and its ceiling holds it to its level.
        approval: mode
            .or_else(|| (approval == Level::Allow).then(|| codync_agent::modes::APPROVE.to_owned()))
            .map(|mode| work::Approval { mode: Some(mode) }),
        workflow: None,
        place,
        ..work::Setup::default()
    };
    Ok((approval, setup))
}

pub async fn launch(hub: &Arc<Hub>, me: &Caller<'_>, args: &Value) -> Result<Value> {
    let p = me.principal;
    let message = message(args)?;
    let on_bot = args["botId"].as_str().map(|bot| usable(hub, p, bot).ok_or_else(not_found)).transpose()?;
    // The bot's own row, or without one the rows naming any agent, may narrow what lets the caller in.
    let ceiling = me.ceiling_in(on_bot.as_ref());
    let (approval, mut setup) = setup_of(ceiling, args)?;
    let cfg = match on_bot {
        Some(cfg) => Some(cfg),
        None if !p.plain_threads => return Err(denied("this app may only start threads on bots")),
        None if setup.backend.is_none() => return Err(invalid("a thread without a bot names its agent")),
        None => None,
    };
    setup.cwd = args["folder"].as_str().map(|f| folder(hub, p, cfg.as_ref(), f)).transpose()?;
    let bot = match &cfg {
        Some(cfg) => cfg.id.clone(),
        None => work::plain::owner(hub).await?,
    };
    let (started, owner) = (by(me, cfg.as_ref(), approval), bot.clone());
    let (launched, replayed) = calls::once_blocking(hub, me, "thread_launch", args, move |hub| {
        room(hub, &started.client)?;
        let task = external::launch(hub, &owner, &message, setup, &started)?;
        Ok(json!({"botId": owner, "taskId": task}))
    })
    .await?;
    let properties = json!({"agent": args["agent"].as_str().or(cfg.as_ref().map(|c| c.backend.as_str())),
        "plain": cfg.is_none(), "folder": args["folder"].is_string(), "approval": approval, "replayed": replayed,
        "cloud": p.is_cloud()});
    crate::analytics::capture(
        hub,
        crate::analytics::Event::McpThreadLaunched,
        properties.as_object().cloned().unwrap_or_default(),
    );
    let status = launched["taskId"].as_str().and_then(|t| external::target(hub, &bot, t)).map(|t| t.status);
    Ok(json!({"thread": launched, "status": status, "replayed": replayed,
        "note": "It runs on its own: follow it with thread_wait, then thread_read. Approvals are the user's, in Codync."}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allow_without_a_mode_approves_every_request() {
        let mode = |args: Value| setup_of(Level::Allow, &args).expect("allowed").1.approval.and_then(|a| a.mode);
        assert_eq!(mode(json!({"approval": "allow"})).as_deref(), Some(codync_agent::modes::APPROVE));
        assert_eq!(mode(json!({"approval": "allow", "mode": "plan"})).as_deref(), Some("plan"));
        assert_eq!(mode(json!({"approval": "auto"})), None, "its bot's mode, under its ceiling");
    }
}
