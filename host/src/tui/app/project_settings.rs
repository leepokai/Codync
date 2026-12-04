//! Project agent settings in the chat (`docs/features/project-agent-settings.md`): the bot's `projectSettings` as the
//! host sends it, the bot form's switch (`←/→`/space on its field) and the chat's offer (`p` uses them, `n` not now,
//! while an offer is open in the selected chat). Both answer at once with `setProjectSettings`, not on the form's save.
//! The files show grouped by agent, then category (`project_groups`).

use serde::Deserialize;
use serde_json::{Value, json};

use super::project_groups::Category;
use super::{After, App, Bot, Entry, Kind};

/// The bot's default project and how its agent config reaches the chat.
#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ProjectSettings {
    pub project: String,
    pub state: Answer,
    #[serde(default)]
    pub files: Vec<ProjectFile>,
}

/// The user's answer about the default project.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    /// Not asked yet: the chat's offer is open.
    Ask,
    On,
    Off,
    /// One this terminal doesn't know.
    #[serde(other)]
    Unknown,
}

/// A file or folder entry of the project an agent reads.
#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ProjectFile {
    /// Relative to the project.
    pub path: String,
    /// What it is called inside its category (`animate` for `.claude/skills/animate`), which the filter matches too;
    /// an older host sends none. The terminal shows the path, so the line itself is the full path.
    #[serde(default)]
    pub name: Option<String>,
    /// The agent's id (`claude`, `codex`…).
    pub agent: String,
    /// What kind of config it is; an older host sends none.
    #[serde(default)]
    pub category: Category,
    pub status: FileStatus,
    /// Where it is linked in the bot's folder, when not by its own name (layered).
    #[serde(default)]
    pub at: Option<String>,
    /// `.mcp.json`'s servers.
    #[serde(default)]
    pub servers: Vec<ProjectServer>,
    /// Why `.mcp.json` couldn't be read.
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FileStatus {
    Linked,
    /// Linked under the bot's own file of the same name.
    Layered,
    /// The bot has its own: the project's isn't used.
    Kept,
    /// Linked, but Codex doesn't trust the project yet.
    Untrusted,
    /// Its link couldn't be made.
    Failed,
    #[serde(other)]
    Unknown,
}

/// A server of the project's `.mcp.json` and the name the session gets it by.
#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ProjectServer {
    pub name: String,
    #[serde(rename = "as")]
    pub runs_as: String,
}

impl ProjectSettings {
    /// `null` (no default project, or one without agent config) or one this terminal can't read: none.
    pub fn parse(v: &Value) -> Option<Self> {
        serde_json::from_value(v.clone()).ok()
    }
}

impl ProjectServer {
    /// The name the session knows it by, when it isn't its own.
    pub fn renamed(&self) -> Option<&str> {
        Some(self.runs_as.as_str()).filter(|n| *n != self.name)
    }
}

impl Entry {
    /// The project a chat's offer is about (`projectSettings` on an info notice).
    pub fn project_offer(&self) -> Option<&str> {
        if self.kind == Kind::Notice { self.data["projectSettings"].as_str() } else { None }
    }

    /// The answer written into an offer: on or off; none while it's open.
    pub fn project_answer(&self) -> Option<bool> {
        match self.data["projectSettingsAnswer"].as_str()? {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        }
    }
}

impl Bot {
    /// Whether offer `e` still waits on the user: about its default project, not asked yet, not answered.
    pub fn offer_open(&self, e: &Entry) -> bool {
        let asks = self.project_settings.as_ref().filter(|s| s.state == Answer::Ask);
        asks.is_some_and(|s| e.project_offer() == Some(s.project.as_str()) && e.project_answer().is_none())
    }
}

impl App {
    /// The selected chat's newest open offer, which `p` / `n` answer.
    pub(in crate::tui) fn open_project_offer(&self) -> Option<&Entry> {
        let bot = self.bot().filter(|b| !b.group)?;
        self.lane(&bot.id).into_iter().filter(|e| bot.offer_open(e)).max_by_key(|e| e.seq)
    }

    /// `p` / `n` on the open offer: uses the project's agent settings or not.
    pub(super) fn answer_project_offer(&mut self, on: bool) {
        let Some(id) = self.open_project_offer().and(self.selected.clone()) else { return };
        self.set_project_settings(&id, on, Some("offer"));
    }

    /// The form's switch: the other answer than the bot's now.
    pub(super) fn toggle_project_settings(&mut self, id: &str) {
        let Some(state) = self.bots.get(id).and_then(|b| b.project_settings.as_ref()).map(|s| s.state) else {
            return;
        };
        self.set_project_settings(id, state != Answer::On, None);
    }

