//! Bots out to a file: this computer's bots and group chats written as Codync's own import format
//! (`codync-import.json`, the one the export skill writes), so another computer's **Import bots…** reads it back.
//! What goes: name, instructions, agent, look and avatar image, section, skills, routines and `MEMORY.md`'s facts.
//! Chats, connectors, keys, workspace files and other memory notes stay on this computer.

use super::archive::{MAX_BYTES, MAX_ENTRIES, is_noise, is_refused};
use super::manifest::{Counted, MAX_BOTS, MAX_MEMORIES, MAX_ROUTINES, capped};
use crate::hub::Hub;
use crate::icons::Icon;
use crate::market::Skill;
use crate::routines::Routine;
use crate::store::{BotConfig, BotKind};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

/// Writes every bot and group chat on this computer to the `.zip` at `path` (absolute, its folder there).
pub async fn export(hub: &Arc<Hub>, b: &Value) -> Result<Value> {
    let path = PathBuf::from(b["path"].as_str().context("`path` is required")?);
    if !path.is_absolute() || !path.parent().is_some_and(Path::is_dir) {
        bail!("There's no folder for {}.", path.display());
    }
    if path.is_dir() {
        bail!("{} is a folder. Name the file to write.", path.display());
    }
    let hub = hub.clone();
    tokio::task::spawn_blocking(move || write(&hub, &path, crate::store::now_ms())).await?
}

fn write(hub: &Hub, path: &Path, now: i64) -> Result<Value> {
    let rows: Vec<BotConfig> = hub
        .store
        .bots()?
        .into_iter()
        .filter(|row| {
            let c = &row.config;
            // A group of another computer's is that one's to export.
            !row.deleted && !c.plain && c.thread_of.is_none() && c.conversation.is_none() && c.owned_by.is_none()
        })
        .map(|row| row.config)
        .collect();
    let (bots, groups): (Vec<_>, Vec<_>) = rows.iter().partition(|c| c.kind == BotKind::Agent);
    if bots.is_empty() {
        bail!("There are no bots to export.");
    }
    let part = path.with_extension("zip.part");
    // Whole or not at all: the file appears only once it's complete.
    let written = write_to(hub, &part, &bots, &groups, now).and_then(|done| {
        std::fs::rename(&part, path)?;
        Ok(done)
    });
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    let (bots, groups, warnings) = written?;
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
    let mut out = Writer { zip: &mut zip, warnings: Vec::new(), entries: 0, bytes: 0 };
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
    capped(Counted::Bots, agents.len(), MAX_BOTS, &mut out.warnings);
    capped(Counted::GroupChats, channels.len(), MAX_BOTS, &mut out.warnings);
    let manifest = json!({
        "format": "codync-bot-import",
        "version": 1,
        "source": {"app": "codync", "exportedAt": chrono::Utc::now().to_rfc3339()},
        "agents": agents,
        "channels": channels,
        "settings": {"sidebarSections": sections.iter().map(|(name, keys)| json!({"name": name, "agentKeys": keys})).collect::<Vec<_>>()},
    });
    out.file("codync-import.json", &serde_json::to_vec_pretty(&manifest)?)?;
    let warnings = std::mem::take(&mut out.warnings);
    zip.finish()?;
    Ok((agents.len(), channels.len(), warnings))
}

/// The archive being written, kept within what an import reads (`MAX_ENTRIES`, `MAX_BYTES`).
struct Writer<'a> {
    zip: &'a mut ZipWriter<std::fs::File>,
    warnings: Vec<String>,
    entries: usize,
    bytes: u64,
}

