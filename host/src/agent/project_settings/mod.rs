//! A bot's chat with its default project's own agent config ([project agent settings](
//! ../../../../docs/features/project-agent-settings.md)). The chat runs in the bot's own folder, so the agent doesn't
//! find the project's `CLAUDE.md`, `.mcp.json`, skills or `.codex/config.toml` by itself. With the user's yes
//! (`BotConfig::project_settings`), Codync links them into the bot's folder (`links`), trusts it for Codex as the
//! project is (`trust`), and hands the project's `.mcp.json` servers to the session, run in the project (`mcp`, `run`).
//! Live, not copied: an edit in the project is what the next session reads. Two files are copies that every sync,
//! before a session opens, brings up to date (`links`): settings with hooks, which are made to run in the project,
//! and any file on Windows without Developer Mode.

mod cache;
mod links;
mod mcp;
mod migrate;
mod notice;
mod offer;
pub mod run;
mod trust;
pub(crate) use trust::codex_provider;

pub use cache::Cache;
pub(crate) use cache::snapshot;
pub(crate) use migrate::migrate;
pub use notice::{hook_failed, mcp_failed};
pub use offer::offer;

use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::{BotConfig, ProjectChoice, Store};
use anyhow::{Context as _, Result};
use codync_agent::acp::provider_auth;
use codync_agent::project_config::{self, Found, Kind};
use codync_agent::project_mcp::ClaudeHome;
use links::{Planned, Record, Status};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// Where the user stands on the default project's agent config.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Not asked about this project yet.
    Ask,
    On,
    Off,
}

/// Whether `cfg` is a bot with projects of its own: not a group, a thread or the box of threads without a bot.
pub fn applies(cfg: &BotConfig) -> bool {
    !(cfg.is_group() || cfg.is_thread() || cfg.plain)
}

/// Its default project and the user's answer about it; none for a bot without projects (a group, a thread, the box
/// of threads without a bot, a bot with no project).
pub fn state(cfg: &BotConfig) -> Option<(&str, State)> {
    if !applies(cfg) {
        return None;
    }
    let project = crate::agent::workspace::default_project(cfg)?;
    let state = match &cfg.project_settings {
        Some(choice) if choice.project == project => {
            if choice.on {
                State::On
            } else {
                State::Off
            }
        }
        _ => State::Ask,
    };
    Some((project, state))
}

/// The project whose agent config the chat uses, when it does.
pub fn linked(cfg: &BotConfig) -> Option<&str> {
    state(cfg).and_then(|(project, state)| (state == State::On).then_some(project))
}

/// The name of `cfg`'s default project where its own OpenCode config, which the chat doesn't use, is why the chat's
/// OpenCode doesn't have `model` (`project_config::sets_up_model`; `has_provider`: it has others of that provider).
/// Blocking.
pub(crate) fn kept_from_chat(cfg: &BotConfig, model: &str, has_provider: bool) -> Option<String> {
    let (project, _) = state(cfg).filter(|(_, state)| *state != State::On)?;
    let missing = provider_auth::on_a_providers_account(&cfg.backend, Some(model))
        && project_config::sets_up_model(Path::new(project), model, has_provider);
    missing.then(|| offer::folder_name(project).to_owned())
}

/// The login profile (none: the default login) of each place the bot runs Codex: its own agent, a fallback, its
/// threads' or dreaming's.
fn codex_logins(cfg: &BotConfig) -> Vec<Option<&str>> {
    std::iter::once((cfg.backend.as_str(), cfg.login_profile.as_deref()))
        .chain(cfg.fallbacks.iter().map(|f| (f.backend.as_str(), f.login_profile.as_deref())))
        .chain(
            cfg.thread_agent.iter().chain(&cfg.dream_agent).map(|f| (f.backend.as_str(), f.login_profile.as_deref())),
        )
        .filter(|(agent, _)| *agent == "codex")
        .map(|(_, profile)| profile)
        .collect()
}

/// The Codex configs the bot's Codex logins read, each once (two profiles can share one through a link). Blocking.
fn codex_configs(store: &Store, cfg: &BotConfig) -> Vec<PathBuf> {
    let mut configs: Vec<PathBuf> = Vec::new();
    for config in codex_logins(cfg).into_iter().filter_map(|profile| trust::config_file(store, profile)) {
        if !configs.iter().any(|c| trust::real(c) == trust::real(&config)) {
            configs.push(config);
        }
    }
    configs
}