    /// Sends the answer, shown at once; the host's bot and entry events confirm it, and a failure shows the answer
    /// before again.
    fn set_project_settings(&mut self, id: &str, on: bool, via: Option<&str>) {
        let Some(s) = self.bots.get_mut(id).and_then(|b| b.project_settings.as_mut()) else { return };
        let before = s.state;
        s.state = if on { Answer::On } else { Answer::Off };
        let mut args = json!({"botId": id, "on": on});
        if let Some(via) = via {
            args["via"] = via.into();
        }
        self.call("setProjectSettings", args, After::ProjectSettings { bot: id.to_owned(), before });
    }

    /// `setProjectSettings` answered: failed, the host kept the answer before, so it shows again (an offer open
    /// again) with the error.
    pub(super) fn project_settings_answered(&mut self, id: &str, before: Answer, r: Result<Value, String>) {
        let Err(error) = r else { return };
        if let Some(s) = self.bots.get_mut(id).and_then(|b| b.project_settings.as_mut()) {
            s.state = before;
        }
        self.flash(&error);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{FIELDS, Field, Overlay, next_request, recording_host};
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent};

    fn settings(state: &str) -> Value {
        json!({"project": "/code/app", "state": state, "files": [
            {"path": "CLAUDE.md", "agent": "claude", "status": "layered", "at": ".claude/CLAUDE.md"},
            {"path": ".codex/config.toml", "agent": "codex", "status": "untrusted"},
            {"path": ".mcp.json", "agent": "claude", "status": "linked",
             "servers": [{"name": "db", "as": "db"}, {"name": "memory", "as": "project-memory"}]},
            {"path": "GEMINI.md", "agent": "gemini", "status": "failed"},
            {"path": "opencode.json", "agent": "opencode", "status": "copied"},
        ]})
    }

    fn bot(state: &str) -> Bot {
        let v = json!({"id": "b", "name": "B", "backend": "claude", "projects": ["/code/app"],
            "projectSettings": settings(state)});
        Bot::parse(&v).expect("a bot")
    }

    fn offer(seq: i64, project: &str, answer: Option<&str>) -> Entry {
        let mut data = json!({"text": "Use the project's settings?", "style": "info", "projectSettings": project});
        if let Some(answer) = answer {
            data["projectSettingsAnswer"] = answer.into();
        }
        let id = format!("n{seq}");
        Entry::parse(&json!({"id": id, "botId": "b", "seq": seq, "kind": "notice", "data": data})).expect("an entry").1
    }

    #[test]
    fn project_settings_parse_into_their_enums_and_tolerate_new_values() {
        let s = bot("ask").project_settings.expect("parsed");
        assert_eq!((s.project.as_str(), s.state), ("/code/app", Answer::Ask));
        let statuses: Vec<FileStatus> = s.files.iter().map(|f| f.status).collect();
        assert_eq!(
            statuses,
            [FileStatus::Layered, FileStatus::Untrusted, FileStatus::Linked, FileStatus::Failed, FileStatus::Unknown]
        );
        assert_eq!(s.files[0].at.as_deref(), Some(".claude/CLAUDE.md"));
        let renamed: Vec<Option<&str>> = s.files[2].servers.iter().map(ProjectServer::renamed).collect();
        assert_eq!(renamed, [None, Some("project-memory")]);
        assert_eq!(
            ProjectSettings::parse(&json!({"project": "/p", "state": "later"})).map(|s| s.state),
            Some(Answer::Unknown)
        );
        assert!(ProjectSettings::parse(&Value::Null).is_none());
        let older = Bot::parse(&json!({"id": "o", "backend": "claude"})).expect("a bot");
        assert!(older.project_settings.is_none(), "a host before project settings");
    }

    #[test]
    fn an_offer_is_open_only_while_asking_about_its_own_project_unanswered() {
        let asking = bot("ask");
        assert!(asking.offer_open(&offer(1, "/code/app", None)));
        assert!(!asking.offer_open(&offer(1, "/code/app", Some("off"))), "answered");
        assert!(!asking.offer_open(&offer(1, "/code/old", None)), "about a project that isn't the default now");
        assert!(!bot("on").offer_open(&offer(1, "/code/app", None)), "answered in settings");
        assert_eq!(offer(1, "/code/app", Some("on")).project_answer(), Some(true));
    }

