//! A bot's Sandbox in its settings form (`docs/features/codync-sandbox.md`): the bot's `sandbox` as the host sends it,
//! what holds it (`←/→` on its field), the folders it may change (`↵` adds, `x` removes) and whether outside apps'
//! threads stay isolated. Each change goes out at once with `setBotSandbox`, not on the form's save.

use crossterm::event::{KeyCode, KeyEvent};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{After, App, Bot, Confirm, ConfirmAct, Entry, FIELDS, Field, Form, Kind, Overlay, cycle};
use crate::sandbox::Network;
use crate::tui::l10n::{fill, tr};
use crate::tui::manage::Scroll;

/// What holds the bot, or what the user chose to.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Holder {
    Off,
    Codync,
    /// The agent's own sandbox.
    Agent,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BotSandbox {
    /// The user's choice, kept while the agent's own takes its place.
    pub hold: Holder,
    /// Threads outside apps start on it, at a level below Allow, run isolated.
    pub isolate_apps: bool,
    /// The agent's own whenever that is on, whatever the choice.
    pub in_effect: Holder,
    /// The agent's own sandbox; none for an agent without one.
    #[serde(default)]
    pub own: Option<Own>,
    /// Why Codync's can't be chosen for it here.
    #[serde(default)]
    pub unavailable: Option<Unavailable>,
    /// Why it can't hold an outside app's thread on it.
    #[serde(default)]
    pub apps_unavailable: Option<String>,
    #[serde(default)]
    pub folders: Vec<Folder>,
    /// Where it may connect to in Codync's sandbox; none from a host that can't limit it yet.
    #[serde(default)]
    pub network: Option<Network>,
    /// On the allowlist: what it may reach without asking.
    #[serde(default)]
    pub domains: Vec<String>,
    /// This computer's ports it may connect to where the network isn't open.
    #[serde(default)]
    pub local_ports: Vec<u16>,
    /// Why this computer can't limit the network.
    #[serde(default)]
    pub network_unavailable: Option<String>,
}

/// The networks in the order `←/→` walks them.
const NETWORKS: [Network; 3] = [Network::Open, Network::Allowlist, Network::ModelOnly];

/// As the apps name one.
pub fn network_label(network: Network) -> &'static str {
    match network {
        Network::Open => "Anywhere",
        Network::Allowlist => "Allowlist",
        Network::ModelOnly => "Model only",
    }
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Own {
    /// `on`, `off`, or `unknown` when its settings couldn't be read.
    pub state: String,
    /// What turned it on: the bot's `mode`, or the agent's `settings`.
    #[serde(default)]
    pub by: Option<String>,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Unavailable {
    pub text: String,
}

/// A folder it may change in Codync's sandbox.
#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub path: String,
    /// `own` (the bot's), `project`, or `added` by the user.
    pub kind: String,
    /// Why the sandbox keeps it read only all the same.
    #[serde(default)]
    pub refused: Option<String>,
}

impl BotSandbox {
    /// `null` (a group, an older host) or one this terminal can't read: none.
    pub fn parse(v: &Value) -> Option<Self> {
        serde_json::from_value(v.clone()).ok()
    }

    /// Always on while Codync's sandbox holds the bot itself.
    pub fn apps_locked(&self) -> bool {
        self.in_effect == Holder::Codync
    }

    pub fn apps_isolated(&self) -> bool {
        self.apps_locked() || self.isolate_apps
    }

    /// What holds the bot now, as the apps name it, on the agent named `agent`.
    pub fn label(&self, agent: &str) -> String {
        match self.in_effect {
            Holder::Off => tr("Off").into_owned(),
            Holder::Codync => tr("Codync sandbox").into_owned(),
            Holder::Agent => fill(&tr("{agent}'s own sandbox"), &[("agent", agent)]),
        }
    }

    /// Why the field's `←/→` can't pick another: the agent's own is on, or Codync's can't hold the bot here.
    pub fn fixed(&self, agent: &str) -> Option<String> {
        if let Some(own) = self.own.as_ref().filter(|own| own.state == "on") {
            let line = if own.by.as_deref() == Some("mode") {
                "Change this bot's mode first: in this one, {agent}'s own sandbox is on."
            } else {
                "Turn off {agent}'s own sandbox in its settings first."
            };
            return Some(fill(&tr(line), &[("agent", agent)]));
        }
        let unavailable = self.unavailable.as_ref().filter(|_| self.hold == Holder::Off)?;
        Some(tr(&fill("Not available here: {reason}", &[("reason", &unavailable.text)])).into_owned())
    }

