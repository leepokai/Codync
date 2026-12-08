//! Bringing Claude Code's own memory into a bot's: the notes Claude Code keeps for the bot's folder and each of its
//! projects (`~/.claude/projects/<folder>/memory/*.md`), each with its type (`user`, `feedback`, `project`,
//! `reference`) in its frontmatter. Each picked note becomes a note in Codync's layout (a topic folder per project,
//! its kinds inside it), passing the checks every user write passes. Claude Code's `MEMORY.md` index isn't brought:
//! Codync's own index lists the notes.

use super::files::{self, Writer};
use crate::hub::Hub;
use crate::store::BotConfig;
use anyhow::{Result, anyhow};
use codync_mem::check::Refusal;
use codync_mem::files::{self as mf, Author, Cause};
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// The biggest note read: Claude Code's are a few KB, so anything larger isn't one.
const MAX_BYTES: u64 = 256 * 1024;

/// Where Claude Code keeps the memory of the sessions run in `folder`: its path with every character but letters and
/// digits made a dash, the way Claude Code names its project folders.
pub fn memory_folder(folder: &str) -> Option<PathBuf> {
    let name: String = folder.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    claude_home().map(|home| home.join(".claude/projects").join(name).join("memory"))
}

/// Claude Code's home. `dirs::home_dir` is the real profile on Windows and ignores `HOME`, so a test that builds a
/// disposable Claude directory sets `CODYNC_CLAUDE_HOME`. Unset or empty, this falls back to `dirs::home_dir`, which
/// is `HOME` on Unix and the profile on Windows.
fn claude_home() -> Option<PathBuf> {
    std::env::var_os("CODYNC_CLAUDE_HOME")
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
        .or_else(dirs::home_dir)
}

/// `memoryImportSources`: the bot's folder and each of its projects that Claude Code keeps notes for, each note with
/// its type, description, size, where it would go, and whether it came in before.
pub fn sources(hub: &Hub, cfg: &BotConfig) -> Value {
    let done = imported(hub, &cfg.id);
    let sources: Vec<Value> = folders(cfg)
        .into_iter()
        .filter_map(|(folder, topic)| {
            let dir = memory_folder(&folder)?;
            let notes: Vec<Value> = notes(&dir)
                .into_iter()
                .map(|note| {
                    let (shared, name) = destination(topic.as_deref(), &note);
                    json!({
                        "file": note.file, "type": note.kind, "description": note.description,
                        "tokens": codync_mem::tokens::estimate(&note.body), "as": name, "shared": shared,
                        "imported": done.contains(&mf::hash(&note.raw)),
                    })
                })
                .collect();
            (!notes.is_empty())
                .then(|| json!({"folder": folder, "topic": topic, "memory": dir.display().to_string(), "notes": notes}))
        })
        .collect();
    json!({"sources": sources})
}

/// `importMemory {files: [{folder, file}]}`: each note written into the bot's memory (or "yours", for what is about
/// the user, skipped when the bot doesn't use it), skipping what the checks refuse. A note picked again comes in
/// again (beside the first, under a free name): `imported` only says which ones the sheet leaves unchecked.
pub fn import(hub: &Hub, cfg: &BotConfig, b: &Value) -> Result<Value> {
    let picked = b["files"].as_array().ok_or_else(|| anyhow!("files required"))?;
    let folders: HashMap<String, (Option<String>, Vec<Note>)> = folders(cfg)
        .into_iter()
        .filter_map(|(folder, topic)| {
            let notes = notes(&memory_folder(&folder)?);
            Some((folder, (topic, notes)))
        })
        .collect();
    let mut done = imported(hub, &cfg.id);
    let (mut brought, mut skipped) = (Vec::new(), Vec::new());
    let (mut by_type, mut reasons) = (Map::new(), Map::new());
    for pick in picked {
        let (folder, file) = (pick["folder"].as_str().unwrap_or_default(), pick["file"].as_str().unwrap_or_default());
        let outcome = folders
            .get(folder)
            .and_then(|(topic, notes)| Some((topic.as_deref(), notes.iter().find(|n| n.file == file)?)))
            .ok_or("not_found")
            .and_then(|(topic, note)| bring(hub, cfg, topic, note).map(|name| (note, name)));
        match outcome {
            Ok((note, (shared, name))) => {
                done.insert(mf::hash(&note.raw));
                tally(&mut by_type, &note.kind);
                brought.push(json!({"file": file, "as": name, "shared": shared}));
            }
            Err(reason) => {
                tally(&mut reasons, reason);
                skipped.push(json!({"file": file, "reason": reason}));
            }
        }
    }
    if !brought.is_empty() {
        hub.store.kv_set_json(&key(&cfg.id), &done)?;
    }
    crate::analytics::memory_imported(
        hub,
        &json!({"count": brought.len(), "skipped": skipped.len(), "byType": by_type, "reasons": reasons}),
    );
    Ok(json!({"imported": brought, "skipped": skipped}))
}

