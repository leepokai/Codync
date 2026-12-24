//! A bot's memory, as in the other apps: what it knows about you (shared by your bots) and on its own, its notes,
//! its dream log, and Claude Code's own memory where the user kept it on. The user edits each `MEMORY.md` and the notes
//! here (`memory_edit`), brings in Claude Code's notes (`memory_import`), or tells the bot.

use super::super::app::{App, BothOn, Confirm, ConfirmAct, Overlay, OwnMemory};
use super::super::l10n::{fill, tr};
use super::memory_edit::{NoteRef, new_note_fields};
use super::s;
use super::{Import, Page, Reply, Scroll};
use crate::chat::memory::{DREAM_BATCH, DREAM_IDLE_MINUTES};
use crate::store::Fallback;
use codync_mem::files::MAIN;
use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Yours,
    Bot,
    /// Both layers' long-form files.
    Notes,
    Dreams,
    /// Claude Code's own memory (its `MEMORY.md`), read-only, where the user kept it on.
    Harness,
}

impl Section {
    /// The layer whose `MEMORY.md` the section shows: `Some(true)` the shared one.
    pub fn layer(self) -> Option<bool> {
        match self {
            Self::Yours => Some(true),
            Self::Bot => Some(false),
            Self::Notes | Self::Dreams | Self::Harness => None,
        }
    }

    const ALL: [Self; 5] = [Self::Yours, Self::Bot, Self::Notes, Self::Dreams, Self::Harness];

    pub fn label(self) -> &'static str {
        match self {
            Self::Yours => "About you",
            Self::Bot => "This bot",
            Self::Notes => "Notes",
            Self::Dreams => "Dreams",
            Self::Harness => "Claude Code",
        }
    }
}

pub struct MemorySheet {
    pub bot: String,
    /// The host's `memory` reply.
    pub view: Option<Value>,
    pub section: Section,
    /// Each layer's `MEMORY.md` as `memoryFile` answered, the bot's own then the shared one (index: `shared`).
    pub main: [Option<Value>; 2],
    /// The row picked in the section's list.
    pub cursor: usize,
    /// The scroll of the text shown: a `MEMORY.md`, the open note, or Claude Code's memory.
    pub scroll: Scroll,
    pub mode: MemoryMode,
    pub error: Option<String>,
    pub busy: bool,
}

pub enum MemoryMode {
    Browse,
    /// One note: what it holds (`detail`, once fetched), or its versions with the one picked (`history`).
    File {
        name: String,
        shared: bool,
        detail: Option<Value>,
        history: Option<usize>,
    },
    /// Claude Code's notes to bring in.
    Import(Import),
}

impl MemorySheet {
    pub fn body(&self) -> Value {
        json!({"botId": self.bot})
    }

    /// The note sheet's fetch, when one is open.
    pub fn file_body(&self) -> Option<Value> {
        match &self.mode {
            MemoryMode::File { name, shared, .. } => Some(json!({"botId": self.bot, "file": name, "shared": shared})),
            MemoryMode::Browse | MemoryMode::Import(_) => None,
        }
    }

    /// The current section's rows: notes (deleted ones left out) or dream runs; the other sections only show text.
    pub fn rows(&self) -> Vec<Value> {
        let Some(view) = &self.view else { return Vec::new() };
        match self.section {
            Section::Dreams => view["dreams"].as_array().cloned().unwrap_or_default(),
            Section::Notes => {
                // This bot's own first, then the shared ones; each layer as a tree.
                let mut rows = Vec::new();
                for (layer, shared) in [("bot", false), ("yours", true)] {
                    let mut files: Vec<Value> = view["files"][layer]["files"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|f| f["deleted"] != true)
                        .cloned()
                        .collect();
                    files.sort_by_cached_key(|f| tree_key(&s(f, "name")));
                    rows.extend(files.into_iter().map(|mut f| {
                        f["shared"] = shared.into();
                        f
                    }));
                }
                rows
            }
            Section::Yours | Section::Bot | Section::Harness => Vec::new(),
        }
    }

