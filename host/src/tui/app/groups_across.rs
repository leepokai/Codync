//! Groups with bots of several of the user's computers (docs/plans/remote-computers-and-groups/groups.md): one computer
//! has the group, and each whose bots take part shows it as a row of its own, read from that one.

use std::collections::HashSet;

use serde_json::{Value, json};

use super::{After, App, Bot, Entry, GroupForm};
use crate::tui::l10n::{fill, tr};

/// How many of a group's newest messages are asked for at once.
const PAGE: usize = 100;

/// Whether the computer that has a group can be read from this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Connecting,
    Here,
    Away,
    Refused,
}

/// The computer that has a group, on the row of one whose bots take part.
#[derive(Clone, Debug)]
pub struct OwnedBy {
    pub computer: String,
    pub reach: Reach,
}

impl OwnedBy {
    pub fn parse(v: &Value) -> Option<Self> {
        let reach = match v["reach"].as_str() {
            Some("here") => Reach::Here,
            Some("away") => Reach::Away,
            Some("refused") => Reach::Refused,
            _ => Reach::Connecting,
        };
        Some(Self { computer: v["computer"].as_str()?.to_owned(), reach })
    }

    /// Why the group can't be read now; `None` while it can.
    pub fn unreadable(&self) -> Option<String> {
        let (words, name) = match self.reach {
            Reach::Here => return None,
            Reach::Connecting => (tr("Connecting to {name}…"), "name"),
            Reach::Away => (
                tr(
                    "{computer} has this group and is away. Its messages show again once it's back, and what you write goes then.",
                ),
                "computer",
            ),
            Reach::Refused => (
                tr(
                    "{computer} has this group and doesn't share it now. Update Codync there, and sign in to the same account on both.",
                ),
                "computer",
            ),
        };
        Some(fill(&words, &[(name, &self.computer)]))
    }
}

/// How a bot of another computer stands towards a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Standing {
    /// It could be added.
    Offered,
    /// Its computer hasn't heard of the group yet.
    Asking,
    /// The user has yet to allow it there.
    Pending,
    Allowed,
}

/// A bot of another computer: one in a group, or one a group could take in (`groupBots`).
#[derive(Clone, Debug)]
pub struct RemoteBot {
    /// Its face, by its address.
    pub bot: Bot,
    pub computer: String,
    /// Its computer is a cloud one, whose provider can read what the group says.
    pub cloud: bool,
    standing: Standing,
}

impl RemoteBot {
    pub fn all(v: &Value) -> Vec<Self> {
        v.as_array().into_iter().flatten().filter_map(Self::parse).collect()
    }

    fn parse(v: &Value) -> Option<Self> {
        let standing = match v["state"].as_str() {
            Some("allowed") => Standing::Allowed,
            Some("pending") => Standing::Pending,
            None if v["online"] == true => Standing::Offered,
            _ => Standing::Asking,
        };
        let computer = v["computer"].as_str().unwrap_or_default().to_owned();
        Some(Self { bot: Bot::parse(v)?, computer, cloud: v["cloud"] == true, standing })
    }

    /// Where it is, or what it waits for.
    pub fn line(&self) -> String {
        let words = match self.standing {
            Standing::Offered | Standing::Allowed => "On {computer}",
            Standing::Asking => "Asked once {computer} is back",
            Standing::Pending => "Allow it on {computer}",
        };
        fill(&tr(words), &[("computer", &self.computer)])
    }
}

impl Bot {
    /// Who is in this group: this computer's bots, then those of others by their address.
    pub fn everyone(&self) -> impl Iterator<Item = &str> {
        self.members.iter().map(String::as_str).chain(self.remote_members.iter().map(|m| m.bot.id.as_str()))
    }

    /// The group's messages can be read from here.
    fn readable(&self) -> bool {
        self.owned_by.as_ref().is_some_and(|owner| owner.reach == Reach::Here)
    }
}

impl Entry {
    /// The computer a message waits for to reach the group there, also one that refused it.
    fn waits_for(&self) -> Option<&str> {
        self.data["waitsFor"].as_str().filter(|_| matches!(self.data["status"].as_str(), Some("queued" | "failed")))
    }

    /// It has yet to reach the computer that has its group.
    pub fn undelivered(&self) -> bool {
        self.waits_for().is_some()
    }

    /// What an undelivered message waits for, or why it didn't go.
    pub fn delivery(&self) -> Option<String> {
        let computer = self.waits_for()?;
        Some(match self.data["error"].as_str() {
            Some(error) => tr(error).into_owned(),
            None => fill(&tr("Waits for {computer}"), &[("computer", computer)]),
        })
    }
}

impl App {
    /// The bot that goes by `id` here: one of this computer, or by its address one of another in a group.
    pub fn face(&self, id: &str) -> Option<&Bot> {
        let grouped = || self.bots.values().flat_map(|b| &b.remote_members).chain(&self.elsewhere);
        self.bots.get(id).or_else(|| grouped().map(|m| &m.bot).find(|b| b.id == id))
    }

