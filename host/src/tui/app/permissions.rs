//! The bot form's Permissions, in its agent's section: the modes its agent lists (`codync_agent::modes`), Auto first,
//! which alone say how the bot is approved. The host also offers Antigravity's Turbo (its official launch flag, under
//! the id of a mode that never asks) to the bots that can run it. For an agent with no modes of its own the host lists
//! Codync's Ask me and Approve automatically ([`ASK`], [`APPROVE`]). A bot without a mode (or in Auto on an agent without
//! one) shows as Ask me, one in Codync's own the list lacks as that one, and one in another mode the list lacks as that
//! mode's id: never as more careful than it is. While the list loads, only the bot's own shows.

use super::super::l10n::{fill, tr};
use super::{App, Form, Scope, cycle};
use codync_agent::modes::{APPROVE, ASK, AUTO, BYPASS, Mode};

/// What a running turn still works in while the mode the user picked waits for the next one (a bot's `modeWaits`, a
/// thread's `permissions.waits`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModeWaits {
    /// The agent's name of the mode it works in, which its list may lack.
    pub name: String,
    /// The mode that waits, by its id; none: the agent's default.
    pub next: Option<String>,
}

impl ModeWaits {
    pub fn parse(v: &serde_json::Value) -> Option<Self> {
        Some(Self { name: v["name"].as_str()?.to_owned(), next: v["next"].as_str().map(str::to_owned) })
    }
}

/// One Permissions choice: the mode it sets (`None`: a choice that keeps the bot's as it is).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModeChoice {
    pub mode: Option<String>,
    /// Translated where it is Codync's own (Ask me, Approve automatically, Auto); an agent's mode name as it is.
    pub label: String,
    /// What it does: translated where it is Codync's own, the agent's own words for its mode as they are.
    pub note: Option<String>,
}

impl ModeChoice {
    fn of(mode: &Mode) -> Self {
        let codyncs = mode.id == ASK || mode.id == APPROVE;
        let shown = |text: &str| if codyncs { tr(text).into_owned() } else { text.to_owned() };
        Self { mode: Some(mode.id.clone()), label: shown(&mode.name), note: mode.description.as_deref().map(shown) }
    }

    /// The bot's own mode where the list lacks it: none, or Auto on an agent without one, is the agent's default
    /// (Ask me); Codync's own shows by its name; any other is its id.
    fn unlisted(mode: Option<&str>, loading: bool) -> Self {
        let label = match mode {
            Some(AUTO) if loading => tr("Auto").into_owned(),
            None | Some(AUTO | ASK) => tr("Ask me").into_owned(),
            Some(APPROVE) => tr("Approve automatically").into_owned(),
            Some(id) if loading => id.to_owned(),
            Some(_) => tr("Not available").into_owned(),
        };
        Self { mode: None, label, note: None }
    }
}

/// The modes an agent's model list came with (`agentModels`), Auto first and listed as `auto`.
pub fn parse_modes(v: &serde_json::Value) -> Vec<Mode> {
    serde_json::from_value(v["modes"].clone()).unwrap_or_default()
}

impl App {
    /// What the form offers for `scope`'s agent, and which one its setting shows as.
    pub fn mode_choices(&self, f: &Form, scope: Scope) -> (Vec<ModeChoice>, usize) {
        let (backend, login_profile) = f.agent_of(scope);
        self.choices_for(Some(&f.bot_id), backend, login_profile, f.runs(scope).mode.as_deref())
    }