    /// Takes a fresh `memory` reply, keeping the cursor on the row it was on: notes and dreams come and go.
    pub fn show(&mut self, view: Value) {
        let key = |row: &Value| json!([row["id"], row["name"], row["shared"]]);
        let was = self.rows().get(self.cursor).map(key);
        self.view = Some(view);
        if !self.sections().contains(&self.section) {
            // Claude Code's memory was just turned off.
            self.section = Section::Bot;
            self.scroll = Scroll::default();
        }
        let rows = self.rows();
        self.cursor = was
            .and_then(|k| rows.iter().position(|row| key(row) == k))
            .unwrap_or_else(|| self.cursor.min(rows.len().saturating_sub(1)));
    }

    /// Sections worth showing: Claude Code's memory only when it is kept on.
    pub fn sections(&self) -> Vec<Section> {
        let harness = self.view.as_ref().is_some_and(|v| v["projectMemory"].is_object());
        Section::ALL.into_iter().filter(|s| *s != Section::Harness || harness).collect()
    }

    /// Back to the section's page, at the row it was on.
    pub(super) fn browse(&mut self) {
        self.mode = MemoryMode::Browse;
        self.scroll = Scroll::default();
    }

    fn step(&mut self, by: isize) {
        let sections = self.sections();
        let at = sections.iter().position(|s| *s == self.section).unwrap_or(0);
        self.section = sections[at.saturating_add_signed(by).min(sections.len() - 1)];
        self.cursor = 0;
        self.scroll = Scroll::default();
    }
}

impl App {
    pub fn open_memory(&mut self) {
        let Some(bot) = self.bot().filter(|b| !b.group).map(|b| b.id.clone()) else {
            self.flash("A group has no memory of its own");
            return;
        };
        let m = MemorySheet {
            bot: bot.clone(),
            view: None,
            section: Section::Bot,
            main: [None, None],
            cursor: 0,
            scroll: Scroll::default(),
            mode: MemoryMode::Browse,
            error: None,
            busy: true,
        };
        self.sheet("memory", m.body(), Reply::Memory(bot));
        self.overlays.push(Overlay::Memory(m));
    }

    /// The name of the bot's harness as the agent list gives it ("Claude Code").
    pub fn harness_name(&self, bot: &str) -> String {
        self.bots.get(bot).map(|b| self.agent_name(&b.backend)).unwrap_or_default()
    }

    /// Reads both layers' `MEMORY.md`, along with every `memory` reply.
    pub(in crate::tui) fn fetch_main_memory(&self, bot: &str) {
        for shared in [false, true] {
            let body = json!({"botId": bot, "file": MAIN, "shared": shared});
            self.sheet("memoryFile", body, Reply::MemoryMain(bot.to_owned()));
        }
    }

    /// A bot's memory changed somewhere (its `memoryRev` moved): an open sheet fetches it again.
    pub(in crate::tui) fn memory_moved(&mut self, bot: &Value) {
        let mut stale = Vec::new();
        for o in &self.overlays {
            if let Overlay::Memory(m) = o
                && bot["id"] == m.bot.as_str()
                && m.view.as_ref().is_some_and(|v| v["memoryRev"] != bot["memoryRev"])
            {
                stale.push(m.bot.clone());
            }
        }
        for id in stale {
            self.sheet("memory", json!({"botId": id}), Reply::Memory(id.clone()));
        }
    }

