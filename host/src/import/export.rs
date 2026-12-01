//! Bots out to a file: this computer's bots and group chats written as Codync's own import format
//! (`codync-import.json`, the one the export skill writes), so another computer's **Import bots…** reads it back.
//! What goes: name, instructions, agent, look and avatar image, section, skills, routines and `MEMORY.md`'s facts.
//! Chats, connectors, keys, workspace files and other memory notes stay on this computer.

use crate::hub::Hub;
use crate::routines::Trigger;
use crate::store::{BotConfig, BotKind};
use anyhow::{Context, Result, bail};
use base64::Engine as _;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

/// Writes every bot and group chat on this computer to the `.zip` at `path` (absolute, its folder there).
pub async fn export(hub: &Arc<Hub>, b: &Value) -> Result<Value> {
    let path = PathBuf::from(b["path"].as_str().context("`path` is required")?);
    if !path.is_absolute() || !path.parent().is_some_and(Path::is_dir) {
        bail!("there's no folder for {}", path.display());
    }
    let hub = hub.clone();
    tokio::task::spawn_blocking(move || write(&hub, &path, crate::store::now_ms())).await?
}

fn write(hub: &Hub, path: &Path, now: i64) -> Result<Value> {
    let rows: Vec<BotConfig> = hub
        .store
        .bots()?
        .into_iter()
        .filter(|row| !row.deleted && !row.config.plain && row.config.thread_of.is_none())
        .map(|row| row.config)
        .collect();
    let (bots, groups): (Vec<_>, Vec<_>) = rows.iter().partition(|c| c.kind == BotKind::Agent);
    if bots.is_empty() {
        bail!("there are no bots to export");
    }
    let part = path.with_extension("zip.part");
    let written = write_to(hub, &part, &bots, &groups, now);
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    let (bots, groups, warnings) = written?;
    // Whole or not at all: the file appears only once it's complete.
    std::fs::rename(&part, path)?;
    Ok(json!({"path": path, "bots": bots, "groups": groups, "warnings": warnings}))
}

/// The archive at `part`: how many bots and groups it holds, and what it left out.
fn write_to(
    hub: &Hub,
    part: &Path,
    bots: &[&BotConfig],
    groups: &[&BotConfig],
    now: i64,
) -> Result<(usize, usize, Vec<String>)> {
    let mut zip = ZipWriter::new(std::fs::File::create(part).with_context(|| format!("writing {}", part.display()))?);
    let mut out = Writer { zip: &mut zip, warnings: Vec::new() };
    let (keys, agents) = out.agents(hub, bots, now)?;
    let channels: Vec<Value> = groups
        .iter()
        .filter_map(|g| channel(g, &keys))
        .enumerate()
        .map(|(i, mut c)| {
            c["key"] = format!("group-{}", i + 1).into();
            c
        })
        .collect();
    let mut sections: Vec<(String, Vec<String>)> = Vec::new();
    for bot in bots {
        let Some(name) = bot.section.clone() else { continue };
        let key = keys[&bot.id].clone();
        match sections.iter_mut().find(|(n, _)| *n == name) {
            Some((_, members)) => members.push(key),
            None => sections.push((name, vec![key])),
        }
    }
    let manifest = json!({
        "format": "codync-bot-import",
        "version": 1,
        "source": {"app": "codync", "exportedAt": chrono::Utc::now().to_rfc3339()},
        "agents": agents,
        "channels": channels,
        "settings": {"sidebarSections": sections.iter().map(|(name, keys)| json!({"name": name, "agentKeys": keys})).collect::<Vec<_>>()},
    });
    let warnings = std::mem::take(&mut out.warnings);
    out.file("codync-import.json", &serde_json::to_vec_pretty(&manifest)?)?;
    zip.finish()?;
    Ok((agents.len(), channels.len(), warnings))
}

struct Writer<'a> {
    zip: &'a mut ZipWriter<std::fs::File>,
    warnings: Vec<String>,
}

