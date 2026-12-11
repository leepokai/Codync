//! The bot form's Permissions, in its agent's section: the modes its agent lists (`codync_agent::modes`), Auto first,
//! which alone say how the bot is approved. The host also offers Turbo on eligible Antigravity bots. For an agent with no
//! modes of its own the host lists Codync's Ask me and Approve automatically ([`ASK`], [`APPROVE`]). A bot without a mode
//! (or in Auto on an agent without one) shows as Ask me, one in Codync's own the list lacks as that one, and one in
//! another mode the list lacks as that mode's id: never as more careful than it is. While the list loads, only the bot's own shows.

use super::super::l10n::tr;
use super::{App, Form, Scope, cycle};
use codync_agent::modes::{APPROVE, ASK, AUTO, Mode};
use codync_agent::turbo::TURBO;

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
        let codyncs = mode.id == ASK || mode.id == APPROVE || mode.id == TURBO;
        let shown = |text: &str| if codyncs { tr(text).into_owned() } else { text.to_owned() };
        Self { mode: Some(mode.id.clone()), label: shown(&mode.name), note: mode.description.as_deref().map(shown) }
    }

    /// The bot's own mode where the list lacks it: none, or Auto on an agent without one, is the agent's default
    /// (Ask me); Codync's own shows by its name; any other is its id.
    fn unlisted(mode: Option<&str>, loading: bool) -> Self {
        let label = match mode {
            Some(TURBO) => tr("Turbo").into_owned(),
            Some(AUTO) if loading => tr("Auto").into_owned(),
            None | Some(AUTO | ASK) => tr("Ask me").into_owned(),
            Some(APPROVE) => tr("Approve automatically").into_owned(),
            Some(id) => id.to_owned(),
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
        self.choices_on(backend, login_profile, f.runs(scope).mode.as_deref())
    }

    /// What agent `backend` on `login_profile` offers, and which one `mode` shows as.
    pub(in crate::tui) fn choices_on(
        &self,
        backend: &str,
        login_profile: Option<&str>,
        mode: Option<&str>,
    ) -> (Vec<ModeChoice>, usize) {
        let Some(modes) = self.modes.get(&Self::model_key(backend, login_profile)) else {
            return (vec![ModeChoice::unlisted(mode, true)], 0);
        };
        let mut choices: Vec<ModeChoice> = modes.iter().map(ModeChoice::of).collect();
        let at = |id: &str| choices.iter().position(|c| c.mode.as_deref() == Some(id));
        let found = match mode {
            Some(id) if at(id).is_some() => at(id),
            None | Some(AUTO) => at(ASK),
            Some(_) => None,
        };
        let selected = found.unwrap_or_else(|| {
            choices.push(ModeChoice::unlisted(mode, false));
            choices.len() - 1
        });
        (choices, selected)
    }

    /// What a thread's permissions show as, named as the agent it runs on lists its mode (a thread's page header).
    pub fn permissions_shown(&self, p: &super::Permissions) -> String {
        let (mut choices, selected) = self.choices_on(&p.agent, p.login_profile.as_deref(), p.mode.as_deref());
        choices.swap_remove(selected).label
    }

    /// The choice `scope`'s setting shows as.
    pub fn mode_choice(&self, f: &Form, scope: Scope) -> ModeChoice {
        let (mut choices, selected) = self.mode_choices(f, scope);
        choices.swap_remove(selected)
    }

    /// What a bot's mode is called on its agent, as far as the list that came says.
    pub fn mode_name<'a>(&'a self, backend: &str, login_profile: Option<&str>, id: &'a str) -> &'a str {
        let listed = self
            .modes
            .get(&Self::model_key(backend, login_profile))
            .or_else(|| self.modes.get(&Self::model_key(backend, None)))
            .and_then(|modes| modes.iter().find(|m| m.id == id));
        listed.map_or(id, |m| m.name.as_str())
    }

    pub(super) fn cycle_mode(&self, f: &mut Form, scope: Scope, d: isize) {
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
        assert_eq!(app.mode_name("codex", None, "read-only"), "Read-only");
        app.cycle_mode(&mut f, Scope::Chat, 1);
        assert_eq!(f.chat.mode.as_deref(), Some("read-only"));
        app.cycle_mode(&mut f, Scope::Chat, 1);
        assert_eq!(f.changes(), json!({"mode": "agent-full-access"}));

        // A bot without a mode is the agent's default, and one in a mode the list lacks shows it; neither is offered
        // back once left.
        f.chat.mode = None;
        assert_eq!(labels(&app, &f), ["Auto review", "Read-only", "Full access", "Ask me"]);
        f.chat.mode = Some("bypassPermissions".into());
        assert_eq!(app.mode_choice(&f, Scope::Chat).label, "bypassPermissions");
        app.cycle_mode(&mut f, Scope::Chat, 1);
        assert_eq!(f.chat.mode.as_deref(), Some("auto"));

        let mut f = form(&mut app, &json!({"id": "b", "backend": "codex", "mode": TURBO}));
        assert_eq!(app.mode_choice(&f, Scope::Chat).label, "Turbo");
        assert_eq!(labels(&app, &f), ["Auto review", "Read-only", "Full access", "Turbo"]);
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
    }
}
