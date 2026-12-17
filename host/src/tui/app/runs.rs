//! The bot form's Fast mode, Summarize and Permissions: one set of fields for the chat and, with Thread settings on, its
//! threads (`Scope`), each on the agent of the conversation it sets. The threads' start as the chat's when Thread
//! settings turn on (Fast mode only on the chat's agent), as the host runs a thread that has none of its own.

use codync_mem::compaction::{Sizes, Threshold};

use super::{Bot, Form, Runs, Scope, cycle};

impl Runs {
    /// Bot `b`'s chat's.
    pub(super) fn chat(b: &Bot) -> Self {
        Self { mode: b.mode.clone(), fast: b.fast_mode, compaction: b.compaction, compaction_typed: String::new() }
    }

    /// Bot `b`'s threads' with Thread settings on: theirs where set, else the chat's as the threads run them.
    pub(super) fn threads(b: &Bot) -> Self {
        let Some(agent) = &b.thread_agent else { return Self::default() };
        let chat = Self::chat(b).for_threads(agent.backend == b.backend);
        Self {
            mode: b.thread_mode.clone().or(chat.mode),
            fast: b.thread_fast_mode.unwrap_or(chat.fast),
            compaction: b.thread_compaction.or(chat.compaction),
            compaction_typed: String::new(),
        }
    }

    /// The chat's, copied for its threads as Thread settings turn on: Fast mode only on the chat's agent (`same`), and
    /// a summarize setting whatever the chat's agent offers, the threads' may.
    pub(super) fn for_threads(&self, same: bool) -> Self {
        Self {
            mode: self.mode.clone(),
            fast: self.fast && same,
            compaction: Some(self.compaction.unwrap_or_default()),
            compaction_typed: String::new(),
        }
    }
}

impl Form {
    pub fn runs(&self, scope: Scope) -> &Runs {
        match scope {
            Scope::Chat => &self.chat,
            Scope::Threads => &self.threads,
        }
    }

    pub(super) fn runs_mut(&mut self, scope: Scope) -> &mut Runs {
        match scope {
            Scope::Chat => &mut self.chat,
            Scope::Threads => &mut self.threads,
        }
    }

    /// The agent and login whose conversation `scope` sets: the bot's, or its threads'.
    pub fn agent_of(&self, scope: Scope) -> (&str, Option<&str>) {
        match (scope, &self.thread_agent) {
            (Scope::Threads, Some(agent)) => (&agent.backend, agent.login_profile.as_deref()),
            _ => (&self.backend, self.login_profile.as_deref()),
        }
    }

    /// The sizes `scope`'s conversation can be summarized at: the chat's window's, which the threads share on its agent.
    pub fn sizes(&self, scope: Scope) -> Option<&Sizes> {
        self.compaction_sizes.as_ref().filter(|_| self.agent_of(scope).0 == self.backend)
    }

    /// Where `scope`'s agent compacts on its own by the user's settings, shown beside Auto.
    pub fn own_size(&self, scope: Scope) -> Option<u64> {
        self.agent_compact_size.filter(|_| self.agent_of(scope).0 == self.backend)
    }

    pub(super) fn toggle_fast(&mut self, scope: Scope) {
        let runs = self.runs_mut(scope);
        runs.fast = !runs.fast;
    }

    /// When Codync summarizes `scope`'s conversation, in the order ← → steps through: the named choices, then the
    /// sizes a menu lists.
    pub fn compaction_choices(&self, scope: Scope) -> Vec<Threshold> {
        choices(self.sizes(scope))
    }

    /// A digit typed into the size (thousands of tokens), or Backspace (`None`); held to the window's sizes on save.
    pub(super) fn type_compaction(&mut self, scope: Scope, digit: Option<char>) {
        if self.sizes(scope).is_none() {
            return;
        }
        let runs = self.runs_mut(scope);
        if runs.compaction.is_none() {
            return;
        }
        match digit {
            Some(c) if runs.compaction_typed.len() < 4 => runs.compaction_typed.push(c),
            Some(_) => return,
            None => {
                runs.compaction_typed.pop();
            }
        }
        if let Ok(k) = runs.compaction_typed.parse::<u64>() {
            runs.compaction = Some(Threshold::Tokens(k * 1000));
        }
    }

    pub(super) fn cycle_compaction(&mut self, scope: Scope, d: isize) {
        let choices = self.compaction_choices(scope);
        let runs = self.runs_mut(scope);
        let Some(now) = runs.compaction else { return };
        runs.compaction_typed.clear();
        runs.compaction = Some(step_compaction(choices, now, d));
    }

    /// `scope`'s summarize setting as saved: a size held to the sizes its window takes.
    pub(super) fn compaction_saved(&self, scope: Scope) -> Option<Threshold> {
        self.runs(scope).compaction.map(|at| match (at, self.sizes(scope)) {
            (Threshold::Tokens(n), Some(sizes)) => Threshold::Tokens(sizes.fit(n)),
            _ => at,
        })
    }
}

