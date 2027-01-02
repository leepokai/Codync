//! Bot memory ([design](../../../../docs/design/bot-memory.md)): it records what makes the bot better next time (how
//! the user wants work done, decisions, fixes, the person), in Markdown files the bot keeps itself. The rules (checks, who wrote what, the opening, dreaming) live in the `codync_mem`
//! crate; this module runs them in the host: the files on disk, the session opening, the bot's memory tools, the
//! apps' view and the user's own edits there, dreaming, and the one-time moves from the memory Codync kept before.

mod api;
mod claude_import;
mod dates;
mod dream;
pub use dream::NoPlan;
mod edit_api;
mod file_api;
mod file_tools;
pub mod files;
mod import;
mod projects;
mod tools;
pub(crate) use tools::{Speaker, section, speaker};
pub mod turns;

pub use api::call;
pub use dates::ymd;
pub use dream::{BATCH as DREAM_BATCH, DreamEvent, IDLE_MINUTES as DREAM_IDLE_MINUTES, spawn_dreamer};
pub use import::{add_facts, import_old_memory};
pub use tools::{INSTRUCTIONS, MEMORY_OFF, call as tool_call, tools};

use rusqlite::OptionalExtension;

use crate::hub::Hub;
use crate::prompt::PatchKind;
use crate::store::{BotConfig, Store};
use codync_mem::check::Warning;

/// Whether a bot uses the memory all bots share: unless the user turned it off, it does.
pub fn shared(cfg: &BotConfig) -> bool {
    cfg.shared_memory.unwrap_or(true)
}

/// Whether the bot uses Codync's memory: unless the user kept only its harness's own (`BotConfig::codync_memory`).
/// Off, it gets no memory in its instructions, no memory tools or folders, and doesn't dream; its files stay.
pub fn on(cfg: &BotConfig) -> bool {
    cfg.codync_memory || !crate::agent::own_memory::kept(cfg)
}

/// [`on`] for the bot as saved, not as a fallback agent runs it (`agent::fallback::on` swaps in an agent that may
/// have no memory switch): the same answer its memory tools and dreaming give.
pub fn on_as_saved(store: &Store, cfg: &BotConfig) -> bool {
    store.bot(&cfg.id).ok().flatten().map_or_else(|| on(cfg), |row| on(&row.config))
}

/// Whether memory keeps what the user says about themselves, beside the work (`BotConfig::remember_person`). In
/// Codync's memory that lives only in the memory every bot shares, so a bot that doesn't use it keeps only the work.
pub fn person(cfg: &BotConfig) -> bool {
    cfg.remember_person && (shared(cfg) || !on(cfg))
}

/// What the instructions add when the bot keeps nothing about the user as a person.
const WORK_ONLY: &str = "Remembering things about the user is off for this bot: keep only the work (how they want it \
done, decisions and fixes, where things are), and save nothing about them as a person (who they are, their people, \
health, preferences outside the work).";

/// What the instructions say when the user turned remembering things about them off, for whichever memory the bot
/// keeps (Codync's or its harness's own); none while it's on.
pub fn work_only(cfg: &BotConfig) -> Option<&'static str> {
    (!person(cfg)).then_some(WORK_ONLY)
}

/// The memory section of a bot's instructions: each `MEMORY.md` it sees, then the index of its notes.
pub fn opening(store: &Store, cfg: &BotConfig) -> String {
    let memory = match store.memory_read(|c| codync_mem::opening::load(c, &cfg.id, shared(cfg))) {
        Ok(opening) => opening.render(|bot| files::folder(bot).display().to_string()),
        Err(error) => {
            tracing::warn!(bot = %cfg.id, error = format!("{error:#}"), "couldn't read memory");
            String::new()
        }
    };
    let work_only = work_only(cfg).map(|line| format!("\n\n{line}")).unwrap_or_default();
    format!("{memory}{work_only}\n\n{}\n\n{UPDATES}", files::index(store, cfg, None))
}

