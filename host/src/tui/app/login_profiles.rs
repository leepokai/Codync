//! The bot form's Login profile field: which of the agent's logins the bot runs on (`agent::login_profiles`), the one the
//! computer already has or one of its other login profiles. ←/→ steps through them; ↵ opens the agent's sheet, where a
//! login profile is added, signed in (or given its keys) and removed. A host without login profiles has no such field.

use serde_json::Value;

use super::{App, FIELDS, Field, Form, Scope, cycle};
use crate::sandbox::Network;
use crate::tui::l10n::tr;

impl App {
    /// Agent `backend`'s other login profiles; `None` for an agent that can't have any.
    pub(in crate::tui) fn login_profiles(&self, backend: &str) -> Option<&[Value]> {
        self.backends.iter().find(|b| b["id"] == backend)?["loginProfiles"].as_array().map(Vec::as_slice)
    }

    /// What the user calls agent `backend`'s default login profile, the login the computer already has.
    pub(in crate::tui) fn default_login_profile_name(&self, backend: &str) -> String {
        let own =
            self.backends.iter().find(|b| b["id"] == backend).and_then(|b| b["defaultLoginProfile"]["name"].as_str());
        own.map_or_else(|| tr("Default login profile").into_owned(), str::to_owned)
    }

    /// The name of agent `backend`'s login profile `id`.
    pub(in crate::tui) fn login_profile_name(&self, backend: &str, id: &str) -> String {
        let login_profile = self.login_profiles(backend).unwrap_or_default().iter().find(|a| a["id"] == id);
        login_profile
            .and_then(|a| a["name"].as_str())
            .map_or_else(|| tr("New login profile").into_owned(), str::to_owned)
    }

    /// Whether the form has `field`: no Login profile for an agent without login profiles, no Threads at once on a
    /// host without the event box, no Worktree per thread outside a git repository or on a host with projects, no
    /// Worktree mode without a project in one.
    pub(in crate::tui) fn field_shown(&self, f: &Form, field: Field) -> bool {
        match field {
            Field::LoginProfile => self.login_profiles(&f.backend).is_some(),
            Field::MaxThreads => f.max_threads.is_some(),
            Field::NotifyLevel => f.notify && self.notification_levels,
            Field::ThreadWorktrees => f.thread_worktrees.is_some(),
            Field::SlowNearLimit => f.slow_near_limit.is_some(),
            Field::PauseNearLimit => f.pause_near_limit.is_some(),
            Field::AgentMessaging => f.agent_messaging.is_some(),
            Field::HarnessMcp => f.harness_mcp.is_some(),
            Field::IdleCompaction => f.idle_compaction.is_some(),
            Field::Idle(_) => f.idle_choices().is_some(),
            Field::CacheWarming => f.cache_warming.is_some(),
            Field::Limit(key) => f.limits.contains_key(&key),
            Field::Projects => f.projects.is_some(),
            Field::ProjectSettings => {
                f.projects.is_some() && self.bots.get(&f.bot_id).is_some_and(|b| b.project_settings.is_some())
            }
            Field::Sandbox | Field::AppThreads => self.bots.get(&f.bot_id).is_some_and(|b| b.sandbox.is_some()),
            Field::SandboxFolders => self.bots.get(&f.bot_id).is_some_and(|b| b.held_by_codync().is_some()),
            Field::SandboxNetwork | Field::SandboxDomains | Field::SandboxPorts => {
                let network = self.bots.get(&f.bot_id).and_then(super::Bot::held_by_codync).and_then(|s| s.network);
                match field {
                    Field::SandboxNetwork => network.is_some(),
                    Field::SandboxDomains => network == Some(Network::Allowlist),
                    _ => network.is_some_and(|n| n != Network::Open),
                }
            }
            Field::SharedFolders => self.shared_project(f).is_some(),
            Field::WorktreeMode => {
                let bot = self.bots.get(&f.bot_id);
                f.projects.iter().flatten().any(|p| bot.is_some_and(|b| b.git_project(p)))
            }
            Field::ThreadSettings => f.has_thread_settings,
            Field::ThreadAgent | Field::ThreadFallbacks => f.thread_agent.is_some(),
            Field::Fast(Scope::Threads) | Field::Compaction(Scope::Threads) | Field::Permissions(Scope::Threads) => {
                f.has_thread_options && f.thread_agent.is_some()
            }
            _ => true,
        }
    }

