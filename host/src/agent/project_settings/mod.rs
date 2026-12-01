//! A bot's chat with its default project's own agent config ([project agent settings](
//! ../../../../docs/features/project-agent-settings.md)). The chat runs in the bot's own folder, so the agent doesn't
//! find the project's `CLAUDE.md`, `.mcp.json`, skills or `.codex/config.toml` by itself. With the user's yes
//! (`BotConfig::project_settings`), Codync links them into the bot's folder (`links`), trusts it for Codex as the
//! project is (`trust`), and hands the project's `.mcp.json` servers to the session, run in the project (`mcp`, `run`).
//! Live, not copied: an edit in the project is what the next session reads.

mod links;
mod mcp;
mod migrate;
mod notice;
mod offer;
pub mod run;
mod trust;

pub(crate) use migrate::migrate;
pub use notice::mcp_failed;
pub use offer::offer;

use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::{BotConfig, ProjectChoice, Store};
use anyhow::{Context as _, Result};
use codync_agent::project_config::{Found, Kind};
use links::{Planned, Record, Status};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use toml_edit::DocumentMut;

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

/// Whether the bot runs Codex anywhere: its own agent, a fallback or its threads'.
fn uses_codex(cfg: &BotConfig) -> bool {
    std::iter::once(cfg.backend.as_str())
        .chain(cfg.fallbacks.iter().map(|f| f.backend.as_str()))
        .chain(cfg.thread_agent.iter().map(|f| f.backend.as_str()))
        .any(|agent| agent == "codex")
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
    used(cfg, codync_agent::project_config::find(Path::new(project)))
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
/// chat. Null where there is nothing to show: no project, or one without agent config the chat doesn't use. Blocking.
pub fn wire(store: &Store, cfg: &BotConfig) -> Value {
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
    let codex = uses_codex(cfg).then(|| trust::config_file(store)).flatten().map(|config| trust::load(&config));
    let files: Vec<Value> = planned
        .iter()
        .map(|p| {
            let failed = state == State::On && p.link.as_ref().is_some_and(|link| record.failed.contains(link));
            file_wire(p, failed, cfg, project, codex.as_ref())
        })
        .collect();
    json!({"project": project, "state": state, "files": files})
}

fn file_wire(planned: &Planned, failed: bool, cfg: &BotConfig, project: &str, codex: Option<&DocumentMut>) -> Value {
    let item = planned.found.item;
    // Codex reads it only in a trusted folder: the bot's is trusted with its project (`trust`).
    let untrusted = item.needs_trust
        && codex
            .is_some_and(|doc| !trust::trusted(doc, Path::new(&cfg.cwd)) && !trust::trusted(doc, Path::new(project)));
    let status = FileStatus::of(planned, failed, untrusted);
    let mut v = json!({"path": planned.found.path, "agent": item.agent, "status": status});
    if let Some(link) = planned.link.as_ref().filter(|link| **link != planned.found.path) {
        v["at"] = link.clone().into();
    }
    if item.kind == Kind::McpServers {
        match mcp::servers(Path::new(project), &mcp::taken(Path::new(&cfg.cwd), &cfg.connectors)) {
            Ok(servers) => {
                let names: Vec<Value> = servers.iter().map(|s| json!({"name": s.server.name, "as": s.name})).collect();
                v["servers"] = names.into();
            }
            Err(error) => v["error"] = error.into(),
        }
    }
    v
}

/// Why a project file couldn't be linked, for analytics.
#[derive(Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Reason {
    /// The file system refused it (on Windows: links need Developer Mode).
    Permission,
    Other,
}

impl Reason {
    fn of(error: &anyhow::Error) -> Self {
        /// Windows' "a required privilege is not held by the client": a link without Developer Mode.
        const PRIVILEGE_NOT_HELD: i32 = 1314;
        let refused = error.chain().filter_map(|e| e.downcast_ref::<std::io::Error>()).any(|io| {
            io.kind() == std::io::ErrorKind::PermissionDenied
                || (cfg!(windows) && io.raw_os_error() == Some(PRIVILEGE_NOT_HELD))
        });
        if refused { Self::Permission } else { Self::Other }
    }
}

fn link_failed(hub: &Hub, cfg: &BotConfig, error: &anyhow::Error) {
    tracing::warn!(bot = %cfg.id, error = format!("{error:#}"), "couldn't link the project's agent settings");
    let properties = Map::from_iter([("reason".to_owned(), json!(Reason::of(error)))]);
    analytics::capture(hub, Event::ProjectSettingsLinkFailed, properties);
}

/// Makes the bot's folder match its answer: the project's links when it uses them, none when it doesn't, and Codex's
/// trust with them. Called before its agent starts and when the answer changes. Blocking.
pub fn sync(hub: &Hub, cfg: &BotConfig) {
    if !applies(cfg) || cfg.cwd.is_empty() {
        return;
    }
    match try_sync(hub, cfg) {
        Ok(failures) => failures.iter().for_each(|error| link_failed(hub, cfg, error)),
        Err(error) => link_failed(hub, cfg, &error),
    }
}