/// How a session hears of memory changed elsewhere after its opening (`change_notice`).
const UPDATES: &str = "When a message says memory was updated, the files it names changed since this was written: \
read them if they matter now.";

/// After memory changed in `bot`'s own layer, or in the shared one (`None`): the apps fetch it again, and every
/// session of a bot that sees the layer hears it on its next message (see [`change_notice`]). The opening itself
/// stays as it is, so the prompt cache does too.
pub fn changed(hub: &Hub, bot: Option<&str>) {
    let bots: Vec<(String, bool)> = match bot {
        Some(bot) => vec![(bot.to_owned(), true)],
        None => hub
            .store
            .bots()
            .map(|rows| {
                rows.into_iter()
                    .filter(|r| !r.deleted && !r.config.is_group())
                    .map(|r| {
                        let sees = shared(&r.config);
                        (r.config.id, sees)
                    })
                    .collect()
            })
            .unwrap_or_default(),
    };
    let revision = hub.store.memory_rev();
    for (id, sees) in &bots {
        if *sees && let Err(error) = flag(&hub.store, id, revision) {
            tracing::warn!(bot = %id, error = format!("{error:#}"), "couldn't flag the memory change");
        }
        hub.emit_bot(id);
    }
}

/// Moves `bot`'s revision to `revision`, made by the write just recorded. The first time, what came before it is
/// what a session opened earlier (with no revision) knows: its notice names what changed after that.
fn flag(store: &Store, bot: &str, revision: i64) -> anyhow::Result<()> {
    // ponytail: another write landing between that write and this misses one name in that one notice; pass the
    // write's own revision in if it ever matters.
    if current_revision(store, bot).is_empty() {
        store.kv_set(&base_key(bot), &(revision - 1).to_string())?;
    }
    store.kv_set(&revision_key(bot), &revision.to_string())
}

/// The user turned the shared memory on or off for `cfg`: each of its sessions hears so on its next message, as its
/// instructions say otherwise until they are rendered again.
pub fn shared_switched(hub: &Hub, cfg: &BotConfig) {
    tell_sessions(hub, cfg, if shared(cfg) { SHARED_ON } else { SHARED_OFF });
    changed(hub, Some(&cfg.id));
}

/// The user turned remembering things about them on or off for `cfg`: each of its sessions hears so on its next
/// message.
pub fn person_switched(hub: &Hub, cfg: &BotConfig) {
    let note = if person(cfg) { PERSON_ON } else { WORK_ONLY };
    tell_sessions(hub, cfg, note);
}

/// The user turned Codync's memory on or off for `cfg`, beside its harness's own: each of its sessions hears so on
/// its next message, and the agent starts again without or with the memory tools (`agent::bot::queue`).
pub fn codync_switched(hub: &Hub, cfg: &BotConfig) {
    let note = if on(cfg) { CODYNC_ON } else { CODYNC_OFF };
    tell_sessions(hub, cfg, note);
    changed(hub, Some(&cfg.id));
}

fn tell_sessions(hub: &Hub, cfg: &BotConfig, note: &str) {
    let sessions = opening_key(&cfg.id, "");
    for key in hub.store.kv_prefix(&sessions) {
        // Its instructions still say otherwise, so it is kept to be told again after a compaction (`compacted`).
        // Only each switch's latest state is kept, so a compaction never tells an older one after it.
        edit_notes(&hub.store, &cfg.id, &key[sessions.len()..], |waiting, switched| {
            waiting.push(note.to_owned());
            switched.retain(|n| !same_switch(n, note));
            switched.push(note.to_owned());
        });
    }
}

/// The two states of each switch a session is told of.
const SWITCHES: [[&str; 2]; 3] = [[SHARED_ON, SHARED_OFF], [PERSON_ON, WORK_ONLY], [CODYNC_ON, CODYNC_OFF]];

/// Whether notes `a` and `b` are states of the same switch.
fn same_switch(a: &str, b: &str) -> bool {
    SWITCHES.iter().any(|pair| pair.contains(&a) && pair.contains(&b))
}