    /// The field `d` steps from the focused one, past the fields the form doesn't have.
    pub(super) fn step_field(&self, f: &Form, d: isize) -> usize {
        let mut next = cycle(f.field, d, FIELDS.len());
        while !self.field_shown(f, FIELDS[next]) {
            next = cycle(next, d, FIELDS.len());
        }
        next
    }

    /// Whether agent `backend`'s default login (the one the computer already has) is there to run on: the host says; an
    /// older one doesn't, so any not known to be signed out is.
    fn has_default_login(&self, backend: &str) -> bool {
        self.backends
            .iter()
            .find(|b| b["id"] == backend)
            .is_none_or(|b| b["defaultLogin"].as_bool().unwrap_or(b["signedIn"] != false))
    }

    /// Agent `backend`'s logins to run on: its default one (`None`) while it's there, then its signed-in login profiles.
    pub(super) fn logins(&self, backend: &str) -> Vec<Option<String>> {
        let login_profiles = self.login_profiles(backend).unwrap_or_default().iter().filter(|a| a["signedIn"] == true);
        self.has_default_login(backend)
            .then_some(None)
            .into_iter()
            .chain(login_profiles.filter_map(|a| a["id"].as_str()).map(|id| Some(id.to_owned())))
            .collect()
    }

    /// [`Self::logins`] with `on`, the login in use, even once it can't run: it stays listed so its field shows it.
    pub(super) fn logins_with(&self, backend: &str, on: Option<&str>) -> Vec<Option<String>> {
        let mut logins = self.logins(backend);
        if !logins.iter().any(|l| l.as_deref() == on) {
            logins.push(on.map(str::to_owned));
        }
        logins
    }

    /// The login a switch to agent `backend` starts on: its default one, or its first login profile where that isn't there.
    pub(in crate::tui) fn first_login(&self, backend: &str) -> Option<String> {
        self.logins(backend).into_iter().next().flatten()
    }