    /// What the one in effect does.
    pub fn about(&self, agent: &str) -> String {
        let agent = [("agent", agent)];
        match self.in_effect {
            Holder::Off => tr("Can change every file your account can.").into_owned(),
            Holder::Codync => match &self.unavailable {
                Some(u) => tr(&fill("Not available here: {reason}", &[("reason", &u.text)])).into_owned(),
                None => tr("Holds the whole agent, its edit tools and MCP servers included. It can change only the folders below.")
                    .into_owned(),
            },
            Holder::Agent if self.own.as_ref().is_some_and(|own| own.by.as_deref() == Some("mode")) => {
                fill(&tr("In use, from this bot's mode. It holds the commands {agent} runs, not its MCP servers."), &agent)
            }
            Holder::Agent => fill(
                &tr("In use, from {agent}'s settings. It usually holds only the commands it runs, not its edit tools."),
                &agent,
            ),
        }
    }

    /// What the switch for outside apps' threads means now.
    pub fn apps_about(&self) -> String {
        if self.apps_locked() {
            return tr("This bot is in the Codync sandbox, so they always are too.").into_owned();
        }
        if !self.isolate_apps {
            return tr("They can read every file your account can, Codync's sign-in files included.").into_owned();
        }
        match &self.apps_unavailable {
            Some(why) => {
                tr(&fill("Threads at Auto ask before every action instead: {reason}", &[("reason", why)])).into_owned()
            }
            None => tr("At levels below Allow, they can change only their own folder.").into_owned(),
        }
    }

    /// What its network setting means, or why this computer can't limit it.
    pub fn network_about(&self) -> String {
        if let Some(why) = &self.network_unavailable {
            return tr(&fill("Not available here: {reason}", &[("reason", why)])).into_owned();
        }
        tr(match self.network.unwrap_or_default() {
            Network::Open => "It can connect anywhere.",
            Network::Allowlist => "Only its model and the domains below. It asks you about any other.",
            Network::ModelOnly => "Only its model. The commands it runs can't connect anywhere else.",
        })
        .into_owned()
    }

    /// The folders the user added.
    fn added(&self) -> Vec<&str> {
        self.folders.iter().filter(|f| f.kind == "added").map(|f| f.path.as_str()).collect()
    }
}

impl Bot {
    /// Its sandbox, when Codync's holds it: where the folders matter.
    pub fn held_by_codync(&self) -> Option<&BotSandbox> {
        self.sandbox.as_ref().filter(|s| s.in_effect == Holder::Codync)
    }
}

impl Entry {
    /// A failure notice its bot's Sandbox settings fix (`A`).
    pub fn opens_sandbox(&self) -> bool {
        self.kind == Kind::Notice && self.data["sandboxSettings"] == true
    }
}

impl App {
    /// The form opens on bot `id`: the agent's own settings change without the host, so they are read again.
    pub(super) fn refresh_sandbox(&self, id: &str) {
        if self.bots.get(id).is_some_and(|b| b.sandbox.is_some()) {
            self.call("botSandbox", json!({"botId": id}), After::BotSandbox);
        }
    }

    /// The agent bot whose sandbox kept a turn in chat `chat` from starting: in a group, the member it was for.
    pub(in crate::tui) fn sandbox_owner(&self, chat: &str, e: &Entry) -> Option<&Bot> {
        let id = e.data["author"].as_str().unwrap_or(chat);
        self.bots.get(id).filter(|b| e.opens_sandbox() && b.sandbox.is_some())
    }

    /// `A` on such a notice: that bot's settings, on its Sandbox field.
    pub(super) fn open_sandbox(&mut self, chat: &str, e: &Entry) {
        let Some(id) = self.sandbox_owner(chat, e).map(|b| b.id.clone()) else { return };
        self.edit_bot_of(&id);
        if let Some(Overlay::Form(f)) = self.overlays.last_mut() {
            f.field = FIELDS.iter().position(|x| *x == Field::Sandbox).unwrap_or(0);
        }
    }

