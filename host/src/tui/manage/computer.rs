//! A bot's Computer page: the computer it lives on (the host this terminal is attached to) and whether it may use it,
//! then the user's other computers it may work on (`botComputers`). The cursor picks a line; the keys act on the
//! computer it belongs to: Space its switch, `f` / `s` / `u` Files, Shell, Use the computer, `a` adds a folder, `x`
//! removes a folder or stops a job. On this computer `b` / `t` / `d` are the bot's own browser: its switch, trying a
//! failed download again, deleting its data. `i` changes idle time and `r` changes sign-in reminders.
//! The apps' live picture of the screen isn't here: a terminal can't draw it.

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

use super::super::app::{After, App, Confirm, ConfirmAct, Editor, Overlay};
use super::super::l10n::{fill, tr};
use super::other_computers::{self, AddFolder, ComputerPage, Grant, Line};
use super::{Page, Reply, Scroll};
use crate::tui::view::{browser, computer_access};

/// The first host that lists other computers.
const OTHERS_SINCE: &str = "2.66.0";

impl App {
    /// A group has no computer page; the key does nothing on one.
    pub fn open_computer(&mut self) {
        let Some(bot) = self.bot().filter(|b| !b.group).map(|b| b.id.clone()) else { return };
        let mut page = ComputerPage::new(bot);
        if crate::compat::at_least(&self.host_version, OTHERS_SINCE) {
            self.list_computers(&mut page);
        } else {
            let needs = tr("{host} needs Codync {version} or newer.");
            page.error = Some(fill(&needs, &[("host", &self.host), ("version", OTHERS_SINCE)]));
        }
        self.overlays.push(Overlay::Computer(Box::new(page)));
    }

    fn list_computers(&self, page: &mut ComputerPage) {
        page.busy = true;
        self.sheet("botComputers", json!({"botId": page.bot}), Reply::BotComputers(page.bot.clone()));
    }

    /// What to know before a bot of this computer gets more on another one, when this is a cloud computer.
    pub fn cloud_warning(&self, page: &ComputerPage) -> Option<String> {
        let cloud = page.others.as_ref().is_some_and(|o| o.cloud);
        cloud.then(|| fill(&tr(crate::network::cloud::UNNAMED), &[("computer", &self.host)]))
    }

    /// A toggle: one that asks for more from a cloud computer waits for Enter on the warning.
    fn flip(&mut self, page: &mut ComputerPage, computer: &str, body: Value) {
        let warning = self.cloud_warning(page).filter(|_| other_computers::asks_more(&body));
        let Some(detail) = warning else { return self.set_computer(page, body) };
        self.overlays.push(Overlay::Confirm(Confirm {
            title: fill(&tr("Give a cloud computer access to {computer}?"), &[("computer", computer)]),
            detail,
            note: String::new(),
            button: "Allow",
            act: ConfirmAct::CloudAccess(body),
            scroll: Scroll::default(),
        }));
    }

    /// Enter on that warning: the change goes to the page under it.
    pub(in crate::tui) fn cloud_access_confirmed(&mut self, body: &Value) {
        let Some(Overlay::Computer(mut page)) = self.overlays.pop() else { return };
        self.set_computer(&mut page, body.clone());
        self.overlays.push(Overlay::Computer(page));
    }

    /// A change sent: its answer is the list again.
    fn set_computer(&self, page: &mut ComputerPage, body: Value) {
        page.busy = true;
        page.error = None;
        self.sheet("setBotComputer", body, Reply::BotComputers(page.bot.clone()));
    }