    pub(in crate::tui) fn memory_key(&mut self, mut m: MemorySheet, k: KeyEvent) -> Option<Overlay> {
        if !self.edits_memory() && super::memory_edit::edit_key(&m, k.code) {
            let needs = tr("Editing memory needs Codync {version} on the computer");
            self.flash(&needs.replace("{version}", super::memory_edit::MEMORY_EDIT_SINCE));
            return Some(Overlay::Memory(m));
        }
        match &m.mode {
            MemoryMode::File { .. } => return self.note_key(m, k),
            MemoryMode::Import(_) => return Some(self.import_key(m, k)),
            MemoryMode::Browse => {}
        }
        if let Some(page) = Page::Memory.step(k) {
            self.open_page(page);
            return None;
        }
        let rows = m.rows();
        if m.scroll.rows_key(&mut m.cursor, rows.len(), k) {
            return Some(Overlay::Memory(m));
        }
        match k.code {
            KeyCode::Esc | KeyCode::Char('q' | 'M') => return None,
            // On a note `h` is its history; ← still goes to the section before.
            KeyCode::Char('h') if m.section == Section::Notes && !rows.is_empty() => {
                let note = &rows[m.cursor];
                self.open_note(&mut m, note, Some(0));
            }
            KeyCode::Tab | KeyCode::Right | KeyCode::Char('l') => self.step_section(&mut m, 1),
            KeyCode::BackTab | KeyCode::Left | KeyCode::Char('h') => self.step_section(&mut m, -1),
            KeyCode::Char('r') => {
                m.busy = true;
                self.sheet("memory", m.body(), Reply::Memory(m.bot.clone()));
            }
            KeyCode::Enter if m.section == Section::Notes => {
                if let Some(file) = rows.get(m.cursor) {
                    self.open_note(&mut m, file, None);
                }
            }
            KeyCode::Char('s') if !m.busy => {
                let shared = m.view.as_ref().is_some_and(|v| v["shared"] == true);
                m.busy = true;
                self.sheet(
                    "updateBot",
                    json!({"id": m.bot, "sharedMemory": !shared}),
                    Reply::MemorySaved(m.bot.clone()),
                );
            }
            KeyCode::Char('m') if !m.busy => return self.harness_memory_key(m),
            KeyCode::Char('p') if !m.busy && m.section == Section::Yours => return Some(self.person_switch(m)),
            KeyCode::Char('c') if !m.busy && m.section == Section::Bot => return self.codync_switch(m),
            KeyCode::Char('g' | 'd' | 'e' | 'i' | 'b') if !m.busy && m.section == Section::Dreams => {
                self.dream_setting(&mut m, k.code);
            }
            KeyCode::Char('I') if m.section == Section::Bot => self.open_import(&mut m),
            KeyCode::Char('e') => {
                if let Some(shared) = m.section.layer() {
                    self.fetch_to_edit(&m.bot, MAIN, shared);
                } else if let Some(note) = rows.get(m.cursor).filter(|_| m.section == Section::Notes) {
                    return self.note_action(m, k.code, NoteRef::of(note, "name"));
                }
            }
            KeyCode::Char('n') if m.section == Section::Notes => {
                return self.edit_over(new_note_fields(&m.bot, false), m);
            }
            KeyCode::Char('N')
                if m.section == Section::Notes && m.view.as_ref().is_some_and(|v| v["shared"] == true) =>
            {
                return self.edit_over(new_note_fields(&m.bot, true), m);
            }
            KeyCode::Char('R' | 'x') if m.section == Section::Notes => {
                if let Some(note) = rows.get(m.cursor).map(|f| NoteRef::of(f, "name")) {
                    return self.note_action(m, k.code, note);
                }
            }
            _ => {}
        }
        Some(Overlay::Memory(m))
    }

    /// Opens a note to read, or on its versions (`history`).
    fn open_note(&self, m: &mut MemorySheet, file: &Value, history: Option<usize>) {
        m.mode = MemoryMode::File { name: s(file, "name"), shared: file["shared"] == true, detail: None, history };
        m.scroll = Scroll::default();
        if let Some(body) = m.file_body() {
            self.sheet("memoryFile", body, Reply::MemoryFile(m.bot.clone()));
        }
    }

    /// `p`: remembering things about the user on or off.
    fn person_switch(&mut self, mut m: MemorySheet) -> Overlay {
        if let Some(bot) = self.bots.get(&m.bot) {
            let patch = json!({"id": m.bot, "rememberPerson": !bot.remember_person});
            self.save_bot(&mut m, patch);
        }
        Overlay::Memory(m)
    }

    /// `c`: Codync's own memory, only beside the harness's.
    fn codync_switch(&mut self, mut m: MemorySheet) -> Option<Overlay> {
        let Some(bot) = self.bots.get(&m.bot) else { return Some(Overlay::Memory(m)) };
        if bot.harness_memory != Some(OwnMemory::Switch(true)) {
            return Some(Overlay::Memory(m));
        }
        if !bot.codync_memory {
            // Back on beside the harness's own: both memories, so it asks first.
            return self.ask_both_on(m, tr("Turn on Codync's memory?").into_owned(), BothOn::Codync);
        }
        let patch = json!({"id": m.bot, "codyncMemory": false});
        self.save_bot(&mut m, patch);
        Some(Overlay::Memory(m))
    }

    /// Saves a change to the bot's memory settings; the sheet waits for it.
    fn save_bot(&self, m: &mut MemorySheet, patch: Value) {
        m.busy = true;
        self.sheet("updateBot", patch, Reply::MemorySaved(m.bot.clone()));
    }