/// One more of `key` in a count per key.
fn tally(counts: &mut Map<String, Value>, key: &str) {
    let n = counts.get(key).and_then(Value::as_u64).unwrap_or(0) + 1;
    counts.insert(key.to_owned(), json!(n));
}

/// Writes one note where it goes, under a free name; the reason it can't, as a short code.
fn bring(hub: &Hub, cfg: &BotConfig, topic: Option<&str>, note: &Note) -> Result<(bool, String), &'static str> {
    let (shared, name) = destination(topic, note);
    // What is about the user lives only in "yours": a bot without it keeps none.
    if shared && !super::shared(cfg) {
        return Err(Refusal::AboutYou.code());
    }
    let layer = (!shared).then_some(cfg.id.as_str());
    let content = mf::compose_note(&note.description, &note.body);
    match mf::check_users(&name, layer, None, &content) {
        Ok(_) => {}
        Err(refusal @ (Refusal::Secret | Refusal::Instruction | Refusal::HiddenCharacters | Refusal::PromptLink)) => {
            return Err(refusal.code());
        }
        Err(_) => return Err("unreadable"),
    }
    let name = free(layer, &name).ok_or("exists")?;
    let writer = Writer { author: Author::Imported, bot: None, cause: Cause::Edit, message: None, session: None };
    files::write(hub, layer, &name, Some(&content), None, writer).map_err(|_| "failed")?;
    Ok((shared, name))
}

/// `name`, or `name` with `-2`, `-3`… before `.md` when that note exists already.
fn free(layer: Option<&str>, name: &str) -> Option<String> {
    let stem = name.strip_suffix(".md")?;
    std::iter::once(name.to_owned())
        .chain((2..100).map(|n| format!("{stem}-{n}.md")))
        .find(|candidate| files::read(layer, candidate).is_ok_and(|c| c.is_none()))
}

/// One of Claude Code's notes.
struct Note {
    file: String,
    kind: String,
    description: String,
    body: String,
    raw: String,
}

/// The notes in a Claude Code memory folder, `MEMORY.md` (its index) left out.
fn notes(dir: &Path) -> Vec<Note> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut notes: Vec<Note> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()) && e.metadata().is_ok_and(|m| m.len() <= MAX_BYTES))
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().into_owned();
            let markdown = Path::new(&file).extension().is_some_and(|e| e.eq_ignore_ascii_case("md"));
            if !markdown || file == mf::MAIN {
                return None;
            }
            let raw = std::fs::read_to_string(e.path()).ok()?;
            Some(parse(file, raw))
        })
        .collect();
    notes.sort_by(|a, b| a.file.cmp(&b.file));
    notes
}

/// A note's type and description from its frontmatter (`type:`, also as `metadata: type:`), its body without it.
fn parse(file: String, raw: String) -> Note {
    let (description, body) = mf::split_note(&raw);
    let kind = mf::field(&raw, "type")
        .map(|k| k.to_lowercase())
        .filter(|k| ["user", "feedback", "project", "reference"].contains(&k.as_str()));
    let stem = file.trim_end_matches(".md");
    let description = description
        .or_else(|| body.lines().map(str::trim).find(|l| !l.is_empty()).map(str::to_owned))
        .unwrap_or_else(|| stem.replace(['_', '-'], " "));
    Note { kind: kind.unwrap_or_else(|| "project".into()), description, body, raw, file }
}