/// Where the Claude Code login of `cfg`'s chat keeps the user's settings: its `CLAUDE_CONFIG_DIR` (its login
/// profile's, the one saved for Claude Code, or the host's), else the home folder's.
pub(crate) fn claude_home(store: &Store, cfg: &BotConfig) -> Option<ClaudeHome> {
    let profile = cfg.login_profile.as_deref();
    let set = crate::agent::auth::launch_value(store, "claude", profile, "CLAUDE_CONFIG_DIR").unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't read Claude Code's CLAUDE_CONFIG_DIR");
        None
    });
    let dir = set.map(PathBuf::from).or_else(|| std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from));
    match dir {
        Some(dir) => Some(ClaudeHome::ConfigDir(dir)),
        None => dirs::home_dir().map(ClaudeHome::Default),
    }
}

/// Whether the chat gets the project's `.mcp.json` servers: Claude Code's file, handed only to its sessions.
fn gets_mcp_servers(cfg: &BotConfig) -> bool {
    cfg.backend == "claude"
}

/// What of `found` reaches `cfg`'s chat: all but `.mcp.json` for an agent that isn't Claude Code.
fn used(cfg: &BotConfig, found: Vec<Found>) -> Vec<Found> {
    found.into_iter().filter(|f| f.item.kind != Kind::McpServers || gets_mcp_servers(cfg)).collect()
}

/// The agent config of `project` that `cfg`'s chat would use. Blocking.
fn find(cfg: &BotConfig, project: &str) -> Vec<Found> {
    used(cfg, project_config::find(Path::new(project)))
}

/// How one project file reaches the chat, as clients show it.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum FileStatus {
    /// Linked by its own name (`.mcp.json`: its servers handed to the session).
    Linked,
    /// Linked under the bot's own file of the same name.
    Layered,
    /// The bot's own file of the same name wins: the project's isn't linked.
    Kept,
    /// Linked, but Codex doesn't trust the project, so it doesn't read it.
    Untrusted,
    /// Its link couldn't be made (`links::apply`).
    Failed,
}

impl FileStatus {
    fn of(planned: &Planned, failed: bool, untrusted: bool) -> Self {
        match planned.status {
            _ if failed => Self::Failed,
            Status::Kept => Self::Kept,
            Status::Layered => Self::Layered,
            Status::Linked if untrusted => Self::Untrusted,
            Status::Linked => Self::Linked,
        }
    }
}

/// What clients show (`projectSettings` on the bot): the project, the answer, and each file with how it reaches the
/// chat. Null where there is nothing to show: no project, or one without agent config the chat doesn't use. Blocking:
/// bot snapshots read it from the [`Cache`].
pub(crate) fn wire(store: &Store, cfg: &BotConfig) -> Value {
    let Some((project, state)) = state(cfg) else { return Value::Null };
    let own = Path::new(&cfg.cwd);
    let record = links::load(&cfg.id);
    let planned: Vec<Planned> = links::plan(own, Path::new(project), &record)
        .into_iter()
        .filter(|p| p.found.item.kind != Kind::McpServers || gets_mcp_servers(cfg))
        .collect();
    if planned.is_empty() && state != State::On {
        return Value::Null;
    }
    let codex = untrusted(store, cfg, Path::new(project), &record);
    let claude = claude_home(store, cfg);
    let files: Vec<Value> = planned
        .iter()
        .map(|p| {
            let failed = state == State::On && p.link.as_ref().is_some_and(|link| record.failed.contains(link));
            let untrusted = p.found.item.needs_trust && codex;
            file_wire(p, failed, untrusted, cfg, project, claude.as_ref())
        })
        .collect();
    json!({"project": project, "state": state, "files": files})
}

/// Whether a Codex login of the bot won't read the project's `.codex/config.toml` through the bot's folder: its
/// config doesn't trust the project, and the folder isn't trusted by the user's own entry (`trust::follow`).
fn untrusted(store: &Store, cfg: &BotConfig, project: &Path, record: &Record) -> bool {
    let own = Path::new(&cfg.cwd);
    codex_configs(store, cfg).iter().any(|config| {
        let doc = trust::load(config);
        let target = trust::real(config);
        let ours = record.codex_trust.iter().any(|c| trust::real(c) == target);
        let users = trust::trusted(&doc, own) && !ours;
        !trust::trusted(&doc, project) && !users
    })
}

fn file_wire(
    planned: &Planned,
    failed: bool,
    untrusted: bool,
    cfg: &BotConfig,
    project: &str,
    claude: Option<&ClaudeHome>,
) -> Value {
    let item = planned.found.item;
    let status = FileStatus::of(planned, failed, untrusted);
    let mut v = json!({"path": planned.found.path, "name": planned.found.name(), "agent": item.agent,
        "category": item.category, "status": status});
    if let Some(link) = planned.link.as_ref().filter(|link| **link != planned.found.path) {
        v["at"] = link.clone().into();
    }
    if item.kind == Kind::McpServers {
        match mcp::servers(Path::new(project), &mcp::taken(Path::new(&cfg.cwd), &cfg.connectors), claude) {
            Ok(servers) => {
                let names: Vec<Value> = servers.iter().map(|s| json!({"name": s.server.name, "as": s.name})).collect();
                v["servers"] = names.into();
            }
            Err(error) => v["error"] = error.into(),
        }
    }
    v
}