    #[tokio::test]
    async fn the_field_shows_with_project_settings_and_its_switch_answers_at_once() {
        let (base, mut requests) = recording_host().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(crate::tui::net::Client::new(&base, Some("token")), tx, String::new());
        app.projects = true;
        app.bots.insert("b".into(), bot("on"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        assert!(app.field_shown(&f, Field::ProjectSettings));
        f.field = FIELDS.iter().position(|x| *x == Field::ProjectSettings).expect("the field");
        let Some(Overlay::Form(f)) = app.form_key(f, KeyEvent::from(KeyCode::Right)) else { panic!("the form stays") };
        let request = loop {
            let request = next_request(&mut requests).await;
            if request.starts_with("POST /api/setProjectSettings") {
                break request;
            }
        };
        assert!(request.ends_with(r#"{"botId":"b","on":false}"#), "{request}");
        assert_eq!(app.bots["b"].project_settings.as_ref().map(|s| s.state), Some(Answer::Off), "shown at once");
        assert!(!f.dirty(), "not part of the form's save");
        assert!(app.form_key(f, KeyEvent::from(KeyCode::Enter)).is_none(), "Enter doesn't save");
        assert!(matches!(app.overlays.last(), Some(Overlay::ProjectFiles(s)) if s.bot_id == "b"), "it lists the files");
        app.on_key(KeyEvent::from(KeyCode::Esc));
        let Some(Overlay::Form(f)) = app.overlays.pop() else { panic!("Esc goes back to the form") };

        app.bots.get_mut("b").expect("the bot").project_settings = None;
        assert!(!app.field_shown(&f, Field::ProjectSettings), "null: no field");
        app.bots.insert("b".into(), bot("ask"));
        app.projects = false;
        app.edit_bot();
        let Some(Overlay::Form(f)) = app.overlays.pop() else { panic!("the editor opens") };
        assert!(!app.field_shown(&f, Field::ProjectSettings), "a host without projects");
    }

    #[tokio::test]
    async fn p_and_n_answer_the_newest_open_offer_in_the_chat() {
        let (base, mut requests) = recording_host().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(crate::tui::net::Client::new(&base, Some("token")), tx, String::new());
        app.bots.insert("b".into(), bot("ask"));
        app.selected = Some("b".into());
        app.chat_page = true;
        let lane = app.entries.entry("b".into()).or_default();
        for e in [offer(1, "/code/app", None), offer(2, "/code/app", None), offer(3, "/code/old", None)] {
            lane.insert(e.seq, e);
        }
        assert_eq!(app.open_project_offer().map(|e| e.id.as_str()), Some("n2"), "the newest about its project");
        app.on_key(KeyEvent::from(KeyCode::Char('n')));
        let request = loop {
            let request = next_request(&mut requests).await;
            if request.starts_with("POST /api/setProjectSettings") {
                break request;
            }
        };
        assert!(request.ends_with(r#"{"botId":"b","on":false,"via":"offer"}"#), "{request}");
        assert!(app.open_project_offer().is_none(), "answered: no offer left open");
        assert!(app.overlays.is_empty(), "n didn't open a new bot");
        app.on_key(KeyEvent::from(KeyCode::Char('n')));
        assert!(!app.overlays.is_empty(), "without an open offer n is a new bot again");
    }

    #[tokio::test]
    async fn a_failed_answer_shows_the_offer_again() {
        let mut app = super::super::test_app();
        app.bots.insert("b".into(), bot("ask"));
        app.selected = Some("b".into());
        app.chat_page = true;
        app.entries.entry("b".into()).or_default().insert(1, offer(1, "/code/app", None));
        app.answer_project_offer(true);
        assert!(app.open_project_offer().is_none(), "shown answered at once");
        app.on_msg(super::super::Msg::Reply(
            After::ProjectSettings { bot: "b".into(), before: Answer::Ask },
            Err("unknown bot".into()),
        ));
        assert_eq!(app.bots["b"].project_settings.as_ref().map(|s| s.state), Some(Answer::Ask));
        assert_eq!(app.open_project_offer().map(|e| e.id.as_str()), Some("n1"), "its keys back");

        app.toggle_project_settings("b");
        assert_eq!(app.bots["b"].project_settings.as_ref().map(|s| s.state), Some(Answer::On));
        app.on_msg(super::super::Msg::Reply(
            After::ProjectSettings { bot: "b".into(), before: Answer::Ask },
            Ok(Value::Null),
        ));
        assert_eq!(app.bots["b"].project_settings.as_ref().map(|s| s.state), Some(Answer::On), "kept once it's done");
    }
}