fn is_switch(note: &str) -> bool {
    SWITCHES.iter().any(|pair| pair.contains(&note))
}

const PERSON_ON: &str = "Remembering things about the user is on again for you: what they tell you about themselves \
goes in memory too (in Codync's, only the memory all their bots share), beside the work.";
const CODYNC_ON: &str = "Codync's memory is on again for you: its MEMORY.md, notes and memory tools are yours to use. \
Read MEMORY.md if it matters now.";
const CODYNC_OFF: &str = "Codync's memory is now off for you: your engine's own memory is your memory. The Codync \
memory in your instructions no longer applies; don't use or change it.";

const SHARED_ON: &str = "Shared memory is now on for you: the shared MEMORY.md and notes, what all bots who share it \
know about the user, are yours to read and keep. Read shared MEMORY.md if it matters now.";
const SHARED_OFF: &str = "Shared memory is now off for you: the shared MEMORY.md and notes in your instructions are no \
longer yours to use or change.";

/// What a bot's memory screen shows changed outside the store (Claude Code's notes came or went): moves
/// `memoryRev` so the apps fetch it again, without telling the bot's sessions.
pub fn screen_changed(hub: &Hub, bot: &str) {
    if let Err(error) = hub.store.memory_write(|_, _, _| Ok(())) {
        tracing::warn!(bot, error = format!("{error:#}"), "couldn't move the memory revision");
    }
    hub.emit_bot(bot);
}

/// The memory revision a bot's layers are at.
fn revision_key(bot: &str) -> String {
    format!("memory.revision.{bot}")
}

/// The revision a session has heard: its opening, then each notice since.
fn announced_key(bot: &str, session: &str) -> String {
    format!("memory.announced.{bot}.{session}")
}

/// The revision a session's opening holds.
fn opening_key(bot: &str, session: &str) -> String {
    format!("memory.opening.{bot}.{session}")
}

/// The revision before a bot's first flagged change (`flag`).
fn base_key(bot: &str) -> String {
    format!("memory.base.{bot}")
}

/// What a session's next message hears besides changed files: its changes that were put back and why, a switch of
/// the shared memory.
fn note_key(bot: &str, session: &str) -> String {
    format!("memory.notes.{bot}.{session}")
}

/// A bot's change to a memory file, made in `session`, was put back (it broke a rule, and no tool call was there to
/// refuse it): that session hears why on its next message, so it can do it right. A routine run's session, never
/// resumed once the run ends, hears nothing; another session didn't make the change, so it isn't told.
pub fn put_back(store: &Store, bot: &str, session: &str, file: &str, why: &str) {
    add_note(store, bot, session, format!("Your change to {file} was put back: {why}"));
}

/// A bot's change to a memory file, made in `session` with its own file tools, was saved but past what memory should
/// keep to (a size, a note's description): that session hears it on its next message, as `edit_memory` would have
/// answered.
pub fn saved_with_warnings(store: &Store, bot: &str, session: &str, file: &str, warnings: &[Warning]) {
    if warnings.is_empty() {
        return;
    }
    add_note(store, bot, session, format!("Your change to {file}: {}", Warning::said(warnings)));
}

/// The switches a session was told of since it opened.
fn switched_key(bot: &str, session: &str) -> String {
    format!("memory.switched.{bot}.{session}")
}

fn add_note(store: &Store, bot: &str, session: &str, note: String) {
    edit_notes(store, bot, session, |waiting, _| waiting.push(note));
}