    pub(in crate::tui) fn computer_key(&mut self, mut page: Box<ComputerPage>, k: KeyEvent) -> Option<Overlay> {
        if let Some(add) = page.add.take() {
            page.add = self.add_folder_key(&mut page, add, k);
            return Some(Overlay::Computer(page));
        }
        if let Some(next) = Page::Computer.step(k) {
            self.open_page(next);
            return None;
        }
        let lines = page.lines().len();
        let line = page.line();
        match k.code {
            KeyCode::Esc | KeyCode::Char('q' | 'O') => return None,
            KeyCode::Down | KeyCode::Char('j') => page.cursor = (page.cursor + 1).min(lines.saturating_sub(1)),
            KeyCode::Up | KeyCode::Char('k') => page.cursor = page.cursor.saturating_sub(1),
            KeyCode::Char('n') if page.others.as_ref().is_some_and(|o| !o.in_network) => {
                self.open_network();
                return Some(Overlay::Computer(page));
            }
            KeyCode::Char(' ' | 'u') if line == Line::Own => self.switch_own(&page.bot),
            KeyCode::Char(c @ ('b' | 't' | 'd' | 'c' | 'i' | 'r')) if line == Line::Own => {
                if let Some(confirm) = self.browser_key(&page.bot, c) {
                    self.overlays.push(Overlay::Computer(page));
                    self.overlays.push(Overlay::Confirm(confirm));
                    return None;
                }
            }
            _ => {
                if let Some(i) = line.computer() {
                    self.other_key(&mut page, i, line, k);
                }
            }
        }
        Some(Overlay::Computer(page))
    }

    /// Use the computer for this one: only a computer that reports a screen offers it, as in the apps, and one that
    /// can't do it at all only lets it be turned off.
    fn switch_own(&mut self, bot: &str) {
        if self.screen.is_null() {
            return;
        }
        let on = self.bots.get(bot).is_some_and(|b| b.computer);
        if on || !computer_access::impossible(&self.screen) {
            self.call("updateBot", json!({"id": bot, "computer": !on}), After::Nothing);
        }
    }

    /// The bot's own browser: `b` turns it on or off, `t` tries its download again, `d` asks to delete what it
    /// keeps and `c` closes it.
    fn browser_key(&self, id: &str, key: char) -> Option<Confirm> {
        let on = self.bots.get(id).is_some_and(|b| b.browser);
        match key {
            'b' if on || browser::supported(&self.browser) => {
                self.call("updateBot", json!({"id": id, "browser": !on}), After::Nothing);
            }
            'i' | 'r' if on && self.browser["preferences"].is_object() => {
                let prefs = &self.browser["preferences"];
                let body = if key == 'i' {
                    json!({"idleMinutes": if prefs["idleMinutes"] == 30 { 10 } else { 30 }})
                } else {
                    json!({"botId": id, "reminders": !browser::reminds(prefs, id)})
                };
                self.call("browserPreferences", body, After::Nothing);
            }
            't' if on && browser::failed(&self.browser) => self.call("browserInstall", json!({}), After::Nothing),
            'c' => return self.confirm_browser_stop(id),
            'd' if on && !self.browser.is_null() => {
                let gone = tr(
                    "{name} is signed out of every site, and its cookies and downloads are deleted. This can't be undone.",
                );
                return Some(Confirm {
                    title: tr("Delete browser data?").into_owned(),
                    detail: fill(&gone, &[("name", &self.bots.get(id)?.name)]),
                    note: String::new(),
                    button: "Delete",
                    act: ConfirmAct::DeleteBrowserData(id.to_owned()),
                    scroll: Scroll::default(),
                });
            }
            _ => {}
        }
        None
    }

    pub(in crate::tui) fn confirm_browser_stop(&self, id: &str) -> Option<Confirm> {
        let current = browser::open(&self.browser, id)?;
        let mut names = Vec::new();
        let mut body = json!({"botId":id});
        for row in self.browser["open"].as_array()? {
            let chat = row["botId"].as_str()?;
            if chat != id && (current["ownerId"].is_null() || current["ownerId"] != row["ownerId"]) {
                continue;
            }
            names.push(browser::conversation(self, chat));
            if current["instance"].is_string() {
                body["instances"][chat] = row["instance"].clone();
            }
        }
        Some(Confirm {
            title: tr("Close all tabs?").into_owned(),
            detail: names.join(" · "),
            note: String::new(),
            button: "Close all tabs",
            act: ConfirmAct::StopBrowser(body),
            scroll: Scroll::default(),
        })
    }

