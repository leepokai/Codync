//! The apps' memory methods: how full the two layers' `MEMORY.md` are, the notes, the dream log and Claude Code's
//! own notes (the apps read each file with `memoryFile`); the user's own edits (`edit_api`) and bringing in Claude Code's memory (`claude_import`).

use crate::hub::Hub;
use crate::store::BotConfig;
use anyhow::{Result, anyhow, bail};
use codync_mem::files::{self as mf, MAIN};
use serde_json::{Value, json};
use std::sync::Arc;

/// Dream runs the memory screen lists.
const DREAMS_SHOWN: usize = 20;
/// The most of a project's `MEMORY.md` the screen shows.
const PROJECT_MEMORY_BYTES: u64 = 64 * 1024;

pub async fn call(hub: &Arc<Hub>, method: &str, b: &Value) -> Result<Value> {
    let hub = hub.clone();
    let method = method.to_owned();
    let b = b.clone();
    tokio::task::spawn_blocking(move || dispatch(&hub, &method, &b)).await?
}

fn dispatch(hub: &Hub, method: &str, b: &Value) -> Result<Value> {
    match method {
        "memory" => view(hub, &bot(hub, str_arg(b, "botId")?)?),
        "memoryFile" => super::file_api::detail(hub, &bot(hub, str_arg(b, "botId")?)?, b),
        "saveMemoryFile" | "renameMemoryFile" | "deleteMemoryFile" | "restoreMemoryFile" => {
            let cfg = bot(hub, str_arg(b, "botId")?)?;
            super::files::scan(hub, &cfg);
            super::edit_api::call(hub, &cfg, method, b)
        }
        "memoryImportSources" => Ok(super::claude_import::sources(hub, &bot(hub, str_arg(b, "botId")?)?)),
        "importMemory" => super::claude_import::import(hub, &bot(hub, str_arg(b, "botId")?)?, b),
        _ => bail!("unknown method: {method}"),
    }
}

fn view(hub: &Hub, cfg: &BotConfig) -> Result<Value> {
    super::files::scan(hub, cfg);
    let bot = cfg.id.as_str();
    let layer = |layer: Option<&str>| -> Result<Value> {
        let content = hub.store.memory_read(|c| mf::current(c, layer, MAIN))?.unwrap_or_default();
        Ok(json!({"used": codync_mem::tokens::estimate(&content), "cap": mf::cap(layer)}))
    };
    Ok(json!({
        "shared": super::shared(cfg),
        "yours": layer(None)?,
        "bot": layer(Some(bot))?,
        "files": super::file_api::listing(hub, cfg)?,
        "dreams": hub.store.memory_read(|c| codync_mem::dream::recent(c, bot, DREAMS_SHOWN))?,
        "dreamFailure": super::dream::failure(&hub.store, bot),
        "projectMemory": project_memory(cfg),
        "memoryRev": hub.store.memory_rev(),
    }))
}

/// Claude Code's own memory of the bot's folder (`~/.claude/projects/<folder>/memory/MEMORY.md`), where the user
/// kept it on, shown read-only so nothing a bot remembers is out of the user's sight. Empty text until Claude Code
/// saves something, so the apps show its section as soon as the switch is on.
fn project_memory(cfg: &BotConfig) -> Value {
    if cfg.backend != "claude" || !crate::agent::own_memory::kept(cfg) {
        return Value::Null;
    }
    let Some(path) = super::claude_import::memory_folder(&cfg.cwd).map(|dir| dir.join(MAIN)) else {
        return Value::Null;
    };
    let read = std::fs::File::open(&path).and_then(|file| {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut std::io::Read::take(file, PROJECT_MEMORY_BYTES), &mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    });
    match read {
        Ok(text) => json!({"path": path.to_string_lossy(), "text": text}),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({"path": path.to_string_lossy(), "text": ""}),
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "couldn't read Claude Code's memory");
            Value::Null
        }
    }
}

fn bot(hub: &Hub, id: &str) -> Result<BotConfig> {
    let cfg = hub.store.bot(id)?.filter(|b| !b.deleted).ok_or_else(|| anyhow!("unknown bot"))?.config;
    if cfg.is_group() {
        bail!("a group has no memory of its own");
    }
    Ok(cfg)
}

fn str_arg<'a>(b: &'a Value, k: &str) -> Result<&'a str> {
    b[k].as_str().ok_or_else(|| anyhow!("{k} required"))
}