    /// `g`, `d`, `e`, `i`, `b`: dreaming's next agent (the bot's, then each agent on its first login), model (the
    /// fixed agent's, else the rule), the model for the bot's agent under Per agent, quiet time or messages a run.
    /// Nothing while Codync's memory is off, as the bot doesn't dream.
    fn dream_setting(&mut self, m: &mut MemorySheet, key: KeyCode) {
        let Some(bot) = self.bots.get(&m.bot).filter(|b| b.codync_memory) else { return };
        let agent = codync_agent::backends::agent_id(&bot.backend).to_owned();
        let patch = match key {
            KeyCode::Char('g') => {
                let own = (bot.backend.as_str(), bot.login_profile.as_deref());
                let on = bot.dream_agent.as_ref().map_or(own.0, |agent| &agent.backend);
                let agents = self.step_agents(on).into_iter().map(|a| (self.first_login(&a), a)).collect();
                json!({"id": m.bot, "dreamAgent": next_dream_agent(bot.dream_agent.as_ref(), own, agents)})
            }
            KeyCode::Char('d') if bot.dream_agent.is_some() => {
                let mut step = bot.dream_agent.clone().unwrap_or_default();
                self.cycle_step_model(&mut step);
                json!({"id": m.bot, "dreamAgent": step})
            }
            KeyCode::Char('d') => {
                use crate::store::DreamModelRule::{Cheapest, PerAgent, Same};
                let rule = match bot.dream_model_rule {
                    Same => Cheapest,
                    Cheapest => PerAgent,
                    PerAgent => Same,
                };
                json!({"id": m.bot, "dreamModelRule": rule})
            }
            KeyCode::Char('e') => {
                if bot.dream_agent.is_some() || bot.dream_model_rule != crate::store::DreamModelRule::PerAgent {
                    return;
                }
                let (backend, login) = (bot.backend.clone(), bot.login_profile.clone());
                let mut models = bot.dream_models.clone();
                self.want_models(&backend, login.as_deref());
                let now = models.get(&agent).cloned().unwrap_or_default();
                // The empty choice, the agent's default in other lists, is the cheapest here: none named.
                let Some(next) = self.cycle_model(&backend, login.as_deref(), &now, 1) else { return };
                if next.is_empty() {
                    models.remove(&agent);
                } else {
                    models.insert(agent, next);
                }
                json!({"id": m.bot, "dreamModels": models})
            }
            KeyCode::Char('i') => {
                let now = bot.dream_idle_minutes.unwrap_or(DREAM_IDLE_MINUTES.into());
                json!({"id": m.bot, "dreamIdleMinutes": next(&IDLE_CHOICES, now)})
            }
            _ => {
                json!({"id": m.bot, "dreamBatch": next(&BATCH_CHOICES, bot.dream_batch.unwrap_or(DREAM_BATCH.into()))})
            }
        };
        self.save_bot(m, patch);
    }

    /// Moves to another section. Claude Code writes its notes outside Codync, so nothing moves `memoryRev`: its
    /// section reads them again on the way in.
    fn step_section(&mut self, m: &mut MemorySheet, by: isize) {
        m.step(by);
        if m.section == Section::Harness {
            m.busy = true;
            self.sheet("memory", m.body(), Reply::Memory(m.bot.clone()));
        }
    }

    /// `m`: turns the harness's own memory off, or asks first, saying what it costs, before turning it on.
    fn harness_memory_key(&mut self, mut m: MemorySheet) -> Option<Overlay> {
        match self.bots.get(&m.bot).and_then(|b| b.harness_memory) {
            Some(OwnMemory::Switch(true)) => {
                m.busy = true;
                self.sheet(
                    "updateBot",
                    json!({"id": m.bot, "harnessMemory": false}),
                    Reply::MemorySaved(m.bot.clone()),
                );
            }
            Some(OwnMemory::Switch(false)) => {
                let title = tr("Turn on {name}'s own memory?").replace("{name}", &self.harness_name(&m.bot));
                return self.ask_both_on(m, title, BothOn::Harness);
            }
            Some(OwnMemory::Shared) | None => {}
        }
        Some(Overlay::Memory(m))
    }