    pub(super) fn cycle_login_profile(&self, f: &mut Form, d: isize) {
        let choices = self.logins_with(&f.backend, f.login_profile.as_deref());
        let i = choices.iter().position(|c| *c == f.login_profile).unwrap_or(0);
        f.login_profile.clone_from(&choices[cycle(i, d, choices.len())]);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Bot, Overlay, test_app};
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent};
    use serde_json::json;

    /// The editor of bot `bot`, on `field`.
    fn editor(app: &mut App, bot: &Value, field: Field) -> Box<Form> {
        app.bots.insert("b".into(), Bot::parse(bot).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        f.field = FIELDS.iter().position(|x| *x == field).expect("the field");
        f
    }

    fn press(app: &mut App, f: Box<Form>, key: KeyCode) -> Box<Form> {
        let Some(Overlay::Form(f)) = app.form_key(f, KeyEvent::from(key)) else { panic!("the editor stays") };
        f
    }

    fn agents() -> Vec<Value> {
        let login_profiles = json!([
            {"id": "a1", "name": "ada@example.com", "signedIn": true},
            {"id": "a2", "name": null, "signedIn": false},
            {"id": "a3", "name": "old@example.com", "signedIn": false},
        ]);
        vec![
            json!({"id": "claude", "name": "Claude Code", "available": true, "installed": true, "loginProfiles": login_profiles}),
            json!({"id": "gemini", "name": "Gemini", "available": true, "installed": true}),
            json!({"id": "codex", "name": "Codex", "available": true, "installed": true, "loginProfiles": [], "defaultLoginProfile": {"name": "Work"}}),
        ]
    }

    #[tokio::test]
    async fn the_login_profile_field_steps_through_the_ones_a_bot_can_run_on() {
        let mut app = test_app();
        app.backends = agents();
        let bot = json!({"id": "b", "name": "B", "backend": "claude", "loginProfile": "a3"});
        let f = editor(&mut app, &bot, Field::LoginProfile);
        assert_eq!(f.changes(), json!({}));
        let f = press(&mut app, f, KeyCode::Right);
        assert_eq!(
            f.changes(),
            json!({"loginProfile": null}),
            "back to the computer's own sign-in, as an explicit null"
        );
        let f = press(&mut app, f, KeyCode::Right);
        assert_eq!(f.changes(), json!({"loginProfile": "a1"}), "then the signed-in ones");
        let f = press(&mut app, f, KeyCode::Right);
        assert_eq!(f.login_profile, None, "a signed-out one shows only while it is the bot's");
        let f = press(&mut app, f, KeyCode::Left);
        assert_eq!(f.login_profile.as_deref(), Some("a1"));
    }

    #[tokio::test]
    async fn changing_the_agent_clears_the_login_profile() {
        let mut app = test_app();
        app.backends = agents();
        let bot = json!({"id": "b", "name": "B", "backend": "claude", "loginProfile": "a1",
            "fallbacks": [{"backend": "gemini"}, {"backend": "gemini", "loginProfile": "g1"}]});
        let f = editor(&mut app, &bot, Field::Agent);
        let f = press(&mut app, f, KeyCode::Right);
        assert_eq!((f.backend.as_str(), f.login_profile.as_deref()), ("gemini", None));
        let kept: Vec<_> = f.fallbacks.iter().map(|x| x.login_profile.as_deref()).collect();
        assert_eq!(kept, [Some("g1")], "only the step on the new agent's default login goes");
        assert_eq!(f.changes()["loginProfile"], Value::Null);
        // Gemini has no login profiles: the field is skipped both ways.
        let f = press(&mut app, f, KeyCode::Tab);
        assert_eq!(f.current(), Field::Model);
        let f = press(&mut app, f, KeyCode::BackTab);
        assert_eq!(f.current(), Field::Agent);
        let f = press(&mut app, f, KeyCode::Left);
        let f = press(&mut app, f, KeyCode::Tab);
        assert_eq!((f.backend.as_str(), f.current()), ("claude", Field::LoginProfile));
    }

    #[tokio::test]
    async fn the_agent_field_steps_only_through_agents_with_a_login_and_the_bots_own() {
        let mut app = test_app();
        let work = json!([{"id": "w", "name": "Work", "signedIn": true}]);
        app.backends = vec![
            json!({"id": "claude", "available": true, "installed": true, "defaultLogin": true}),
            json!({"id": "kiro", "available": true, "installed": true, "signedIn": false, "defaultLogin": false, "loginProfiles": work}),
            json!({"id": "dirac", "available": true, "registry": "dirac", "defaultLogin": false}),
        ];
        assert_eq!(app.agent_choices("claude"), ["claude", "kiro"], "no login: not listed");
        assert_eq!(app.agent_choices("dirac"), ["claude", "kiro", "dirac"], "the one in use stays");
        let f = editor(&mut app, &json!({"id": "b", "name": "B", "backend": "claude"}), Field::Agent);
        let f = press(&mut app, f, KeyCode::Right);
        assert_eq!((f.backend.as_str(), f.login_profile.as_deref()), ("kiro", Some("w")), "on the login it has");
        assert_eq!(app.logins_with("kiro", Some("w")), [Some("w".to_owned())], "its default login isn't there");
        assert_eq!(app.logins_with("dirac", None), [None], "never empty for the login in use");
        let f = press(&mut app, f, KeyCode::Right);
        assert_eq!((f.backend.as_str(), f.login_profile.as_deref()), ("claude", None));
    }

    #[tokio::test]
    async fn the_login_profile_field_shows_only_for_an_agent_with_login_profiles() {
        use ratatui::{Terminal, backend::TestBackend};
        let mut app = test_app();
        app.backends = agents();
        let mut drawn = |bot: Value| {
            let f = editor(&mut app, &bot, Field::Name);
            app.overlays.push(Overlay::Form(f));
            let mut terminal = Terminal::new(TestBackend::new(100, 60)).expect("terminal");
            terminal.draw(|frame| crate::tui::view::draw(frame, &mut app)).expect("draw the form");
            app.overlays.clear();
            terminal.backend().buffer().content().iter().map(ratatui::buffer::Cell::symbol).collect::<String>()
        };
        assert!(drawn(json!({"id": "b", "name": "B", "backend": "claude"})).contains("Default login profile"));
        let signed_out = drawn(json!({"id": "b", "name": "B", "backend": "claude", "loginProfile": "a2"}));
        assert!(signed_out.contains("New login profile") && signed_out.contains("Not signed in"), "{signed_out}");
        assert!(!drawn(json!({"id": "b", "name": "B", "backend": "gemini"})).contains("Default login profile"));
        assert!(drawn(json!({"id": "b", "name": "B", "backend": "codex"})).contains("‹ Work ›"), "named by the user");
    }
}