    /// A key on one of the form's sandbox fields it handles itself. The confirmation opens over the form, which the
    /// caller puts back first (`Some(true)`).
    pub(super) fn sandbox_key(&mut self, f: &mut Form, k: KeyEvent) -> Option<bool> {
        let field = f.current();
        let sandbox = self.bots.get(&f.bot_id)?.sandbox.clone()?;
        let switches = matches!(k.code, KeyCode::Left | KeyCode::Right | KeyCode::Char(' '));
        let saves = match field {
            Field::Sandbox | Field::SandboxNetwork | Field::AppThreads => switches,
            Field::SandboxFolders => k.code == KeyCode::Char('x'),
            Field::SandboxDomains | Field::SandboxPorts => {
                let key = if f.sandbox_item.text.is_empty() { KeyCode::Backspace } else { KeyCode::Enter };
                k.code == key || (k.code == KeyCode::Delete && key == KeyCode::Backspace)
            }
            _ => false,
        };
        // Each list goes out whole: one made of a list still being saved would undo or repeat that change.
        if saves && self.sandbox_saving {
            self.flash("Saving…");
            return Some(false);
        }
        match field {
            Field::Sandbox if switches => {
                let agent = self.bots.get(&f.bot_id).map(|b| self.agent_name(&b.backend)).unwrap_or_default();
                if let Some(why) = sandbox.fixed(&agent) {
                    self.flash(&why);
                } else {
                    let hold = if sandbox.hold == Holder::Off { "codync" } else { "off" };
                    self.set_sandbox(&f.bot_id, &json!({"hold": hold}));
                }
                Some(false)
            }
            Field::SandboxFolders => {
                let count = sandbox.folders.len();
                match k.code {
                    KeyCode::Left | KeyCode::Right if count > 0 => {
                        f.sub = cycle(f.sub, if k.code == KeyCode::Left { -1 } else { 1 }, count);
                    }
                    KeyCode::Char('x') => {
                        let gone = sandbox.folders.get(f.sub).filter(|folder| folder.kind == "added")?.path.clone();
                        let rest: Vec<&str> = sandbox.added().into_iter().filter(|path| *path != gone).collect();
                        f.sub = 0;
                        self.set_sandbox(&f.bot_id, &json!({"writable": rest}));
                    }
                    _ => return None,
                }
                Some(false)
            }
            Field::SandboxNetwork if switches => {
                let at = sandbox.network.unwrap_or_default();
                let i = NETWORKS.iter().position(|n| *n == at).unwrap_or(0);
                let next = NETWORKS[cycle(i, if k.code == KeyCode::Left { -1 } else { 1 }, NETWORKS.len())];
                if sandbox.network_unavailable.is_none() {
                    self.set_sandbox(&f.bot_id, &json!({"network": next}));
                } else if at == Network::Open {
                    self.flash(&sandbox.network_about());
                } else {
                    // Limited where this computer can't: it can only be let go.
                    self.set_sandbox(&f.bot_id, &json!({"network": Network::Open}));
                }
                Some(false)
            }
            Field::SandboxDomains => {
                let typed = f.sandbox_item.text.clone();
                let next = list_key(f, k, &sandbox.domains, |typed| Some(typed.to_owned()))?;
                if let Some(domains) = next {
                    self.set_sandbox_list(&f.bot_id, &json!({"domains": domains}), field, typed);
                }
                Some(false)
            }
            Field::SandboxPorts => {
                let typed = f.sandbox_item.text.clone();
                let next = list_key(f, k, &sandbox.local_ports, |typed| typed.parse().ok().filter(|p| *p >= 1024))?;
                if let Some(ports) = next {
                    self.set_sandbox_list(&f.bot_id, &json!({"localPorts": ports}), field, typed);
                } else if k.code == KeyCode::Enter && !f.sandbox_item.text.is_empty() {
                    self.flash("A port is a number from 1024 to 65535");
                }
                Some(false)
            }
            Field::AppThreads if switches && sandbox.apps_locked() => {
                self.flash(&sandbox.apps_about());
                Some(false)
            }
            Field::AppThreads if switches && sandbox.isolate_apps => Some(true),
            Field::AppThreads if switches => {
                self.set_sandbox(&f.bot_id, &json!({"isolateApps": true}));
                Some(false)
            }
            _ => None,
        }
    }

