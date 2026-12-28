//! A thread page's rows: its own transcript, what it put in its bot's chat where that came, and its conversations.

use std::borrow::Cow;

use super::chat_items::{Talks, fold_talks};
use super::{App, Bot, Entry, Kind, nested, waiting_card};

/// One row of a thread's page.
#[derive(Debug)]
pub enum ThreadItem<'a> {
    /// What it put in its bot's chat (`is_shared`), which that chat draws too.
    Shared(&'a Entry, &'a Bot),
    /// Answered requests of its own with nothing between them, in its bot's chat. Never empty, oldest first.
    Requests(Vec<&'a Entry>, &'a Bot),
    /// A capsule, as a chat has it.
    Conversation(&'a Entry),
    Talks(Talks<'a>),
    /// An entry of its own, so many calls deep.
    Own(&'a Entry, usize),
}

impl<'a> ThreadItem<'a> {
    /// What `tab` picks the row by: none for a step of the thread's own.
    pub fn pick(&self) -> Option<Cow<'a, str>> {
        match self {
            Self::Shared(e, _) | Self::Conversation(e) => Some(Cow::Borrowed(&e.id)),
            Self::Requests(run, _) => run.first().map(|e| Cow::Borrowed(e.id.as_str())),
            Self::Talks(talks) => Some(Cow::Owned(talks.id())),
            Self::Own(..) => None,
        }
    }

    fn talk(&self) -> Option<&'a Entry> {
        if let Self::Conversation(e) = self { Some(e) } else { None }
    }

    /// Whether `pick` picks the row.
    pub fn is_picked(&self, pick: Option<&str>) -> bool {
        pick.is_some() && self.pick().as_deref() == pick
    }
}

impl App {
    /// The page of `bot`'s thread `thread`, oldest first. What draws nothing there is left out: the user's messages
    /// that wait for their turn (over the composer), and kinds this app doesn't know.
    pub fn thread_items(&self, bot: &str, thread: &str) -> Vec<ThreadItem<'_>> {
        let own: Vec<&Entry> =
            self.thread_entries.of(thread).filter(|e| (!e.queued() || e.told()) && e.kind != Kind::Other).collect();
        // Drawn with the bot whose chat they are in; a bot just removed leaves none.
        let chat = self.bots.get(bot);
        let shared = if chat.is_some() { self.shared(bot, thread) } else { vec![] };
        // The card the thread waits on is last (`waiting_card`): the agent may go on after `request_decision`, and the
        // card the user answers belongs at the bottom.
        let card = chat
            .and_then(|b| b.work.iter().find(|t| t.thread.as_deref() == Some(thread)))
            .and_then(|t| t.card.as_ref())
            .map(|c| c.id.as_str());
        let waiting = waiting_card(&own, &shared, card);
        let mut entries: Vec<(&Entry, Option<&Bot>)> =
            own.into_iter().map(|e| (e, None)).chain(shared.into_iter().map(|e| (e, chat))).collect();
        // Stable: at the same moment the thread's own entry comes first.
        entries.sort_by_key(|(e, _)| (waiting.is_some_and(|w| std::ptr::eq(w, *e)), e.created_at));
        let mut items = vec![];
        for ((e, chat), depth) in nested(&entries, |(e, _)| e) {
            match (chat, items.last_mut()) {
                (Some(_), Some(ThreadItem::Requests(run, _))) if e.settled_request() => run.push(e),
                (Some(b), _) if e.settled_request() => items.push(ThreadItem::Requests(vec![e], b)),
                (Some(b), _) => items.push(ThreadItem::Shared(e, b)),
                (None, _) if e.capsule() => items.push(ThreadItem::Conversation(e)),
                (None, _) => items.push(ThreadItem::Own(e, depth)),
            }
        }
        fold_talks(items, &self.opened, ThreadItem::talk, ThreadItem::Talks)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Msg, test_app};
    use super::*;
    use serde_json::{Value, json};

    /// An app whose bot Ada has a thread, `t`, with `entries`: each its kind and data.
    fn app(entries: &[(&str, Value)]) -> App {
        let mut app = test_app();
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "Ada"}})));
        for (seq, (kind, data)) in (1..).zip(entries) {
            let entry = json!({"id": format!("e{seq}"), "botId": "t", "seq": seq, "rev": seq, "kind": kind, "turn": 1,
                "createdAt": seq, "data": data});
            app.on_msg(Msg::Event(json!({"type": "threadEntry", "rev": seq, "thread": "t", "entry": entry})));
        }
        app
    }

    /// The rows of `app`'s thread.
    fn rows(app: &App) -> Vec<String> {
        let row = |item: &ThreadItem<'_>| match item {
            ThreadItem::Shared(e, _) => format!("chat {}", e.id),
            ThreadItem::Requests(run, _) => format!("{} requests", run.len()),
            ThreadItem::Conversation(e) => format!("talk {}", e.id),
            ThreadItem::Talks(talks) => format!("{} more", talks.count),
            ThreadItem::Own(e, _) => e.id.clone(),
        };
        app.thread_items("a", "t").iter().map(row).collect()
    }

    #[tokio::test]
    async fn a_threads_talks_are_capsules_and_those_that_brought_nothing_fold() {
        let link =
            |state: &str, brought: bool| json!({"id": "x", "name": "Refactor", "state": state, "brought": brought});
        let mut app = app(&[
            ("user", json!({"text": "Fix login", "from": "host"})),
            ("notice", json!({"text": "", "conversation": link("answered", false)})),
            // Waits over the composer, and what this app doesn't know draws nothing: neither comes between the two.
            ("user", json!({"text": "and the tests", "status": "queued"})),
            ("somethingNew", json!({})),
            ("notice", json!({"text": "", "conversation": link("passed", false)})),
            ("tool", json!({"title": "cargo test"})),
            // What a round brought while the thread worked is told as words of the host's.
            ("user", json!({"text": "Refactor: done", "from": "host", "conversation": link("answered", true)})),
            // The entry a capsule moved on from.
            ("notice", json!({"text": "", "removed": true, "conversation": link("waiting", false)})),
            ("notice", json!({"text": "", "conversation": link("waiting", false)})),
        ]);
        assert_eq!(rows(&app), ["e1", "2 more", "e6", "talk e7", "talk e9"]);
        assert_eq!(app.pickable("a", "t"), ["talks/e2", "e7", "e9"], "no step");
        app.opened.insert("talks/e2".into());
        assert_eq!(app.pickable("a", "t"), ["talks/e2", "e2", "e5", "e7", "e9"]);
    }
}
