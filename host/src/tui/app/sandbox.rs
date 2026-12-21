//! A bot's Sandbox in its settings form (`docs/features/codync-sandbox.md`): the bot's `sandbox` as the host sends it,
//! what holds it (`←/→` on its field), the folders it may change (`↵` adds, `x` removes) and whether outside apps'
//! threads stay isolated. Each change goes out at once with `setBotSandbox`, not on the form's save.

use crossterm::event::{KeyCode, KeyEvent};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{After, App, Bot, Confirm, ConfirmAct, Entry, FIELDS, Field, Form, Kind, Overlay, cycle};
use crate::tui::l10n::{fill, tr};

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
        Some(fill(&tr("Not available here: {reason}"), &[("reason", &unavailable.text)]))
    }

    /// What the one in effect does.
    pub fn about(&self, agent: &str) -> String {
        let agent = [("agent", agent)];
        match self.in_effect {
            Holder::Off => tr("Can change every file your account can.").into_owned(),
            Holder::Codync => match &self.unavailable {
                Some(u) => fill(&tr("Not available here: {reason}"), &[("reason", &u.text)]),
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
            Some(why) => fill(&tr("Threads at Auto ask before every action instead: {reason}"), &[("reason", why)]),
            None => tr("At levels below Allow, they can change only their own folder.").into_owned(),
        }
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
        }));
    }

    /// The folder picker chose `path` for the form's sandbox folders; whether that is where it was opened from.
    pub(super) fn sandbox_folder_chosen(&self, f: &Form, path: &str) -> bool {
        if f.current() != Field::SandboxFolders {
            return false;
        }
        if let Some(sandbox) = self.bots.get(&f.bot_id).and_then(|b| b.sandbox.as_ref())
            && !sandbox.folders.iter().any(|folder| folder.path == path)
        {
            let mut folders = sandbox.added();
            folders.push(path);
            self.set_sandbox(&f.bot_id, &json!({"writable": folders}));
        }
        true
    }

    /// Saves a change of bot `id`'s setting; it shows once the host took it, and a refusal says why.
    pub(super) fn set_sandbox(&self, id: &str, change: &Value) {
        self.call("setBotSandbox", json!({"botId": id, "change": change}), After::BotSandbox);
    }

    /// Either method answered with the bot: its sandbox as it is now.
    pub(super) fn sandbox_answered(&mut self, v: &Value) {
        if let Some(bot) = v["bot"]["id"].as_str().and_then(|id| self.bots.get_mut(id)) {
            bot.sandbox = BotSandbox::parse(&v["bot"]["sandbox"]);
        }
    }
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

    /// The next `setBotSandbox` body.
    async fn sent(requests: &mut tokio::sync::mpsc::UnboundedReceiver<String>) -> Value {
        loop {
            let request = next_request(requests).await;
            if request.starts_with("POST /api/setBotSandbox") {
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
        assert_eq!(sent(&mut requests).await, json!({"botId": "b", "change": {"hold": "codync"}}));
        assert!(!f.dirty(), "not part of the form's save");

        let held = json!({"bot": {"id": "b", "sandbox": wire(&json!({"hold": "codync", "inEffect": "codync"}))}});
        app.on_msg(Msg::Reply(After::BotSandbox, Ok(held)));
        assert!(app.field_shown(&f, Field::SandboxFolders), "the host's answer shows");
        f.field = at(Field::SandboxFolders);
        let Some(Overlay::Form(f)) = app.form_key(f, KeyEvent::from(KeyCode::Char('x'))) else { panic!("it stays") };
        let Some(Overlay::Form(f)) = app.form_key(f, KeyEvent::from(KeyCode::Right)) else { panic!("it stays") };
        let Some(Overlay::Form(f)) = app.form_key(f, KeyEvent::from(KeyCode::Char('x'))) else { panic!("it stays") };
        assert_eq!(
            sent(&mut requests).await,
            json!({"botId": "b", "change": {"writable": []}}),
            "only an added folder goes, never the bot's own"
        );
        app.overlays.push(Overlay::Form(f));
        app.folder_chosen("/code/new".into());
        assert_eq!(sent(&mut requests).await["change"], json!({"writable": ["/code/lib", "/code/new"]}));

        app.bots.insert("b".into(), bot(&json!({})));
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the form") };
        f.field = at(Field::AppThreads);
        assert!(app.form_key(f, KeyEvent::from(KeyCode::Right)).is_none());
        assert!(matches!(app.overlays.as_slice(), [Overlay::Form(_), Overlay::Confirm(_)]), "asked over the form");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(sent(&mut requests).await["change"], json!({"isolateApps": false}));
        assert!(matches!(app.overlays.as_slice(), [Overlay::Form(_)]));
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