    /// Asks before outside apps' threads on bot `id` run without a sandbox, with what may happen then.
    pub(super) fn confirm_apps_bare(&mut self, id: &str) {
        self.overlays.push(Overlay::Confirm(Confirm {
            title: tr("Run outside apps' threads without a sandbox?").into_owned(),
            detail: [
                tr("Levels below Allow then act on your computer directly too. For example:").into_owned(),
                format!(
                    "• {}",
                    tr("A thread Cursor started reads a harmful web page, and follows it to your SSH keys.")
                ),
                format!("• {}", tr("It can also read Codync's sign-in files, and could use them to change your bots.")),
            ]
            .join("\n"),
            note: "Turn this off only if you trust every app you connect.".into(),
            button: "Don't isolate",
            act: ConfirmAct::AppsBare(id.to_owned()),
            scroll: Scroll::default(),
        }));
    }

    /// The folder picker chose `path` for bot `id`'s sandbox folders.
    pub(super) fn sandbox_folder_chosen(&mut self, id: &str, path: &str) {
        let Some(sandbox) = self.bots.get(id).and_then(|b| b.sandbox.as_ref()) else { return };
        if sandbox.folders.iter().any(|folder| folder.path == path) {
            return;
        }
        if self.sandbox_saving {
            self.flash("Saving…");
            return;
        }
        let mut folders = sandbox.added();
        folders.push(path);
        let change = json!({"writable": folders});
        self.set_sandbox(id, &change);
    }

    /// Saves a change of bot `id`'s setting; it shows once the host took it, and a refusal says why.
    pub(super) fn set_sandbox(&mut self, id: &str, change: &Value) {
        self.save_sandbox(id, change, After::SandboxSaved);
    }

    /// Saves a list the user types into; `typed` is what was added, empty when one was removed.
    fn set_sandbox_list(&mut self, id: &str, change: &Value, field: Field, typed: String) {
        self.save_sandbox(id, change, After::SandboxItem(field, typed));
    }

    fn save_sandbox(&mut self, id: &str, change: &Value, after: After) {
        self.sandbox_saving = true;
        self.call("setBotSandbox", json!({"botId": id, "change": change}), after);
    }

    /// The host refused `typed`: it is back on its field, unless the user went on.
    pub(super) fn sandbox_item_refused(&mut self, field: Field, typed: &str) {
        if let Some(Overlay::Form(f)) = self.overlays.last_mut()
            && f.current() == field
            && f.sandbox_item.text.is_empty()
        {
            f.sandbox_item.insert(typed);
        }
    }

    /// Either method answered with the bot: its sandbox as it is now.
    pub(super) fn sandbox_answered(&mut self, v: &Value) {
        if let Some(bot) = v["bot"]["id"].as_str().and_then(|id| self.bots.get_mut(id)) {
            bot.sandbox = BotSandbox::parse(&v["bot"]["sandbox"]);
        }
    }
}

/// A key on a list the user types into: `←/→` picks, `⌫` removes the picked one, typing and `↵` adds what `read` makes
/// of it. None for a key the form handles (what was typed is dropped); the list to save when it changed.
#[expect(clippy::option_option, reason = "not a key of the list, a key that changes nothing, or the new list")]
fn list_key<T: Clone + PartialEq>(
    f: &mut Form,
    k: KeyEvent,
    list: &[T],
    read: impl Fn(&str) -> Option<T>,
) -> Option<Option<Vec<T>>> {
    let typing = !f.sandbox_item.text.is_empty();
    match k.code {
        KeyCode::Left | KeyCode::Right if !typing && !list.is_empty() => {
            f.sub = cycle(f.sub, if k.code == KeyCode::Left { -1 } else { 1 }, list.len());
        }
        KeyCode::Backspace | KeyCode::Delete if !typing && f.sub < list.len() => {
            let mut rest = list.to_vec();
            rest.remove(f.sub);
            f.sub = f.sub.min(rest.len().saturating_sub(1));
            return Some(Some(rest));
        }
        KeyCode::Enter if typing => {
            // One that can't be read stays to be fixed.
            let Some(item) = read(f.sandbox_item.text.trim()) else { return Some(None) };
            f.sandbox_item.clear();
            if !list.contains(&item) {
                return Some(Some([list, &[item]].concat()));
            }
        }
        KeyCode::Tab | KeyCode::BackTab | KeyCode::Up | KeyCode::Down | KeyCode::Esc | KeyCode::Enter => {
            f.sandbox_item.clear();
            return None;
        }
        _ if !f.sandbox_item.key(k) => return None,
        _ => {}
    }
    Some(None)
}

