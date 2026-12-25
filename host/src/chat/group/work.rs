//! Work a member starts from a group chat: `add_task` in its chat there puts a task in the member's own box
//! (`chat::work`), tagged with the group (`Task::chat`). The group gets a line from the member that it started; its
//! report comes back to the member's chat there, where the member tells the room how it went (`rounds::report`).
//! Only when that turn says nothing does the group get a line with how it ended ([`ended`]). Neither line starts a
//! room turn.

use crate::analytics::errors::host_error;
use crate::chat::team::{conclusion, conversation};
use crate::chat::work::{FromGroup, Report, level};
use crate::hub::Hub;
use crate::store::{EntryKind, Lane};
use codync_network::Access;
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

/// Member `bot`'s task from `group` ended (`line`) and the member said nothing of it there (its report's turn passed or
/// failed, the report went to its own chat, or there was none): the group's line with how, unless the group or the
/// member's place in it is gone. `came`: what its report says, and what that is held to, as the line then is.
pub fn ended(
    hub: &Hub,
    bot: &str,
    group: &FromGroup,
    task: &str,
    title: &str,
    line: Line,
    came: Option<(&str, Access)>,
) {
    if !super::chats::member_of(hub, &group.id, bot) {
        return;
    }
    let came = came.and_then(|(words, level)| Some((summary(words)?, level)));
    post(hub, bot, group, task, title, line, came);
}

/// `reports` that no turn of `bot`'s on page `group` tells of go to its own chat, each as a conclusion of its own, and the
/// page shows how each task ended.
pub fn hand_home(hub: &Hub, bot: &str, group: &str, reports: &[Report]) {
    for report in reports {
        ended_line(hub, bot, group, report);
        conclusion::report_home(hub, bot, Some(group), report);
    }
}

/// `bot` said nothing in `group` of what `reports` tell: the group's line with how each task ended.
pub fn passed(hub: &Hub, bot: &str, group: &str, reports: &[Report]) {
    if conversation::get(&hub.store, group).is_none_or(|page| !conversation::is_group(&page)) {
        return;
    }
    for report in reports {
        ended_line(hub, bot, group, report);
    }
}

/// The line on page `group` with how `report`'s task ended, from `bot`. One that stayed done has its line.
fn ended_line(hub: &Hub, bot: &str, group: &str, report: &Report) {
    let Some(from) = super::chats::live(hub, group, bot).filter(|_| !report.stayed_done) else { return };
    let (line, words) = match &report.outcome {
        Ok(text) => (Line::Done, text),
        Err(why) => (Line::Failed, why),
    };
    ended(hub, bot, &from, &report.task, &report.title, line, Some((words, report.access())));
}

/// A line about a task, which goes by `title` now (`data`: its entry's). Whether that changed it.
pub fn renamed(data: &mut serde_json::Value, title: &str) -> bool {
    let of = &mut data["groupTask"];
    let Ok(line) = serde_json::from_value::<Line>(of["status"].clone()) else { return false };
    if of["title"] == title {
        return false;
    }
    of["title"] = title.into();
    let summary = of["summary"].as_str().map(|summary| format!("\n\n{summary}")).unwrap_or_default();
    data["text"] = format!("{}{summary}", line.text(title)).into();
    true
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
/// starts no room turn. `came`: the short form of its report that it carries, and what holds that.
fn post(hub: &Hub, bot: &str, group: &FromGroup, task: &str, title: &str, line: Line, came: Option<(String, Access)>) {
    let marker = json!({"bot": bot, "task": task, "title": title, "status": line});
    let mut data = json!({"text": line.text(title), "final": true, "author": bot, "groupTask": marker});
    if let Some((summary, held)) = came {
        data["text"] = format!("{}\n\n{summary}", line.text(title)).into();
        data["groupTask"]["summary"] = summary.into();
        if held.is_ceiling() {
            level::stamp(&mut data, held);
        }
    }
    let lane = Lane::main(&group.id);
    if hub.add_entry(&lane, EntryKind::Agent, hub.store.max_turn(&group.id), &data).is_none() {
        host_error!(hub, "couldn't post a group task's line", group = group.id, bot, line = format!("{line:?}"));
        return;
    }
    hub.emit_bot(&group.id);
}