/// Changes a session's waiting notes and its switch ledger in one transaction: `updateBot` saving a switch, a
/// compaction rebuilding the notes and a message taking them run apart, and none may lose another's change.
fn edit_notes(store: &Store, bot: &str, session: &str, edit: impl FnOnce(&mut Vec<String>, &mut Vec<String>)) {
    let keys = [note_key(bot, session), switched_key(bot, session)];
    let saved = store.with_immediate(|tx| {
        let read = |key: &str| -> anyhow::Result<Vec<String>> {
            let value: Option<String> =
                tx.query_row("SELECT v FROM kv WHERE k = ?1", [key], |r| r.get(0)).optional()?;
            Ok(value.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default())
        };
        let (mut waiting, mut switched) = (read(&keys[0])?, read(&keys[1])?);
        edit(&mut waiting, &mut switched);
        for (key, list) in keys.iter().zip([waiting, switched]) {
            if list.is_empty() {
                tx.execute("DELETE FROM kv WHERE k = ?1", [key])?;
            } else {
                let value = serde_json::to_string(&list).expect("notes are plain strings");
                tx.execute("INSERT INTO kv(k, v) VALUES(?1, ?2) ON CONFLICT(k) DO UPDATE SET v = ?2", [key, &value])?;
            }
        }
        Ok(())
    });
    if let Err(error) = saved {
        tracing::warn!(bot, error = format!("{error:#}"), "couldn't keep a memory note for the bot");
    }
}

/// The most files a notice names; more are counted.
const NAMED_MAX: usize = 5;

/// What a memory notice came to (`memory_notice`).
#[derive(serde::Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Notice {
    /// Files changed since the session last heard: it was told which.
    Sent,
    /// The revision moved but no file the session sees changed (another bot's own layer, a write that recorded no
    /// version): no file was named (a note, such as a switch of the shared memory, may still have gone).
    Unchanged,
    /// A session taken up again kept the newer revision it had heard over its older instructions' (`reopened`),
    /// where it used to hear those changes again each time.
    Held,
}

/// What a session's next message carries of memory (`change_notice`).
#[derive(Debug, PartialEq, Eq)]
pub struct Due {
    /// The `<warm_patch>` blocks, when there is something to say: `memory` (files changed, a change put back) and
    /// `memory_switch` (a switch turned), each when it has a line.
    pub text: Option<String>,
    /// The kinds of those blocks, in order.
    pub patches: Vec<PatchKind>,
    /// The revision to acknowledge once the message reached the agent.
    pub revision: String,
    /// When the revision moved: whether memory had news for the session.
    pub notice: Option<Notice>,
}

/// Before the session's next message: its changes that were put back, and, when memory changed since the session
/// last heard, one line naming the files that changed. Never their content: the bot reads the files when it
/// matters. After a compaction it names them again (`compacted`).
pub fn change_notice(store: &Store, cfg: &BotConfig, session: &str) -> Option<Due> {
    let revision = current_revision(store, &cfg.id);
    let heard = store.kv_get(&announced_key(&cfg.id, session)).unwrap_or_default();
    let moved = !revision.is_empty() && heard != revision;
    let mut parts = Vec::new();
    edit_notes(store, &cfg.id, session, |waiting, _| parts = std::mem::take(waiting));
    if !moved && parts.is_empty() {
        return None;
    }
    // With Codync's memory off the bot has none of its files to read: only the notes put back go out.
    let changed = if moved && on(cfg) { changed_since(store, cfg, &heard) } else { Vec::new() };
    let notice = moved.then_some(if changed.is_empty() { Notice::Unchanged } else { Notice::Sent });
    if !changed.is_empty() {
        parts.push(hint(&changed));
    }
    let (switches, notes): (Vec<String>, Vec<String>) = parts.into_iter().partition(|part| is_switch(part));
    let blocks: Vec<(PatchKind, Vec<String>)> = [(PatchKind::Memory, notes), (PatchKind::MemorySwitch, switches)]
        .into_iter()
        .filter(|(_, l)| !l.is_empty())
        .collect();
    // The notes carry error text and the hint file names: outside words.
    let rendered: Vec<String> = blocks
        .iter()
        .map(|(kind, lines)| lines.iter().fold(kind.element(), |el, line| el.data(line)).to_string())
        .collect();
    let text = (!rendered.is_empty()).then(|| rendered.join("\n\n"));
    let patches = blocks.into_iter().map(|(kind, _)| kind).collect();
    Some(Due { text, patches, revision, notice })
}