/// The links that couldn't be made.
fn try_sync(hub: &Hub, cfg: &BotConfig) -> Result<Vec<anyhow::Error>> {
    let own = Path::new(&cfg.cwd);
    let project = linked(cfg).map(Path::new);
    let mut record = links::load(&cfg.id);
    let before = record.clone();
    let applied = links::apply(own, project, &mut record)?;
    let codex_linked = applied.linked.iter().any(|p| p.found.item.needs_trust && p.link.is_some());
    let config = trust::config_file(&hub.store);
    sync_trust(cfg, config, project.filter(|_| codex_linked && uses_codex(cfg)), &mut record);
    if record != before {
        links::save(&cfg.id, &record)?;
    }
    Ok(applied.failed)
}

/// Trusts the bot's folder for Codex (its config `config`) while it links a trusted project's `.codex/config.toml`;
/// takes back a trust Codync added once it doesn't.
fn sync_trust(cfg: &BotConfig, config: Option<PathBuf>, project: Option<&Path>, record: &mut Record) {
    let own = Path::new(&cfg.cwd);
    let result = match (project, config) {
        (Some(project), Some(config)) => trust::follow(&config, project, own).map(|(_, added)| {
            if added {
                record.codex_trust = Some(config);
            }
        }),
        _ => match record.codex_trust.take() {
            Some(config) => trust::forget(&config, own),
            None => Ok(()),
        },
    };
    if let Err(error) = result {
        tracing::warn!(bot = %cfg.id, error = format!("{error:#}"), "couldn't set Codex's trust for the bot's folder");
    }
}

/// For a bot being deleted: forgets its open offer, and returns the blocking work that undoes what project settings
/// made outside its data (its links, the trust Codync gave its folder in Codex's config) and drops its record.
pub fn forget(hub: &Hub, cfg: &BotConfig) -> impl FnOnce() + Send + use<> {
    offer::forget(hub, &cfg.id);
    let cfg = cfg.clone();
    move || {
        if !applies(&cfg) || cfg.cwd.is_empty() {
            return;
        }
        let mut record = links::load(&cfg.id);
        if let Err(error) = links::apply(Path::new(&cfg.cwd), None, &mut record) {
            tracing::warn!(bot = %cfg.id, error = format!("{error:#}"), "couldn't remove a deleted bot's project links");
        }
        sync_trust(&cfg, None, None, &mut record);
        links::remove(&cfg.id);
    }
}

/// The project's `.mcp.json` servers for a session of `cfg`'s chat, when it uses them and runs Claude Code (whose
/// file it is), named past `codync` (the servers it has already). Blocking.
pub fn session_servers(cfg: &BotConfig, codync: &[Value], exe: &Path, port: u16) -> Vec<Value> {
    let Some(project) = linked(cfg).filter(|_| gets_mcp_servers(cfg)) else { return Vec::new() };
    let mut taken = mcp::taken(Path::new(&cfg.cwd), &cfg.connectors);
    taken.extend(codync.iter().filter_map(|s| s["name"].as_str().map(str::to_owned)));
    match mcp::servers(Path::new(project), &taken) {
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
/// agent started again before its next turn so it reads them, and the chat's offer answered. Blocking.
pub fn set(hub: &Hub, id: &str, on: bool, via: Via) -> Result<Value> {
    let (cfg, project) = {
        let _g = hub.emit_lock.locked();
        let row = hub.store.bot(id)?.filter(|row| !row.deleted).context("unknown bot")?;
        let mut cfg = row.config;
        let project = state(&cfg).map(|(p, _)| p.to_owned()).context("the bot has no project")?;
        cfg.project_settings = Some(ProjectChoice { project: project.clone(), on });
        hub.store.save_bot(&cfg)?;
        (cfg, project)
    };
    sync(hub, &cfg);
    offer::answer(hub, &cfg, on);
    let properties = Map::from_iter([
        ("on".to_owned(), on.into()),
        ("via".to_owned(), json!(via)),
        ("files".to_owned(), find(&cfg, &project).len().into()),
        ("agent".to_owned(), cfg.backend.clone().into()),
    ]);
    analytics::capture(hub, Event::ProjectSettingsSet, properties);
    // A bot whose actor doesn't run reads the saved answer when it starts.
    let _ = hub.offer_cmd(id, Cmd::Reconfigure(Box::new(cfg)));
    hub.emit_bot(id);
    Ok(hub.bot_value(id).unwrap_or(Value::Null))
}

/// For `chat::context`: what the chat is told when it uses its default project's agent config.
pub fn instructions(cfg: &BotConfig) -> Option<String> {
    let project = linked(cfg)?;
    let servers = if gets_mcp_servers(cfg) { " and gives you its .mcp.json servers" } else { "" };
    Some(format!(
        "Your chat uses your default project's own agent settings: Codync links its instruction files, settings and skills into your folder{servers}, live. Paths in them are relative to {project}, not your folder. Where your folder has a file of the same name, yours comes first."
    ))
}

#[cfg(test)]
mod tests;
