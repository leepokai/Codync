//! The user's messages waiting behind a running turn: `S` sends the next one now (`steer`), or with none the answer a
//! choice card waits with, `D` takes back the last one (`unqueue`), `Y` (`E` on a thread's page, ↑ in an empty box)
//! brings the last one back to the box to edit (`recallQueued`). Right after a Stop, ↑ in the empty box brings back the
//! message the Stop interrupted (`recallStopped`).

use super::{After, App, Entry, Kind, card_to_answer};
use serde_json::{Value, json};

/// What `S` and `D` do to a waiting message.
#[derive(Clone, Copy)]
pub enum Queued {
    /// `S`: the next one goes now.
    SendNow,
    /// `D`: the last one is taken back.
    Remove,
}

/// The first host that sends a queued message now and takes one back.
const STEER_SINCE: &str = "2.39.0";

/// The first host that brings a queued message back to the box (`recallQueued`).
const RECALL_SINCE: &str = "2.59.1";

/// The first host that brings a stopped message back to the box (`recallStopped`).
const RECALL_STOPPED_SINCE: &str = "2.63.0";

/// The upload ids of a draft's files already on the computer, for `send`'s `attachments`.
pub(in crate::tui) fn upload_ids(uploaded: Option<&Vec<Value>>) -> Vec<Value> {
    uploaded.into_iter().flatten().filter_map(|f| f.get("id").cloned()).collect()
}

/// The box after a recall or a rewind: the message's text, then a draft that was there.
pub(in crate::tui) fn refilled(recalled: &str, draft: &str) -> String {
    match (recalled.trim().is_empty(), draft.trim().is_empty()) {
        (_, true) => recalled.to_owned(),
        (true, false) => draft.trim().to_owned(),
        (false, false) => format!("{recalled}\n\n{}", draft.trim()),
    }
}

impl App {
    /// `bot`'s queued messages, oldest (the next to go) first.
    pub fn queued(&self, bot: &str) -> Vec<&Entry> {
        let mut v: Vec<&Entry> = self.lane(bot).into_iter().filter(|e| e.queued()).collect();
        v.sort_by_key(|e| e.seq);
        v
    }

    /// `bot`'s chat: its lane without the queued messages, which wait above the composer.
    pub fn chat(&self, bot: &str) -> Vec<&Entry> {
        self.lane(bot).into_iter().filter(|e| !e.queued()).collect()
    }

    /// Whether the host takes `S` and `D`: an older one only queues.
    pub fn queue_keys(&self) -> bool {
        crate::compat::at_least(&self.host_version, STEER_SINCE)
    }

    /// What `S` sends now in `bot`'s chat: the next queued message, else the card whose answer waits (the picked one, or
    /// the newest).
    pub fn next_out(&self, bot: &str) -> Option<&Entry> {
        let cards = || self.lane(bot).into_iter().filter(|e| e.answer_waits());
        let next = self.queued(bot).into_iter().find(|e| !e.undelivered());
        next.or_else(|| card_to_answer(cards(), self.pick.as_ref()))
    }

    /// `S`: it goes out now ([`App::next_out`]), into the running turn when the agent can take it.
    pub(super) fn steer_next(&mut self) {
        let Some(bot) = self.selected.clone() else { return };
        let next = self.next_out(&bot).map(|e| e.id.clone());
        self.on_queued(Queued::SendNow, json!({"botId": bot}), next);
    }

    /// `D`: the last queued message never goes out.
    pub(super) fn unqueue_last(&mut self) {
        let Some(bot) = self.selected.clone() else { return };
        let last = self.queued(&bot).last().map(|e| e.id.clone());
        self.on_queued(Queued::Remove, json!({"botId": bot}), last);
    }

    /// Whether the host brings a queued message back to the box.
    pub fn recalls_queued(&self) -> bool {
        crate::compat::at_least(&self.host_version, RECALL_SINCE)
    }

    /// Whether ↑ in `bot`'s empty box recalls: a message waits there and the host takes it back to the box.
    pub(in crate::tui) fn recalls(&self, bot: &str) -> bool {
        self.queued(bot).iter().any(|e| e.kind == Kind::User) && self.recalls_queued()
    }

    /// Whether ↑ in `bot`'s empty box brings back the message a Stop just interrupted: no turn runs, the chat's last
    /// entry is that Stop's "Stopped." notice, and the host takes it back (`recallStopped`). The host decides again.
    pub(super) fn recalls_stopped(&self, bot: &str) -> bool {
        let last = self.lane(bot).into_iter().max_by_key(|e| e.seq);
        let stopped = last.is_some_and(|e| e.kind == Kind::Notice && e.data["stopReason"] == "cancelled");
        stopped
            && self.bots.get(bot).is_some_and(|b| !b.busy() && !b.group)
            && crate::compat::at_least(&self.host_version, RECALL_STOPPED_SINCE)
    }

