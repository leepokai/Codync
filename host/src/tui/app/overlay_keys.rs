//! Keys in the pickers: go-to, actions and folders.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::json;

use crate::analytics::reported::{Reported, UnhideSource};

use super::super::l10n::tr;
use super::super::manage::{AnalyticsSheet, Reply, Scroll};
use super::{
    ACTIONS, Action, After, App, Bot, ConfirmAct, Dir, Editor, FILTERS, Field, FolderMode, FolderPicker, Goto,
    GotoItem, HelpSheet, Overlay, PairCode, contains, fuzzy,
};

impl App {
    pub fn goto_items(&self, g: &Goto) -> Vec<GotoItem> {
        let q = g.query.text.trim();
        let want = FILTERS[g.filter].1;
        let mut bots: Vec<&Bot> = self
            .bots
            .values()
            .filter(|b| !b.conversation)
            .filter(|b| want.is_none_or(|m| b.roster_mark() == m))
            .filter(|b| {
                fuzzy(q, &[&b.name, &b.backend, &self.agent_name(&b.backend)])
                    || contains(q, &[&b.cwd, &b.last_message])
            })
            .collect();
        bots.sort_by(|a, b| {
            b.roster_mark()
                .priority()
                .cmp(&a.roster_mark().priority())
                .then(b.last_at.cmp(&a.last_at))
                .then(a.name.cmp(&b.name))
        });
        let mut items: Vec<GotoItem> = bots.into_iter().map(|b| GotoItem::Bot(b.id.clone())).collect();
        if want.is_none() {
            // First among the actions, so they show without scrolling past the long list.
            let unhide = tr("Unhide");
            let hidden = self.hidden_bots().into_iter().filter(|b| fuzzy(q, &[&b.name, "Unhide", unhide.as_ref()]));
            items.extend(hidden.map(|b| GotoItem::Unhide(b.id.clone())));
            items.extend(
                ACTIONS
                    .iter()
                    .filter(|(_, _, a)| *a != Action::ResetCredentials || self.credentials_reset)
                    .filter(|(_, _, a)| !matches!(a, Action::ThreadKeep(_)) || self.thread_keep_days.is_some())
                    .filter(|(_, _, a)| *a != Action::AutoResend || self.auto_resend.is_some())
                    .filter(|(label, _, a)| {
                        fuzzy(q, &[&super::palette_label(label, *a), &super::thread_keep::palette_english(label, *a)])
                    })
                    .map(|(_, _, a)| GotoItem::Action(*a)),
            );
        }
        items
    }

    fn run_action(&mut self, a: Action) {
        match a {
            Action::NewBot => self.new_bot(),
            Action::NewGroup => self.new_group(),
            Action::Market => self.open_market(),
            Action::Memory => self.open_memory(),
            Action::Details => self.open_details(),
            Action::Library => self.open_library(),
            Action::NewSession => self.ask_new_session(),
            Action::RefreshAgents => self.call("refreshBackends", json!({}), After::Backends),
            Action::Pair => self.open_pair(),
            Action::Network => self.open_network(),
            Action::McpAccess => self.open_mcp_access(),
            Action::Usage => self.overlays.push(Overlay::Usage(Scroll::default())),
            Action::CheckUpdate => self.call("checkHostUpdate", json!({}), After::Update),
            Action::Analytics => self.toggle_analytics(),
            Action::AutoOrder => self.toggle_auto_order(),
            Action::AutoResend => self.toggle_auto_resend(),
            Action::ThreadKeep(days) => self.set_thread_keep(days),
            Action::NotifyLevel(level) => self.pick_notification_level(level),
            Action::ComputerName => self.ask_computer_name(),
            Action::ResetCredentials => self.ask_reset_credentials(),
            Action::AboutAnalytics => self.overlays.push(Overlay::Analytics(AnalyticsSheet::default())),
            Action::Appearance(mode) => match super::super::appearance::select(mode) {
                Ok(()) => self.flash(&format!("{}: {}", tr("Appearance"), tr(mode.name()))),
                Err(error) => self.flash(&format!("{} {error}", tr("Couldn't save the changes."))),
            },
            Action::Language => {
                let title = super::super::l10n::cycle_language();
                self.flash(title.as_ref());
            }
            Action::ThinkingDetails => self.flash(if super::super::details::toggle() {
                "Thinking details on: > unfolds a working bot's steps"
            } else {
                "Thinking details off"
            }),
            Action::RoutineRuns => self.toggle_routine_runs(),
            Action::Keys => self.overlays.push(Overlay::Help(HelpSheet::default())),
        }
    }