/// Logs a link that couldn't be made, and counts it once per bot and reason a host run.
fn link_failed(hub: &Hub, cfg: &BotConfig, error: &anyhow::Error) {
    tracing::warn!(bot = %cfg.id, error = format!("{error:#}"), "couldn't link the project's agent settings");
    let reason = analytics::LinkFailure::of(error);
    if hub.project_settings.first_failure(&cfg.id, reason) {
        let properties = Map::from_iter([("reason".to_owned(), json!(reason))]);
        analytics::capture(hub, Event::ProjectSettingsLinkFailed, properties);
    }
}

/// Makes the bot's folder match its saved answer: the project's links when it uses them, none when it doesn't, and
/// Codex's trust with them, and the bot's snapshot ([`Cache`]) brought up to date. Re-reads the live row under the
/// bot's settings lock so a stale config from before a newer `set` or delete never wins. Called before a session
/// opens and during migration. Blocking.
pub fn sync(hub: &Hub, cfg: &BotConfig) {
    if !applies(cfg) || cfg.cwd.is_empty() {
        return;
    }
    let lock = hub.project_settings.lock(&cfg.id);
    let _g = lock.locked();
    let Some(live) = hub.store.bot(&cfg.id).ok().flatten().filter(|row| !row.deleted) else {
        return;
    };
    sync_locked(hub, &live.config);
}

/// Applies links, Codex trust, and cache refresh for `cfg`. Caller holds `hub.project_settings.lock(&cfg.id)`.
fn sync_locked(hub: &Hub, cfg: &BotConfig) {
    if !applies(cfg) || cfg.cwd.is_empty() {
        return;
    }
    match try_sync(hub, cfg) {
        Ok(failures) => failures.iter().for_each(|error| link_failed(hub, cfg, error)),
        Err(error) => link_failed(hub, cfg, &error),
    }
    cache::refresh(hub, cfg);
}

/// The links that couldn't be made.
fn try_sync(hub: &Hub, cfg: &BotConfig) -> Result<Vec<anyhow::Error>> {
    let own = Path::new(&cfg.cwd);
    let project = linked(cfg).map(Path::new);
    let mut record = links::load(&cfg.id);
    let before = record.clone();
    let applied = links::apply(own, project, &mut record)?;
    let codex_linked = applied.linked.iter().any(|p| p.found.item.needs_trust && p.status != Status::Kept);
    let configs = codex_configs(&hub.store, cfg);
    sync_trust(cfg, &configs, project.filter(|_| codex_linked), &mut record);
    if record != before {
        links::save(&cfg.id, &record)?;
    }
    Ok(applied.failed)
}

/// Trusts the bot's folder in each Codex config of the bot (`configs`) while it links `project`'s
/// `.codex/config.toml` and Codex trusts the project there; takes out a trust Codync added once it doesn't: the
/// project isn't trusted anymore, isn't linked, or the bot no longer runs Codex on that config.
fn sync_trust(cfg: &BotConfig, configs: &[PathBuf], project: Option<&Path>, record: &mut Record) {
    let own = Path::new(&cfg.cwd);
    let warn = |error: &anyhow::Error| {
        tracing::warn!(bot = %cfg.id, error = format!("{error:#}"), "couldn't set Codex's trust for the bot's folder");
    };
    let mut ours = Vec::new();
    let mut followed = Vec::new();
    if let Some(project) = project {
        for config in configs {
            let target = trust::real(config);
            let had = record.codex_trust.iter().any(|c| trust::real(c) == target);
            match trust::follow(config, project, own, had) {
                Ok(trust::Followed::Added) => ours.push(target.clone()),
                Ok(trust::Followed::Trusted) if had => ours.push(target.clone()),
                Ok(_) => {}
                Err(error) => {
                    warn(&error);
                    if had {
                        ours.push(target.clone());
                    }
                }
            }
            followed.push(target);
        }
    }
    let mut forgotten = Vec::new();
    for config in &record.codex_trust {
        let target = trust::real(config);
        if followed.contains(&target) || forgotten.contains(&target) {
            continue;
        }
        forgotten.push(target.clone());
        if let Err(error) = trust::forget(config, own) {
            warn(&error);
            ours.push(target);
        }
    }
    record.codex_trust = ours;
}