    /// A key on another computer's lines: what it changes there, unless that computer can't be changed now.
    fn other_key(&mut self, page: &mut ComputerPage, i: usize, line: Line, k: KeyEvent) {
        let Some(other) = page.other(i).cloned() else { return };
        // Space is the computer's own switch: on a folder or a job it would take the whole computer away.
        let space = k.code == KeyCode::Char(' ') && !matches!(line, Line::Computer(_));
        if space || !matches!(k.code, KeyCode::Char(' ' | 'f' | 's' | 'b' | 'u' | 'a' | 'x')) {
            return;
        }
        if page.busy {
            self.flash("Wait for the last change to finish");
            return;
        }
        if let Some(why) = other.read_only() {
            self.flash(&why);
            return;
        }
        let bot = page.bot.clone();
        let name = other.name().to_owned();
        let grant = match k.code {
            KeyCode::Char(' ') if other.on() => return self.set_computer(page, other_computers::off(&bot, &other)),
            KeyCode::Char(' ' | 'a') => return page.add = Some(self.browse_folders(&bot, &other)),
            KeyCode::Char('x') => return self.remove_line(page, &other, line),
            KeyCode::Char('b') if other.sandbox_switch() => {
                return self.flip(page, &name, other_computers::sandbox_flipped(&bot, &other));
            }
            KeyCode::Char('b') if other.wanted().shell => {
                let why = tr(if other.row.sandbox_support.is_some() {
                    "{computer} can't run the sandbox: its commands run as its user, without one."
                } else {
                    "Codync on {computer} is too old for this"
                });
                return self.flash(&fill(&why, &[("computer", &name)]));
            }
            KeyCode::Char('b') => {
                return self.flash(&fill(&tr("Turn on Shell on {computer} first."), &[("computer", &name)]));
            }
            KeyCode::Char('f') => Grant::Files,
            KeyCode::Char('s') => Grant::Shell,
            _ => Grant::Screen,
        };
        if !other.on() {
            self.flash(&fill(&tr("Turn on {computer} first: Space, then a folder."), &[("computer", &name)]));
        } else if grant == Grant::Screen && !other.row.computer_use && !other.wanted().screen {
            self.flash(&fill(&tr("Set up Computer access on {computer} first."), &[("computer", &name)]));
        } else {
            self.flip(page, &name, other_computers::toggled(&bot, &other, grant));
        }
    }

    /// `x`: a folder leaves the list, or a job stops.
    fn remove_line(&mut self, page: &mut ComputerPage, other: &other_computers::Other, line: Line) {
        match line {
            Line::Folder(_, j) => {
                let mut folders = other.wanted().folders;
                if j < folders.len() {
                    folders.remove(j);
                    self.set_computer(page, other_computers::with_folders(&page.bot, other, &folders));
                }
            }
            Line::Job(_, j) => {
                let Some(job) = other.jobs.get(j) else { return };
                page.busy = true;
                let body = json!({"botId": page.bot, "computer": other.name(), "id": job.job});
                self.sheet("stopRemoteWork", body, Reply::RemoteJobStopped(page.bot.clone()));
            }
            Line::Own | Line::Computer(_) => self.flash("Select a folder or a job first"),
        }
    }

    /// Opens Add folder on `other`, listing the folders the bot may already pick from there.
    fn browse_folders(&self, bot: &str, other: &other_computers::Other) -> AddFolder {
        let granted = other.row.allowed.as_ref().is_some_and(|a| !a.folders.is_empty());
        if granted {
            self.browse(bot, other.name(), None);
        }
        AddFolder {
            computer: other.name().to_owned(),
            path: Editor::default(),
            folders: (!granted).then(Vec::new),
            cursor: None,
            error: None,
        }
    }