    /// Show routine runs: this terminal's chats draw routines' run lines, or leave them out.
    fn toggle_routine_runs(&mut self) {
        let on = super::super::routine_runs::toggle();
        self.track(Reported::RoutineRunsShown { on });
        self.flash(if on { "Routine runs show in the chats" } else { "Routine runs hidden from the chats" });
    }

    pub(super) fn overlay_key(&mut self, k: KeyEvent) {
        let Some(top) = self.overlays.pop() else { return };
        let depth = self.overlays.len();
        let keep = match top {
            Overlay::Goto(g) => self.goto_key(g, k),
            Overlay::Help(HelpSheet { mut filter, mut scroll }) => match k.code {
                KeyCode::Esc => None,
                KeyCode::Char('?') if filter.text.is_empty() => None,
                KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown => {
                    scroll.key(k);
                    Some(Overlay::Help(HelpSheet { filter, scroll }))
                }
                _ => {
                    if k.code != KeyCode::Char('/') || !filter.text.is_empty() {
                        filter.key(k);
                    }
                    Some(Overlay::Help(HelpSheet { filter, scroll: Scroll::default() }))
                }
            },
            Overlay::Confirm(mut c) => match k.code {
                KeyCode::Enter => {
                    let changed = After::Sheet(Reply::Changed);
                    match &c.act {
                        ConfirmAct::Delete(id) => self.call("deleteBot", json!({"botId": id}), After::Nothing),
                        ConfirmAct::NewSession(id) => self.call("newSession", json!({"botId": id}), After::Nothing),
                        ConfirmAct::KeepBothMemories { bot, turn_on } => {
                            self.track(Reported::MemoryBothOnAnswered { confirmed: true });
                            self.call("updateBot", json!({"id": bot, turn_on.key(): true}), changed);
                        }
                        ConfirmAct::DeleteMemoryFile { .. } => self.memory_confirmed(&c.act),
                        ConfirmAct::DeleteRoutine(bot, id) => {
                            self.call("deleteRoutine", json!({"botId": bot, "id": id}), changed);
                        }
                        ConfirmAct::StopBrowser(body) => self.call("browserStop", body.clone(), After::Nothing),
                        ConfirmAct::DeleteBrowserData(bot) => {
                            self.call("browserDeleteData", json!({"botId": bot}), After::Nothing);
                        }
                        ConfirmAct::RotateRoutineKey(bot, id) => self.call(
                            "routineWebhook",
                            json!({"botId": bot, "id": id, "rotate": true}),
                            After::Sheet(Reply::Webhook),
                        ),
                        ConfirmAct::RemoveConnector(id) => {
                            self.call("removeConnector", json!({"id": id}), changed);
                            // Its page, under the question, goes with it.
                            if matches!(self.overlays.last(), Some(Overlay::Connector(p)) if p.id == *id) {
                                self.overlays.pop();
                            }
                        }
                        ConfirmAct::RemoveSkill(id) => self.call("removeSkill", json!({"id": id}), changed),
                        ConfirmAct::ResetCredentials => self.ask_delete_credentials(),
                        ConfirmAct::DeleteCredentials => {
                            self.call("resetCredentials", json!({}), After::CredentialsReset);
                        }
                        ConfirmAct::StopWork { bot, task } => self.stop_work(bot, task),
                        ConfirmAct::DeleteWorkflow(id) => {
                            self.call(
                                "deleteWorkflow",
                                json!({"id": id}),
                                After::Sheet(Reply::Workflow(super::super::manage::WorkflowReply::Deleted)),
                            );
                        }
                        ConfirmAct::CloudAccess(body) => self.cloud_access_confirmed(body),
                        ConfirmAct::AppsBare(id) => self.set_sandbox(id, &json!({"isolateApps": false})),
                        ConfirmAct::RejectWorkflowStep(id) => {
                            self.call("decideWorkflowStep", json!({"stepId": id, "approved": false}), changed);
                        }
                        ConfirmAct::Rewind { bot, entry } => self.rewind(bot, entry, false),
                    }
                    None
                }
                KeyCode::Char('f') if matches!(c.act, ConfirmAct::Rewind { .. }) => {
                    if let ConfirmAct::Rewind { bot, entry } = &c.act {
                        self.rewind(bot, entry, true);
                    }
                    None
                }
                KeyCode::Esc | KeyCode::Char('q') => {
                    if matches!(c.act, ConfirmAct::KeepBothMemories { .. }) {
                        self.track(Reported::MemoryBothOnAnswered { confirmed: false });
                    }
                    None
                }
                _ => {
                    c.scroll.key(k);
                    Some(Overlay::Confirm(c))
                }
            },
            Overlay::NewBot(n) => self.new_bot_key(n, k),
            Overlay::Folder(p) => self.folder_key(p, k),
            Overlay::Form(f) => self.form_key(f, k),
            Overlay::ProjectFiles(s) => self.project_files_key(s, k),
            Overlay::Group(g) => self.group_key(g, k),
            Overlay::Memory(m) => self.memory_key(m, k),
            Overlay::Thread(s) => self.thread_key(s, k),
            Overlay::Plan(p) => self.plan_key(p, k),
            Overlay::TaskWords(p) => self.task_words_key(p, k),
            Overlay::CutIn(c) => self.cut_in_key(c, k),
            Overlay::AllWork(p) => self.all_work_key(p, k),
            Overlay::DevServers(sheet) => self.dev_servers_key(sheet, k),
            Overlay::Details(l) => self.details_key(l, k),
            Overlay::Routine(f) => self.routine_key(f, k),
            Overlay::Computer(page) => self.computer_key(page, k),
            Overlay::Library(l) => self.library_key(l, k),
            Overlay::Gear(g) => self.gear_key(g, k),
            Overlay::Market(m) => self.market_key(m, k),
            Overlay::Agent(a) => self.agent_key(a, k),
            Overlay::Fields(f) => self.fields_key(f, k),
            Overlay::KeyImport(i) => self.key_import_key(i, k),
            Overlay::Skill(s) => self.skill_key(s, k),
            Overlay::Connector(p) => self.connector_key(p, k),
            Overlay::Analytics(s) => s.key(k),
            Overlay::Network(n) => self.network_key(n, k),
            Overlay::Mcp(s) => self.mcp_key(s, k),
            Overlay::WhatsNew(s) => s.key(k),
            Overlay::Kofi(s) => s.key(k),
            // A phone that scanned the code waits for this computer to let it in.
            o @ Overlay::Pair(_)
                if !self.pairing_requests.is_empty() && matches!(k.code, KeyCode::Char('y' | 'w' | 'n')) =>
            {
                self.decide_pairing(k.code);
                // Answering the last question closes a sheet opened only for it.
                (!(matches!(o, Overlay::Pair(PairCode::QuestionOnly)) && self.pairing_requests.is_empty())).then_some(o)
            }
            Overlay::Browsers { mut row, mut details } => {
                let rows = self.browser["open"].as_array().map_or(&[][..], Vec::as_slice);
                row = row.min(rows.len().saturating_sub(1));
                match k.code {
                    KeyCode::Esc if details.is_none() => return,
                    KeyCode::Esc => details = None,
                    KeyCode::Down | KeyCode::Char('j') => {
                        row = (row + 1).min(rows.len().saturating_sub(1));
                        details = None;
                    }
                    KeyCode::Up | KeyCode::Char('k') => {
                        row = row.saturating_sub(1);
                        details = None;
                    }
                    KeyCode::Char('t') if self.online && crate::tui::view::browser::failed(&self.browser) => {
                        self.call("browserInstall", json!({}), After::Nothing);
                    }
                    KeyCode::Char('c') if self.online => {
                        if let Some(confirm) =
                            rows.get(row).and_then(|r| self.confirm_browser_stop(r["botId"].as_str()?))
                        {
                            self.overlays.push(Overlay::Browsers { row, details });
                            self.overlays.push(Overlay::Confirm(confirm));
                            return;
                        }
                    }
                    KeyCode::Char('x') if self.online => {
                        if let (Some(r), Some((id, data))) = (rows.get(row), &details)
                            && r["botId"] == *id
                            && r["control"] == "bot"
                            && r["instance"].is_string()
                            && r["instance"] == data["instance"]
                            && let Some(tab) = data["tabs"][0]["id"].as_str()
                        {
                            self.call(
                                "browserCloseTab",
                                json!({"botId":id,"instance":r["instance"],"tab":tab}),
                                After::Nothing,
                            );
                            details = None;
                        }
                    }
                    KeyCode::Enter if self.online => {
                        if let Some(id) = rows.get(row).and_then(|r| r["botId"].as_str()) {
                            details = Some((id.to_owned(), json!(null)));
                            self.call("browserSession", json!({"botId": id}), After::BrowserDetails(id.to_owned()));
                        }
                    }
                    _ => {}
                }
                Some(Overlay::Browsers { row, details })
            }
            Overlay::Workflows(sheet) => self.workflows_key(*sheet, k),
            // A new code: after a failure, or in place of the one shown.
            o @ Overlay::Pair(PairCode::QuestionOnly) if k.code == KeyCode::Char('r') => Some(o),
            Overlay::Pair(_) if k.code == KeyCode::Char('r') => {
                self.request_pairing_code();
                Some(Overlay::Pair(PairCode::Loading))
            }
            Overlay::LeadAgent(_) if matches!(k.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q' | 'I')) => None,
            Overlay::LeadAgent(mut scroll) => {
                scroll.key(k);
                Some(Overlay::LeadAgent(scroll))
            }
            Overlay::Usage(scroll) => self.usage_key(scroll, k),
            Overlay::UsageChooser { row, moving } => self.usage_chooser_key(row, moving, k),
            o @ Overlay::Pair(_) => {
                if matches!(k.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q' | 'U' | 'P')) {
                    None
                } else {
                    Some(o)
                }
            }
        };
        if let Some(o) = keep {
            // Anything the handler opened stays on top of the overlay it came from.
            self.overlays.insert(depth.min(self.overlays.len()), o);
        }
    }

    fn goto_key(&mut self, mut g: Goto, k: KeyEvent) -> Option<Overlay> {
        let items_len = self.goto_items(&g).len();
        match k.code {
            KeyCode::Esc => return None,
            KeyCode::Tab => {
                g.filter = (g.filter + 1) % FILTERS.len();
                g.cursor = 0;
            }
            KeyCode::BackTab => {
                g.filter = (g.filter + FILTERS.len() - 1) % FILTERS.len();
                g.cursor = 0;
            }
            KeyCode::Down => g.cursor = (g.cursor + 1).min(items_len.saturating_sub(1)),
            KeyCode::Up => g.cursor = g.cursor.saturating_sub(1),
            KeyCode::Char('n' | 'j') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                g.cursor = (g.cursor + 1).min(items_len.saturating_sub(1));
            }
            KeyCode::Char('p') if k.modifiers.contains(KeyModifiers::CONTROL) => g.cursor = g.cursor.saturating_sub(1),
            KeyCode::Enter => {
                let items = self.goto_items(&g);
                match items.get(g.cursor) {
                    Some(GotoItem::Bot(id)) => {
                        let id = id.clone();
                        self.select(&id);
                        self.start_typing();
                    }
                    Some(GotoItem::Action(a)) => self.run_action(*a),
                    Some(GotoItem::Unhide(id)) => self.unhide_bot(id, UnhideSource::Palette),
                    None => {}
                }
                return None;
            }
            _ => {
                if g.query.key(k) {
                    g.cursor = 0;
                }
            }
        }
        Some(Overlay::Goto(g))
    }