impl Writer<'_> {
    fn file(&mut self, name: &str, data: &[u8]) -> Result<()> {
        self.entries += 1;
        self.bytes += data.len() as u64;
        if self.entries > MAX_ENTRIES || self.bytes > MAX_BYTES {
            bail!("The export would hold more than an import reads ({MAX_ENTRIES} files or 500 MB).");
        }
        self.zip.start_file(name, SimpleFileOptions::default())?;
        self.zip.write_all(data)?;
        Ok(())
    }

    /// Each bot's manifest entry and folder; the keys by bot id.
    fn agents(&mut self, hub: &Hub, bots: &[&BotConfig], now: i64) -> Result<(HashMap<String, String>, Vec<Value>)> {
        let icons = crate::icons::list(&hub.store)?;
        let skills = crate::market::skills(&hub.store);
        let routines = crate::routines::of_bots(&hub.store, &bots.iter().map(|b| b.id.as_str()).collect::<Vec<_>>())?;
        let (mut keys, mut taken, mut agents) = (HashMap::new(), Vec::new(), Vec::new());
        for bot in bots {
            let key = crate::market::unique_id(&key_base(&bot.name), &taken);
            let avatar = self.avatar(&icons, bot, &key)?;
            let folders = self.skills(&skills, bot, &key);
            let schedules = self.routines(&routines, bot, now);
            let memories = self.memories(bot)?;
            agents.push(json!({
                "key": key,
                "name": bot.name,
                "description": bot.description,
                "provider": (!bot.backend.is_empty()).then_some(&bot.backend),
                "avatarColor": bot.avatar_color,
                "avatarShape": bot.avatar_shape,
                "avatar": avatar,
                "skills": folders,
                "routines": schedules,
                "memories": memories,
                "files": null,
            }));
            taken.push(key.clone());
            keys.insert(bot.id.clone(), key);
        }
        Ok((keys, agents))
    }

    /// The bot's custom icon as `avatar.png` in its folder.
    fn avatar(&mut self, icons: &BTreeMap<String, Icon>, bot: &BotConfig, key: &str) -> Result<Option<String>> {
        let Some(bytes) = icons.get(&format!("bot:{}", bot.id)).and_then(Icon::png) else { return Ok(None) };
        let at = format!("agents/{key}/avatar.png");
        self.file(&at, &bytes)?;
        Ok(Some(at))
    }

    /// The folders of the skills the bot has on or wrote, each one whole or left out with a warning.
    fn skills(&mut self, skills: &[Skill], bot: &BotConfig, key: &str) -> Vec<String> {
        let mut folders = Vec::new();
        for skill in skills.iter().filter(|s| bot.skills.contains(&s.id) || s.written_by.as_deref() == Some(&bot.id)) {
            let at = format!("agents/{key}/skills/{}", skill.id);
            match self.folder(&skill.dir(), &at) {
                Ok(()) => folders.push(at),
                Err(e) => self.warnings.push(format!("{}: left out the skill {}. {e:#}", bot.name, skill.name)),
            }
        }
        folders
    }

    /// The bot's routines, one per trigger an export can carry; the others are left out with a warning.
    fn routines(&mut self, routines: &[Routine], bot: &BotConfig, now: i64) -> Vec<Value> {
        let mut out = Vec::new();
        for routine in routines.iter().filter(|r| r.bot_id == bot.id && !r.deleted) {
            for trigger in &routine.triggers {
                match super::schedule::exported(trigger, now) {
                    Some((schedule, zone)) => out.push(json!({
                        "name": routine.name, "instruction": routine.instruction, "active": routine.enabled,
                        "timezone": zone, "schedule": schedule,
                    })),
                    None => self.warnings.push(format!(
                        "{}: left out the routine {}. Only a cron schedule, an interval of whole minutes or a future \
                         one-time run carries over.",
                        bot.name, routine.name
                    )),
                }
            }
        }
        capped(Counted::Routines(&bot.name), out.len(), MAX_ROUTINES, &mut self.warnings);
        out
    }

    /// The facts of the bot's `MEMORY.md`.
    fn memories(&mut self, bot: &BotConfig) -> Result<Vec<String>> {
        let memory = crate::chat::memory::files::read(Some(&bot.id), codync_mem::files::MAIN)?.unwrap_or_default();
        let memories: Vec<String> = codync_mem::files::facts(&memory).into_iter().map(str::to_owned).collect();
        capped(Counted::Memories(&bot.name), memories.len(), MAX_MEMORIES, &mut self.warnings);
        Ok(memories)
    }

    /// The files of folder `dir` (a skill's) under `at`, but for the ones an import leaves out; links are left
    /// out too. Nothing is written when the folder wouldn't fit (one entry stays free for the manifest).
    fn folder(&mut self, dir: &Path, at: &str) -> Result<()> {
        if !dir.join("SKILL.md").is_file() {
            bail!("It has no SKILL.md.");
        }
        let (mut files, mut size) = (Vec::new(), 0);
        for entry in walkdir(dir)? {
            let name = format!("{at}/{}", entry.strip_prefix(dir)?.to_string_lossy().replace('\\', "/"));
            if is_noise(&name) || is_refused(&name) {
                continue;
            }
            size += std::fs::metadata(&entry)?.len();
            files.push((name, entry));
        }
        if self.entries + files.len() >= MAX_ENTRIES || self.bytes + size > MAX_BYTES {
            bail!("It holds more than an import reads.");
        }
        for (name, entry) in files {
            self.file(&name, &std::fs::read(&entry)?)?;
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

/// What a bot's key is made from: its name's slug (cut short without a trailing hyphen, which keys can't end in),
/// or `bot` for a name without ASCII letters.
fn key_base(name: &str) -> String {
    match crate::market::slug(name).trim_end_matches('-') {
        "item" => "bot".to_owned(),
        base => base.to_owned(),
    }
}