    fn browse(&self, bot: &str, computer: &str, path: Option<&str>) {
        let r = Reply::RemoteBrowse { bot: bot.to_owned(), computer: computer.to_owned() };
        self.sheet("remoteBrowse", json!({"botId": bot, "computer": computer, "path": path}), r);
    }

    /// A key in Add folder: ↑↓ pick a listed folder (none: the typed path), → opens it, ↵ adds it, esc goes back.
    fn add_folder_key(&mut self, page: &mut ComputerPage, mut add: AddFolder, k: KeyEvent) -> Option<AddFolder> {
        let listed = add.folders.as_ref().map_or(0, Vec::len);
        let picked = add.cursor.and_then(|i| add.folders.as_ref()?.get(i).cloned());
        match k.code {
            KeyCode::Esc => return None,
            KeyCode::Down if listed > 0 => add.cursor = Some(add.cursor.map_or(0, |i| (i + 1).min(listed - 1))),
            KeyCode::Up => add.cursor = add.cursor.and_then(|i| i.checked_sub(1)),
            KeyCode::Right | KeyCode::Tab if picked.is_some() => {
                let folder = picked.unwrap_or_default();
                self.browse(&page.bot, &add.computer, Some(&folder));
                add.path = Editor::with(&folder);
                (add.folders, add.cursor, add.error) = (None, None, None);
            }
            KeyCode::Enter => {
                let folder = picked.unwrap_or_else(|| add.path.text.trim().to_owned());
                if folder.is_empty() {
                    add.error = Some("Enter folder path".into());
                    return Some(add);
                }
                let other = page.others.as_ref().and_then(|o| o.computers.iter().find(|c| c.name() == add.computer))?;
                let mut folders = other.wanted().folders;
                if !folders.contains(&folder) {
                    folders.push(folder);
                }
                let body = other_computers::with_folders(&page.bot, other, &folders);
                self.set_computer(page, body);
                return None;
            }
            _ if add.cursor.is_none() => {
                add.path.key(k);
            }
            _ => {}
        }
        Some(add)
    }

    /// `botComputers` or `setBotComputer` answered for `bot`.
    pub(in crate::tui) fn bot_computers_listed(&mut self, bot: &str, res: Result<&Value, &str>) {
        for o in &mut self.overlays {
            let Overlay::Computer(page) = o else { continue };
            if page.bot != bot {
                continue;
            }
            match &res {
                Ok(v) => page.show(v),
                Err(e) => {
                    page.busy = false;
                    page.error = Some((*e).to_owned());
                }
            }
        }
        self.list_if_stale(bot);
    }

    /// `remoteBrowse` answered for Add folder on `computer`.
    pub(in crate::tui) fn remote_browsed(&mut self, bot: &str, computer: &str, res: Result<&Value, &str>) {
        for o in &mut self.overlays {
            let Overlay::Computer(page) = o else { continue };
            let Some(add) = page.add.as_mut().filter(|a| page.bot == bot && a.computer == computer) else { continue };
            match &res {
                Ok(v) => {
                    let folders = v["folders"].as_array().into_iter().flatten();
                    add.folders = Some(folders.filter_map(Value::as_str).map(str::to_owned).collect());
                }
                Err(e) => {
                    add.folders = Some(Vec::new());
                    add.error = Some((*e).to_owned());
                }
            }
        }
    }

    /// `stopRemoteWork` answered: the list again, or why it didn't stop.
    pub(in crate::tui) fn remote_job_stopped(&mut self, bot: &str, res: Result<(), String>) {
        let Some(i) = self.overlays.iter().position(|o| matches!(o, Overlay::Computer(p) if p.bot == bot)) else {
            return;
        };
        match res {
            Ok(()) => self.relist(i),
            Err(e) => {
                if let Overlay::Computer(page) = &mut self.overlays[i] {
                    page.busy = false;
                    page.error = Some(e);
                }
                self.list_if_stale(bot);
            }
        }
    }