    pub(in crate::tui) fn open_folder(&mut self, start: &str) {
        let request_id = uuid::Uuid::new_v4().to_string();
        self.overlays.push(Overlay::Folder(FolderPicker {
            request_id: request_id.clone(),
            mode: FolderMode::Recent,
            recent: vec![],
            remembers: false,
            busy: true,
            path: start.to_owned(),
            parent: None,
            dirs: vec![],
            query: Editor::default(),
            cursor: 0,
            error: None,
        }));
        let body = if start.is_empty() { json!({}) } else { json!({"path": start}) };
        self.call("listDirs", body, After::Dirs(request_id));
    }

    pub fn folder_matches(p: &FolderPicker) -> Vec<&Dir> {
        let items = if p.mode == FolderMode::Recent { &p.recent } else { &p.dirs };
        items.iter().filter(|d| fuzzy(&p.query.text, &[&d.name, &d.path])).collect()
    }

    fn folder_key(&mut self, mut p: FolderPicker, k: KeyEvent) -> Option<Overlay> {
        if k.code == KeyCode::Esc && p.mode != FolderMode::Path {
            return None;
        }
        if p.busy {
            return Some(Overlay::Folder(p));
        }
        if k.modifiers.contains(KeyModifiers::CONTROL) {
            match k.code {
                KeyCode::Char('r') => {
                    p.mode = FolderMode::Recent;
                    p.query.clear();
                    p.cursor = 0;
                }
                KeyCode::Char('b') => {
                    p.mode = FolderMode::Browse;
                    p.query.clear();
                    p.cursor = 0;
                }
                KeyCode::Char('l') => {
                    p.mode = FolderMode::Path;
                    p.query.clear();
                }
                _ => {
                    p.query.key(k);
                }
            }
            return Some(Overlay::Folder(p));
        }
        if p.mode == FolderMode::Path {
            match k.code {
                KeyCode::Esc => {
                    p.mode = FolderMode::Browse;
                    p.query.clear();
                }
                KeyCode::Enter if !p.query.text.trim().is_empty() => {
                    self.call("listDirs", json!({"path": p.query.text.trim()}), After::Dirs(p.request_id.clone()));
                    p.mode = FolderMode::Browse;
                    p.busy = true;
                }
                _ => {
                    p.query.key(k);
                }
            }
            return Some(Overlay::Folder(p));
        }
        let matches: Vec<Dir> = Self::folder_matches(&p).into_iter().cloned().collect();
        match k.code {
            KeyCode::Esc => return None,
            KeyCode::Down => p.cursor = (p.cursor + 1).min(matches.len().saturating_sub(1)),
            KeyCode::Up => p.cursor = p.cursor.saturating_sub(1),
            KeyCode::Right | KeyCode::Tab => {
                if let Some(d) = matches.get(p.cursor) {
                    self.call("listDirs", json!({"path": d.path}), After::Dirs(p.request_id.clone()));
                    p.mode = FolderMode::Browse;
                    p.busy = true;
                }
            }
            KeyCode::Left | KeyCode::Backspace if p.query.text.is_empty() => {
                if let Some(parent) = p.parent.clone() {
                    self.call("listDirs", json!({"path": parent}), After::Dirs(p.request_id.clone()));
                    p.mode = FolderMode::Browse;
                    p.busy = true;
                }
            }
            KeyCode::Enter | KeyCode::Char('.') if k.code == KeyCode::Enter || p.query.text.is_empty() => {
                let current = k.code == KeyCode::Char('.') || k.modifiers.contains(KeyModifiers::ALT);
                let chosen = if current {
                    p.path.clone()
                } else {
                    matches.get(p.cursor).map_or_else(String::new, |d| d.path.clone())
                };
                if !chosen.is_empty() {
                    // Older hosts still validate using their existing directory endpoint.
                    self.call(
                        if p.remembers { "selectWorkspace" } else { "listDirs" },
                        json!({"path": chosen}),
                        After::WorkspaceSelected(p.request_id.clone()),
                    );
                    p.busy = true;
                }
            }
            _ => {
                if p.query.key(k) {
                    p.cursor = 0;
                }
            }
        }
        Some(Overlay::Folder(p))
    }