#[cfg(test)]
mod tests {
    use super::super::{Msg, next_request, recording_host, test_app};
    use super::*;

    fn wire(change: &Value) -> Value {
        let mut v = json!({"hold": "off", "isolateApps": true, "inEffect": "off", "own": {"state": "off"},
            "unavailable": null, "appsUnavailable": null,
            "folders": [{"path": "/bots/b", "kind": "own"}, {"path": "/code/lib", "kind": "added"}]});
        for (key, value) in change.as_object().expect("a change") {
            v[key] = value.clone();
        }
        v
    }

    fn bot(change: &Value) -> Bot {
        Bot::parse(&json!({"id": "b", "name": "B", "backend": "claude", "sandbox": wire(change)})).expect("a bot")
    }

    fn sandbox(change: &Value) -> BotSandbox {
        bot(change).sandbox.expect("parsed")
    }

    #[test]
    fn a_bots_sandbox_parses_and_an_older_hosts_bot_has_none() {
        let s = sandbox(&json!({"hold": "codync", "inEffect": "agent", "own": {"state": "on", "by": "mode"}}));
        assert_eq!((s.hold, s.in_effect), (Holder::Codync, Holder::Agent));
        assert_eq!(s.added(), ["/code/lib"]);
        assert!(Bot::parse(&json!({"id": "o"})).expect("a bot").sandbox.is_none());
        assert!(BotSandbox::parse(&json!({"hold": "later"})).is_none(), "one it doesn't know shows no field");
    }

    #[test]
    fn the_field_says_why_it_cant_change() {
        assert_eq!(sandbox(&json!({})).fixed("Claude Code"), None);
        assert_eq!(sandbox(&json!({"own": {"state": "unknown"}})).fixed("Claude Code"), None, "unread settings");
        let on = |by: &str| sandbox(&json!({"inEffect": "agent", "own": {"state": "on", "by": by}}));
        assert!(
            on("settings")
                .fixed("Claude Code")
                .is_some_and(|w| w.contains("Claude Code's own sandbox in its settings"))
        );
        assert!(on("mode").fixed("Codex").is_some_and(|w| w.starts_with("Change this bot's mode first")));
        let cant = json!({"unavailable": {"reason": "computer", "text": "no kernel support"}});
        assert_eq!(sandbox(&cant).fixed("x").as_deref(), Some("Not available here: no kernel support"));
        let mut held = cant;
        held["hold"] = "codync".into();
        held["inEffect"] = "codync".into();
        assert_eq!(sandbox(&held).fixed("x"), None, "one chosen before can always be turned off");
    }

    #[test]
    fn the_apps_switch_is_locked_on_only_while_codyncs_holds_the_bot() {
        assert!(sandbox(&json!({})).apps_isolated());
        let off = sandbox(&json!({"isolateApps": false}));
        assert!(!off.apps_isolated() && off.apps_about().contains("Codync's sign-in files"));
        let held = sandbox(&json!({"isolateApps": false, "hold": "codync", "inEffect": "codync"}));
        assert!(held.apps_isolated() && held.apps_locked());
        let agents = sandbox(&json!({"isolateApps": false, "hold": "codync", "inEffect": "agent"}));
        assert!(!agents.apps_isolated() && !agents.apps_locked(), "back to the user's own value");
    }

    /// The next `setBotSandbox` body, which the host then takes.
    async fn sent(app: &mut App, requests: &mut tokio::sync::mpsc::UnboundedReceiver<String>) -> Value {
        loop {
            let request = next_request(requests).await;
            if request.starts_with("POST /api/setBotSandbox") {
                assert!(app.sandbox_saving, "another change waits for this one's answer");
                app.on_msg(Msg::Reply(After::SandboxSaved, Ok(json!({}))));
                let body = request.rsplit("\r\n\r\n").next().expect("a body");
                return serde_json::from_str(body).expect("JSON");
            }
        }
    }