    /// ↑ right after a Stop: the stopped message (with those the Stop dropped from the queue) comes back to the box.
    pub(super) fn recall_stopped(&mut self) {
        let Some(bot) = self.selected.clone() else { return };
        let draft = self.has_draft(&bot);
        let to = json!({"botId": bot});
        self.call("recallStopped", json!({"botId": bot, "draftMerged": draft}), After::Recalled(to));
    }

    /// `Y` or ↑: the last queued message comes back to the box; again, the one before it.
    pub(super) fn recall_last(&mut self) {
        let Some(bot) = self.selected.clone() else { return };
        let last = self.queued(&bot).into_iter().rfind(|e| e.kind == Kind::User).map(|e| e.id.clone());
        let draft = self.has_draft(&bot);
        self.recall(json!({"botId": bot}), last, draft);
    }

    /// `bot`'s box holds a draft: words or files.
    fn has_draft(&self, bot: &str) -> bool {
        self.drafts.get(bot).is_some_and(|d| !d.text.trim().is_empty())
            || self.files.get(bot).is_some_and(|f| !f.is_empty())
            || self.uploaded.get(bot).is_some_and(|f| !f.is_empty())
    }

    /// Asks the host for the queued message `id` of the chat or thread `to` names; its words fill the box once it
    /// answers (`recalled`). `draft`: the box already holds one (for analytics).
    pub(in crate::tui) fn recall(&mut self, mut to: Value, id: Option<String>, draft: bool) {
        let Some(id) = id else {
            self.flash("No message waiting");
            return;
        };
        if self
            .host_supports(RECALL_SINCE, "Update Codync on {host}: editing a queued message needs {version} or newer.")
            && self.answering.insert(id.clone(), "edit".into()).is_none()
        {
            to["entryId"] = id.into();
            to["via"] = "key".into();
            to["draftMerged"] = draft.into();
            self.call("recallQueued", to.clone(), After::Recalled(to));
        }
    }

    /// The host's answer to a recall: too late, or the message for the box of the chat or thread it waited in.
    pub(super) fn recalled(&mut self, to: &Value, v: &Value) {
        if let Some(id) = to["entryId"].as_str() {
            self.answering.remove(id);
        }
        match v["refused"].as_str() {
            Some("sent") => return self.flash("Already handed to the bot, too late to edit."),
            Some("sending") => return self.flash("Handing it to the bot. Try again in a moment."),
            Some(_) if to["entryId"].is_null() => return self.flash("Nothing stopped to bring back."),
            Some(_) => return self.flash("That message isn't waiting anymore."),
            None => {}
        }
        let text = v["text"].as_str().unwrap_or_default();
        let files = v["attachments"].as_array().cloned().unwrap_or_default();
        let Some(bot) = to["botId"].as_str() else { return };
        if let Some(task) = to["taskId"].as_str() {
            self.thread_recalled(task, text, files);
        } else {
            let draft = self.drafts.get(bot).map(|d| d.text.clone()).unwrap_or_default();
            let filled = refilled(text, &draft);
            self.recalled_text.insert(bot.to_owned(), filled.clone());
            self.drafts.insert(bot.to_owned(), super::editor::Editor::with(&filled));
            self.uploaded.entry(bot.to_owned()).or_default().splice(0..0, files);
            if let Some(quoted) = v["replyTo"]["id"].as_str().filter(|_| self.selected.as_deref() == Some(bot)) {
                self.reply = Some(quoted.to_owned());
            }
            let pasted = v["pasted"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned);
            self.pasted.entry(bot.to_owned()).or_default().extend(pasted);
            if self.selected.as_deref() == Some(bot) {
                self.start_typing();
            }
        }
        self.flash("Back in the message box to edit");
    }