    pub(super) fn folder_chosen(&mut self, path: String) {
        // The drive list (Windows) has no path of its own to use.
        if path.is_empty() {
            return;
        }
        if let Some(Overlay::Form(f)) = self.overlays.last()
            && f.current() == Field::SandboxFolders
        {
            let id = f.bot_id.clone();
            self.sandbox_folder_chosen(&id, &path);
            return;
        }
        if let Some(Overlay::Form(f)) = self.overlays.last_mut() {
            if f.projects.is_some() {
                f.add_project(path);
            } else {
                f.cwd = path;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Action, Bot, Editor, Goto, GotoItem, test_app};
    use crate::tui::{appearance::Appearance, l10n::set_language};
    use serde_json::json;

    #[tokio::test]
    async fn closing_a_browser_confirms_only_the_selected_bots_conversations() {
        let mut app = test_app();
        app.browser = json!({"open":[{"botId":"a","ownerId":"a","instance":"1"},{"botId":"b","ownerId":"a","instance":"2"},{"botId":"c","ownerId":"c","instance":"3"}]});
        let super::ConfirmAct::StopBrowser(body) = app.confirm_browser_stop("b").expect("stop confirmation").act else {
            panic!()
        };
        assert_eq!(body, json!({"botId":"b","instances":{"a":"1","b":"2"}}));
    }

    #[tokio::test]
    async fn leaving_a_browser_row_ignores_its_late_details() {
        use super::{After, KeyCode, KeyEvent, KeyModifiers, Overlay};
        use crate::tui::app::Msg;
        let mut app = test_app();
        app.online = true;
        app.browser = json!({"open": [{"botId":"a"}, {"botId":"b"}]});
        app.overlays.push(Overlay::Browsers { row: 0, details: Some(("a".into(), json!(null))) });
        app.overlay_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        app.on_msg(Msg::Reply(After::BrowserDetails("a".into()), Ok(json!({"open":true}))));
        assert!(matches!(app.overlays.last(), Some(Overlay::Browsers { row: 1, details: None })));
        app.overlay_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(app.overlays.len(), 0);
    }

    #[tokio::test]
    async fn the_finder_takes_the_words_it_shows_and_their_english() {
        set_language("zh-Hant");
        let mut app = test_app();
        app.backends = vec![json!({"id": "claude", "name": "Claude Code"})];
        let ada = json!({"id": "ada", "name": "Ada", "backend": "claude"});
        app.bots.insert("ada".into(), Bot::parse(&ada).expect("a bot with an id parses"));
        let found = |typed: &str| app.goto_items(&Goto { query: Editor::with(typed), filter: 0, cursor: 0 });
        assert!(found("claude code").iter().any(|i| matches!(i, GotoItem::Bot(id) if id == "ada")));
        for typed in ["外觀: 深色", "appearance: dark", "dark"] {
            let dark = |i: &GotoItem| matches!(i, GotoItem::Action(Action::Appearance(Appearance::Dark)));
            assert!(found(typed).iter().any(dark), "{typed}");
        }
    }

    #[tokio::test]
    async fn the_palette_offers_to_unhide_hidden_bots() {
        let mut app = test_app();
        for (id, hidden) in [("shown", false), ("hidden", true)] {
            let bot = Bot::parse(&json!({"id": id, "name": id, "hidden": hidden})).expect("a bot with an id parses");
            app.bots.insert(id.into(), bot);
        }
        let g = Goto { query: Editor::default(), filter: 0, cursor: 0 };
        let unhide: Vec<String> = app
            .goto_items(&g)
            .into_iter()
            .filter_map(|i| match i {
                GotoItem::Unhide(id) => Some(id),
                _ => None,
            })
            .collect();
        assert_eq!(unhide, ["hidden"]);
    }
}