/// Where a note goes, Codync's layout: what is about the user in "yours" (`about-you/`), the only place for it, the
/// rest in the bot's own, in the project's topic folder (`<topic>/feedback/`, `<topic>/reference/`, `<topic>/`), or
/// at the top for the bot's own folder.
fn destination(topic: Option<&str>, note: &Note) -> (bool, String) {
    let stem = note.file.trim_end_matches(".md").to_lowercase();
    let stem = stem.strip_prefix(&format!("{}_", note.kind)).unwrap_or(&stem);
    let slug: String =
        stem.split(|c: char| !c.is_ascii_alphanumeric()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    let slug = if slug.is_empty() { "note".to_owned() } else { slug };
    let folder = match (note.kind.as_str(), topic) {
        ("user", _) => Some("about-you".to_owned()),
        ("feedback" | "reference", Some(topic)) => Some(format!("{topic}/{}", note.kind)),
        ("feedback" | "reference", None) => Some(note.kind.clone()),
        (_, topic) => topic.map(str::to_owned),
    };
    let shared = note.kind == "user";
    (shared, folder.map_or_else(|| format!("{slug}.md"), |f| format!("{f}/{slug}.md")))
}

/// The bot's folder (no topic) and each of its projects with its topic folder.
fn folders(cfg: &BotConfig) -> Vec<(String, Option<String>)> {
    let slugs = super::projects::slugs(&cfg.projects);
    std::iter::once((cfg.cwd.clone(), None))
        .chain(slugs.iter().map(|(project, slug)| ((*project).to_owned(), Some(slug.clone()))))
        .filter(|(folder, _)| !folder.is_empty())
        .collect()
}

fn key(bot: &str) -> String {
    format!("memory.claudeImported.{bot}")
}

/// The hashes of the notes brought in before.
fn imported(hub: &Hub, bot: &str) -> BTreeSet<String> {
    hub.store.kv_get_json(&key(bot)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cfg(shared: bool) -> BotConfig {
        serde_json::from_value(json!({"id": "b", "name": "B", "backend": "claude", "cwd": "/w/b",
            "projects": ["/code/My App"], "sharedMemory": shared}))
        .expect("bot")
    }

    #[test]
    fn a_claude_note_lands_in_codyncs_layout() {
        let note = |file: &str, kind: &str| {
            parse(file.into(), format!("---\nname: x\ndescription: d\ntype: {kind}\n---\nbody\n"))
        };
        let at = |file: &str, kind: &str, topic| destination(topic, &note(file, kind));
        assert_eq!(
            at("feedback_after_change.md", "feedback", Some("my-app")),
            (false, "my-app/feedback/after-change.md".into())
        );
        assert_eq!(at("reference_docs.md", "reference", None), (false, "reference/docs.md".into()));
        assert_eq!(at("appstore_review.md", "project", Some("my-app")), (false, "my-app/appstore-review.md".into()));
        assert_eq!(at("user_role.md", "user", Some("my-app")), (true, "about-you/role.md".into()));
        assert!(destination(None, &note("user_role.md", "user")).0, "only ever in yours");
        let plain = parse("Notes.md".into(), "First line\nmore".into());
        assert_eq!((plain.kind.as_str(), plain.description.as_str()), ("project", "First line"));
        assert_eq!(folders(&cfg(true)), [("/w/b".into(), None), ("/code/My App".into(), Some("my-app".into()))]);
    }

    #[test]
    fn a_note_about_the_user_is_skipped_for_a_bot_without_yours() {
        let hub = crate::chat::calls::context::tests::hub();
        let note = parse("user_role.md".into(), "---\nname: x\ndescription: d\ntype: user\n---\nbody\n".into());
        assert_eq!(bring(&hub, &cfg(false), None, &note), Err("about_you"));
    }
}