    /// `act` on the queued message `id` of the chat or thread `to` names (`botId`, and a `taskId` for a thread).
    pub(in crate::tui) fn on_queued(&mut self, act: Queued, mut to: Value, id: Option<String>) {
        let Some(id) = id else {
            self.flash("No message waiting");
            return;
        };
        if self
            .host_supports(STEER_SINCE, "Update Codync on {host}: sending now and taking back need {version} or newer.")
        {
            to["entryId"] = id.into();
            let (method, done) = match act {
                Queued::SendNow => ("steer", "Sending now…"),
                Queued::Remove => ("unqueue", "Removed"),
            };
            self.call(method, to, After::Nothing);
            self.flash(done);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Msg, test_app};
    use super::upload_ids;
    use serde_json::json;

    fn entry(app: &mut super::App, id: &str, seq: i64, data: &serde_json::Value) {
        let e = json!({"id": id, "botId": "a", "seq": seq, "kind": "user", "turn": seq, "data": data});
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": e})));
    }

    #[test]
    fn queued_lists_waiting_messages_oldest_first_and_never_a_removed_one() {
        let mut app = test_app();
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A"}})));
        entry(&mut app, "sent", 1, &json!({"text": "hi", "status": "sent"}));
        entry(&mut app, "second", 3, &json!({"text": "two", "status": "queued"}));
        entry(&mut app, "first", 2, &json!({"text": "one", "status": "queued"}));
        entry(&mut app, "gone", 4, &json!({"text": "x", "status": "cancelled", "removed": true}));
        let ids: Vec<&str> = app.queued("a").iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["first", "second"]);
        let chat: Vec<&str> = app.chat("a").iter().map(|e| e.id.as_str()).collect();
        assert_eq!(chat, ["sent"], "the chat has neither the waiting messages nor a removed one");
    }

    /// The option pressed on a card waits with that card: `S` sends it once no message of the user's goes first.
    #[test]
    fn a_pressed_option_is_no_queued_message_and_goes_out_by_its_card() {
        let mut app = test_app();
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A"}})));
        let card = json!({"id": "card", "botId": "a", "seq": 1, "kind": "notice", "turn": 1,
            "data": {"decision": true, "status": "answered", "selected": "B", "answerWaits": "agent"}});
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": card})));
        entry(&mut app, "press", 2, &json!({"text": "B", "status": "queued", "from": "decision"}));
        assert!(app.queued("a").is_empty(), "no row over the composer");
        assert_eq!(app.chat("a").iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["card"], "nor in the chat");
        let next = |app: &super::App| app.next_out("a").map(|e| e.id.clone());
        assert_eq!(next(&app).as_deref(), Some("card"));
        entry(&mut app, "typed", 3, &json!({"text": "and the docs", "status": "queued"}));
        assert_eq!(next(&app).as_deref(), Some("typed"), "a message goes first");
        entry(&mut app, "press", 2, &json!({"text": "B", "status": "sent", "from": "decision"}));
        assert!(app.chat("a").iter().any(|e| e.id == "press"), "the chat shows it once the agent has it");
    }

    #[test]
    fn keys_find_the_pending_card_of_their_kind_under_a_newer_card() {
        let mut app = test_app();
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A"}})));
        let card = |id: &str, seq: i64, kind: &str, data: serde_json::Value| json!({"type": "entry", "entry": {"id": id, "botId": "a", "seq": seq, "kind": kind, "turn": 1, "data": data}});
        app.on_msg(Msg::Event(card(
            "choice",
            1,
            "notice",
            json!({"decision": true, "choices": ["A", "B"], "status": "pending"}),
        )));
        app.on_msg(Msg::Event(card("approval", 2, "permission", json!({"status": "pending", "options": []}))));
        app.selected = Some("a".into());
        let id = |kind| app.pending_of(kind).map(|e| e.id.clone());
        assert_eq!(id(super::super::Kind::Decision).as_deref(), Some("choice"), "F-keys still reach the choice");
        assert_eq!(id(super::super::Kind::Permission).as_deref(), Some("approval"));
    }

