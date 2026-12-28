//! Work a member starts from a group chat: `add_task` in its chat there puts a task in the member's own box
//! (`chat::work`), tagged with the group (`Task::chat`). The group gets a line from the member that it started; its
//! report comes back to the member's chat there, where the member tells the room how it went (`chat::group::speak`).
//! Only when that turn says nothing does the group get a line with how it ended ([`ended`]). Neither line starts a
//! room turn.

use crate::analytics::errors::host_error;
use crate::chat::work::FromGroup;
use crate::hub::Hub;
use crate::store::{EntryKind, Lane};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// How much of a task's result the group's line carries.
const SUMMARY_CHARS: usize = 200;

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

/// Member `bot` started task `task` (its id and `title`) from `group`, or starts it again: the group's line, unless
/// the group or the member's place in it is gone.
pub fn started(hub: &Hub, bot: &str, group: &FromGroup, task: &str, title: &str) {
    if super::chats::member_of(hub, &group.id, bot) {
        post(hub, bot, group, task, title, Line::Started, None);
    }
}

/// Member `bot`'s task from `group` ended (`line`, `result`) and the member said nothing of it there (its report's
/// turn passed or failed, the report went to its own chat, or there was none): the group's line with how, unless the
/// group or the member's place in it is gone.
pub fn ended(hub: &Hub, bot: &str, group: &FromGroup, task: &str, title: &str, line: Line, result: Option<&str>) {
    if !super::chats::member_of(hub, &group.id, bot) {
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
