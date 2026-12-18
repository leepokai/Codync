//! The memory tools every harness gets for its files: read one or list them, and change one. Agents that reach the
//! folders with their own file tools may use those instead; both go through the same checks.

use super::files::{self, Writer};
use crate::hub::Hub;
use crate::store::BotConfig;
use anyhow::{Result, anyhow, bail};
use codync_mem::files::{self as mf, Author, Cause, MAIN};
use serde_json::{Value, json};
use std::sync::Arc;

pub fn definitions() -> [Value; 2] {
    let file = json!({"type": "string", "description": "MEMORY.md, or a note's name like my-app/decisions.md."});
    let shared = json!({"type": "boolean", "description": "True for the memory all the user's bots share."});
    [
        json!({
            "name": "read_memory",
            "description": "Read one of your memory files, or without a file, list them with their descriptions and sizes.",
            "inputSchema": {"type": "object", "properties": {"file": file, "shared": shared}},
            "annotations": {"readOnlyHint": true},
        }),
        json!({
            "name": "edit_memory",
            "description": "Change one of your memory files: MEMORY.md (one short line per rule or fact, in every session) or a note (one topic, frontmatter description: first, about 2,000 tokens at most; in its topic's folder: <topic>/feedback/ for how the user wants that work done, <topic>/decisions.md for decisions and fixes, <topic>/reference/ for where things are). Give append to add a line, old and new to replace text that appears once, content to write the whole file (a new note), or delete. Only in your own chat with the user can you change or take out lines; elsewhere you can only add.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "file": file,
                    "shared": shared,
                    "append": {"type": "string", "description": "A line to add at the end, like \"- Has two cats\"."},
                    "old": {"type": "string", "description": "Text the file has exactly once."},
                    "new": {"type": "string", "description": "What replaces old."},
                    "content": {"type": "string", "description": "The whole file (a note: frontmatter first)."},
                    "delete": {"type": "boolean"},
                },
                "required": ["file"],
            },
        }),
    ]
}

/// `actor`: whose turn makes the call, `cfg` itself or one of its threads.
pub async fn call(hub: &Arc<Hub>, cfg: &BotConfig, actor: &str, name: &str, args: &Value) -> Result<Value> {
    let (hub, cfg, actor, name, args) = (hub.clone(), cfg.clone(), actor.to_owned(), name.to_owned(), args.clone());
    tokio::task::spawn_blocking(move || match name.as_str() {
        "read_memory" => read(&hub, &cfg, &args),
        "edit_memory" => edit(&hub, &cfg, &actor, &args),
        _ => bail!("unknown memory tool: {name}"),
    })
    .await?
}

fn layer(cfg: &BotConfig, args: &Value) -> Result<Option<String>> {
    if args["shared"] != true {
        return Ok(Some(cfg.id.clone()));
    }
    if !super::shared(cfg) {
        bail!("This bot doesn't use the shared memory.");
    }
    Ok(None)
}

fn read(hub: &Hub, cfg: &BotConfig, args: &Value) -> Result<Value> {
    files::scan(hub, cfg);
    let Some(name) = args["file"].as_str() else {
        let mut files = Vec::new();
        for layer in files::layers(cfg) {
            let live = hub.store.memory_read(|c| mf::layer(c, layer.as_deref()))?.into_iter().filter(|f| !f.deleted);
            files.extend(live.map(|f| {
                json!({"file": f.name, "shared": f.bot.is_none(), "description": f.description, "tokens": f.tokens})
            }));
        }
        return Ok(json!({"files": files}));
    };
    let layer = layer(cfg, args)?;
    let content = files::read(layer.as_deref(), name)?;
    let content = match content {
        Some(content) => content,
        None if name == MAIN => String::new(),
        None => bail!("There's no memory file {name}."),
    };
    Ok(json!({"file": name, "content": content}))
}

fn edit(hub: &Hub, cfg: &BotConfig, actor: &str, args: &Value) -> Result<Value> {
    let name = args["file"].as_str().ok_or_else(|| anyhow!("file required"))?;
    let layer = layer(cfg, args)?;
    files::scan(hub, cfg);
    let before = files::read(layer.as_deref(), name)?;
    let after = if args["delete"] == true {
        if before.is_none() {
            bail!("There's no memory file {name}.");
        }
        None
    } else if let Some(content) = args["content"].as_str() {
        Some(content.to_owned())
    } else if let Some(line) = args["append"].as_str() {
        let line = line.trim();
        if line.is_empty() {
            bail!("append needs a line.");
        }
        let start = match before.as_deref().map(str::trim_end) {
            Some(text) if !text.is_empty() => format!("{text}\n"),
            _ if name == MAIN => String::new(),
            _ => bail!("There's no note {name}; give content to create it, frontmatter first."),
        };
        Some(format!("{start}{line}\n"))
    } else {
        let (old, new) = (args["old"].as_str().unwrap_or_default(), args["new"].as_str().unwrap_or_default());
        let current =
            before.as_deref().ok_or_else(|| anyhow!("There's no memory file {name}; give content to create it."))?;
        match current.matches(old).count() {
            _ if old.is_empty() => bail!("Give append, old and new, content, or delete."),
            1 => Some(current.replacen(old, new, 1)),
            0 => bail!("old isn't in {name}. Read it again."),
            _ => bail!("old appears more than once in {name}. Give more of the text around it."),
        }
    };
    let expected = before.as_deref().map(mf::hash);
    let cause = if after.is_some() { Cause::Edit } else { Cause::Delete };
    // The write is its turn's: a thread's is made in the thread's session, and no user's message started it, so it
    // only adds. With no turn running (a call from outside one), the actor's runtime says the same.
    let (session, message) = super::turns::running(actor).map_or_else(
        || {
            let runtime = hub.runtime(actor);
            (runtime.session, runtime.message)
        },
        |(session, message)| (Some(session), message),
    );
    let writer =
        Writer { author: Author::Bot, bot: Some(cfg), cause, message: message.as_deref(), session: session.as_deref() };
    let saved = files::write(hub, layer.as_deref(), name, after.as_deref(), expected.as_deref(), writer)?;
    if saved.warnings.is_empty() {
        return Ok(json!({"status": "saved", "file": name}));
    }
    // Sizes and a note's description are recommendations: the change stands, and the bot hears what to tidy.
    let codes: Vec<&str> = saved.warnings.iter().map(|w| w.code()).collect();
    let said: Vec<&str> = saved.warnings.iter().map(|w| w.message()).collect();
    Ok(json!({"status": "saved", "file": name, "warnings": codes, "note": said.join(" ")}))
}