    /// The `botComputers` event: an open page for that bot lists again, or once the call on its way answers (an Allow
    /// pressed there meanwhile isn't lost). The host tells only of a change, so a listing's own event ends after one.
    pub(in crate::tui) fn bot_computers_changed(&mut self, bot: &str) {
        let Some(i) = self.overlays.iter().position(|o| matches!(o, Overlay::Computer(p) if p.bot == bot)) else {
            return;
        };
        if let Overlay::Computer(page) = &mut self.overlays[i]
            && page.busy
        {
            page.stale = true;
            return;
        }
        self.relist(i);
    }

    /// The open page for `bot`, its call answered, lists again when an event came meanwhile.
    fn list_if_stale(&mut self, bot: &str) {
        let Some(i) = self.overlays.iter().position(|o| matches!(o, Overlay::Computer(p) if p.bot == bot && p.stale))
        else {
            return;
        };
        if let Overlay::Computer(page) = &mut self.overlays[i] {
            page.stale = false;
        }
        self.relist(i);
    }

    /// The Computer page at `overlays[i]` lists its computers again.
    fn relist(&mut self, i: usize) {
        let Overlay::Computer(mut page) = self.overlays.remove(i) else { return };
        self.list_computers(&mut page);
        self.overlays.insert(i, Overlay::Computer(page));
    }
}

#[cfg(test)]
mod tests {
    use super::super::other_computers::tests::row;
    use super::*;
    use crate::tui::app::{Bot, next_request, recording_host, test_app};
    use crate::tui::net::Client;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use serde_json::json;