/// For a bot being deleted: forgets its open offer, and returns the blocking work that undoes what project settings
/// made outside its data (its links, the trust Codync gave its folder in Codex's config) and drops its record,
/// serialized against any in-flight `set` or `sync` for the bot.
pub fn forget(hub: &Hub, cfg: &BotConfig) -> impl FnOnce() + Send + use<> {
    offer::forget(hub, &cfg.id);
    hub.project_settings.forget(&cfg.id);
    let lock = hub.project_settings.lock(&cfg.id);
    let me = hub.me();
    let cfg = cfg.clone();
    move || {
        let guard = lock.locked();
        if applies(&cfg) && !cfg.cwd.is_empty() {
            let mut record = links::load(&cfg.id);
            if let Err(error) = links::apply(Path::new(&cfg.cwd), None, &mut record) {
                tracing::warn!(bot = %cfg.id, error = format!("{error:#}"), "couldn't remove a deleted bot's project links");
            }
            sync_trust(&cfg, &[], None, &mut record);
            links::remove(&cfg.id);
        }
        if let Some(hub) = me.as_ref() {
            hub.project_settings.forget(&cfg.id);
        }
        drop(guard);
        if let Some(hub) = me {
            hub.project_settings.release_lock(&cfg.id, lock);
        }
    }
}

/// The project's `.mcp.json` servers for a session of `cfg`'s chat, when it uses them and runs Claude Code (whose
/// file it is), named past `codync` (the servers it has already). Blocking.
pub fn session_servers(store: &Store, cfg: &BotConfig, codync: &[Value], exe: &Path, port: u16) -> Vec<Value> {
    let Some(project) = linked(cfg).filter(|_| gets_mcp_servers(cfg)) else { return Vec::new() };
    let mut taken = mcp::taken(Path::new(&cfg.cwd), &cfg.connectors);
    taken.extend(codync.iter().filter_map(|s| s["name"].as_str().map(str::to_owned)));
    match mcp::servers(Path::new(project), &taken, claude_home(store, cfg).as_ref()) {
        Ok(servers) => servers.iter().map(|s| mcp::acp(s, &cfg.id, Path::new(project), exe, port)).collect(),
        Err(error) => {
            tracing::warn!(bot = %cfg.id, error, "couldn't read the project's MCP servers");
            Vec::new()
        }
    }
}

/// How a choice was made (`setProjectSettings`' `via`), for analytics.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    /// The offer in the chat.
    Offer,
    /// The bot's settings.
    Settings,
}

/// The user's answer for the bot's default project (`setProjectSettings`): saved, the folder made to match, the
/// agent started again before its next turn so it reads them, and the chat's offer answered. Serialized per bot so
/// overlapping requests never apply links or send `Reconfigure` out of order. Blocking.
pub fn set(hub: &Hub, id: &str, on: bool, via: Via) -> Result<Value> {
    let lock = hub.project_settings.lock(id);
    let _bot = lock.locked();
    let (cfg, project) = {
        let _g = hub.emit_lock.locked();
        let row = hub.store.bot(id)?.filter(|row| !row.deleted).context("unknown bot")?;
        let mut cfg = row.config;
        let project = state(&cfg).map(|(p, _)| p.to_owned()).context("the bot has no project")?;
        cfg.project_settings = Some(ProjectChoice { project: project.clone(), on });
        hub.store.save_bot(&cfg)?;
        (cfg, project)
    };
    sync_locked(hub, &cfg);
    offer::answer(hub, &cfg, on);
    let properties = Map::from_iter([
        ("on".to_owned(), on.into()),
        ("via".to_owned(), json!(via)),
        ("files".to_owned(), find(&cfg, &project).len().into()),
        ("agent".to_owned(), cfg.backend.clone().into()),
    ]);
    analytics::capture(hub, Event::ProjectSettingsSet, properties);
    // Re-read the live row so a concurrent bot edit or delete never loses to a stale config.
    if let Some(live) = hub.store.bot(id)?.filter(|row| !row.deleted) {
        if live.config.projects != cfg.projects || live.config.project_settings != cfg.project_settings {
            sync_locked(hub, &live.config);
        }
        // A bot whose actor doesn't run reads the saved answer when it starts.
        let _ = hub.offer_cmd(id, Cmd::Reconfigure(Box::new(live.config)));
        hub.emit_bot(id);
    }
    Ok(hub.bot_value(id).unwrap_or(Value::Null))
}

/// For `chat::context`: what the chat is told when it uses its default project's agent config.
pub fn instructions(cfg: &BotConfig) -> Option<String> {
    let project = linked(cfg)?;
    let servers = if gets_mcp_servers(cfg) { " and gives you its .mcp.json servers" } else { "" };
    // interface-text-ok: the agent reads it
    Some(format!(
        "Your chat uses your default project's own agent settings: Codync links its instruction files, settings and skills into your folder{servers}, live. Paths in them are relative to {project}, not your folder. Where your folder has a file of the same name, yours comes first."
    ))
}

#[cfg(test)]
mod tests;
