//! What a thread is called, by whoever reads of it: the thread a message is from ([`Signed`], its `data.fromThread`),
//! since no client lists a thread among the bots, and a thread's title as another thread of its bot may see it
//! ([`seen_title`]).

use super::external::StartedBy;
use super::level as msg_level;
use super::tasks::Task;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::{BotConfig, Store};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The field of a message's `data` that says which thread sent it: `{taskId, title, titleHidden?, app?}`.
pub const FROM: &str = "fromThread";

/// The thread a message is from, as the message keeps it ([`FROM`]).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Signed {
    pub task_id: String,
    pub title: String,
    /// The bot whose thread it is.
    pub bot_id: String,
    /// The outside app that started it ([`app`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<Value>,
}

impl Signed {
    /// Who asks, as the bot asked reads it. `name`: the thread's bot, or the app.
    pub fn who(thread: Option<&Self>, name: &str) -> String {
        match thread {
            None => format!("Another Codync bot, {name},"),
            Some(Self { title, app: None, .. }) => format!("Another Codync bot, {name}, in its thread \"{title}\","),
            Some(Self { title, .. }) => {
                format!("{name}, an outside app the user connected, in a thread it started, \"{title}\",")
            }
        }
    }
}

/// Names the thread `author` on the message `data` it wrote in a conversation: no client lists a thread among the bots.
/// Its report comes once its task ended, and is named the same. Nothing for a bot.
pub fn sign(hub: &Hub, author: &str, data: &mut Value) {
    let Some(cfg) = author_thread(&hub.store, author) else { return };
    match signed(&hub.store, &cfg) {
        Some(thread) => data[FROM] = json!(thread),
        None => analytics::capture(hub, Event::ThreadMessageUnnamed, serde_json::Map::new()),
    }
}

/// [`sign`] for a message saved without its thread's name, as the clients read it: `data` of one by `author`.
pub fn sign_saved(store: &Store, author: &str, data: &mut Value) {
    let thread = author_thread(store, author).and_then(|cfg| signed(store, &cfg));
    if let Some(thread) = thread {
        data[FROM] = json!(thread);
    }
}

/// The thread `author` is, parked with its archived tasks or not. None for a bot, and for a thread that was removed.
pub(crate) fn author_thread(store: &Store, author: &str) -> Option<BotConfig> {
    let row = store.bot(author).ok().flatten();
    let cfg = match row {
        Some(row) => (!row.deleted).then_some(row.config),
        None => store.parked_thread(author).ok().flatten(),
    }?;
    (cfg.is_thread() && !cfg.is_group_chat()).then_some(cfg)
}

/// The thread `cfg` as a message names it whatever became of its task: working, ended or archived.
pub fn signed(store: &Store, cfg: &BotConfig) -> Option<Signed> {
    let task = super::task_of(store, cfg).or_else(|| super::shown_task(store, cfg))?;
    Some(Signed {
        app: task.started_by.as_ref().map(app),
        task_id: task.id,
        title: task.title,
        bot_id: cfg.owner().to_owned(),
    })
}

/// How a message names the outside app that started the thread it is from.
pub(super) fn app(by: &StartedBy) -> Value {
    json!({"label": by.label, "client": by.client, "from": by.from})
}

/// Whether `viewer` (a thread's task) may see `other`'s title in `work_status` or an overlap notice:
/// this computer's threads see every title; an app's thread sees its own app's titles and, with `allThreads`,
/// this computer's threads' titles, never another app's title.
pub(super) fn sees_title(store: &Store, viewer: &Task, other: &Task) -> bool {
    let Some(by) = viewer.started_by.as_ref() else { return true };
    if msg_level::same_domain(store, Some(by), other.started_by.as_ref()) {
        return true;
    }
    other.started_by.is_none() && msg_level::has_all_threads(store, by)
}

/// How thread `viewer` may name its sibling thread `other` ([`visible_title`]); none unless both are threads of one
/// bot's box, including tasks that have ended.
pub fn seen_title(store: &Store, viewer: &BotConfig, other: &BotConfig) -> Option<String> {
    seen(store, viewer, other).map(|(title, _)| title)
}

/// [`seen_title`], and whether it stands in for a title `viewer` may not see. A thread whose task can't be read counts
/// as hidden.
// interface-text-ok: a thread's name
fn seen(store: &Store, viewer: &BotConfig, other: &BotConfig) -> Option<(String, bool)> {
    let (true, true) = (viewer.in_box(), other.in_box()) else { return None };
    let (Some(mine), Some(theirs)) = (super::shown_task(store, viewer), super::shown_task(store, other)) else {
        return Some(("Thread".into(), true));
    };
    Some((visible_title(store, &mine, &theirs), !sees_title(store, &mine, &theirs)))
}

/// `from`, the thread `author` a message of `conversation` names ([`FROM`]), as the clients may show it: where the
/// thread it talks with may not see its title, the stand-in marked `titleHidden`, as the conversation's names have it.
pub fn hide_title(store: &Store, conversation: &BotConfig, author: &str, from: &mut Value) {
    let other = conversation.members.iter().find(|m| *m != author);
    // A bot sees its own threads' titles: nothing to look up for work it handed out.
    let Some(other) = other.filter(|m| from["botId"] != m.as_str()) else { return };
    let thread = |id: &str| author_thread(store, id);
    if let (Some(viewer), Some(cfg)) = (thread(other), thread(author))
        && let Some((title, true)) = seen(store, &viewer, &cfg)
    {
        from["title"] = title.into();
        from["titleHidden"] = true.into();
    }
}

/// How `target` is named to `viewer`: its title when `viewer` may see it (`sees_title`), else its app's name or id.
// interface-text-ok: a thread's name
pub(super) fn visible_title(store: &Store, viewer: &Task, target: &Task) -> String {
    if sees_title(store, viewer, target) {
        target.title.clone()
    } else if let Some(by) = &target.started_by {
        format!("{} thread {}", by.label, target.id)
    } else {
        format!("thread {}", target.id)
    }
}