    /// What agent `backend` on `login_profile` offers for `bot_id` (when scoped), and which one `mode` shows as.
    pub(in crate::tui) fn choices_for(
        &self,
        bot_id: Option<&str>,
        backend: &str,
        login_profile: Option<&str>,
        mode: Option<&str>,
    ) -> (Vec<ModeChoice>, usize) {
        let scoped = bot_id
            .filter(|id| !id.is_empty())
            .and_then(|id| self.scoped_modes.get(&Self::scoped_mode_key(id, backend, login_profile)))
            .and_then(Option::as_ref);
        let shared = self.modes.get(&Self::model_key(backend, login_profile));
        // The agent's own modes from the live shared list, with the bot-scoped answer's Turbo added; that answer alone
        // while there is no shared list.
        let modes: Vec<&Mode> = match (shared, scoped) {
            (Some(shared), scoped) => {
                let turbo = scoped
                    .and_then(|s| s.iter().find(|m| m.id == BYPASS))
                    .filter(|_| shared.iter().all(|m| m.id != BYPASS));
                shared.iter().chain(turbo).collect()
            }
            (None, Some(scoped)) => scoped.iter().collect(),
            (None, None) => return (vec![ModeChoice::unlisted(mode, true)], 0),
        };
        let mut choices: Vec<ModeChoice> = modes.into_iter().map(ModeChoice::of).collect();
        let at = |id: &str| choices.iter().position(|c| c.mode.as_deref() == Some(id));
        let found = match mode {
            Some(id) if at(id).is_some() => at(id),
            None | Some(AUTO) => at(ASK),
            Some(_) => None,
        };
        let selected = found.unwrap_or_else(|| {
            choices.push(ModeChoice::unlisted(
                mode,
                mode != Some(AUTO) && choices.iter().all(|c| matches!(c.mode.as_deref(), Some(ASK | APPROVE))),
            ));
            choices.len() - 1
        });
        (choices, selected)
    }

    /// What `mode` shows as, named as the agent it runs on lists it (the headers of a chat and of a thread's page).
    pub fn mode_shown(
        &self,
        bot_id: Option<&str>,
        backend: &str,
        login_profile: Option<&str>,
        mode: Option<&str>,
    ) -> String {
        let (mut choices, selected) = self.choices_for(bot_id, backend, login_profile, mode);
        choices.swap_remove(selected).label
    }

    /// [`Self::mode_shown`] for what a turn works in, with the mode that `waits` for the next one: "Manual · Accept edits
    /// applies from the next turn".
    pub fn turn_mode_shown(
        &self,
        bot_id: Option<&str>,
        backend: &str,
        login_profile: Option<&str>,
        mode: Option<&str>,
        waits: Option<&ModeWaits>,
    ) -> String {
        let Some(waits) = waits else { return self.mode_shown(bot_id, backend, login_profile, mode) };
        let (mut choices, selected) = self.choices_for(bot_id, backend, login_profile, mode);
        let now = choices.swap_remove(selected);
        // One the list lacks goes by the agent's name of it, Codync's own by its own.
        let codyncs = matches!(mode, None | Some(AUTO | ASK | APPROVE));
        let now = if now.mode.is_some() || codyncs { now.label } else { waits.name.clone() };
        let next = self.mode_shown(bot_id, backend, login_profile, waits.next.as_deref());
        format!("{now} · {}", fill(&tr("{mode} applies from the next turn"), &[("mode", &next)]))
    }

    /// The choice `scope`'s setting shows as.
    pub fn mode_choice(&self, f: &Form, scope: Scope) -> ModeChoice {
        let (mut choices, selected) = self.mode_choices(f, scope);
        choices.swap_remove(selected)
    }