/// The files of the layers `cfg` sees that changed after revision `heard`, as the notice names them:
/// `shared MEMORY.md`, `your travel.md`. A session that heard no revision opened before the bot's first change.
fn changed_since(store: &Store, cfg: &BotConfig, heard: &str) -> Vec<String> {
    let after = if heard.is_empty() {
        rev_number(&store.kv_get(&base_key(&cfg.id)).unwrap_or_default())
    } else {
        rev_number(heard)
    };
    // With nothing to go by, a file gone before it was ever told of is no news.
    let news = |f: &codync_mem::files::File| f.rev > after && !(after == 0 && f.deleted);
    let mut names = Vec::new();
    for layer in files::layers(cfg) {
        let whose = if layer.is_some() { "your" } else { "shared" };
        match store.memory_read(|c| codync_mem::files::layer(c, layer.as_deref())) {
            Ok(files) => names.extend(files.iter().filter(|f| news(f)).map(|f| {
                let gone = if f.deleted { " (deleted)" } else { "" };
                format!("{whose} {}{gone}", f.name)
            })),
            Err(error) => tracing::warn!(bot = %cfg.id, error = format!("{error:#}"), "couldn't list memory changes"),
        }
    }
    names
}

/// The one line a memory change is told as.
fn hint(changed: &[String]) -> String {
    let named = changed[..changed.len().min(NAMED_MAX)].join(", ");
    let more = match changed.len().saturating_sub(NAMED_MAX) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    format!("Memory updated: {named}{more}. Read the file if it matters now.")
}

/// The session heard memory up to `revision`, from a notice.
pub fn mark_announced(store: &Store, bot: &str, session: &str, revision: &str) -> anyhow::Result<()> {
    store.kv_set(&announced_key(bot, session), revision)
}

/// The session's opening now holds memory at `revision` (a new session, or instructions it got again).
pub fn opened(store: &Store, bot: &str, session: &str, revision: &str) -> anyhow::Result<()> {
    store.kv_set(&opening_key(bot, session), revision)?;
    mark_announced(store, bot, session, revision)
}

/// `session` began as a fork of `source`: it holds the memory `source`'s opening holds, and every notice `source`
/// heard since.
pub fn forked(store: &Store, bot: &str, source: &str, session: &str) -> anyhow::Result<()> {
    for key in [opening_key, announced_key] {
        if let Some(revision) = store.kv_get(&key(bot, source)) {
            store.kv_set(&key(bot, session), &revision)?;
        }
    }
    Ok(())
}

/// Whether a switch of memory waits for `session`'s next message: a warm patch other than memory's own, which the
/// rebase folds in. Read only: the notes stay for the message.
pub fn switch_waits(store: &Store, bot: &str, session: &str) -> bool {
    let notes: Vec<String> =
        store.kv_get(&note_key(bot, session)).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    notes.iter().any(|note| is_switch(note))
}

/// The session was rebased: its new opening holds memory at `revision` and every switch, so nothing waits for it.
pub fn rebased(store: &Store, bot: &str, session: &str, revision: &str) -> anyhow::Result<()> {
    edit_notes(store, bot, session, |waiting, switched| {
        waiting.clear();
        switched.clear();
    });
    opened(store, bot, session, revision)
}

/// A session the agent took up again (after it was stopped while idle) holds memory at `revision` in its
/// instructions, and still holds every notice it heard since in its conversation: what it heard never goes back.
/// Only a compaction can drop those notices (`compacted`). Returns whether it kept a newer revision than `revision`.
pub fn reopened(store: &Store, bot: &str, session: &str, revision: &str) -> anyhow::Result<bool> {
    store.kv_set(&opening_key(bot, session), revision)?;
    let heard = store.kv_get(&announced_key(bot, session)).unwrap_or_default();
    if heard.is_empty() || rev_number(revision) >= rev_number(&heard) {
        mark_announced(store, bot, session, revision)?;
        return Ok(false);
    }
    Ok(true)
}

/// A revision as a number: none (or an unreadable one) is 0, before any change.
fn rev_number(revision: &str) -> i64 {
    revision.parse().unwrap_or(0)
}

