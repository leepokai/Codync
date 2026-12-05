//! Work a member starts from a group chat: `add_task` in its reply thread puts a task in the member's own box
//! (`chat::work`), tagged with the group (`Task::group`). The group gets a line from the member that it started, and
//! one with how it ended; the member's own chat is told at its next prompt ([`notes`]) and gets the report as for any
//! of its tasks. Neither line starts a room turn.

use crate::LockExt;
use crate::analytics::errors::host_error;
use crate::chat::work::FromGroup;
use crate::hub::Hub;
use crate::store::{BotConfig, EntryKind, Lane, Store};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Mutex;

/// How much of a task's brief its member's own chat is told; the whole brief is on the task.
const NOTE_BRIEF: usize = 2000;
/// How much of a task's result the group's line carries.
const SUMMARY_CHARS: usize = 200;
/// Held while a member's notes are read and written, so a note added meanwhile is never lost.
static NOTES: Mutex<()> = Mutex::new(());

/// What a group's line about a member's task says (`data.groupTask.status`).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum Line {
    Started,
    Done,
    Failed,
    Stopped,
}

impl Line {
    /// Its words in English, with `{title}` for the task's title: the key the clients translate.
    pub const fn template(self) -> &'static str {
        match self {
            Self::Started => "Started: {title}",
            Self::Done => "Finished: {title}",
            Self::Failed => "Couldn't finish: {title}",
            Self::Stopped => "Stopped: {title}",
        }
    }

    /// The English line older clients show as the message's text; newer ones word it from `status` and `title`.
    fn text(self, title: &str) -> String {
        self.template().replace("{title}", title)
    }
}

/// The group `room` (a group reply thread) answers in `chat`, the lane of its running room turn: the room's own group,
/// still there with its member in it.
pub fn of_room(hub: &Hub, room: &BotConfig, chat: &str) -> Option<FromGroup> {
    if super::thread::id(chat, room.owner()) != room.id {
        return None;
    }
    let group = hub.store.bot(chat).ok().flatten().filter(|row| !row.deleted && row.config.is_group())?.config;
    group.members.iter().any(|m| m == room.owner()).then_some(FromGroup { id: group.id, name: group.name })
}

/// Member `bot` started task `task` (its id, `title` and `brief`) from `group`: the group's line, and the note its
/// own chat reads next.
pub fn started(hub: &Hub, bot: &str, group: &FromGroup, task: &str, title: &str, brief: &str) {
    post(hub, bot, group, task, title, Line::Started, None);
    let brief = codync_agent::acp::truncate(brief, NOTE_BRIEF);
    let note = format!(
        "In the group chat \"{}\" you started a task, now in your event box: \"{title}\". Its brief: {brief}",
        group.name
    );
    let key = notes_key(bot);
    let _held = NOTES.locked();
    let mut notes: Vec<String> = hub.store.kv_get_json(&key).unwrap_or_default();
    notes.push(note);
    if let Err(error) = hub.store.kv_set_json(&key, &notes) {
        host_error!(hub, "couldn't keep a group task's note", bot, error = format!("{error:#}"));
    }
}

/// Member `bot`'s task from `group` ended (`line`, `result`), or starts again (`Line::Started`): the group's line
/// with how, unless the group or the member's place in it is gone.
pub fn finished(hub: &Hub, bot: &str, group: &FromGroup, task: &str, title: &str, line: Line, result: Option<&str>) {
    let here = hub.store.bot(&group.id).ok().flatten().filter(|row| !row.deleted);
    if !here.is_some_and(|row| row.config.members.iter().any(|m| m == bot)) {
        return;
    }
    post(hub, bot, group, task, title, line, result.and_then(summary));
}

/// The first line of a task's result, short enough for the group.
fn summary(result: &str) -> Option<String> {
    let line = result.lines().map(str::trim).find(|l| !l.is_empty())?;
    let chars = line.chars().count();
    Some(if chars > SUMMARY_CHARS {
        format!("{}…", line.chars().take(SUMMARY_CHARS).collect::<String>())
    } else {
        line.to_owned()
    })
}

/// Writes member `bot`'s line about `task` in `group`, as its message there: a room line members read too, which
/// starts no room turn.
fn post(hub: &Hub, bot: &str, group: &FromGroup, task: &str, title: &str, line: Line, summary: Option<String>) {
    let text = match &summary {
        Some(summary) => format!("{}\n\n{summary}", line.text(title)),
        None => line.text(title),
    };
    let mut marker = json!({"bot": bot, "task": task, "title": title, "status": line});
    if let Some(summary) = summary {
        marker["summary"] = summary.into();
    }
    let data = json!({"text": text, "final": true, "author": bot, "groupTask": marker});
    let lane = Lane::main(&group.id);
    if hub.add_entry(&lane, EntryKind::Agent, hub.store.max_turn(&group.id), &data).is_none() {
        host_error!(hub, "couldn't post a group task's line", group = group.id, bot, line = format!("{line:?}"));
        return;
    }
    hub.emit_bot(&group.id);
}

fn notes_key(bot: &str) -> String {
    format!("group.work.notes.{bot}")
}

/// What member `bot`'s own chat hasn't been told yet of the tasks it started from groups: how many notes, and them as
/// one line for its next prompt. They stay until [`told`].
pub fn notes(store: &Store, bot: &str) -> Option<(usize, String)> {
    let notes: Vec<String> = store.kv_get_json(&notes_key(bot))?;
    (!notes.is_empty()).then(|| (notes.len(), format!("[Codync: {}]", notes.join("\n\n"))))
}

/// Member `bot`'s own chat got the first `count` of its [`notes`]: they go, and any added since stay owed.
pub fn told(store: &Store, bot: &str, count: usize) {
    let key = notes_key(bot);
    let _held = NOTES.locked();
    let mut notes: Vec<String> = store.kv_get_json(&key).unwrap_or_default();
    notes.drain(..count.min(notes.len()));
    let kept = if notes.is_empty() { store.kv_delete(&key) } else { store.kv_set_json(&key, &notes) };
    if let Err(error) = kept {
        tracing::warn!(bot, error = format!("{error:#}"), "couldn't clear a group task's note");
    }
}

/// The group line `status` of a task that ended so.
pub fn line_of(status: crate::chat::work::Status) -> Option<Line> {
    use crate::chat::work::Status;
    match status {
        Status::Done => Some(Line::Done),
        Status::Failed => Some(Line::Failed),
        Status::Stopped => Some(Line::Stopped),
        Status::Waiting | Status::Working | Status::NeedsYou => None,
    }
}