    pub(super) fn cycle_mode(&mut self, f: &mut Form, scope: Scope, d: isize) {
        let (backend, login_profile) = f.agent_of(scope);
        self.want_scoped_modes(&f.bot_id, backend, login_profile);
        let (choices, selected) = self.mode_choices(f, scope);
        if let Some(mode) = &choices[cycle(selected, d, choices.len())].mode {
            f.runs_mut(scope).mode = Some(mode.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Overlay, test_app};
    use super::*;
    use serde_json::{Value, json};

    fn form(app: &mut App, bot: &Value) -> Form {
        app.bots.insert("b".into(), super::super::Bot::parse(bot).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(f)) = app.overlays.pop() else { panic!("the editor opens") };
        *f
    }

    fn labels(app: &App, f: &Form) -> Vec<String> {
        app.mode_choices(f, Scope::Chat).0.into_iter().map(|c| c.label).collect()
    }

    #[tokio::test]
    async fn permissions_are_the_agents_modes_alone() {
        let mut app = test_app();
        let codex = json!({"modes": [{"id": "auto", "name": "Auto review", "description": "Only ask for unsafe actions"},
            {"id": "read-only", "name": "Read-only"}, {"id": "agent-full-access", "name": "Full access"}]});
        app.modes.insert(("codex".into(), None), parse_modes(&codex));
        let mut f = form(&mut app, &json!({"id": "b", "backend": "codex", "mode": "auto"}));
        let auto = app.mode_choice(&f, Scope::Chat);
        assert_eq!((auto.label.as_str(), auto.note.as_deref()), ("Auto review", Some("Only ask for unsafe actions")));
        assert_eq!(labels(&app, &f), ["Auto review", "Read-only", "Full access"]);
        assert_eq!(app.mode_shown(Some("b"), "codex", None, Some("read-only")), "Read-only");
        app.cycle_mode(&mut f, Scope::Chat, 1);
        assert_eq!(f.chat.mode.as_deref(), Some("read-only"));
        app.cycle_mode(&mut f, Scope::Chat, 1);
        assert_eq!(f.changes(), json!({"mode": "agent-full-access"}));

        // A bot without a mode is the agent's default, and one in a mode the list lacks shows it; neither is offered
        // back once left.
        f.chat.mode = None;
        assert_eq!(labels(&app, &f), ["Auto review", "Read-only", "Full access", "Ask me"]);
        f.chat.mode = Some("bypassPermissions".into());
        assert_eq!(app.mode_choice(&f, Scope::Chat).label, "Not available");
        app.cycle_mode(&mut f, Scope::Chat, 1);
        assert_eq!(f.chat.mode.as_deref(), Some("auto"));

        // An agent without modes lists Codync's two; Auto there is Ask me. One whose list hasn't come shows its own.
        let own =
            json!({"modes": [{"id": "ask", "name": "Ask me"}, {"id": "approveAll", "name": "Approve automatically"}]});
        app.modes.insert(("gemini".into(), None), parse_modes(&own));
        let mut f = form(&mut app, &json!({"id": "b", "backend": "gemini", "mode": "auto"}));
        assert_eq!(labels(&app, &f), ["Ask me", "Approve automatically"]);
        assert_eq!(app.mode_choice(&f, Scope::Chat).label, "Ask me");
        app.cycle_mode(&mut f, Scope::Chat, 1);
        assert_eq!(f.chat.mode.as_deref(), Some(APPROVE));
        let f = form(&mut app, &json!({"id": "b", "backend": "other", "mode": "auto"}));
        assert_eq!(labels(&app, &f), ["Auto"]);
        // Codync's own on an agent with modes: by its name, not its id.
        let f = form(&mut app, &json!({"id": "b", "backend": "codex", "mode": APPROVE}));
        assert_eq!(app.mode_choice(&f, Scope::Chat).label, "Approve automatically");

        // A bot-scoped reply adds Turbo only for that bot without polluting the shared cache.
        let mut f_eligible = form(&mut app, &json!({"id": "b", "backend": "antigravity", "mode": "auto"}));
        let shared_agy = json!({"modes": [{"id": "default", "name": "Default"}, {"id": "auto", "name": "Auto"}]});
        app.on_sheet_reply(
            crate::tui::manage::Reply::Models(("antigravity".into(), None)),
            Ok(json!({"models": [{"id": "m1", "name": "M1"}], "modes": shared_agy["modes"], "fastMode": true})),
        );
        let scoped_agy = json!({"models": [{"id": "scoped", "name": "Scoped"}],
            "modes": [{"id": "default", "name": "Default"}, {"id": "auto", "name": "Auto"}, {"id": BYPASS, "name": "Turbo"}]});
        app.on_sheet_reply(
            crate::tui::manage::Reply::ScopedModes(("b".into(), "antigravity".into(), None)),
            Ok(scoped_agy),
        );
        assert!(app.has_fast_mode("antigravity", None));
        assert_eq!(app.models_for("antigravity", None).and_then(Option::as_ref).map(|m| m[0].id.as_str()), Some("m1"));
        assert!(!app.modes[&("antigravity".into(), None)].iter().any(|m| m.id == BYPASS));

        assert_eq!(labels(&app, &f_eligible), ["Default", "Auto", "Turbo"]);
        app.cycle_mode(&mut f_eligible, Scope::Chat, 1);
        assert_eq!(f_eligible.chat.mode.as_deref(), Some(BYPASS));

        app.bots.insert(
            "other".into(),
            super::super::Bot::parse(&json!({"id": "other", "backend": "antigravity", "mode": "auto"})).expect("other"),
        );
        app.selected = Some("other".into());
        app.edit_bot();
        let Some(Overlay::Form(f_other)) = app.overlays.pop() else { panic!("other form") };
        assert_eq!(labels(&app, &f_other), ["Default", "Auto"]);
    }

    #[tokio::test]
    async fn routine_bot_activity_keeps_turbo_while_eligibility_and_network_changes_refresh() {
        use super::super::{Field, Msg, Scope, next_request, recording_host};
        use crate::tui::manage::Reply;
        use crate::tui::net::Client;
        use crossterm::event::{KeyCode, KeyEvent};

        let (base, mut requests) = recording_host().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new(&base, Some("token")), tx, String::new());
        let bot_v1 = json!({
            "id": "b", "name": "B", "backend": "antigravity", "mode": "auto",
            "status": "idle", "activity": "", "unread": 0
        });
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": bot_v1})));
        app.selected = Some("b".into());
        app.edit_bot();

        let shared_agy = json!({"models": [{"id": "m1", "name": "M1"}],
            "modes": [{"id": "default", "name": "Default"}, {"id": "auto", "name": "Auto"}]});
        let scoped_agy = json!({"models": [{"id": "m1", "name": "M1"}],
            "modes": [{"id": "default", "name": "Default"}, {"id": "auto", "name": "Auto"}, {"id": BYPASS, "name": "Turbo"}]});
        app.on_sheet_reply(Reply::Models(("antigravity".into(), None)), Ok(shared_agy));
        app.on_sheet_reply(Reply::ScopedModes(("b".into(), "antigravity".into(), None)), Ok(scoped_agy.clone()));

        // Drain initial requests emitted when edit_bot opened.
        while requests.try_recv().is_ok() {}

        // Normal status/activity/unread bot updates must not drop scoped Turbo.
        let bot_busy = json!({
            "id": "b", "name": "B", "backend": "antigravity", "mode": "auto",
            "status": "working", "activity": "Thinking…", "unread": 2
        });
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": bot_busy})));
        assert!(app.scoped_modes.contains_key(&("b".into(), "antigravity".into(), None)));
        let Some(Overlay::Form(mut form_box)) = app.overlays.pop() else { panic!("open form") };
        assert_eq!(labels(&app, &form_box), ["Default", "Auto", "Turbo"]);
        app.cycle_mode(&mut form_box, Scope::Chat, 1);
        assert_eq!(form_box.chat.mode.as_deref(), Some(BYPASS));
        app.overlays.push(Overlay::Form(form_box));

        // Network changes clear stale cache AND re-request scoped modes for the open form.
        app.on_msg(Msg::Event(json!({"type": "network", "network": {}})));
        let mut saw_scoped = false;
        for _ in 0..4 {
            let req = next_request(&mut requests).await;
            if req.contains("/api/agentModels") && req.contains("\"botId\":\"b\"") {
                saw_scoped = true;
                break;
            }
        }
        assert!(saw_scoped, "network change must re-fetch scoped modes for open form");

        // Eligibility change (login profile change) invalidates and re-requests scoped modes.
        app.on_sheet_reply(Reply::ScopedModes(("b".into(), "antigravity".into(), None)), Ok(scoped_agy));
        while requests.try_recv().is_ok() {}
        let bot_login = json!({
            "id": "b", "name": "B", "backend": "antigravity", "loginProfile": "prof-2", "mode": "auto"
        });
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": bot_login})));
        let mut saw_refetch = false;
        for _ in 0..4 {
            let req = next_request(&mut requests).await;
            if req.contains("/api/agentModels") && req.contains("\"botId\":\"b\"") {
                saw_refetch = true;
                break;
            }
        }
        assert!(saw_refetch, "eligibility change must invalidate and re-fetch open form scoped modes");

        // Pressing Right on Field::Permissions when scoped_modes entry is absent recovers by requesting it.
        app.scoped_modes.clear();
        while requests.try_recv().is_ok() {}
        if let Some(Overlay::Form(f)) = app.overlays.last_mut() {
            f.field =
                super::super::FIELDS.iter().position(|x| *x == Field::Permissions(Scope::Chat)).expect("permissions");
        }
        app.on_key(KeyEvent::from(KeyCode::Right));
        let req = next_request(&mut requests).await;
        assert!(req.contains("/api/agentModels") && req.contains("\"botId\":\"b\""));
    }
}
