//! A bot's chat with its default project's own agent config ([project agent settings](
//! ../../../../docs/features/project-agent-settings.md)). The chat runs in the bot's own folder, so the agent doesn't
//! find the project's `CLAUDE.md`, `.mcp.json`, skills or `.codex/config.toml` by itself. With the user's yes
//! (`BotConfig::project_settings`), Codync links them into the bot's folder (`links`), trusts it for Codex as the
//! project is (`trust`), and hands the project's `.mcp.json` servers to the session, run in the project (`mcp`, `run`).
//! Live, not copied: an edit in the project is what the next session reads.

mod links;
mod mcp;
mod migrate;
pub mod run;
mod trust;

pub(crate) use migrate::migrate;

use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::{BotConfig, EntryKind, Lane, ProjectChoice, Store};
use anyhow::{Context as _, Result};
use codync_agent::project_config::Kind;
use links::{Planned, Record, Status};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The same failing project server is told in the chat once in this long.
const FAILURE_QUIET: Duration = Duration::from_mins(10);

/// Where the user stands on the default project's agent config.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Not asked about this project yet.
    Ask,
    On,
    Off,
}

/// Its default project and the user's answer about it; none for a bot without projects (a group, a thread, the box
/// of threads without a bot, a bot with no project).
pub fn state(cfg: &BotConfig) -> Option<(&str, State)> {
    if cfg.is_group() || cfg.is_thread() || cfg.plain {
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

/// What clients show (`projectSettings` on the bot): the project, the answer, and each file with how it reaches the
/// chat. Null where there is nothing to show: no project, or one without agent config the chat doesn't use. Blocking.
pub fn wire(store: &Store, cfg: &BotConfig) -> Value {
    let Some((project, state)) = state(cfg) else { return Value::Null };
    let own = Path::new(&cfg.cwd);
    let planned = links::plan(own, Path::new(project), &links::load(&cfg.id));
    if planned.is_empty() && state != State::On {
        return Value::Null;
    }
    let codex = uses_codex(cfg).then(|| trust::config_file(store)).flatten();
    let files: Vec<Value> = planned.iter().map(|p| file_wire(p, cfg, project, codex.as_deref())).collect();
    json!({"project": project, "state": state, "files": files})
}

fn file_wire(planned: &Planned, cfg: &BotConfig, project: &str, codex: Option<&Path>) -> Value {
    let item = planned.found.item;
    let mut status = match planned.status {
        Status::Linked => "linked",
        Status::Layered => "layered",
        Status::Kept => "kept",
    };
    // Codex reads it only in a trusted folder: the bot's is trusted with its project (`trust`).
    if item.needs_trust
        && planned.status == Status::Linked
        && codex.is_some_and(|config| {
            !trust::trusted(config, Path::new(&cfg.cwd)) && !trust::trusted(config, Path::new(project))
        })
    {
        status = "untrusted";
    }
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

/// Makes the bot's folder match its answer: the project's links when it uses them, none when it doesn't, and Codex's
/// trust with them. Called before its agent starts and when the answer changes. Blocking.
pub fn sync(hub: &Hub, cfg: &BotConfig) {
    if cfg.is_group() || cfg.is_thread() || cfg.plain || cfg.cwd.is_empty() {
        return;
    }
    if let Err(error) = try_sync(hub, cfg) {
        tracing::warn!(bot = %cfg.id, error = format!("{error:#}"), "couldn't link the project's agent settings");
        let reason = if error.chain().any(|e| {
            e.downcast_ref::<std::io::Error>().is_some_and(|io| io.kind() == std::io::ErrorKind::PermissionDenied)
        }) {
            "permission"
        } else {
            "other"
        };
        let properties = Map::from_iter([("reason".to_owned(), reason.into())]);
        analytics::capture(hub, Event::ProjectSettingsLinkFailed, properties);
    }
}

fn try_sync(hub: &Hub, cfg: &BotConfig) -> Result<()> {
    let own = Path::new(&cfg.cwd);
    let project = linked(cfg).map(Path::new);
    let mut record = links::load(&cfg.id);
    let before = record.clone();
    let linked = links::apply(&cfg.id, own, project, &mut record)?;
    let codex_linked = linked.iter().any(|p| p.found.item.needs_trust && p.link.is_some());
    sync_trust(hub, cfg, project.filter(|_| codex_linked && uses_codex(cfg)), &mut record);
    if record != before {
        links::save(&cfg.id, &record)?;
    }
    Ok(())
}

/// Trusts the bot's folder for Codex while it links a trusted project's `.codex/config.toml`; takes back a trust
/// Codync added once it doesn't.
fn sync_trust(hub: &Hub, cfg: &BotConfig, project: Option<&Path>, record: &mut Record) {
    let own = Path::new(&cfg.cwd);
    let result = match (project, trust::config_file(&hub.store)) {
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

/// The project's `.mcp.json` servers for a session of `cfg`'s chat, when it uses them and runs Claude Code (whose
/// file it is), named past `codync` (the servers it has already). Blocking.
pub fn session_servers(cfg: &BotConfig, codync: &[Value], exe: &Path, port: u16) -> Vec<Value> {
    let Some(project) = linked(cfg).filter(|_| cfg.backend == "claude") else { return Vec::new() };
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

/// How a choice was made, for analytics.
#[derive(Clone, Copy)]
pub enum Via {
    /// The offer in the chat.
    Offer,
    /// The bot's settings.
    Settings,
}

/// The user's answer for the bot's default project (`setProjectSettings`): saved, the folder made to match, the
/// agent started again before its next turn so it reads them, and the chat's offer answered. Blocking.
pub fn set(hub: &Hub, id: &str, on: bool, via: Via) -> Result<Value> {
    let cfg = {
        let _g = hub.emit_lock.locked();
        let row = hub.store.bot(id)?.filter(|row| !row.deleted).context("unknown bot")?;
        let mut cfg = row.config;
        let project = state(&cfg).map(|(p, _)| p.to_owned()).context("the bot has no project")?;
        cfg.project_settings = Some(ProjectChoice { project, on });
        hub.store.save_bot(&cfg)?;
        cfg
    };
    sync(hub, &cfg);
    answer_offer(hub, &cfg, on);
    let files = linked(&cfg)
        .or(state(&cfg).map(|(p, _)| p))
        .map_or(0, |p| codync_agent::project_config::find(Path::new(p)).len());
    let properties = Map::from_iter([
        ("on".to_owned(), on.into()),
        ("via".to_owned(), (if matches!(via, Via::Offer) { "offer" } else { "settings" }).into()),
        ("files".to_owned(), files.into()),
        ("agent".to_owned(), cfg.backend.clone().into()),
    ]);
    analytics::capture(hub, Event::ProjectSettingsSet, properties);
    // A bot whose actor doesn't run reads the saved answer when it starts.
    let _ = hub.offer_cmd(id, Cmd::Reconfigure(Box::new(cfg)));
    hub.emit_bot(id);
    Ok(hub.bot_value(id).unwrap_or(Value::Null))
}

fn offer_key(bot: &str) -> String {
    format!("project_settings.offer.{bot}")
}

/// After a save that took the bot from `before` (none: it's new) to `cfg`: a new default project with agent config
/// the user wasn't asked about gets an offer in the chat. Blocking.
pub fn offer(hub: &Hub, before: Option<&BotConfig>, cfg: &BotConfig) {
    let Some((project, State::Ask)) = state(cfg) else { return };
    if before.and_then(crate::agent::workspace::default_project) == Some(project) {
        return;
    }
    let found = codync_agent::project_config::find(Path::new(project));
    if found.is_empty() {
        return;
    }
    let text = format!(
        "{} has its own agent settings: {}. Use them in this chat? Codync links them into the bot's folder, so edits in the project apply here too.",
        folder_name(project),
        listed(&found)
    );
    let data = json!({"text": text, "style": "info", "projectSettings": project});
    if let Some(entry) = hub.add_entry(&Lane::main(&cfg.id), EntryKind::Notice, hub.store.max_turn(&cfg.id), &data) {
        if let Err(error) = hub.store.kv_set(&offer_key(&cfg.id), &entry.id) {
            tracing::warn!(error = format!("{error:#}"), "couldn't keep the project settings offer");
        }
        let properties = Map::from_iter([("files".to_owned(), found.len().into())]);
        analytics::capture(hub, Event::ProjectSettingsOffered, properties);
    }
}

/// The chat's open offer, answered: it shows what the user picked, and offers nothing more.
fn answer_offer(hub: &Hub, cfg: &BotConfig, on: bool) {
    let Some(id) = hub.store.kv_get(&offer_key(&cfg.id)) else { return };
    if let Some(mut entry) = hub.store.entry(&id) {
        entry.data["projectSettingsAnswer"] = (if on { "on" } else { "off" }).into();
        hub.set_entry(&id, &entry.data);
    }
    if let Err(error) = hub.store.kv_delete(&offer_key(&cfg.id)) {
        tracing::warn!(error = format!("{error:#}"), "couldn't forget the project settings offer");
    }
}

/// "CLAUDE.md, .mcp.json and 3 more".
fn listed(found: &[codync_agent::project_config::Found]) -> String {
    const SHOWN: usize = 3;
    let names: Vec<&str> = found.iter().take(SHOWN).map(|f| f.path.as_str()).collect();
    match found.len().saturating_sub(SHOWN) {
        0 => names.join(", "),
        more => format!("{} and {more} more", names.join(", ")),
    }
}

fn folder_name(project: &str) -> &str {
    Path::new(project).file_name().and_then(|n| n.to_str()).unwrap_or(project)
}

/// A project server reported by `run` as not started: told in the bot's chat, once in [`FAILURE_QUIET`] per server.
pub fn mcp_failed(hub: &Hub, bot: &str, name: &str, error: &str) -> Result<()> {
    static TOLD: Mutex<Option<HashMap<(String, String), Instant>>> = Mutex::new(None);
    let cfg = hub.store.bot(bot)?.filter(|row| !row.deleted).map(|row| row.config).context("unknown bot")?;
    let project = linked(&cfg).context("the bot doesn't use project settings")?.to_owned();
    {
        let mut told = TOLD.locked();
        let told = told.get_or_insert_with(HashMap::new);
        let key = (bot.to_owned(), name.to_owned());
        if told.get(&key).is_some_and(|at| at.elapsed() < FAILURE_QUIET) {
            return Ok(());
        }
        told.insert(key, Instant::now());
    }
    let error = codync_agent::acp::truncate(error, 600);
    let text = format!("The project's MCP server {name} (.mcp.json in {project}) didn't start: {error}");
    let data = json!({"text": text, "style": "error"});
    hub.add_entry(&Lane::main(bot), EntryKind::Notice, hub.store.max_turn(bot), &data);
    let stage = if error.starts_with("couldn't start") { "start" } else { "exit" };
    analytics::capture(hub, Event::ProjectMcpFailed, Map::from_iter([("stage".to_owned(), stage.into())]));
    Ok(())
}

/// For `chat::context`: the bot's chat uses `project`'s agent config.
pub fn instructions(project: &str) -> String {
    format!(
        "Your chat uses your default project's own agent settings: Codync links its instruction files, settings and skills into your folder and gives you its .mcp.json servers, live. Paths in them are relative to {project}, not your folder. Where your folder has a file of the same name, yours comes first."
    )
}

#[cfg(test)]
mod tests;