impl Writer<'_> {
    fn file(&mut self, name: &str, data: &[u8]) -> Result<()> {
        self.zip.start_file(name, SimpleFileOptions::default())?;
        self.zip.write_all(data)?;
        Ok(())
    }

    /// Each bot's manifest entry and folder; the keys by bot id.
    fn agents(&mut self, hub: &Hub, bots: &[&BotConfig], now: i64) -> Result<(HashMap<String, String>, Vec<Value>)> {
        let icons = crate::icons::list(&hub.store)?;
        let skills = crate::market::skills(&hub.store);
        let routines = crate::routines::of_bots(&hub.store, &bots.iter().map(|b| b.id.as_str()).collect::<Vec<_>>())?;
        let (mut keys, mut agents) = (HashMap::new(), Vec::new());
        for bot in bots {
            let key = unique_key(&bot.name, keys.values());
            let avatar = match icons.get(&format!("bot:{}", bot.id)).and_then(|i| png(&i.data_url)) {
                Some(bytes) => {
                    let at = format!("agents/{key}/avatar.png");
                    self.file(&at, &bytes)?;
                    Some(at)
                }
                None => None,
            };
            let mut folders = Vec::new();
            let own = skills.iter().filter(|s| bot.skills.contains(&s.id) || s.written_by.as_deref() == Some(&bot.id));
            for skill in own {
                let at = format!("agents/{key}/skills/{}", skill.id);
                match self.folder(&skill.dir(), &at) {
                    Ok(()) => folders.push(at),
                    Err(e) => self.warnings.push(format!("{}: left out the skill {}: {e:#}", bot.name, skill.name)),
                }
            }
            let mut out = Vec::new();
            for routine in routines.iter().filter(|r| r.bot_id == bot.id && !r.deleted) {
                for trigger in &routine.triggers {
                    match schedule(trigger, now) {
                        Some((schedule, zone)) => out.push(json!({
                            "name": routine.name, "instruction": routine.instruction, "active": routine.enabled,
                            "timezone": zone, "schedule": schedule,
                        })),
                        None => self.warnings.push(format!(
                            "{}: left out the routine {}: a webhook, event or past one-time run doesn't carry over",
                            bot.name, routine.name
                        )),
                    }
                }
            }
            let memory = crate::chat::memory::files::read(Some(&bot.id), codync_mem::files::MAIN)?.unwrap_or_default();
            let memories = codync_mem::files::facts(&memory);
            if memories.len() > super::manifest::MAX_MEMORIES {
                self.warnings.push(format!(
                    "{}: only its first {} memories are read back",
                    bot.name,
                    super::manifest::MAX_MEMORIES
                ));
            }
            agents.push(json!({
                "key": key,
                "name": bot.name,
                "description": bot.description,
                "provider": (!bot.backend.is_empty()).then_some(&bot.backend),
                "avatarColor": bot.avatar_color,
                "avatarShape": bot.avatar_shape,
                "avatar": avatar,
                "skills": folders,
                "routines": out,
                "memories": memories,
                "files": null,
            }));
            keys.insert(bot.id.clone(), key);
        }
        Ok((keys, agents))
    }

    /// The files of folder `dir` (a skill's) under `at`; links are left out.
    fn folder(&mut self, dir: &Path, at: &str) -> Result<()> {
        if !dir.join("SKILL.md").is_file() {
            bail!("it has no SKILL.md");
        }
        for entry in walkdir(dir)? {
            let rel = entry.strip_prefix(dir)?.to_string_lossy().replace('\\', "/");
            self.file(&format!("{at}/{rel}"), &std::fs::read(&entry)?)?;
        }
        Ok(())
    }
}

/// The regular files below `dir`, never through a link.
fn walkdir(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            files.extend(walkdir(&entry.path())?);
        } else if kind.is_file() {
            files.push(entry.path());
        }
    }
    Ok(files)
}

/// A group chat as a channel of the exported bots, its lead (first member) first.
fn channel(group: &BotConfig, keys: &HashMap<String, String>) -> Option<Value> {
    let members: Vec<&String> = group.members.iter().filter_map(|id| keys.get(id)).collect();
    let lead = *members.first()?;
    Some(json!({"name": group.name, "instructions": group.description, "members": members, "lead": lead}))
}

/// A routine trigger as the export's schedule and time zone; `None` for one it can't carry.
fn schedule(trigger: &Trigger, now: i64) -> Option<(Value, String)> {
    let zone = crate::routines::local_zone();
    match trigger {
        Trigger::Cron { expression, time_zone } => {
            Some((json!({"kind": "custom", "expression": expression}), time_zone.clone()))
        }
        Trigger::Interval { seconds } => {
            let (amount, unit) = [(86_400, "days"), (3_600, "hours"), (60, "minutes")]
                .into_iter()
                .find(|(size, _)| seconds % size == 0)
                .map(|(size, unit)| (seconds / size, unit))?;
            Some((json!({"kind": "interval", "amount": amount, "unit": unit}), zone))
        }
        Trigger::Once { at } if *at > now => {
            let tz: chrono_tz::Tz = zone.parse().ok()?;
            let local = chrono::DateTime::from_timestamp_millis(*at)?.with_timezone(&tz);
            let schedule = json!({"kind": "once", "date": local.format("%Y-%m-%d").to_string(), "time": local.format("%H:%M").to_string()});
            Some((schedule, zone))
        }
        _ => None,
    }
}

/// A key from `name` that none of `taken` has: `research`, `research-2`, or `bot`, `bot-2` for a name without
/// ASCII letters.
fn unique_key<'a>(name: &str, taken: impl Iterator<Item = &'a String>) -> String {
    let base = match crate::market::slug(name) {
        s if s == "item" => "bot".to_owned(),
        s => s,
    };
    let taken: Vec<&String> = taken.collect();
    // `taken` is finite, so one of its length + 1 candidates is free.
    (1..=taken.len() + 1)
        .map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") })
        .find(|k| !taken.contains(&k))
        .expect("a free key")
}

/// The PNG in a `data:image/png;base64,…` URL.
fn png(data_url: &str) -> Option<Vec<u8>> {
    let data = data_url.split_once(";base64,")?.1;
    base64::engine::general_purpose::STANDARD.decode(data).ok()
}
