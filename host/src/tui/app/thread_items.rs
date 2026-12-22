//! A thread page's rows: its own transcript, what it put in its bot's chat where that came, and the messages in a row
//! in one conversation as that conversation's capsule.

use std::collections::HashMap;

use super::chat_items::joins;
use super::{App, Bot, Entry, Exchange, Kind, nested};

/// One row of a thread's page.
#[derive(Debug)]
pub enum ThreadItem<'a> {
    /// What it put in its bot's chat (`is_shared`), which that chat draws too.
    Shared(&'a Entry, &'a Bot),
    /// Messages in a row in one conversation. Never empty, oldest first.
    Conversation(Vec<&'a Entry>),
    /// An entry of its own, so many calls deep.
    Own(&'a Entry, usize),
}

impl<'a> ThreadItem<'a> {
    /// The entry `tab` picks the row by: none for a step of the thread's own.
    fn pick(&self) -> Option<&'a Entry> {
        match self {
            Self::Shared(e, _) => Some(e),
            Self::Conversation(run) => run.first().copied(),
            Self::Own(..) => None,
        }
    }
}

/// What `tab` picks among a thread page's rows, oldest first: what it put in its bot's chat, and its conversations.
pub fn picks<'a>(items: &[ThreadItem<'a>]) -> Vec<&'a Entry> {
    items.iter().filter_map(ThreadItem::pick).collect()
}

impl App {
    /// The page of `bot`'s thread `thread`, oldest first. What draws nothing there is left out: the user's messages
    /// that wait for their turn (over the composer), and kinds this app doesn't know.
    pub fn thread_items(&self, bot: &str, thread: &str) -> Vec<ThreadItem<'_>> {
        let own = self.thread_entries.of(thread).filter(|e| (!e.queued() || e.told()) && e.kind != Kind::Other);
        // Drawn with the bot whose chat they are in; a bot just removed leaves none.
        let chat = self.bots.get(bot);
        let shared = chat.into_iter().flat_map(|b| self.shared(bot, thread).into_iter().map(move |e| (e, Some(b))));
        let mut entries: Vec<(&Entry, Option<&Bot>)> = own.map(|e| (e, None)).chain(shared).collect();
        // The thread's own choice cards still waiting go after the rest of their turn (the desktop's `cardsLast`): the
        // agent may go on after `request_decision`, and the card the user answers belongs at the bottom.
        let mut turn_end: HashMap<i64, i64> = HashMap::new();
        for (e, chat) in &entries {
            if chat.is_none() {
                let end = turn_end.entry(e.turn).or_insert(e.created_at);
                *end = (*end).max(e.created_at);
            }
        }
        // Stable: at the same moment the thread's own entry comes first.
        entries.sort_by_key(|(e, chat)| match chat {
            None if e.kind == Kind::Decision && e.pending() => (turn_end[&e.turn], true),
            _ => (e.created_at, false),
        });
        let mut items = vec![];
        for ((e, chat), depth) in nested(&entries, |(e, _)| e) {
            match (chat, items.last_mut()) {
                (Some(b), _) => items.push(ThreadItem::Shared(e, b)),
                (None, Some(ThreadItem::Conversation(run))) if joins(run, e) => run.push(e),
                (None, _) if e.capsule() => items.push(ThreadItem::Conversation(vec![e])),
                (None, _) => items.push(ThreadItem::Own(e, depth)),
            }
        }
        items
    }

    /// Where the capsule that holds the row `row` on the page of `bot`'s thread `thread` leads.
    pub fn thread_exchange_at(&self, bot: &str, thread: &str, row: &str) -> Option<Exchange> {
        self.thread_items(bot, thread).iter().find_map(|item| match item {
            ThreadItem::Conversation(run) if run.iter().any(|e| e.id == row) => Exchange::of(run),
            _ => None,
        })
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

    /// The rows of `app`'s thread, a conversation's by how many messages it stands for.
    fn rows(app: &App) -> Vec<String> {
        let row = |item: &ThreadItem<'_>| match item {
            ThreadItem::Shared(e, _) => format!("chat {}", e.id),
            ThreadItem::Conversation(run) => format!("{} in {}", run.len(), run[0].conversation().unwrap_or_default()),
            ThreadItem::Own(e, _) => e.id.clone(),
        };
        app.thread_items("a", "t").iter().map(row).collect()
    }

    #[tokio::test]
    async fn what_a_thread_asked_and_the_answer_in_a_row_are_one_capsule_picked_as_one() {
        let link = |id: &str, incoming: bool| json!({"id": id, "name": "Refactor", "incoming": incoming, "status": "completed"});
        let told = |id: &str| {
            json!({"text": "Refactor replied: done", "from": "host", "botReply": true, "status": "sent",
            "conversation": link(id, true), "conversationAnchor": "q"})
        };
        let app = app(&[
            ("user", json!({"text": "Fix login", "from": "host"})),
            ("notice", json!({"text": "Is auth.rs free?", "conversation": link("x", false)})),
            // Waits over the composer, and what this app doesn't know draws nothing: neither comes between the two.
            ("user", json!({"text": "and the tests", "status": "queued"})),
            ("somethingNew", json!({})),
            ("user", told("x")),
            ("tool", json!({"title": "cargo test"})),
            ("user", told("x")),
            ("user", told("y")),
            // An answer stored without its conversation stays a row of its own.
            ("user", json!({"text": "Refactor replied: done", "from": "host", "botReply": true})),
        ]);
        assert_eq!(rows(&app), ["e1", "2 in x", "e6", "1 in x", "1 in y", "e9"]);
        let picked: Vec<&str> = app.pickable("a", "t").iter().map(|e| e.id.as_str()).collect();
        assert_eq!(picked, ["e2", "e7", "e8"], "a capsule by its first message, and no step");
    }
}