/// What a summarize setting steps through: the named choices, then the sizes a menu lists.
pub fn choices(sizes: Option<&Sizes>) -> Vec<Threshold> {
    let presets = sizes.iter().flat_map(|s| s.presets.iter().map(|&n| Threshold::Tokens(n)));
    [Threshold::Off, Threshold::Early, Threshold::Proactive, Threshold::NearLimit].into_iter().chain(presets).collect()
}

/// The setting `d` (±1) from `now` among `choices`; a size of one's own steps from its place among the presets.
pub fn step_compaction(mut choices: Vec<Threshold>, now: Threshold, d: isize) -> Threshold {
    if let Threshold::Tokens(n) = now
        && !choices.contains(&now)
    {
        choices.insert(choices.partition_point(|c| !matches!(c, Threshold::Tokens(p) if *p > n)), now);
    }
    let i = choices.iter().position(|c| *c == now).unwrap_or(0);
    choices[cycle(i, d, choices.len())]
}

#[cfg(test)]
mod tests {
    use super::super::{App, FIELDS, Field, Overlay, test_app};
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent};
    use serde_json::{Value, json};

    fn editor(app: &mut App, bot: &Value) -> Box<Form> {
        app.backends = ["claude", "codex"]
            .iter()
            .map(|id| json!({"id": id, "name": id, "available": true, "installed": true}))
            .collect();
        app.bots.insert("b".into(), Bot::parse(bot).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(f)) = app.overlays.pop() else { panic!("the editor opens") };
        f
    }

    fn press(app: &mut App, mut f: Box<Form>, field: Field, keys: &[KeyCode]) -> Box<Form> {
        f.field = FIELDS.iter().position(|x| *x == field).expect("the field");
        for key in keys {
            let Some(Overlay::Form(next)) = app.form_key(f, KeyEvent::from(*key)) else { panic!("the editor stays") };
            f = next;
        }
        f
    }

    #[tokio::test]
    async fn thread_settings_start_from_the_chats_and_change_with_the_chats_own_fields() {
        let mut app = test_app();
        app.thread_options = true;
        let bot = json!({"id": "b", "name": "B", "backend": "claude", "mode": "acceptEdits", "fastMode": true,
            "compaction": "early", "threadAgent": null, "threadFallbacks": []});
        let f = editor(&mut app, &bot);
        let threads =
            [Field::Fast(Scope::Threads), Field::Compaction(Scope::Threads), Field::Permissions(Scope::Threads)];
        assert!(threads.iter().all(|x| !app.field_shown(&f, *x)), "off: the chat's");
        let f = press(&mut app, f, Field::ThreadSettings, &[KeyCode::Char(' ')]);
        assert!(threads.iter().all(|x| app.field_shown(&f, *x)));
        let changes = f.changes();
        assert_eq!(
            (&changes["threadMode"], &changes["threadFastMode"], &changes["threadCompaction"]),
            (&json!("acceptEdits"), &json!(true), &json!("early")),
            "copied from the chat's"
        );
        // The same fields as the chat's, on the threads' own.
        let f = press(&mut app, f, Field::Fast(Scope::Threads), &[KeyCode::Char(' ')]);
        let f = press(&mut app, f, Field::Compaction(Scope::Threads), &[KeyCode::Right]);
        let changes = f.changes();
        assert_eq!((&changes["threadFastMode"], &changes["threadCompaction"]), (&json!(false), &json!("proactive")));
        assert!(changes.get("fastMode").is_none() && changes.get("compaction").is_none(), "the chat's stay");

        // On another agent the chat's window and Fast mode stay with the chat; off, they go with Thread settings.
        let f = press(&mut app, f, Field::ThreadAgent, &[KeyCode::Right]);
        assert_eq!(f.agent_of(Scope::Threads).0, "codex");
        assert!(f.sizes(Scope::Threads).is_none(), "the chat's window isn't the threads' agent's");
        assert!(!f.chat.for_threads(false).fast, "Fast mode only on the chat's agent");
        let f = press(&mut app, f, Field::ThreadSettings, &[KeyCode::Char(' ')]);
        assert_eq!(f.changes(), json!({}), "back as it opened");
    }

    #[tokio::test]
    async fn a_bot_whose_threads_follow_the_chat_shows_the_chats_and_an_older_host_sends_none() {
        let mut app = test_app();
        app.thread_options = true;
        let bot = json!({"id": "b", "name": "B", "backend": "claude", "mode": "plan", "fastMode": true,
            "threadAgent": {"backend": "claude"}, "threadFallbacks": [], "threadCompaction": "nearLimit"});
        let f = editor(&mut app, &bot);
        assert_eq!(f.threads.mode.as_deref(), Some("plan"));
        assert!(f.threads.fast);
        assert_eq!(f.threads.compaction, Some(Threshold::NearLimit));
        app.thread_options = false;
        let f = editor(&mut app, &bot);
        assert!(!app.field_shown(&f, Field::Permissions(Scope::Threads)));
        assert!(f.changes().get("threadMode").is_none());
    }
}