    #[tokio::test]
    async fn digits_answer_a_choice_only_while_the_bot_waits_on_it() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut app = test_app();
        let card = json!({"id": "choice", "botId": "a", "seq": 1, "kind": "notice", "turn": 1,
            "data": {"decision": true, "choices": ["A", "B"], "status": "pending"}});
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "status": "idle"}})));
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": card})));
        app.selected = Some("a".into());
        app.on_key(KeyEvent::new(KeyCode::Char('2'), KeyModifiers::NONE));
        assert!(app.answering.is_empty(), "a card left open by an idle bot doesn't take a jump key");
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "status": "needsYou"}})));
        app.on_key(KeyEvent::new(KeyCode::Char('2'), KeyModifiers::NONE));
        assert_eq!(app.answering.get("choice").map(String::as_str), Some("B"));
    }

    #[tokio::test]
    async fn s_and_d_act_on_a_waiting_message_on_a_host_that_takes_them() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut app = test_app();
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A"}})));
        app.selected = Some("a".into());
        app.host = "test".into();
        let hint = |app: &mut super::App, c: char| {
            app.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::SHIFT));
            app.hint.take().map(|(text, _)| text).unwrap_or_default()
        };
        assert_eq!(hint(&mut app, 'S'), "No message waiting");
        entry(&mut app, "q", 1, &json!({"text": "one", "status": "queued"}));
        app.host_version = "2.38.0".into();
        assert!(!app.queue_keys());
        assert_eq!(hint(&mut app, 'S'), "Update Codync on test: sending now and taking back need 2.39.0 or newer.");
        app.host_version = "2.39.0".into();
        assert!(app.queue_keys());
        assert_eq!(hint(&mut app, 'S'), "Sending now…");
        assert_eq!(hint(&mut app, 'D'), "Removed");
    }

    #[tokio::test]
    async fn y_and_up_bring_the_last_waiting_message_back_before_the_draft() {
        use super::super::{After, Msg};
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut app = test_app();
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A"}})));
        app.selected = Some("a".into());
        app.host = "test".into();
        entry(&mut app, "q1", 1, &json!({"text": "one", "status": "queued"}));
        entry(&mut app, "q2", 2, &json!({"text": "two", "status": "queued"}));
        app.host_version = "2.59.0".into();
        assert!(!app.recalls("a"), "an older host keeps ↑ for scrolling");
        app.host_version = "2.59.1".into();
        app.on_key(KeyEvent::new(KeyCode::Char('Y'), KeyModifiers::SHIFT));
        assert_eq!(app.answering.get("q2").map(String::as_str), Some("edit"), "the last one is asked for");
        let to = json!({"botId": "a", "entryId": "q2", "via": "key"});
        let back = json!({"text": "two", "attachments": [{"id": "u1", "name": "a.png", "size": 3}]});
        app.drafts.insert("a".into(), super::super::Editor::with("draft"));
        app.on_msg(Msg::Reply(After::Recalled(to.clone()), Ok(back)));
        assert_eq!(app.drafts["a"].text, "two\n\ndraft", "the recalled words go first, the draft after");
        assert_eq!(upload_ids(app.uploaded.get("a")), [json!("u1")], "its file goes again by id");
        assert!(app.answering.is_empty());
        app.on_msg(Msg::Reply(After::Recalled(to), Ok(json!({"refused": "sent"}))));
        assert_eq!(app.hint.take().map(|(t, _)| t).unwrap_or_default(), "Already handed to the bot, too late to edit.");
        assert_eq!(app.drafts["a"].text, "two\n\ndraft", "a refusal leaves the box as it was");
        // ↑ in a box the last recall filled asks for the one before; once typed in, it moves the caret again.
        app.typing = true;
        app.on_key(KeyEvent::from(KeyCode::Up));
        assert!(app.answering.contains_key("q2"), "q2 is still listed until sync takes it out");
        app.answering.clear();
        app.drafts.insert("a".into(), super::super::Editor::with("typed"));
        app.on_key(KeyEvent::from(KeyCode::Up));
        assert!(app.answering.is_empty());
    }

    #[test]
    fn up_right_after_a_stop_brings_the_stopped_message_back() {
        use super::super::{After, Msg};
        let mut app = test_app();
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "status": "idle"}})));
        app.selected = Some("a".into());
        entry(&mut app, "m1", 1, &json!({"text": "two", "status": "sent"}));
        // The message the Stop dropped from the queue: a later turn, but before the notice.
        let dropped = json!({"id": "q1", "botId": "a", "seq": 2, "kind": "user", "turn": 9,
            "data": {"text": "three", "status": "cancelled"}});
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": dropped})));
        let notice = json!({"id": "n1", "botId": "a", "seq": 3, "kind": "notice", "turn": 1,
            "data": {"text": "Stopped.", "stopReason": "cancelled"}});
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": notice})));
        app.host_version = "2.62.1".into();
        assert!(!app.recalls_stopped("a"), "an older host keeps ↑ for scrolling");
        app.host_version = "2.63.0".into();
        assert!(app.recalls_stopped("a"));
        app.on_msg(Msg::Reply(After::Recalled(json!({"botId": "a"})), Ok(json!({"text": "two\n\nthree"}))));
        assert_eq!(app.drafts["a"].text, "two\n\nthree");
        app.on_msg(Msg::Reply(After::Recalled(json!({"botId": "a"})), Ok(json!({"refused": "gone"}))));
        assert_eq!(app.hint.take().map(|(t, _)| t).unwrap_or_default(), "Nothing stopped to bring back.");
        entry(&mut app, "m2", 4, &json!({"text": "four", "status": "sent"}));
        assert!(!app.recalls_stopped("a"), "a message after the Stop ends the moment");
    }
}
