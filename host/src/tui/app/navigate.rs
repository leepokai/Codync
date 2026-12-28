//! Moving through panes and messages, and answering permission cards.

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

use super::{After, App, Entry, Focus, Item, Lead, Msg, Shows, Width, copy, group};
use crate::analytics::reported::{ConversationFrom, Reported, Unfolded};

impl App {
    /// `bot`'s chat on screen with the keys, at its newest message, `pick` picked (an entry's id).
    pub(in crate::tui) fn show_chat(&mut self, bot: &str, pick: Option<String>) {
        self.select(bot);
        self.chat_page = true;
        self.focus = Focus::Chat;
        self.chat_scroll = 0;
        self.pick = pick;
    }

    /// The conversation of two bots a line in this chat links to; `esc` comes back.
    pub(in crate::tui) fn open_conversation(&mut self, id: &str) {
        if !self.bots.contains_key(id) {
            return;
        }
        let from = self.selected.clone();
        self.show_chat(id, None);
        self.came_from = from;
    }

    /// The rows of `bot`'s chat, as it is drawn.
    pub(in crate::tui) fn chat_items(&self, bot: &str) -> Vec<Item<'_>> {
        let several = self.bots.get(bot).is_some_and(|b| b.group);
        let shows = Shows {
            routine_runs: super::super::routine_runs::shown(),
            steps: several && super::super::details::enabled(),
        };
        group(&self.chat(bot), shows, &self.opened)
    }

    /// `↵` on a capsule of the chat on screen, or a click on it.
    pub(in crate::tui) fn open_capsule(&mut self, entry: &str) {
        let Some(bot) = self.selected.as_deref() else { return };
        let lead = self.lane(bot).into_iter().find(|e| e.id == entry && e.capsule()).map(Lead::of);
        if let Some(lead) = lead {
            self.follow(lead);
        }
    }

    /// `↵` on a line that stands for rows it opens in place, or a click on it: they show under it, or fold again.
    /// `count`: how many.
    pub(in crate::tui) fn toggle_rows(&mut self, id: String, what: Unfolded, count: usize) {
        if !self.opened.remove(&id) {
            self.track(Reported::ConversationUnfolded { what, count: u32::try_from(count).unwrap_or(u32::MAX) });
            self.opened.insert(id);
        }
    }

    /// Whether the conversation `lead` leads to is here to open.
    pub(in crate::tui) fn leads_away(&self, lead: &Lead) -> bool {
        lead.conversation.as_ref().is_some_and(|id| self.bots.contains_key(id))
    }

    /// Opens the conversation a capsule leads to, at its round. With none to open, what came of it shows under the
    /// capsule, or folds again.
    pub(in crate::tui) fn follow(&mut self, lead: Lead) {
        let found = self.leads_away(&lead);
        if !found && (!lead.words || self.opened.remove(&lead.entry)) {
            return;
        }
        self.track(Reported::ConversationOpened { from: ConversationFrom::Row, found, concluded: lead.brought });
        if let Some(id) = lead.conversation.clone().filter(|_| found) {
            self.open_conversation(&id);
            self.led_to = Some(lead);
            self.reveal_led_to();
        } else {
            self.opened.insert(lead.entry);
        }
    }

    /// Picks the divider of the round the capsule just opened leads to, at the top of the chat, once the older messages
    /// it may be among are loaded.
    pub(super) fn reveal_led_to(&mut self) {
        let Some(lead) = self.led_to.take() else { return };
        let (Some(chat), Some(anchor)) = (&lead.conversation, &lead.anchor) else { return };
        if self.selected.as_ref() != Some(chat) {
            return;
        }
        if self.lane(chat).iter().any(|e| &e.id == anchor) {
            self.pick = lead.anchor;
        } else if !self.history_complete(chat) {
            self.led_to = Some(lead);
            self.load_history();
        }
    }

    /// Back to the chat the conversation on screen was opened from, if it was.
    pub(in crate::tui) fn leave_conversation(&mut self) -> bool {
        if !self.bot().is_some_and(|b| b.conversation) {
            return false;
        }
        let Some(from) = self.came_from.take() else { return false };
        self.show_chat(&from, None);
        true
    }

    /// From a conversation to the chat of a bot that is one of its sides: the one it was opened from, else the first.
    pub(super) fn leave_to_chat(&mut self) {
        let Some(talk) = self.bot() else { return };
        let mut here = talk.members.iter().filter(|m| self.bots.contains_key(*m));
        let from = self.came_from.as_ref();
        let home = here.clone().find(|m| Some(*m) == from).or_else(|| here.next()).cloned();
        if let Some(home) = home {
            self.came_from = None;
            self.show_chat(&home, None);
        }
    }

    /// `I` installs and starts the host here: offered while this computer's host can't be reached, not when one
    /// answers but refuses this user's token (another user's host on the port, which a new install can't take).
    pub(in crate::tui) fn offers_install(&self) -> bool {
        self.bots.is_empty()
            && self.on_this_computer
            && self.error.as_deref().is_some_and(|e| !crate::tui::net::is_token_refused(e))
    }

    /// `codync-host install` on this TUI's port with this same binary, for when nothing is listening yet.
    pub(super) fn install_host(&mut self) {
        let Ok(exe) = std::env::current_exe() else { return };
        self.flash("Installing the host…");
        let tx = self.tx.clone();
        let port = self.port.to_string();
        tokio::spawn(async move {
            let out = tokio::process::Command::new(exe).args(["install", "--port", &port]).output().await;
            let r = match out {
                Ok(o) if o.status.success() => Ok(Value::Null),
                Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_owned()),
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(Msg::Reply(After::Installed, r));
        });
    }

    pub(super) fn start_typing(&mut self) {
        if self.selected.is_some() {
            self.close_find();
            self.typing = true;
            self.chat_page = true;
            self.focus = Focus::Chat;
        }
    }

    pub(super) fn line(&mut self, d: isize) {
        match self.focus {
            Focus::Roster => self.move_bot(d),
            Focus::Chat if self.width == Width::Narrow && !self.chat_page => self.move_bot(d),
            Focus::Chat => self.scroll_chat(-d),
        }
    }

    /// The roster or the chat takes the keys; a narrow window shows one at a time.
    pub(super) fn focus_pane(&mut self, pane: Focus) {
        if self.width != Width::Narrow {
            self.focus = pane;
        }
    }

    pub(in crate::tui) fn answer(&mut self, entry: &str, option: &str) {
        // One answer per card: while it is on its way, the card spins and takes no other.
        if self.answering.contains_key(entry) {
            return;
        }
        self.answering.insert(entry.to_owned(), option.to_owned());
        // A choice card answers with the option's text, an approval with its id.
        let choice = self.is_decision(entry);
        let (method, args) = if choice {
            ("respondDecision", json!({"entryId": entry, "option": option}))
        } else {
            ("respondPermission", json!({"entryId": entry, "optionId": option}))
        };
        self.call(method, args, After::Answered(entry.to_owned()));
    }

    /// Whether `entry` is a choice card (`request_decision`): it answers with an option's text, not its id.
    fn is_decision(&self, entry: &str) -> bool {
        self.entries
            .values()
            .flat_map(|entries| entries.values())
            .find(|e| e.id == entry)
            .is_some_and(|e| e.kind == super::model::Kind::Decision)
    }

    pub(super) fn answer_kind(&mut self, key: char) {
        let Some(e) = self.pending_of(super::model::Kind::Permission).cloned() else { return };
        if self.answer_card_kind(&e, key) && key == 'N' {
            self.start_typing();
        }
    }

    /// y / a / n / N on approval card `e`: the option of that kind it offers. Whether it offers one.
    pub(in crate::tui) fn answer_card_kind(&mut self, e: &Entry, key: char) -> bool {
        let want: &[&str] = match key {
            'y' => &["allow_once", "allow_always"],
            'a' => &["allow_always", "allow_once"],
            _ => &["reject_once", "reject_always"],
        };
        let opts = e.options();
        let Some((option, _, _)) = want.iter().find_map(|k| opts.iter().find(|(_, _, kind)| kind == k)) else {
            self.flash("That choice isn't offered; use 1–9");
            return false;
        };
        self.answer(&e.id, option);
        true
    }

    /// `r`: moves the pick through the chat's messages (none picked: the newest).
    pub(super) fn step_pick(&mut self, d: isize) {
        let Some(id) = self.selected.clone() else { return };
        let picks: Vec<(String, bool)> = self
            .chat_items(&id)
            .into_iter()
            .filter_map(|item| match item {
                Item::Entry(e)
                    if e.is_message()
                        || e.unfolds()
                        || e.retries()
                        || e.continues()
                        || e.adds_fallback()
                        || e.opens_sandbox()
                        || e.plan_thread().is_some()
                        || self.opens_bot(e)
                        || e.is_round() =>
                {
                    Some((e.id.clone(), e.is_message()))
                }
                Item::Conversation(e) => Some((e.id.clone(), false)),
                Item::Requests(run) => Some((run[0].id.clone(), false)),
                Item::Talks(talks) => Some((talks.id(), false)),
                Item::Steps(steps) => Some((steps.id(), false)),
                Item::Entry(_) | Item::Runs { .. } => None,
            })
            .collect();
        if picks.is_empty() {
            self.pick = None;
            self.flash("No message to reply to yet");
            return;
        }
        let at = self.pick.as_ref().and_then(|p| picks.iter().position(|(x, _)| x == p));
        // A fresh pick lands on the newest message, so `r` still replies to it; j/k reach bot rows.
        let newest = picks.iter().rposition(|&(_, message)| message).unwrap_or(picks.len() - 1);
        let i = at.map_or(newest, |i| i.saturating_add_signed(d).min(picks.len() - 1));
        self.pick = Some(picks[i].0.clone());
    }

    /// A click or `o` on the line of answered requests in the chat on screen that starts with `first`.
    pub(in crate::tui) fn open_requests(&mut self, first: &str) {
        let Some(bot) = self.selected.clone() else { return };
        let count = self.chat_items(&bot).iter().find_map(|item| match item {
            Item::Requests(run) if run[0].id == first => Some(run.len()),
            _ => None,
        });
        self.toggle_requests(first, count.unwrap_or(1));
    }

    /// Opens the line of `count` answered requests that starts with `first`, or folds it again.
    pub(in crate::tui) fn toggle_requests(&mut self, first: &str, count: usize) {
        if !self.unfolded.remove(first) {
            self.track(Reported::RequestsOpened { count: u32::try_from(count).unwrap_or(u32::MAX) });
            self.unfolded.insert(first.to_owned());
        }
    }

    /// `o` on a row of `bot`'s chat: what is folded shows, or folds again.
    fn toggle_text(&mut self, bot: &str, e: Entry) {
        // On screen from its start, however long it is now.
        self.pick_drawn = None;
        if e.settled_request() {
            return self.open_requests(&e.id);
        }
        if self.unfolded.remove(&e.id) {
            return;
        }
        // A call's own messages, which the loaded chat may not reach back to.
        if let Some(call) = e.call().filter(|c| e.kind == super::Kind::Notice && !self.call_entries.contains_key(*c)) {
            self.fetch_call(bot, call);
        }
        self.unfolded.insert(e.id);
    }

    /// Whether `↵` on this `Created bot …` notice opens the new bot's chat: while that bot is still here.
    pub(in crate::tui) fn opens_bot(&self, e: &Entry) -> bool {
        e.created_bot().is_some_and(|id| self.bots.contains_key(id))
    }

    /// `↵` on the picked line of folded talks or of an answer's steps, or on the picked divider of a round that began with earlier ones'
    /// records. Whether it is one.
    fn toggle_picked_fold(&mut self, bot: &str) -> bool {
        let Some(pick) = self.pick.clone() else { return false };
        let fold = self.chat_items(bot).into_iter().find_map(|item| match item {
            Item::Talks(talks) if talks.id() == pick => Some((Unfolded::Talks, talks.count)),
            Item::Steps(line) if line.id() == pick => Some((Unfolded::Steps, line.rows.len())),
            Item::Entry(e) if e.id == pick && e.carries() > 0 => Some((Unfolded::Records, e.carries())),
            _ => None,
        });
        if let Some((what, count)) = fold {
            self.toggle_rows(pick, what, count);
        }
        fold.is_some()
    }

    /// Keys while a message is picked. Returns whether the key was used.
    pub(super) fn pick_key(&mut self, k: KeyEvent) -> bool {
        let Some(id) = self.selected.clone() else { return false };
        let picked = self.pick.as_ref().and_then(|p| self.lane(&id).into_iter().find(|e| &e.id == p).cloned());
        // A picked card waiting for an answer: its own keys answer it (`to_answer`).
        if picked.as_ref().is_some_and(Entry::pending) && matches!(k.code, KeyCode::Char('1'..='9')) {
            return false;
        }
        match k.code {
            KeyCode::Char('j') | KeyCode::Down => self.step_pick(1),
            KeyCode::Char('k') | KeyCode::Up => self.step_pick(-1),
            KeyCode::Char('C') => self.open_connection(),
            KeyCode::Char('F') => self.retry_or_continue(),
            KeyCode::Char('A') if picked.as_ref().is_some_and(|e| self.fallback_owner(&id, e).is_some()) => {
                if let Some(e) = picked {
                    self.add_fallback(&id, &e);
                }
            }
            KeyCode::Char('A') if picked.as_ref().is_some_and(|e| self.sandbox_owner(&id, e).is_some()) => {
                if let Some(e) = picked {
                    self.open_sandbox(&id, &e);
                }
            }
            KeyCode::Enter if self.toggle_picked_fold(&id) => {}
            KeyCode::Enter if picked.as_ref().is_some_and(Entry::capsule) => {
                if let Some(e) = picked {
                    self.open_capsule(&e.id);
                }
            }
            // `o`: the thread that asked (`↵` replies, as on any message); `O` too, where `o` unfolds the message.
            KeyCode::Char(key @ ('o' | 'O'))
                if picked.as_ref().is_some_and(|e| e.asking_thread().is_some() && (key == 'O' || !e.unfolds())) =>
            {
                if let Some((bot, task)) = picked.as_ref().and_then(Entry::asking_thread) {
                    self.open_thread_ask(bot, task);
                }
            }
            KeyCode::Enter if picked.as_ref().and_then(Entry::plan_thread).is_some() => {
                if let Some(plan) = picked.as_ref().and_then(Entry::plan_thread) {
                    self.open_plan_thread(&id, plan);
                }
            }
            KeyCode::Enter if picked.as_ref().is_some_and(|e| self.opens_bot(e)) => {
                if let Some(made) = picked.as_ref().and_then(Entry::created_bot) {
                    self.track(Reported::CreatedBotOpened);
                    self.select(made);
                }
            }
            KeyCode::Enter if picked.as_ref().is_some_and(|e| e.data["connectionRequest"]["status"] == "pending") => {
                self.open_connection();
            }
            KeyCode::Char('o') if picked.as_ref().is_some_and(|e| e.artifact().is_some()) => {
                if let Some(artifact) = picked.as_ref().and_then(Entry::artifact) {
                    self.fetch_artifact(&id, artifact, crate::tui::net::artifacts::ArtifactTo::Browser);
                }
            }
            KeyCode::Char('o') if picked.as_ref().is_some_and(Entry::unfolds) => {
                if let Some(e) = picked {
                    self.toggle_text(&id, e);
                }
            }
            KeyCode::Char('e') if picked.as_ref().is_some_and(|e| e.data["handoff"]["status"] == "draft") => {
                if let Some(e) = picked {
                    self.overlays.push(super::Overlay::Fields(Box::new(crate::tui::manage::handoff_fields(&e))));
                }
            }
            KeyCode::Char('K') if picked.as_ref().is_some_and(|e| e.data["handoff"]["status"] == "draft") => {
                if let Some(e) = picked {
                    self.call("keepConversation", json!({"entryId": e.id}), After::Answered(e.id.clone()));
                }
            }
            // `q`: picks the message the picked one quotes, which brings it on screen (the apps' tap on a quote).
            // Never the quit it is outside picking: one press too many on a chain of quotes would close the app.
            KeyCode::Char('q') => match picked.as_ref().and_then(Entry::quotes) {
                Some(quoted) => {
                    // ponytail: only among the loaded messages, as in the apps.
                    let found = self.lane(&id).iter().any(|e| e.id == quoted);
                    self.track(Reported::QuoteOpened { found });
                    if found {
                        self.pick = Some(quoted.to_owned());
                    } else {
                        self.flash("That message isn't loaded");
                    }
                }
                None => self.flash("This message quotes nothing"),
            },
            KeyCode::Enter | KeyCode::Char('r') => match picked {
                Some(e) if !e.takes_reply() => self.flash("Only messages take replies"),
                Some(e) => {
                    self.reply = Some(e.id);
                    self.pick = None;
                    self.start_typing();
                }
                None => self.pick = None,
            },
            KeyCode::Char(c @ '1'..='6') => {
                if let Some(e) = picked {
                    self.react(&e.id, (c as usize) - ('1' as usize));
                }
            }
            KeyCode::Char('f') => {
                if let Some(e) = picked {
                    self.save_files(&id, &e.id, &e.data);
                }
            }
            KeyCode::Char('c') => {
                if let Some(e) = picked {
                    copy(e.text());
                    self.flash("Copied");
                }
            }
            KeyCode::Char('z') => {
                if let Some(e) = picked {
                    self.ask_rewind(&id, &e);
                }
            }
            KeyCode::Esc => self.pick = None,
            _ => return false,
        }
        true
    }

    /// `F`, on the picked notice, else the newest in this chat: runs a failed routine run's work again, or continues a
    /// bot chain paused near its usage limit.
    pub(super) fn retry_or_continue(&mut self) {
        let Some(bot) = self.selected.clone() else { return };
        let notice = self
            .lane(&bot)
            .into_iter()
            .filter(|e| (e.retries() || e.continues()) && self.pick.as_ref().is_none_or(|id| *id == e.id))
            .max_by_key(|e| e.seq);
        match notice {
            Some(e) if e.continues() => {
                self.call("continueChain", json!({"entryId": e.id}), After::Nothing);
                self.flash("Continuing…");
            }
            Some(e) => {
                self.call("retryRoutineRun", json!({"botId": bot, "runId": e.data["runId"]}), After::Nothing);
                self.flash("Trying it again");
            }
            None => self.flash("No failed routine run to try again here"),
        }
    }

    /// Moves the selected bot one place up (-1) or down (+1) and saves the order, staying in its band
    /// (`Bot::band`: pinned bots, the rest). Pinned bots move among all pinned bots (they
    /// show no sections), the rest only inside their section. Shown at once; the host's bot events
    /// confirm it.
    pub(super) fn reorder_bot(&mut self, d: isize) {
        let roster = self.roster();
        let Some(i) = self.selected.as_ref().and_then(|s| roster.iter().position(|b| &b.id == s)) else { return };
        let group = roster[i].roster_group();
        // A folded section shows no order to change.
        if group.1.is_some_and(|s| self.folded.contains(s)) {
            return;
        }
        let Some(j) = i.checked_add_signed(d).filter(|&j| roster.get(j).is_some_and(|b| b.roster_group() == group))
        else {
            return;
        };
        let mut ids: Vec<String> = roster.iter().map(|b| b.id.clone()).collect();
        ids.swap(i, j);
        for (position, id) in (0_i64..).zip(&ids) {
            if let Some(b) = self.bots.get_mut(id) {
                b.position = position;
            }
        }
        self.call("reorderBots", json!({"ids": ids}), After::Nothing);
    }

    pub(super) fn copy_last(&mut self) {
        let Some(id) = self.selected.clone() else { return };
        let Some(text) = self.lane(&id).into_iter().rev().find(|e| e.is_final()).map(|e| e.text().to_owned()) else {
            self.flash("No reply to copy");
            return;
        };
        copy(&text);
        self.flash("Copied the last reply");
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Bot, Click, Msg, test_app};
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    use ratatui::{Terminal, backend::TestBackend};
    use serde_json::json;

    #[tokio::test]
    async fn enter_on_a_picked_plan_notice_opens_the_plan_thread() {
        let mut app = test_app();
        let work = json!([{"id": "p", "title": "Plan login", "status": "working", "thread": "thread-p",
            "kind": "plan"}]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        app.selected = Some("a".into());
        let notice = json!({"id": "n", "botId": "a", "seq": 1, "kind": "notice", "turn": 1,
            "data": {"text": "Planning · Plan login", "planThread": {"id": "p", "title": "Plan login"}}});
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": notice})));
        app.step_pick(-1);
        assert_eq!(app.pick.as_deref(), Some("n"), "it can be picked");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(matches!(app.overlays.last(), Some(super::super::Overlay::Thread(s)) if s.task == "p"));
    }

    #[tokio::test]
    async fn enter_on_a_created_bots_notice_opens_its_chat_while_the_bot_is_there() {
        let mut app = test_app();
        for id in ["a", "new"] {
            app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": id, "name": id}})));
        }
        app.selected = Some("a".into());
        for (seq, made) in [(1, "gone"), (2, "new")] {
            let notice = json!({"id": made, "botId": "a", "seq": seq, "kind": "notice", "turn": seq,
                "data": {"text": format!("Created bot {made}"), "createdBotId": made}});
            app.on_msg(Msg::Event(json!({"type": "entry", "entry": notice})));
        }
        app.step_pick(-1);
        assert_eq!(app.pick.as_deref(), Some("new"), "it can be picked");
        app.step_pick(-1);
        assert_eq!(app.pick.as_deref(), Some("new"), "a deleted bot's line opens nothing");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!((app.selected.as_deref(), app.pick.as_deref()), (Some("new"), None));
    }

    /// Egan's chat with the capsule of a round with Owen, and the conversation's page `c` whose divider of that round is
    /// `c-2`; `c`'s older messages aren't loaded unless `loaded`.
    fn talked(app: &mut super::App, loaded: bool) {
        for (id, more) in [
            ("a", json!({"name": "Egan"})),
            ("c", json!({"name": "Egan ⇄ Owen", "kind": "group", "members": ["a"], "conversation": {}})),
        ] {
            let mut bot = more;
            bot["id"] = id.into();
            app.on_msg(Msg::Event(json!({"type": "bot", "bot": bot})));
        }
        let entry = |bot: &str, id: &str, seq: i64, kind: &str, data: serde_json::Value| {
            let entry = json!({"id": id, "botId": bot, "seq": seq, "kind": kind, "turn": seq, "data": data});
            Msg::Event(json!({"type": "entry", "entry": entry}))
        };
        app.on_msg(entry(
            "a",
            "talk",
            1,
            "notice",
            json!({"text": "", "conversationAnchor": "c-2",
                "conversation": {"id": "c", "name": "Owen", "state": "answered", "brought": true, "words": "Yes."}}),
        ));
        if loaded {
            app.on_msg(entry("c", "c-1", 1, "agent", json!({"text": "Ready?", "final": true, "author": "a"})));
            app.on_msg(entry("c", "c-2", 2, "notice", divider()));
        }
        app.on_msg(entry("c", "c-9", 9, "agent", json!({"text": "Bye.", "final": true, "author": "a"})));
        app.show_chat("a", None);
    }

    fn divider() -> serde_json::Value {
        json!({"text": "", "style": "round", "round": {"n": 2, "carries": [], "state": "answered"}})
    }

    #[tokio::test]
    async fn a_capsule_opens_its_page_at_the_divider_of_its_round_by_key_and_by_click() {
        let mut app = test_app();
        talked(&mut app, true);
        app.step_pick(-1);
        assert_eq!(app.pick.as_deref(), Some("talk"));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let opened = |app: &super::App| (app.selected.clone(), app.pick.clone());
        let there = (Some("c".to_owned()), Some("c-2".to_owned()));
        assert_eq!(opened(&app), there);

        app.show_chat("a", None);
        click(&mut app, |hit| matches!(hit, Click::Capsule(_)));
        assert_eq!(opened(&app), there);
    }

    /// Draws the app and clicks what `on` takes.
    fn click(app: &mut super::App, on: impl Fn(&Click) -> bool) {
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).expect("terminal");
        terminal.draw(|frame| crate::tui::view::draw(frame, app)).expect("draw the chat");
        let at = app.hits.clicks.iter().find(|(_, hit)| on(hit)).expect("it is drawn").0;
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: at.x,
            row: at.y,
            modifiers: KeyModifiers::NONE,
        });
    }

    #[tokio::test]
    async fn a_round_among_older_messages_is_picked_once_they_load() {
        let mut app = test_app();
        talked(&mut app, false);
        app.open_capsule("talk");
        assert_eq!((app.selected.as_deref(), app.pick.as_deref()), (Some("c"), None));
        assert!(app.history_busy.contains("c"), "it asks for them");
        let older = json!({"id": "c-2", "botId": "c", "seq": 2, "kind": "notice", "turn": 2, "data": divider()});
        app.on_msg(Msg::Reply(super::After::History("c".into()), Ok(json!({"entries": [older]}))));
        assert_eq!(app.pick.as_deref(), Some("c-2"));
        assert!(app.led_to.is_none());

        // Gone elsewhere before they came: that chat stays as it is.
        let mut app = test_app();
        talked(&mut app, false);
        app.open_capsule("talk");
        app.show_chat("a", None);
        app.on_msg(Msg::Reply(super::After::History("c".into()), Ok(json!({"entries": []}))));
        assert_eq!((app.selected.as_deref(), app.pick.as_deref()), (Some("a"), None));
    }

    #[tokio::test]
    async fn with_no_page_to_open_what_came_of_a_talk_opens_in_place_and_folds_again() {
        let mut app = test_app();
        talked(&mut app, true);
        app.bots.remove("c");
        app.step_pick(-1);
        for shown in [true, false, true] {
            app.on_key(KeyEvent::from(KeyCode::Enter));
            assert_eq!(app.selected.as_deref(), Some("a"), "still here");
            assert_eq!(app.opened.contains("talk"), shown);
        }
    }

    #[tokio::test]
    async fn a_line_of_folded_talks_opens_and_folds_by_key_and_by_click() {
        let mut app = test_app();
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A"}})));
        for (seq, id) in (1..).zip(["one", "two"]) {
            let entry = json!({"id": id, "botId": "a", "seq": seq, "kind": "notice", "turn": seq,
                "data": {"text": "", "conversation": {"id": "c", "name": "Owen", "state": "answered"}}});
            app.on_msg(Msg::Event(json!({"type": "entry", "entry": entry})));
        }
        app.show_chat("a", None);
        let rows = |app: &super::App| app.chat_items("a").len();
        assert_eq!(rows(&app), 1);
        app.step_pick(-1);
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(rows(&app), 3, "its capsules under it");
        app.on_key(KeyEvent::from(KeyCode::Char('j')));
        assert_eq!(app.pick.as_deref(), Some("one"));
        click(&mut app, |hit| matches!(hit, Click::Fold { .. }));
        assert_eq!(rows(&app), 1);
    }

    #[tokio::test]
    async fn a_long_message_a_thread_wrote_unfolds_with_o_and_opens_the_thread_with_a_capital() {
        let mut app = test_app();
        talked(&mut app, true);
        let work = json!([{"id": "t", "title": "Fix login", "status": "working", "thread": "thread-t"}]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "Egan", "work": work}})));
        let said = |id: &str, seq: i64, foldable: bool| {
            json!({"type": "entry", "entry": {"id": id, "botId": "c", "seq": seq, "kind": "agent", "turn": seq, "data": {
                "text": "Yes.", "final": true, "foldable": foldable,
                "fromThread": {"taskId": "t", "botId": "a", "title": "Fix login"}}}})
        };
        app.on_msg(Msg::Event(said("long", 20, true)));
        app.on_msg(Msg::Event(said("short", 21, false)));
        let thread =
            |app: &super::App| matches!(app.overlays.last(), Some(super::super::Overlay::Thread(s)) if s.task == "t");
        app.show_chat("c", Some("long".into()));
        app.on_key(KeyEvent::from(KeyCode::Char('o')));
        assert!(app.unfolded.contains("long") && !thread(&app));
        app.on_key(KeyEvent::from(KeyCode::Char('O')));
        assert!(thread(&app));
        app.overlays.clear();
        app.show_chat("c", Some("short".into()));
        app.on_key(KeyEvent::from(KeyCode::Char('o')));
        assert!(thread(&app), "nothing to unfold: the same key as before");
    }

    #[tokio::test]
    async fn reordering_stays_inside_a_band() {
        let mut app = test_app();
        let bots = [("p", true, false, 0), ("a", false, false, 3), ("b", false, false, 2), ("l", false, true, 0)];
        for (id, pinned, lead, last_at) in bots.into_iter().chain([("c", false, false, 1)]) {
            let bot = Bot::parse(&json!({"id": id, "pinned": pinned, "lead": lead, "lastAt": last_at}))
                .expect("a bot with an id parses");
            app.bots.insert(id.into(), bot);
        }
        let order = |app: &super::App| app.roster().iter().map(|b| b.id.clone()).collect::<Vec<_>>();
        assert_eq!(order(&app), ["p", "a", "b", "c", "l"], "unarranged: pinned, then recent activity");
        app.selected = Some("c".into());
        app.reorder_bot(-1);
        assert_eq!(order(&app), ["p", "a", "c", "b", "l"]);
        app.selected = Some("a".into());
        app.reorder_bot(-1);
        assert_eq!(order(&app), ["p", "a", "c", "b", "l"], "an unpinned bot can't move above a pinned one");
        app.selected = Some("l".into());
        app.reorder_bot(-1);
        assert_eq!(order(&app), ["p", "a", "c", "l", "b"], "the lead moves like any bot");
    }

    #[tokio::test]
    async fn unpinned_bots_reorder_inside_their_section_pinned_ones_among_all_pinned() {
        let mut app = test_app();
        let bots = [
            ("p1", true, Some("Home"), 5),
            ("p2", true, None, 4),
            ("a", false, Some("Work"), 3),
            ("b", false, Some("Work"), 2),
            ("c", false, None, 1),
        ];
        for (id, pinned, section, last_at) in bots {
            let bot = Bot::parse(&json!({"id": id, "pinned": pinned, "section": section, "lastAt": last_at}))
                .expect("a bot with an id parses");
            app.bots.insert(id.into(), bot);
        }
        let order = |app: &super::App| app.roster().iter().map(|b| b.id.clone()).collect::<Vec<_>>();
        app.selected = Some("p2".into());
        app.reorder_bot(-1);
        assert_eq!(order(&app), ["p2", "p1", "a", "b", "c"], "pinned rows show no sections: any two swap");
        app.selected = Some("c".into());
        app.reorder_bot(-1);
        assert_eq!(order(&app), ["p2", "p1", "a", "b", "c"], "a bot in no section can't move into one");
        app.selected = Some("b".into());
        app.reorder_bot(-1);
        assert_eq!(order(&app), ["p2", "p1", "b", "a", "c"]);
        app.folded.insert("Work".into());
        app.reorder_bot(1);
        assert_eq!(order(&app), ["p2", "p1", "b", "a", "c"], "a folded section shows no order to change");
    }
}