    #[tokio::test]
    async fn the_fields_change_it_at_once_and_turning_isolation_off_asks_first() {
        let (base, mut requests) = recording_host().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(crate::tui::net::Client::new(&base, Some("token")), tx, String::new());
        app.bots.insert("b".into(), bot(&json!({})));
        app.selected = Some("b".into());
        app.edit_bot();
        let at = |field: Field| FIELDS.iter().position(|x| *x == field).expect("the field");
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        assert!(app.field_shown(&f, Field::Sandbox) && app.field_shown(&f, Field::AppThreads));
        assert!(!app.field_shown(&f, Field::SandboxFolders), "no folders while nothing holds it");
        f.field = at(Field::Sandbox);
        let Some(Overlay::Form(mut f)) = app.form_key(f, KeyEvent::from(KeyCode::Right)) else { panic!("it stays") };
        assert_eq!(sent(&mut app, &mut requests).await, json!({"botId": "b", "change": {"hold": "codync"}}));
        assert!(!f.dirty(), "not part of the form's save");

        let held = json!({"bot": {"id": "b", "sandbox": wire(&json!({"hold": "codync", "inEffect": "codync"}))}});
        app.on_msg(Msg::Reply(After::BotSandbox, Ok(held)));
        assert!(app.field_shown(&f, Field::SandboxFolders), "the host's answer shows");
        f.field = at(Field::SandboxFolders);
        let Some(Overlay::Form(f)) = app.form_key(f, KeyEvent::from(KeyCode::Char('x'))) else { panic!("it stays") };
        let Some(Overlay::Form(f)) = app.form_key(f, KeyEvent::from(KeyCode::Right)) else { panic!("it stays") };
        let Some(Overlay::Form(f)) = app.form_key(f, KeyEvent::from(KeyCode::Char('x'))) else { panic!("it stays") };
        assert_eq!(
            sent(&mut app, &mut requests).await,
            json!({"botId": "b", "change": {"writable": []}}),
            "only an added folder goes, never the bot's own"
        );
        app.overlays.push(Overlay::Form(f));
        app.folder_chosen("/code/new".into());
        assert_eq!(sent(&mut app, &mut requests).await["change"], json!({"writable": ["/code/lib", "/code/new"]}));

        app.bots.insert("b".into(), bot(&json!({})));
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the form") };
        f.field = at(Field::AppThreads);
        assert!(app.form_key(f, KeyEvent::from(KeyCode::Right)).is_none());
        assert!(matches!(app.overlays.as_slice(), [Overlay::Form(_), Overlay::Confirm(_)]), "asked over the form");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(sent(&mut app, &mut requests).await["change"], json!({"isolateApps": false}));
        assert!(matches!(app.overlays.as_slice(), [Overlay::Form(_)]));
    }