    #[tokio::test]
    async fn o_opens_a_bots_computer_page_and_shift_arrows_leave_it() {
        let mut app = test_app();
        for (id, kind) in [("b", "bot"), ("g", "group")] {
            app.bots.insert(id.into(), Bot::parse(&json!({"id": id, "name": id, "kind": kind})).expect("a bot"));
        }
        app.selected = Some("g".into());
        app.on_key(KeyEvent::from(KeyCode::Char('O')));
        assert!(app.overlays.is_empty(), "a group has no computer page");
        app.selected = Some("b".into());
        app.on_key(KeyEvent::from(KeyCode::Char('O')));
        assert!(matches!(app.overlays.last(), Some(Overlay::Computer(p)) if p.bot == "b"));
        app.on_key(KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT));
        assert!(matches!(app.overlays.as_slice(), [Overlay::Details(_)]), "in place of the Computer page");
        app.on_key(KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT));
        assert!(matches!(app.overlays.as_slice(), [Overlay::Computer(_)]));
        app.on_key(KeyEvent::from(KeyCode::Esc));
        assert!(app.overlays.is_empty());
    }

    fn page(app: &App) -> &ComputerPage {
        let Some(Overlay::Computer(p)) = app.overlays.last() else { panic!("the Computer page is open") };
        p
    }

    fn press(app: &mut App, c: char) {
        app.on_key(KeyEvent::from(KeyCode::Char(c)));
    }

    /// A page for bot `b` on a host that lists other computers, answered with `computers`.
    async fn listed(computers: Value) -> (App, tokio::sync::mpsc::UnboundedReceiver<String>) {
        let (base, mut requests) = recording_host().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new(&base, Some("token")), tx, String::new());
        app.host_version = OTHERS_SINCE.into();
        app.bots.insert("b".into(), Bot::parse(&json!({"id": "b", "name": "B"})).expect("a bot"));
        app.selected = Some("b".into());
        press(&mut app, 'O');
        assert!(next_request(&mut requests).await.contains(r#""botId":"b""#), "it lists the bot's computers");
        app.bot_computers_listed("b", Ok(&json!({"inNetwork": true, "computers": computers})));
        (app, requests)
    }

    #[tokio::test]
    async fn b_turns_the_sandbox_off_only_beside_shell_on_a_computer_that_runs_it() {
        let shell = json!({"files": true, "shell": true, "screen": false, "folders": ["/srv/app"]});
        let mut vps = row("vps", shell, Value::Null);
        vps["sandboxSupport"] = "full".into();
        let mut old =
            row("desk", json!({"files": true, "shell": true, "screen": false, "folders": ["/w"]}), Value::Null);
        old["computerId"] = "id-desk".into();
        let (mut app, mut requests) = listed(json!([old, vps])).await;
        press(&mut app, 'j');
        press(&mut app, 'b');
        assert!(!page(&app).busy, "an older computer can't take the switch");
        for _ in 0..2 {
            press(&mut app, 'j');
        }
        assert_eq!(page(&app).line(), Line::Computer(1));
        press(&mut app, 'b');
        let sent = next_request(&mut requests).await;
        assert!(sent.contains("setBotComputer") && sent.contains(r#""sandbox":"off""#), "{sent}");
    }

    #[tokio::test]
    async fn on_a_cloud_computer_a_toggle_turned_on_waits_for_allow_on_the_warning() {
        let granted = json!({"files": true, "shell": false, "screen": false, "folders": ["/srv/app"]});
        let laptop = row("laptop", granted, Value::Null);
        let (mut app, mut requests) = listed(json!([laptop])).await;
        app.host = "box".into();
        app.bot_computers_listed("b", Ok(&json!({"inNetwork": true, "cloud": true, "computers": [laptop]})));
        press(&mut app, 'j');
        press(&mut app, 's');
        let Some(Overlay::Confirm(c)) = app.overlays.last() else { panic!("it warns first") };
        assert!(c.title.contains("laptop") && c.detail.starts_with("box is a cloud computer"), "{}", c.detail);
        app.on_key(KeyEvent::from(KeyCode::Esc));
        assert!(!page(&app).busy, "nothing was asked for");
        press(&mut app, 's');
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(page(&app).busy);
        assert!(next_request(&mut requests).await.contains(r#""shell":true"#));
        // Taking away needs no word.
        app.bot_computers_listed("b", Ok(&json!({"inNetwork": true, "cloud": true, "computers": [laptop]})));
        press(&mut app, 'f');
        assert!(next_request(&mut requests).await.contains(r#""files":false"#));
    }

    #[tokio::test]
    async fn the_keys_change_the_picked_computer_with_only_what_moves() {
        let granted = json!({"files": true, "shell": false, "screen": false, "folders": ["/srv/app"]});
        let mut vps = row("vps", granted, Value::Null);
        vps["jobs"] = json!([{"job": "j1", "command": "npm run dev", "running": true, "started": 1}]);
        let (mut app, mut requests) = listed(json!([vps])).await;
        press(&mut app, 'j');
        assert_eq!(page(&app).line(), Line::Computer(0));
        press(&mut app, 's');
        let sent = next_request(&mut requests).await;
        assert!(sent.contains("setBotComputer") && sent.contains(r#""shell":true"#) && sent.contains(r#""on":true"#));
        assert!(!sent.contains("files"), "only the toggle that changes: {sent}");
        assert!(page(&app).busy);
        press(&mut app, 'f');
        assert!(page(&app).busy, "a second change waits for the first");

        app.bot_computers_listed("b", Ok(&json!({"inNetwork": true, "computers": [vps]})));
        press(&mut app, 'u');
        assert!(!page(&app).busy, "Use the computer waits for computer access there");
        press(&mut app, 'j');
        assert_eq!(page(&app).line(), Line::Folder(0, 0));
        press(&mut app, ' ');
        assert!(!page(&app).busy, "Space on a folder never turns the computer off");
        press(&mut app, 'x');
        let sent = next_request(&mut requests).await;
        assert!(sent.contains(r#""folders":[]"#), "the folder leaves the list: {sent}");
        app.bot_computers_listed("b", Ok(&json!({"inNetwork": true, "computers": [vps]})));
        press(&mut app, 'j');
        assert_eq!(page(&app).line(), Line::Job(0, 0));
        press(&mut app, 'x');
        let sent = next_request(&mut requests).await;
        assert!(sent.contains("stopRemoteWork") && sent.contains(r#""id":"j1""#), "{sent}");
        app.remote_job_stopped("b", Ok(()));
        assert!(next_request(&mut requests).await.contains("botComputers"), "the list again");
        app.bot_computers_listed("b", Ok(&json!({"inNetwork": true, "computers": [vps]})));
        page_cursor(&mut app, 1);
        press(&mut app, ' ');
        let sent = next_request(&mut requests).await;
        assert!(sent.contains(r#""on":false"#), "Space turns it off: {sent}");
    }

    fn page_cursor(app: &mut App, to: usize) {
        if let Some(Overlay::Computer(p)) = app.overlays.last_mut() {
            p.cursor = to;
        }
    }

    #[tokio::test]
    async fn turning_a_computer_on_picks_its_first_folder() {
        let (mut app, mut requests) = listed(json!([row("vps", Value::Null, Value::Null)])).await;
        press(&mut app, 'j');
        press(&mut app, 's');
        assert!(page(&app).add.is_none(), "a toggle waits for the switch");
        press(&mut app, ' ');
        let add = page(&app).add.as_ref().expect("Add folder opens");
        assert_eq!(add.folders.as_deref(), Some(&[][..]), "nothing granted to browse yet: the path is typed");
        for c in "/srv/app".chars() {
            press(&mut app, c);
        }
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let sent = next_request(&mut requests).await;
        assert!(sent.contains(r#""folders":["/srv/app"]"#) && sent.contains(r#""files":true"#), "{sent}");
        assert!(page(&app).add.is_none());
    }

    #[tokio::test]
    async fn add_folder_browses_the_granted_folders_and_adds_the_picked_one() {
        let granted = json!({"files": true, "shell": false, "screen": false, "folders": ["/srv"]});
        let (mut app, mut requests) = listed(json!([row("vps", granted, Value::Null)])).await;
        press(&mut app, 'j');
        press(&mut app, 'a');
        assert!(next_request(&mut requests).await.contains("remoteBrowse"));
        app.remote_browsed("b", "vps", Ok(&json!({"folders": ["/srv"]})));
        app.on_key(KeyEvent::from(KeyCode::Down));
        app.on_key(KeyEvent::from(KeyCode::Right));
        let sent = next_request(&mut requests).await;
        assert!(sent.contains(r#""path":"/srv""#), "it opens the picked folder: {sent}");
        app.remote_browsed("b", "vps", Ok(&json!({"folders": ["/srv/app", "/srv/tools"]})));
        app.on_key(KeyEvent::from(KeyCode::Down));
        app.on_key(KeyEvent::from(KeyCode::Down));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let sent = next_request(&mut requests).await;
        assert!(sent.contains(r#""folders":["/srv","/srv/tools"]"#), "{sent}");
        assert!(!sent.contains("files"), "already on: only the folders change");
    }

    #[tokio::test]
    async fn an_away_or_old_computer_is_read_only_and_no_network_links_the_network_page() {
        let mut away = row("vps", json!({"files": true, "shell": false, "screen": false, "folders": []}), Value::Null);
        away["online"] = false.into();
        let mut old = row("desk", Value::Null, Value::Null);
        old["reach"] = "tooOld".into();
        let (mut app, _requests) = listed(json!([away, old])).await;
        for (to, key) in [(1, 'f'), (2, ' ')] {
            page_cursor(&mut app, to);
            press(&mut app, key);
            assert!(!page(&app).busy && page(&app).add.is_none(), "nothing is sent");
        }
        app.bot_computers_listed("b", Ok(&json!({"inNetwork": false, "computers": []})));
        press(&mut app, 'n');
        assert!(matches!(app.overlays.last(), Some(Overlay::Network(_))), "n opens the Network page");
    }

    #[tokio::test]
    async fn a_computer_that_cant_be_used_only_lets_its_switch_turn_off() {
        let (mut app, mut requests) = listed(json!([])).await;
        app.screen = json!({"platform": "linux", "capabilities": [
            {"feature": "computerUse", "level": "unsupported", "reason": "noDisplay"},
        ]});
        assert_eq!(page(&app).line(), Line::Own);
        press(&mut app, ' ');
        app.bots.insert("b".into(), Bot::parse(&json!({"id": "b", "name": "B", "computer": true})).expect("a bot"));
        press(&mut app, ' ');
        let sent = next_request(&mut requests).await;
        assert!(sent.contains("updateBot") && sent.contains(r#""computer":false"#), "only off is sent: {sent}");
    }

    #[tokio::test]
    async fn idle_time_goes_to_the_computer_and_reminders_to_just_the_selected_bot() {
        let (mut app, mut requests) = listed(json!([])).await;
        app.bots.insert("b".into(), Bot::parse(&json!({"id": "b", "name": "B", "browser": true})).expect("a bot"));
        app.browser = json!({"supported": true, "setup": {"state": "ready"}});
        press(&mut app, 'r'); // An older host does not offer these controls.
        app.browser["preferences"] = json!({"idleMinutes":10,"mutedBots":["b"]});
        press(&mut app, 'i');
        let idle = next_request(&mut requests).await;
        assert!(idle.contains("browserPreferences") && idle.contains(r#""idleMinutes":30"#) && !idle.contains("botId"));
        press(&mut app, 'r');
        let reminders = next_request(&mut requests).await;
        assert!(reminders.contains(r#""reminders":true"#) && reminders.contains(r#""botId":"b""#));
    }

    #[tokio::test]
    async fn b_switches_the_bots_browser_and_d_asks_before_its_data_goes() {
        let (mut app, mut requests) = listed(json!([])).await;
        press(&mut app, 'b');
        app.browser = json!({"supported": true, "setup": {"state": "ready"}});
        app.bots.insert("b".into(), Bot::parse(&json!({"id": "b", "name": "B", "browser": true})).expect("a bot"));
        press(&mut app, 't');
        press(&mut app, 'd');
        assert!(matches!(app.overlays.last(), Some(Overlay::Confirm(c)) if c.detail.starts_with("B is signed out")));
        app.overlays.pop();
        press(&mut app, 'b');
        let sent = next_request(&mut requests).await;
        assert!(sent.contains("updateBot") && sent.contains(r#""browser":false"#), "the first thing sent: {sent}");
    }

    #[tokio::test]
    async fn an_event_lists_again_and_one_during_a_call_waits_for_its_answer() {
        let (mut app, mut requests) = listed(json!([])).await;
        app.bot_computers_changed("other");
        assert!(!page(&app).busy, "another bot's");
        app.bot_computers_changed("b");
        assert!(next_request(&mut requests).await.contains("botComputers"), "right after an answer too");
        // An Allow pressed there while that listing is on its way.
        app.bot_computers_changed("b");
        assert!(page(&app).stale, "kept for when the call answers");
        app.bot_computers_listed("b", Err("vps refused: no grant"));
        assert_eq!(page(&app).error.as_deref(), Some("vps refused: no grant"), "the host's words");
        assert!(page(&app).busy && !page(&app).stale, "it lists again");
        assert!(next_request(&mut requests).await.contains("botComputers"));
        app.bot_computers_listed("b", Ok(&json!({"inNetwork": true, "computers": []})));
        assert!(!page(&app).busy, "and stops there");
    }
}