    /// The bots of other computers `g` lists: those in the group, then the rest it could take in.
    fn elsewhere_for<'a>(&'a self, g: &GroupForm) -> impl Iterator<Item = &'a RemoteBot> {
        let group = g.group_id.as_ref().and_then(|id| self.bots.get(id));
        let inside = group.map_or(&[][..], |b| b.remote_members.as_slice());
        let more = self.elsewhere.iter().filter(|one| inside.iter().all(|m| m.bot.id != one.bot.id));
        inside.iter().chain(more)
    }

    /// The bots a group can hold: the roster's agents, hidden ones already in it, and those of other computers.
    pub fn group_candidates(&self, g: &GroupForm) -> Vec<&Bot> {
        let mut v: Vec<&Bot> = self.roster().into_iter().filter(|b| !b.group).collect();
        v.extend(self.bots.values().filter(|b| b.hidden && !b.group && g.members.contains(&b.id)));
        v.extend(self.elsewhere_for(g).map(|one| &one.bot));
        v
    }

    /// The bot of another computer that `g` lists by the address `id`.
    pub fn elsewhere_in(&self, g: &GroupForm, id: &str) -> Option<&RemoteBot> {
        self.elsewhere_for(g).find(|one| one.bot.id == id)
    }

    /// Asks which bots of other computers a group can take in, as its form opens.
    pub(super) fn load_elsewhere(&mut self) {
        if self.groups_across {
            self.call("groupBots", json!({}), After::GroupBots);
        }
    }

    /// The members `g` sends: this computer's, and those of others, which a host that takes none isn't told of.
    pub(super) fn group_members(&self, g: &GroupForm) -> Value {
        let (there, here): (Vec<&String>, Vec<&String>) = g.members.iter().partition(|id| !self.bots.contains_key(*id));
        let mut body = json!({"members": here});
        if self.groups_across {
            body["remoteMembers"] = there.iter().map(|id| json!({"id": id})).collect();
        }
        body
    }

    /// Row `id` of a group another computer has changed how it is reached: its messages are read again once it is back,
    /// as nothing keeps them here meanwhile.
    pub(super) fn reach_moved(&mut self, id: &str, new: &Bot) {
        let before = self.bots.get(id).is_some_and(Bot::readable);
        if new.owned_by.is_some() && !(before && new.readable()) {
            self.to_read.insert(id.to_owned());
        }
    }

    /// A new connection: what the groups of other computers said meanwhile isn't in its catch-up.
    pub(super) fn read_groups_again(&mut self) {
        self.to_read.extend(self.bots.values().filter(|b| b.owned_by.is_some()).map(|b| b.id.clone()));
    }

    /// Reads the newest messages of the group on screen when it is to be read.
    pub(super) fn read_group(&mut self) {
        let Some(id) = self.selected.clone().filter(|id| self.bots.get(id).is_some_and(Bot::readable)) else { return };
        if self.chat_visible() && !self.news.contains_key(&id) && self.to_read.remove(&id) {
            self.news.insert(id.clone(), HashSet::new());
            let page = json!({"botId": id, "beforeSeq": i64::MAX, "limit": PAGE});
            self.call("history", page, After::GroupRead(id));
        }
    }

    /// The newest messages of group `id`, or none as it couldn't be read. What waits to go there stays, and what came or
    /// changed meanwhile, which this page may say as it was before.
    pub(super) fn group_read(&mut self, id: String, page: Option<&Value>) {
        let news = self.news.remove(&id).unwrap_or_default();
        let Some(page) = page.and_then(|v| v["entries"].as_array()) else {
            self.to_read.insert(id);
            return;
        };
        let lane = self.entries.entry(id.clone()).or_default();
        lane.retain(|seq, e| news.contains(seq) || e.undelivered() || e.id.starts_with("local-"));
        lane.extend(
            page.iter().filter_map(Entry::parse).map(|(_, e)| (e.seq, e)).filter(|(seq, _)| !news.contains(seq)),
        );
        if page.len() < PAGE {
            self.history_done.insert(id);
        } else {
            self.history_done.remove(&id);
        }
    }

    /// Where the bot on row `b` is, beside its name: only a group of another computer's says so.
    pub fn place(b: &Bot) -> Option<String> {
        b.owned_by.as_ref().map(|owner| fill(&tr("on {computer}"), &[("computer", &owner.computer)]))
    }
}

#[cfg(test)]
mod tests {
    use ratatui::{Terminal, backend::TestBackend};