    #[tokio::test]
    async fn the_network_fields_show_where_they_count_and_save_at_once() {
        let (base, mut requests) = recording_host().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(crate::tui::net::Client::new(&base, Some("token")), tx, String::new());
        let held = |change: Value| {
            let mut v =
                json!({"hold": "codync", "inEffect": "codync", "network": "open", "domains": [], "localPorts": []});
            v.as_object_mut().expect("an object").extend(change.as_object().expect("a change").clone());
            bot(&v)
        };
        app.bots.insert("b".into(), held(json!({})));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        let shown = |app: &App, f: &Form| {
            [Field::SandboxNetwork, Field::SandboxDomains, Field::SandboxPorts].map(|field| app.field_shown(f, field))
        };
        assert_eq!(shown(&app, &f), [true, false, false], "nothing to list while it connects anywhere");
        f.field = FIELDS.iter().position(|x| *x == Field::SandboxNetwork).expect("the field");
        let Some(Overlay::Form(mut f)) = app.form_key(f, KeyEvent::from(KeyCode::Right)) else { panic!("it stays") };
        assert_eq!(sent(&mut app, &mut requests).await["change"], json!({"network": "allowlist"}));

        app.bots.insert("b".into(), held(json!({"network": "modelOnly"})));
        assert_eq!(shown(&app, &f), [true, false, true]);
        app.bots.insert("b".into(), held(json!({"network": "allowlist", "domains": ["a.com"], "localPorts": [1234]})));
        assert_eq!(shown(&app, &f), [true, true, true]);
        let type_in = |app: &mut App, mut f: Box<Form>, field: Field, text: &str| {
            f.field = FIELDS.iter().position(|x| *x == field).expect("the field");
            for key in text.chars().map(KeyCode::Char).chain([KeyCode::Enter]) {
                let Some(Overlay::Form(next)) = app.form_key(f, KeyEvent::from(key)) else { panic!("it stays") };
                f = next;
            }
            f
        };
        f = type_in(&mut app, f, Field::SandboxDomains, "b.com");
        assert_eq!(sent(&mut app, &mut requests).await["change"], json!({"domains": ["a.com", "b.com"]}));
        assert_eq!(f.sandbox_item.text, "", "room for the next one");
        app.overlays.push(Overlay::Form(f));
        let refused = After::SandboxItem(Field::SandboxDomains, "b com".into());
        app.on_msg(Msg::Reply(refused, Err("“b com” isn't a domain.".into())));
        let Some(Overlay::Form(back)) = app.overlays.pop() else { panic!("it stays") };
        assert_eq!(back.sandbox_item.text, "b com", "one the host refused comes back to be fixed");
        f = back;
        f.sandbox_item.clear();
        app.overlays.push(Overlay::Form(f));
        app.on_paste("c.com");
        let Some(Overlay::Form(pasted)) = app.overlays.pop() else { panic!("it stays") };
        assert_eq!(pasted.sandbox_item.text, "c.com", "pasted text goes in the field, not the chat behind the form");
        f = pasted;
        f.sandbox_item.clear();
        f = type_in(&mut app, f, Field::SandboxPorts, "80");
        assert_eq!(f.sandbox_item.text, "80", "one the host won't take stays to be fixed, and nothing is sent");
        f.sandbox_item.clear();
        f = type_in(&mut app, f, Field::SandboxPorts, "11434");
        f = type_in(&mut app, f, Field::SandboxPorts, "3000");
        assert_eq!(f.sandbox_item.text, "3000", "one typed before the host answered waits, it isn't lost");
        f.sandbox_item.clear();
        assert_eq!(sent(&mut app, &mut requests).await["change"], json!({"localPorts": [1234, 11434]}));
        f.field = FIELDS.iter().position(|x| *x == Field::SandboxDomains).expect("the field");
        let _ = app.form_key(f, KeyEvent::from(KeyCode::Backspace));
        assert_eq!(sent(&mut app, &mut requests).await["change"], json!({"domains": []}));
    }

    #[tokio::test]
    async fn the_notice_of_a_turn_the_sandbox_stopped_can_be_picked_and_a_opens_the_setting() {
        let mut app = test_app();
        app.bots.insert("b".into(), bot(&json!({})));
        app.selected = Some("b".into());
        let notice = json!({"id": "n", "botId": "b", "seq": 1, "kind": "notice", "turn": 1,
            "data": {"text": "failed", "sandboxSettings": true}});
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": notice})));
        app.step_pick(-1);
        assert_eq!(app.pick.as_deref(), Some("n"), "it can be picked");
        app.on_key(KeyEvent::from(KeyCode::Char('A')));
        let Some(Overlay::Form(f)) = app.overlays.last() else { panic!("its settings open") };
        assert_eq!(FIELDS[f.field], Field::Sandbox);
    }

    #[test]
    fn a_turn_the_sandbox_stopped_opens_its_bots_setting() {
        let notice = |data: Value| {
            Entry::parse(&json!({"id": "n", "botId": "b", "seq": 1, "kind": "notice", "data": data}))
                .expect("an entry")
                .1
        };
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let _in_it = rt.enter();
        let mut app = test_app();
        app.bots.insert("b".into(), bot(&json!({})));
        assert!(app.sandbox_owner("b", &notice(json!({"text": "failed"}))).is_none());
        app.open_sandbox("b", &notice(json!({"text": "failed", "sandboxSettings": true})));
        let Some(Overlay::Form(f)) = app.overlays.last() else { panic!("its settings open") };
        assert_eq!(FIELDS[f.field], Field::Sandbox);
    }
}