    /// Asks before turning on one memory beside the other, saying what having both costs.
    fn ask_both_on(&mut self, m: MemorySheet, title: String, turn_on: BothOn) -> Option<Overlay> {
        let c = Confirm {
            title,
            detail: tr("The bot may remember things twice, the two memories can disagree, and both take up room in its context.")
                .into_owned(),
            note: fill(
                &tr("Editing or forgetting something in Codync doesn't reach {name}'s own memory."),
                &[("name", &self.harness_name(&m.bot))],
            ),
            button: "Turn on",
            act: ConfirmAct::KeepBothMemories { bot: m.bot.clone(), turn_on },
            scroll: Scroll::default(),
        };
        self.overlays.push(Overlay::Memory(m));
        self.overlays.push(Overlay::Confirm(c));
        None
    }
}

/// A note's place in the tree: at each level folders come before files, each by name.
fn tree_key(name: &str) -> Vec<(bool, String)> {
    let mut parts = name.split('/').peekable();
    std::iter::from_fn(|| {
        let part = parts.next()?;
        Some((parts.peek().is_none(), part.to_owned()))
    })
    .collect()
}

/// Dreaming's quiet minutes and messages a run the apps offer, the host's defaults among them.
const IDLE_CHOICES: [u64; 5] = [5, 10, 20, 30, 60];
const BATCH_CHOICES: [u64; 5] = [5, 10, 15, 25, 40];

/// The choice after `now` in `choices`, round.
fn next(choices: &[u64], now: u64) -> u64 {
    choices.iter().copied().find(|c| *c > now).unwrap_or(choices[0])
}