/// The agent summarized its context, so the notices it got since its opening may be gone: it is left knowing what
/// its opening holds, and hears anything newer again, the switches too.
pub fn compacted(store: &Store, bot: &str, session: &str) -> anyhow::Result<()> {
    // The ledger holds each switch's latest state, so it replaces the switch notes still waiting, in its order.
    edit_notes(store, bot, session, |waiting, switched| {
        waiting.retain(|n| !is_switch(n));
        waiting.extend(switched.iter().cloned());
    });
    match store.kv_get(&opening_key(bot, session)) {
        Some(opening) => mark_announced(store, bot, session, &opening),
        None => Ok(()),
    }
}

/// A bot wrote memory itself in `session`, which therefore knows the change: when it had heard everything up to
/// `before`, it has heard this too.
pub fn heard_own_write(store: &Store, bot: &str, session: &str, before: &str) -> anyhow::Result<()> {
    if store.kv_get(&announced_key(bot, session)).unwrap_or_default() == before {
        mark_announced(store, bot, session, &current_revision(store, bot))
    } else {
        Ok(())
    }
}

/// The memory revision a bot's layers are at; an opening rendered now holds it.
pub fn current_revision(store: &Store, bot: &str) -> String {
    store.kv_get(&revision_key(bot)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store::open(&std::env::temp_dir().join(format!("codync-memory-{}.db", uuid::Uuid::new_v4()))).unwrap()
    }

    fn bot(id: &str) -> BotConfig {
        serde_json::from_value(serde_json::json!({"id": id, "name": "Fixer", "backend": "claude", "cwd": "/nowhere"}))
            .unwrap()
    }

    /// A file of `layer` recorded as a scan records it, and the revision moved as `changed` moves it.
    fn write(store: &Store, cfg: &BotConfig, layer: Option<&str>, name: &str, content: &str) {
        record_only(store, layer, name, content);
        moved(store, cfg);
    }

    /// A file of `layer` recorded, with no bot told.
    fn record_only(store: &Store, layer: Option<&str>, name: &str, content: &str) {
        use codync_mem::files::{Author, Cause, Change, record};
        let change = Change {
            bot: layer,
            name,
            content: Some(content),
            author: Author::User,
            author_bot: None,
            cause: Cause::Edit,
            message: None,
            mtime: 0,
            size: content.len() as u64,
        };
        store.memory_write(|c, now, rev| record(c, &change, now, rev)).unwrap();
    }

    /// The revision moves with nothing the bot sees changed (another bot's own memory, say).
    fn moved(store: &Store, cfg: &BotConfig) {
        flag(store, &cfg.id, store.memory_rev()).unwrap();
    }

    fn deliver(store: &Store, cfg: &BotConfig, session: &str) -> Option<Due> {
        let due = change_notice(store, cfg, session)?;
        mark_announced(store, &cfg.id, session, &due.revision).unwrap();
        Some(due)
    }

    #[test]
    fn a_bot_uses_the_shared_memory_wherever_it_works_unless_turned_off() {
        let cfg = |shared: serde_json::Value| -> BotConfig {
            serde_json::from_value(serde_json::json!({
                "id": "5f0c7a52-0000-4000-8000-000000000004", "name": "Fixer", "backend": "claude",
                "cwd": "/projects/api", "sharedMemory": shared,
            }))
            .unwrap()
        };
        assert!(shared(&cfg(serde_json::Value::Null)), "unset is on, even in a project folder");
        assert!(!shared(&cfg(serde_json::json!(false))));
    }

    #[test]
    fn a_session_hears_each_change_once_as_one_line_and_again_after_a_compaction() {
        let store = store();
        let cfg = bot("5f0c7a52-0000-4000-8000-000000000002");
        opened(&store, &cfg.id, "s1", "").unwrap();
        assert!(change_notice(&store, &cfg, "s1").is_none());

        write(&store, &cfg, Some(&cfg.id), "MEMORY.md", "- Plays the piano\n");
        let due = deliver(&store, &cfg, "s1").expect("a change");
        let text = due.text.expect("news");
        assert_eq!(due.notice, Some(Notice::Sent));
        assert_eq!(
            text,
            PatchKind::Memory
                .element()
                .ours("Memory updated: your MEMORY.md. Read the file if it matters now.")
                .to_string()
        );
        assert_eq!(due.patches, [PatchKind::Memory]);
        assert!(!text.contains("piano"), "a hint, not the content");
        assert!(change_notice(&store, &cfg, "s1").is_none(), "told once");
        compacted(&store, &cfg.id, "s1").unwrap();
        assert!(change_notice(&store, &cfg, "s1").is_some_and(|d| d.text.is_some()), "the summary may have dropped it");

        // What the session wrote itself, with nothing else new, needs no notice; unless it missed something before.
        let at = current_revision(&store, &cfg.id);
        opened(&store, &cfg.id, "s1", &at).unwrap();
        write(&store, &cfg, Some(&cfg.id), "travel.md", "Tokyo in May\n");
        heard_own_write(&store, &cfg.id, "s1", &at).unwrap();
        assert!(change_notice(&store, &cfg, "s1").is_none());
    }

    #[test]
    fn a_revision_that_moved_with_no_file_changed_says_nothing() {
        let store = store();
        let cfg = bot("5f0c7a52-0000-4000-8000-000000000004");
        write(&store, &cfg, Some(&cfg.id), "MEMORY.md", "- Likes tea\n");
        opened(&store, &cfg.id, "s1", &current_revision(&store, &cfg.id)).unwrap();
        // Another bot's own memory changed: the revision every bot keeps moved, nothing this one sees did.
        write(&store, &cfg, Some("someone-else"), "MEMORY.md", "- Other\n");
        let due = deliver(&store, &cfg, "s1").expect("the revision moved");
        assert_eq!((due.text, due.notice), (None, Some(Notice::Unchanged)));
        assert!(change_notice(&store, &cfg, "s1").is_none(), "and it is acknowledged");
        // A write that recorded no version (a file's new times, a dream that found nothing) moves it too.
        store.memory_write(|_, _, _| Ok(())).unwrap();
        moved(&store, &cfg);
        assert!(deliver(&store, &cfg, "s1").is_some_and(|d| d.text.is_none()));
    }

    #[test]
    fn a_session_taken_up_again_doesnt_hear_what_it_already_heard() {
        // The audited bug: a Claude session whose prompt was frozen before memory had a revision got the whole
        // memory again each time its agent was stopped while idle and took it up again.
        let store = store();
        let cfg = bot("5f0c7a52-0000-4000-8000-000000000005");
        opened(&store, &cfg.id, "s1", "").unwrap();
        write(&store, &cfg, Some(&cfg.id), "MEMORY.md", "- Likes tea\n");
        assert!(deliver(&store, &cfg, "s1").is_some_and(|d| d.text.is_some()));
        for _ in 0..3 {
            assert!(reopened(&store, &cfg.id, "s1", "").unwrap(), "it keeps what it heard");
            assert!(change_notice(&store, &cfg, "s1").is_none(), "its conversation still holds the notice");
        }
        // A compaction may have dropped it: then it is told again.
        compacted(&store, &cfg.id, "s1").unwrap();
        assert!(change_notice(&store, &cfg, "s1").is_some());
        // A prompt rendered anew holds memory as it is now.
        reopened(&store, &cfg.id, "s1", &current_revision(&store, &cfg.id)).unwrap();
        assert!(change_notice(&store, &cfg, "s1").is_none());
    }

    #[test]
    fn a_session_opened_before_the_bots_first_change_hears_only_that_change() {
        let store = store();
        let mut cfg = bot("5f0c7a52-0000-4000-8000-000000000006");
        cfg.shared_memory = Some(true);
        for n in 0..6 {
            record_only(&store, None, &format!("n{n}.md"), "- Older\n");
        }
        opened(&store, &cfg.id, "s1", &current_revision(&store, &cfg.id)).unwrap();
        // Its own write in that session: nothing to tell it.
        let before = current_revision(&store, &cfg.id);
        write(&store, &cfg, None, "travel.md", "Tokyo in May\n");
        heard_own_write(&store, &cfg.id, "s1", &before).unwrap();
        assert!(change_notice(&store, &cfg, "s1").is_none());
        // Another session, open since before that first change, is told that file alone.
        opened(&store, &cfg.id, "s2", &before).unwrap();
        let text = deliver(&store, &cfg, "s2").and_then(|d| d.text).expect("news");
        assert!(text.contains("Memory updated: shared travel.md."), "{text}");
    }

    #[test]
    fn a_switch_of_the_shared_memory_is_told_to_each_session_once() {
        let hub = crate::chat::calls::context::tests::hub();
        let mut cfg = bot("5f0c7a52-0000-4000-8000-000000000007");
        for session in ["s1", "s2"] {
            opened(&hub.store, &cfg.id, session, "").unwrap();
        }
        cfg.shared_memory = Some(true);
        shared_switched(&hub, &cfg);
        for session in ["s1", "s2"] {
            let due = deliver(&hub.store, &cfg, session).expect("news");
            let text = due.text.expect("a line");
            assert!(text.contains(SHARED_ON), "{text}");
            let switch = PatchKind::MemorySwitch.element().data(SHARED_ON).to_string();
            assert!(text.starts_with(&switch), "a warm patch of its own: {text}");
            assert!(due.patches.contains(&PatchKind::MemorySwitch), "{:?}", due.patches);
            assert!(change_notice(&hub.store, &cfg, session).is_none(), "told once");
        }
        // A compaction may drop it, and the instructions still say otherwise.
        compacted(&hub.store, &cfg.id, "s1").unwrap();
        let text = deliver(&hub.store, &cfg, "s1").and_then(|d| d.text).expect("told again");
        assert!(text.contains(SHARED_ON), "{text}");
        assert!(change_notice(&hub.store, &cfg, "s2").is_none(), "only the compacted session");
    }

    #[test]
    fn a_compaction_tells_only_the_latest_state_of_a_switch() {
        let hub = crate::chat::calls::context::tests::hub();
        let mut cfg = bot("5f0c7a52-0000-4000-8000-000000000008");
        opened(&hub.store, &cfg.id, "s1", "").unwrap();
        cfg.shared_memory = Some(true);
        shared_switched(&hub, &cfg);
        deliver(&hub.store, &cfg, "s1").expect("on told");
        // Turned off, and the agent compacts before that is told.
        cfg.shared_memory = Some(false);
        shared_switched(&hub, &cfg);
        compacted(&hub.store, &cfg.id, "s1").unwrap();
        let text = deliver(&hub.store, &cfg, "s1").and_then(|d| d.text).expect("news");
        assert!(text.contains(SHARED_OFF) && !text.contains(SHARED_ON), "{text}");
    }

    #[test]
    fn many_changes_are_counted_past_a_few_names() {
        let changed: Vec<String> = (0..7).map(|n| format!("shared n{n}.md")).collect();
        assert_eq!(
            hint(&changed),
            "Memory updated: shared n0.md, shared n1.md, shared n2.md, shared n3.md, shared n4.md and 2 more. Read the file if it matters now."
        );
    }

    #[test]
    fn a_put_back_is_told_to_the_session_that_made_the_change() {
        let store = store();
        let cfg = bot("5f0c7a52-0000-4000-8000-000000000003");
        put_back(&store, &cfg.id, "routine", "MEMORY.md", "only the user may take a line out");
        assert!(change_notice(&store, &cfg, "chat").is_none(), "another session didn't make it");
        let due = change_notice(&store, &cfg, "routine").expect("the routine's session hears it");
        assert_eq!(due.notice, None, "memory itself didn't change");
        let notice = due.text.expect("the reason");
        assert!(notice.contains("Your change to MEMORY.md was put back"), "{notice}");
        assert!(change_notice(&store, &cfg, "routine").is_none(), "told once");
    }
}