    use super::super::{Msg, Overlay, test_app};
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent};

    fn bot(app: &mut App, v: &Value) {
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": v})));
    }

    fn shown(app: &mut App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(110, 30)).expect("terminal");
        terminal.draw(|f| crate::tui::view::draw(f, app)).expect("draw");
        terminal.backend().to_string()
    }

    fn message(id: &str, seq: i64, kind: &str, data: &Value) -> Value {
        json!({"id": id, "botId": "row", "seq": seq, "kind": kind, "turn": seq, "data": data})
    }

    /// Ada here, in the laptop's group with its Rex.
    fn elsewhere(reach: &str) -> App {
        let mut app = test_app();
        app.host_version = env!("CARGO_PKG_VERSION").into();
        bot(&mut app, &json!({"id": "a", "name": "Ada"}));
        reached(&mut app, reach);
        app.selected = Some("row".into());
        app
    }

    fn reached(app: &mut App, reach: &str) {
        let rex = json!({"id": "rex@laptop", "name": "Rex", "computer": "laptop", "state": "allowed"});
        bot(
            app,
            &json!({"id": "row", "name": "Crew", "kind": "group", "members": ["a"], "remoteMembers": [rex],
                "ownedBy": {"computer": "laptop", "reach": reach, "group": "g"}}),
        );
    }

    #[tokio::test]
    async fn another_computers_group_is_read_while_that_one_is_there_and_says_why_when_it_is_not() {
        let mut app = elsewhere("here");
        assert!(app.to_read.contains("row"));
        app.width = super::super::Width::Wide;
        app.read_group();
        assert!(!app.to_read.contains("row"), "asked for once");
        let said =
            message("1", 7, "agent", &json!({"text": "The notes are left.", "final": true, "author": "rex@laptop"}));
        let mine = message("2", 8, "user", &json!({"text": "What else?", "fromComputer": "desk"}));
        app.on_msg(Msg::Reply(After::GroupRead("row".into()), Ok(json!({"entries": [said, mine]}))));
        let screen = shown(&mut app);
        for words in ["on laptop", "Rex", "The notes are left.", "From desk"] {
            assert!(screen.contains(words), "{words}: {screen}");
        }

        reached(&mut app, "away");
        let waits =
            message("3", 1 << 52, "user", &json!({"text": "Anyone?", "status": "queued", "waitsFor": "laptop"}));
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": waits})));
        let screen = shown(&mut app);
        assert!(screen.contains("laptop is away") && !screen.contains("The notes are left."), "{screen}");
        assert!(screen.contains("› Anyone?") && screen.contains("Waits for laptop"), "{screen}");
        assert!(!screen.contains("send now"), "nothing here can send it sooner: {screen}");

        // Back: read again, and what waits stays.
        reached(&mut app, "here");
        assert!(app.to_read.contains("row"));
        app.on_msg(Msg::Reply(After::GroupRead("row".into()), Ok(json!({"entries": []}))));
        assert_eq!(app.queued("row").len(), 1);
        assert!(app.chat("row").is_empty());
    }

    #[tokio::test]
    async fn a_group_read_again_undoes_nothing_that_came_while_it_was_asked_for() {
        let mut app = elsewhere("here");
        app.width = super::super::Width::Wide;
        let waits = |status: &str, removed: bool| {
            let data = json!({"text": "Anyone?", "status": status, "waitsFor": "laptop", "removed": removed});
            message("waits", 1 << 52, "user", &data)
        };
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": waits("queued", false)})));
        app.read_group();
        // It got there, and the answer came, while the page that still says it waits was on its way.
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": waits("cancelled", true)})));
        let answer = message("answer", 9, "agent", &json!({"text": "Here.", "final": true, "author": "rex@laptop"}));
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": answer})));
        let page = json!({"entries": [message("old", 7, "user", &json!({"text": "Hello"})), waits("queued", false)]});
        app.on_msg(Msg::Reply(After::GroupRead("row".into()), Ok(page)));
        assert!(app.queued("row").is_empty());
        let ids: Vec<&str> = app.chat("row").iter().filter(|e| !e.hidden()).map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["old", "answer"]);
    }

    #[tokio::test]
    async fn another_computers_group_is_not_edited_here() {
        let mut app = elsewhere("here");
        app.edit_bot();
        assert!(app.overlays.is_empty());
        assert_eq!(app.hint.map(|(words, _)| words).as_deref(), Some("This group is on laptop: change it there."));
    }

    #[tokio::test]
    async fn the_group_form_lists_the_bots_of_other_computers_and_sends_them_apart() {
        let mut app = test_app();
        app.groups_across = true;
        bot(&mut app, &json!({"id": "a", "name": "Ada"}));
        let rex = json!({"id": "rex@laptop", "name": "Rex", "computer": "laptop", "online": true, "cloud": false});
        app.new_group();
        app.on_msg(Msg::Reply(After::GroupBots, Ok(json!({"bots": [rex]}))));
        let screen = shown(&mut app);
        assert!(screen.contains("Rex") && screen.contains("On laptop"), "{screen}");
        for code in [KeyCode::Char(' '), KeyCode::Down, KeyCode::Char(' ')] {
            let Some(Overlay::Group(g)) = app.overlays.pop() else { panic!("the group form is open") };
            let g = app.group_key(g, KeyEvent::from(code)).expect("stays open");
            app.overlays.push(g);
        }
        assert!(shown(&mut app).contains("takes part once you allow it there"));
        let Some(Overlay::Group(g)) = app.overlays.pop() else { panic!("the group form is open") };
        assert_eq!(app.group_members(&g), json!({"members": ["a"], "remoteMembers": [{"id": "rex@laptop"}]}));
        assert_eq!(app.group_default_name(&g.members), "Ada, Rex");
    }
}