/// Dreaming's agent after `now` (none: the bot's) in the bot's, then each of `agents` (with the login it starts on),
/// back to the bot's: on its cheapest model, the bot's own agent (`own`: it and its login) keeping its login.
fn next_dream_agent(
    now: Option<&Fallback>,
    own: (&str, Option<&str>),
    agents: Vec<(Option<String>, String)>,
) -> Option<Fallback> {
    let mut cycle = vec![None];
    cycle.extend(agents.into_iter().map(Some));
    let at = cycle.iter().position(|a| a.as_ref().map(|(_, id)| id) == now.map(|f| &f.backend)).unwrap_or(0);
    cycle.swap_remove((at + 1) % cycle.len()).map(|(first, backend)| {
        let login_profile = if backend == own.0 { own.1.map(str::to_owned) } else { first };
        let model = codync_agent::models_chain::cheapest_model(codync_agent::backends::agent_id(&backend));
        Fallback { backend, login_profile, model: model.map(str::to_owned), ..Fallback::default() }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn g_steps_dreamings_agent_through_the_agents_and_back_to_the_bots() {
        let agents = || vec![(None, "claude".to_owned()), (Some("c1".to_owned()), "codex".to_owned())];
        let own = ("claude", Some("work"));
        let first = next_dream_agent(None, own, agents()).expect("the first agent");
        assert_eq!(
            (first.backend.as_str(), first.login_profile.as_deref(), first.model.as_deref()),
            ("claude", Some("work"), Some("haiku")),
            "the bot's own agent keeps its login, on its cheapest model"
        );
        let second = next_dream_agent(Some(&first), own, agents()).expect("the next agent");
        assert_eq!(
            (second.backend.as_str(), second.login_profile.as_deref()),
            ("codex", Some("c1")),
            "its first login"
        );
        assert_eq!(next_dream_agent(Some(&second), own, agents()), None, "back to the bot's");
    }

    #[test]
    fn dream_settings_step_round_from_the_hosts_defaults() {
        assert_eq!(next(&IDLE_CHOICES, DREAM_IDLE_MINUTES.into()), 30);
        assert_eq!(next(&IDLE_CHOICES, 60), 5);
        assert_eq!(next(&BATCH_CHOICES, DREAM_BATCH.into()), 25);
        assert_eq!(next(&BATCH_CHOICES, 7), 10);
    }

    #[test]
    fn notes_list_folders_first_and_the_cursor_follows_its_note() {
        let view = |names: &[&str]| {
            let files: Vec<Value> = names.iter().map(|n| json!({"name": n})).collect();
            json!({"files": {"bot": {"files": files}}})
        };
        let mut m = MemorySheet {
            bot: "b".into(),
            view: Some(view(&["a.md", "z/b.md", "z/y/c.md"])),
            section: Section::Notes,
            main: [None, None],
            cursor: 2,
            scroll: Scroll::default(),
            mode: MemoryMode::Browse,
            error: None,
            busy: false,
        };
        let names = |m: &MemorySheet| m.rows().iter().map(|r| s(r, "name")).collect::<Vec<_>>();
        assert_eq!(names(&m), ["z/y/c.md", "z/b.md", "a.md"]);
        m.show(view(&["a.md", "b.md"]));
        assert_eq!(m.cursor, 0, "a.md was under the cursor");
        m.show(view(&[]));
        assert_eq!(m.cursor, 0, "gone: the cursor stays in range");
    }

    #[test]
    fn a_memory_change_keeps_an_open_notes_scroll_and_its_row() {
        let files = |names: [&str; 2]| json!({"files": {"bot": {"files": names.map(|n| json!({"name": n}))}}});
        let mut m = MemorySheet {
            bot: "b".into(),
            view: Some(files(["n", "z"])),
            section: Section::Notes,
            main: [None, None],
            cursor: 0,
            scroll: Scroll { top: Some(10), ..Scroll::default() },
            mode: MemoryMode::File { name: "n".into(), shared: false, detail: None, history: None },
            error: None,
            busy: false,
        };
        m.show(files(["a", "n"]));
        assert_eq!((m.cursor, m.scroll.top), (1, Some(10)), "the list keeps its row, the note its scroll");
    }

    #[test]
    fn turning_claude_codes_memory_off_leaves_its_section() {
        let layer = json!({"used": 1, "cap": 2});
        let mut m = MemorySheet {
            bot: "b".into(),
            view: Some(json!({"bot": layer, "projectMemory": {"path": "p", "text": "a\nb\nc\nd"}})),
            section: Section::Harness,
            main: [None, None],
            cursor: 0,
            scroll: Scroll { top: Some(3), ..Scroll::default() },
            mode: MemoryMode::Browse,
            error: None,
            busy: false,
        };
        m.show(json!({"bot": layer, "projectMemory": null}));
        assert_eq!((m.section, m.cursor, m.scroll.top), (Section::Bot, 0, None), "from its first line");
    }

    #[test]
    fn codyncs_memory_back_on_beside_the_harnesss_asks_first() {
        let mut app = crate::tui::app::test_app();
        let bot = json!({"id": "b", "name": "B", "backend": "claude", "harnessMemory": true, "codyncMemory": false});
        app.on_msg(crate::tui::app::Msg::Event(json!({"type": "bot", "bot": bot})));
        let sheet = MemorySheet {
            bot: "b".into(),
            view: None,
            section: Section::Bot,
            main: [None, None],
            cursor: 0,
            scroll: Scroll::default(),
            mode: MemoryMode::Browse,
            error: None,
            busy: false,
        };
        assert!(app.codync_switch(sheet).is_none());
        assert!(matches!(
            app.overlays.as_slice(),
            [Overlay::Memory(_), Overlay::Confirm(c)] if matches!(&c.act, ConfirmAct::KeepBothMemories { bot, turn_on: BothOn::Codync } if bot == "b")
        ));
    }

    #[tokio::test]
    async fn p_remembers_you_from_about_you_only() {
        let (base, mut requests) = crate::tui::app::recording_host().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(crate::tui::net::Client::new(&base, Some("token")), tx, String::new());
        let bot = json!({"id": "b", "name": "B", "backend": "claude", "rememberPerson": true});
        app.on_msg(crate::tui::app::Msg::Event(json!({"type": "bot", "bot": bot})));
        let sheet = |section| MemorySheet {
            bot: "b".into(),
            view: None,
            section,
            main: [None, None],
            cursor: 0,
            scroll: Scroll::default(),
            mode: MemoryMode::Browse,
            error: None,
            busy: false,
        };
        let p = KeyEvent::from(KeyCode::Char('p'));
        let Some(Overlay::Memory(m)) = app.memory_key(sheet(Section::Bot), p) else { panic!("the sheet stays") };
        assert!(!m.busy, "This bot has no p");
        let Some(Overlay::Memory(m)) = app.memory_key(sheet(Section::Yours), p) else { panic!("the sheet stays") };
        assert!(m.busy);
        let sent = crate::tui::app::next_request(&mut requests).await;
        assert!(sent.starts_with("POST /api/updateBot") && sent.contains(r#""rememberPerson":false"#), "{sent}");
    }
}
