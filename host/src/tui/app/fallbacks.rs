//! The bot form's Fallbacks field: the logins that carry on, in order, when the bot's own can't answer
//! (`agent::fallback`). A login is an agent on one of its login profiles or (none) on its default one, the bot's own agent
//! on another login profile included; a login comes again on another model (the host keeps each login and model once).
//! ←/→ picks a fallback or the "+ add" slot after them; space adds the next step on the slot (the bot's own agent on a
//! login the chain doesn't have first, suggested: the same session carries on; then a login the chain has, on a model it
//! doesn't run yet) and cycles a fallback's model, past the ones other steps run on its login; `a` gives a fallback the
//! next agent; `c` its agent's next login; `[`/`]` move it; `x` removes it. There is no limit on how many. `A` on a
//! failure notice that offers a fallback opens the field.

use crossterm::event::{KeyCode, KeyEvent};

use super::{App, Bot, Entry, FIELDS, Field, Form, Overlay, Scope, cycle};
use crate::store::Fallback;

impl App {
    /// The agent bot a failure notice in chat `chat` offers a fallback for: in a group, the member whose agent failed.
    pub(in crate::tui) fn fallback_owner(&self, chat: &str, e: &Entry) -> Option<&Bot> {
        let id = e.data["author"].as_str().unwrap_or(chat);
        self.bots.get(id).filter(|b| e.adds_fallback() && !b.group)
    }

    /// `A` on such a notice: that bot's settings, on its Fallbacks field.
    pub(super) fn add_fallback(&mut self, chat: &str, e: &Entry) {
        let Some(id) = self.fallback_owner(chat, e).map(|b| b.id.clone()) else { return };
        self.edit_bot_of(&id);
        if let Some(Overlay::Form(f)) = self.overlays.last_mut() {
            f.field = FIELDS.iter().position(|x| *x == Field::Fallbacks).unwrap_or(0);
        }
    }

    /// A key on the Fallbacks field (or Thread settings' Threads' fallbacks); whether it was one of the field's.
    pub(super) fn fallback_key(&mut self, f: &mut Form, k: KeyEvent) -> bool {
        let len = chain(f).len();
        // The models of the chain's logins tell which are left to add.
        for step in steps_but(f, None) {
            self.want_models(&step.backend, step.login_profile.as_deref());
        }
        let slots = len + usize::from(self.next_step(f).is_some());
        let at = f.sub.min(slots.saturating_sub(1));
        match k.code {
            KeyCode::Left | KeyCode::Right => {
                f.sub = cycle(at, if k.code == KeyCode::Left { -1 } else { 1 }, slots.max(1));
            }
            KeyCode::Char(' ') if at == len => {
                if let Some(step) = self.next_step(f) {
                    self.want_models(&step.backend, step.login_profile.as_deref());
                    chain_mut(f).push(step);
                }
            }
            KeyCode::Char(' ') if at < len => {
                let taken = steps_but(f, Some(at));
                let original = chain(f)[at].clone();
                let mut step = original.clone();
                // The next model no other step runs on this login (staying on the current one keeps its settings).
                for _ in 0..self
                    .models_for(&step.backend, step.login_profile.as_deref())
                    .map_or(1, |m| m.as_ref().map_or(1, |l| l.len() + 1))
                {
                    self.cycle_step_model(&mut step);
                    if !same_step(&step, &original) && !taken.iter().any(|t| same_step(t, &step)) {
                        chain_mut(f)[at] = step;
                        break;
                    }
                }
            }
            KeyCode::Char('a') if at < len => {
                // The agents after this step's, around to the ones before it.
                let own = chain(f)[at].backend.clone();
                let mut agents = self.step_agents();
                let i = agents.iter().position(|a| *a == own);
                agents.rotate_left(i.map_or(0, |i| i + 1));
                let other = agents.into_iter().filter(|a| *a != own).find_map(|a| self.free_step(f, &a, Some(at)));
                if let Some(step) = other {
                    self.want_models(&step.backend, step.login_profile.as_deref());
                    chain_mut(f)[at] = step;
                }
            }
            KeyCode::Char('c') if at < len => {
                // Its agent's next login with a model left: its own model there, else one no other step runs on it.
                let step = chain(f)[at].clone();
                let logins = self.logins(&step.backend);
                let i = logins.iter().position(|l| *l == step.login_profile).unwrap_or(0);
                let taken = steps_but(f, Some(at));
                let next = (1..logins.len()).find_map(|d| {
                    let login_profile = logins[cycle(i, d.cast_signed(), logins.len())].clone();
                    let moved = Fallback { login_profile: login_profile.clone(), ..step.clone() };
                    if taken.iter().any(|t| same_step(t, &moved)) {
                        // Without the model's settings, which belonged to the one it left.
                        self.free_on(&taken, &step.backend, login_profile.as_deref())
                            .map(|free| Fallback { command: moved.command.clone(), ..free })
                    } else {
                        Some(moved)
                    }
                });
                if let Some(next) = next {
                    self.want_models(&next.backend, next.login_profile.as_deref());
                    chain_mut(f)[at] = next;
                }
            }
            KeyCode::Char('[') if at > 0 && at < len => {
                chain_mut(f).swap(at, at - 1);
                f.sub = at - 1;
            }
            KeyCode::Char(']') if at + 1 < len => {
                chain_mut(f).swap(at, at + 1);
                f.sub = at + 1;
            }
            KeyCode::Char('x') | KeyCode::Backspace | KeyCode::Delete if at < len => {
                chain_mut(f).remove(at);
            }
            _ => return false,
        }
        true
    }

    /// Thread settings on: its threads start on the bot's own agent, model, fallbacks, permissions, Fast mode and
    /// summarize setting (on a custom command, which a step can't be, on the first agent one can); off: no threads'
    /// agent or chain, and the chat's settings.
    pub(super) fn toggle_thread_settings(&mut self, f: &mut Form) {
        if f.thread_agent.take().is_some() {
            f.thread_fallbacks.clear();
            return;
        }
        if f.backend != "custom" {
            let model = f.model.text.trim();
            f.thread_agent = Some(Fallback {
                backend: f.backend.clone(),
                login_profile: f.login_profile.clone(),
                model: (!model.is_empty()).then(|| model.to_owned()),
                model_options: f.model_options().cloned().unwrap_or_default(),
                ..Fallback::default()
            });
            f.thread_fallbacks.clone_from(&f.fallbacks);
            self.want_scoped_modes(&f.bot_id, &f.backend, f.login_profile.as_deref());
        } else if let Some(backend) = self.step_agents().into_iter().next() {
            self.want_models(&backend, None);
            self.want_scoped_modes(&f.bot_id, &backend, None);
            f.thread_agent = Some(Fallback { backend, ..Fallback::default() });
        }
        let same = f.agent_of(Scope::Threads).0 == f.backend;
        f.threads = f.chat.for_threads(same);
    }

    /// ←/→ on Threads' agent: the next agent a step can be on, on its default login; a threads' fallback there goes.
    pub(super) fn cycle_thread_agent(&mut self, f: &mut Form, d: isize) {
        let agents = self.step_agents();
        let Some(agent) = &f.thread_agent else { return };
        if agents.is_empty() {
            return;
        }
        let i = agents.iter().position(|a| *a == agent.backend).unwrap_or(0);
        let backend = agents[cycle(i, d, agents.len())].clone();
        let head = Fallback { backend: backend.clone(), ..Fallback::default() };
        f.thread_fallbacks = crate::agent::fallback::chain::behind_step(std::mem::take(&mut f.thread_fallbacks), &head);
        self.want_models(&backend, None);
        self.want_scoped_modes(&f.bot_id, &backend, None);
        f.thread_agent = Some(Fallback { backend, ..Fallback::default() });
    }

    /// Space on a fallback or on Threads' agent: its next model.
    pub(in crate::tui) fn cycle_step_model(&mut self, step: &mut Fallback) {
        self.want_models(&step.backend, step.login_profile.as_deref());
        if let Some(model) =
            self.cycle_model(&step.backend, step.login_profile.as_deref(), step.model.as_deref().unwrap_or_default(), 1)
        {
            step.model = (!model.is_empty()).then_some(model);
            step.model_options.clear();
        }
    }

    /// `c` on Threads' agent: its next login; a threads' fallback on that login goes.
    pub(super) fn cycle_thread_login(&mut self, f: &mut Form) {
        let Some(agent) = f.thread_agent.as_mut() else { return };
        let logins = self.logins(&agent.backend);
        let i = logins.iter().position(|l| *l == agent.login_profile).unwrap_or(0);
        agent.login_profile.clone_from(&logins[cycle(i, 1, logins.len())]);
        let head = agent.clone();
        f.thread_fallbacks = crate::agent::fallback::chain::behind_step(std::mem::take(&mut f.thread_fallbacks), &head);
        self.want_models(&head.backend, head.login_profile.as_deref());
        self.want_scoped_modes(&f.bot_id, &head.backend, head.login_profile.as_deref());
    }

    /// Whether "+ add" has another login or model to add to the chain (`chat`: the bot's own, else Threads' fallbacks).
    pub(in crate::tui) fn can_add_fallback(&self, f: &Form, chat: bool) -> bool {
        self.next_step_for(f, !chat).is_some()
    }

    /// The step "+ add" adds: the chain's own agent on a login the chain doesn't have first, which resumes the same session
    /// with nothing lost, then the next agent with such a login, then a login the chain has on a model it doesn't run
    /// yet (the chain's own agent first). None while every login runs all its models, or their lists haven't come.
    fn next_step(&self, f: &Form) -> Option<Fallback> {
        self.next_step_for(f, threads(f))
    }

    fn next_step_for(&self, f: &Form, for_threads: bool) -> Option<Fallback> {
        let own = head_for(f, for_threads).0;
        let mut agents = self.step_agents();
        agents.sort_by_key(|a| a != own);
        let unused = agents
            .iter()
            .find_map(|a| self.unused_logins_for(f, a, for_threads).into_iter().next().map(|l| (a.clone(), l)));
        if let Some((backend, login_profile)) = unused {
            return Some(Fallback { backend, login_profile, ..Fallback::default() });
        }
        let taken = steps_but_for(f, for_threads, None);
        agents.iter().find_map(|a| self.logins(a).into_iter().find_map(|l| self.free_on(&taken, a, l.as_deref())))
    }

    /// What "+ add" on the focused chain suggests: the chain's own agent on another of its logins ("suggested · same
    /// session"); none when that agent has no login the chain doesn't have.
    pub(in crate::tui) fn suggested_step(&self, f: &Form) -> Option<Fallback> {
        let own = head(f).0;
        let login = self.unused_logins_for(f, own, threads(f)).into_iter().next()?;
        Some(Fallback { backend: own.to_owned(), login_profile: login, ..Fallback::default() })
    }

    /// Runnable agents a step can be on, in the pickers' order.
    pub(in crate::tui) fn step_agents(&self) -> Vec<String> {
        self.agent_choices().into_iter().filter(|a| a != "custom").collect()
    }

    /// Agent `backend`'s logins: its default one (`None`), then its signed-in login profiles.
    fn logins(&self, backend: &str) -> Vec<Option<String>> {
        let login_profiles = self.login_profiles(backend).unwrap_or_default().iter().filter(|a| a["signedIn"] == true);
        std::iter::once(None)
            .chain(login_profiles.filter_map(|a| a["id"].as_str()).map(|id| Some(id.to_owned())))
            .collect()
    }

    /// The logins of agent `backend` the chain (`for_threads` or chat), its first agent's included, doesn't have.
    fn unused_logins_for(&self, f: &Form, backend: &str, for_threads: bool) -> Vec<Option<String>> {
        let (own, own_login) = head_for(f, for_threads);
        let list = if for_threads { &f.thread_fallbacks } else { &f.fallbacks };
        let taken = |l: &Option<String>| {
            (own == backend && own_login == l.as_deref())
                || list.iter().any(|x| x.backend == backend && x.login_profile == *l)
        };
        self.logins(backend).into_iter().filter(|l| !taken(l)).collect()
    }

    /// A step on agent `backend` for the chain but step `but`: on its first login the chain doesn't have (its default
    /// model), else on a login with a model no step runs yet. None while there is none, or its lists haven't come.
    fn free_step(&self, f: &Form, backend: &str, but: Option<usize>) -> Option<Fallback> {
        let taken = steps_but(f, but);
        self.logins(backend)
            .into_iter()
            .find_map(|login_profile| self.free_on(&taken, backend, login_profile.as_deref()))
    }

    /// A step on `backend`'s login `login_profile` no step of `taken` is: the agent's default on a login `taken` doesn't
    /// have, else its first listed model `taken` doesn't run yet, the default last. None when it runs them all, or the
    /// list hasn't come.
    fn free_on(&self, taken: &[Fallback], backend: &str, login_profile: Option<&str>) -> Option<Fallback> {
        let on = |model: Option<String>| Fallback {
            backend: backend.to_owned(),
            login_profile: login_profile.map(str::to_owned),
            model,
            ..Fallback::default()
        };
        if !taken.iter().any(|t| t.backend == backend && t.login_profile.as_deref() == login_profile) {
            return Some(on(None));
        }
        let listed = self.models_for(backend, login_profile).and_then(Option::as_ref).into_iter().flatten();
        let models = listed.filter(|m| !m.name.to_lowercase().starts_with("default")).map(|m| Some(m.id.clone()));
        models.chain([None]).map(on).find(|step| !taken.iter().any(|t| same_step(t, step)))
    }
}

/// Whether the focused field is Thread settings' Threads' fallbacks, not the bot's own.
fn threads(f: &Form) -> bool {
    f.current() == Field::ThreadFallbacks
}

/// The chain the focused field edits.
fn chain(f: &Form) -> &[Fallback] {
    if threads(f) { &f.thread_fallbacks } else { &f.fallbacks }
}

fn chain_mut(f: &mut Form) -> &mut Vec<Fallback> {
    if threads(f) { &mut f.thread_fallbacks } else { &mut f.fallbacks }
}

/// The focused chain's steps but fallback `but`'s, its first agent's included (on its model).
fn steps_but(f: &Form, but: Option<usize>) -> Vec<Fallback> {
    steps_but_for(f, threads(f), but)
}

fn steps_but_for(f: &Form, for_threads: bool, but: Option<usize>) -> Vec<Fallback> {
    let model = f.model.text.trim();
    let first = f.thread_agent.clone().filter(|_| for_threads).unwrap_or_else(|| Fallback {
        backend: f.backend.clone(),
        login_profile: f.login_profile.clone(),
        model: (!model.is_empty()).then(|| model.to_owned()),
        ..Fallback::default()
    });
    let list = if for_threads { &f.thread_fallbacks } else { &f.fallbacks };
    let rest = list.iter().enumerate().filter(|(i, _)| Some(*i) != but).map(|(_, x)| x.clone());
    std::iter::once(first).chain(rest).collect()
}

/// Whether two steps are one: the same login on the same model (the host's `step_key`; none, empty and `default` alike).
fn same_step(a: &Fallback, b: &Fallback) -> bool {
    let model = |f: &Fallback| f.model.clone().filter(|m| !m.is_empty() && m != "default");
    a.backend == b.backend && a.login_profile == b.login_profile && model(a) == model(b)
}

/// The agent and login that chain starts at: the bot's own, or its threads'.
fn head(f: &Form) -> (&str, Option<&str>) {
    head_for(f, threads(f))
}

fn head_for(f: &Form, for_threads: bool) -> (&str, Option<&str>) {
    match f.thread_agent.as_ref().filter(|_| for_threads) {
        Some(agent) => (&agent.backend, agent.login_profile.as_deref()),
        None => (&f.backend, f.login_profile.as_deref()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_app;
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn the_fallbacks_field_adds_moves_and_removes_agents() {
        let mut app = test_app();
        app.backends = ["claude", "codex", "gemini"]
            .iter()
            .map(|id| json!({"id": id, "name": id, "available": true, "installed": true}))
            .collect();
        let bot =
            json!({"id": "b", "name": "Lead", "backend": "claude", "fallbacks": [{"backend": "codex", "model": null}]});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        f.field = FIELDS.iter().position(|x| *x == Field::Fallbacks).expect("a fallbacks field");
        let key = |c: KeyCode| KeyEvent::from(c);
        assert!(app.fallback_key(&mut f, key(KeyCode::Right)), "to the add slot");
        assert!(app.fallback_key(&mut f, key(KeyCode::Char(' '))));
        let agents = |f: &Form| f.fallbacks.iter().map(|x| x.backend.clone()).collect::<Vec<_>>();
        assert_eq!(agents(&f), ["codex", "gemini"], "the next free agent, never the bot's own");
        assert!(f.dirty());
        f.sub = 1;
        app.fallback_key(&mut f, key(KeyCode::Char('[')));
        assert_eq!((agents(&f), f.sub), (vec!["gemini".to_owned(), "codex".to_owned()], 0));
        app.fallback_key(&mut f, key(KeyCode::Char('x')));
        assert_eq!(agents(&f), ["codex"]);
        assert!(!app.fallback_key(&mut f, key(KeyCode::Char('q'))), "other keys aren't the field's");
        assert!(!f.dirty(), "back to the list it opened with");
    }

    #[tokio::test]
    async fn add_suggests_the_bots_own_agent_on_another_login_first() {
        let mut app = test_app();
        app.backends = vec![
            json!({"id": "claude", "name": "Claude Code", "available": true, "installed": true}),
            json!({"id": "codex", "name": "Codex", "available": true, "installed": true,
                "loginProfiles": [{"id": "c1", "name": "Home", "signedIn": true}]}),
        ];
        app.bots.insert("b".into(), Bot::parse(&json!({"id": "b", "name": "B", "backend": "codex"})).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        f.field = FIELDS.iter().position(|x| *x == Field::Fallbacks).expect("a fallbacks field");
        let suggested = app.suggested_step(&f).expect("its own agent has another login");
        assert_eq!(
            crate::tui::view::step_label(&app, &suggested),
            "Codex (Home) · default",
            "before Claude Code, though the pickers list it first"
        );
        app.fallback_key(&mut f, KeyEvent::from(KeyCode::Char(' ')));
        assert_eq!(f.fallbacks.last().map(|x| x.login_profile.as_deref()), Some(Some("c1")));
        assert!(app.suggested_step(&f).is_none(), "every login of its own agent is in the chain");
        f.sub = 1;
        app.fallback_key(&mut f, KeyEvent::from(KeyCode::Char(' ')));
        assert_eq!(f.fallbacks.last().map(|x| x.backend.as_str()), Some("claude"), "then the next agent");
    }

    #[tokio::test]
    async fn a_fallback_runs_on_a_free_login_the_bots_own_agent_included() {
        let mut app = test_app();
        let login_profiles = json!([
            {"id": "a1", "name": "Work", "signedIn": true},
            {"id": "a2", "signedIn": true},
            {"id": "a3", "signedIn": false},
        ]);
        app.backends = vec![
            json!({"id": "claude", "name": "Claude Code", "available": true, "installed": true, "loginProfiles": login_profiles}),
            json!({"id": "codex", "name": "Codex", "available": true, "installed": true}),
        ];
        let bot = json!({"id": "b", "name": "Lead", "backend": "claude", "loginProfile": "a1", "model": "opus",
            "agentStep": {"agent": "claude", "loginProfile": "a2", "step": 2},
            "resting": [{"agent": "claude", "loginProfile": "a1", "until": i64::MAX, "reason": "usageLimit"}]});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        let key = |c: char| KeyEvent::from(KeyCode::Char(c));
        let steps =
            |f: &Form| f.fallbacks.iter().map(|x| (x.backend.clone(), x.login_profile.clone())).collect::<Vec<_>>();
        let (claude, codex) =
            (|a: Option<&str>| ("claude".to_owned(), a.map(str::to_owned)), ("codex".to_owned(), None));
        app.fallback_key(&mut f, key(' '));
        assert_eq!(steps(&f), [claude(None)], "its own agent, on the first login it isn't on");
        app.fallback_key(&mut f, key('c'));
        assert_eq!(
            steps(&f),
            [claude(Some("a1"))],
            "then its signed-in login profiles, the bot's own on another model"
        );
        app.fallback_key(&mut f, key('c'));
        app.fallback_key(&mut f, key('c'));
        assert_eq!(steps(&f), [claude(None)], "never a signed-out one");
        f.sub = 1;
        app.fallback_key(&mut f, key(' '));
        f.sub = 2;
        app.fallback_key(&mut f, key(' '));
        assert_eq!(steps(&f), [claude(None), claude(Some("a2")), codex.clone()], "logins the chain doesn't have first");
        f.sub = 0;
        app.fallback_key(&mut f, key('a'));
        assert_eq!(steps(&f)[0], claude(None), "Codex runs its only login's default already, its list not in: none");
        let listed = |ids: &[&str]| {
            let model = |id: &str| super::super::AgentModel {
                id: id.into(),
                name: id.into(),
                options: Vec::new(),
                options_error: None,
            };
            Some(ids.iter().map(|id| model(id)).collect())
        };
        app.models.insert(("codex".into(), None), listed(&["o3"]));
        app.fallback_key(&mut f, key('a'));
        let on = |f: &Form| (f.fallbacks[0].backend.clone(), f.fallbacks[0].model.clone());
        let on_last = |f: &Form| f.fallbacks.last().map(|x| (x.backend.clone(), x.model.clone())).expect("a step");
        assert_eq!(on(&f), ("codex".into(), Some("o3".into())), "then a model its login doesn't run yet");
        // Space cycles its models past the ones other steps run on its login, and "+ add" takes the next one left.
        // Staying on the current model when no other is free keeps its model_options intact.
        f.fallbacks[2].model = Some("o3".into());
        f.fallbacks[0].model = None;
        f.fallbacks[0].model_options.insert("effort".into(), "high".into());
        app.fallback_key(&mut f, key(' '));
        assert_eq!(on(&f).1, None, "o3 runs in step 3: around to the default, the one free");
        assert_eq!(f.fallbacks[0].model_options.get("effort").map(String::as_str), Some("high"), "settings kept");
        f.sub = 3;
        app.fallback_key(&mut f, key(' '));
        assert_eq!(steps(&f).len(), 4, "no limit on how many");
        assert_eq!(steps(&f)[3], claude(None), "a login the chain doesn't have first");
        // Every login used: the next is one that has a model left (Claude Code's on a1 runs only opus, in the head).
        app.models.insert(("codex".into(), None), listed(&["o3", "o4"]));
        f.sub = 4;
        app.fallback_key(&mut f, key(' '));
        assert_eq!(steps(&f)[4], claude(Some("a1")), "the head's login, on the agent's default");
        f.sub = 5;
        app.fallback_key(&mut f, key(' '));
        assert_eq!(on_last(&f), ("codex".into(), Some("o4".into())), "then Codex on the model it doesn't run yet");
        // Every login's models used: "+ add" hides.
        assert!(!app.can_add_fallback(&f, true), "nothing left to add");
        f.fallbacks.truncate(1);
        // Claude Code lists its default as a model too: Space goes past it, not stuck on the same step.
        app.models.insert(("claude".into(), Some("a1".into())), listed(&["default", "haiku"]));
        f.fallbacks[0] = Fallback { backend: "claude".into(), login_profile: Some("a1".into()), ..Fallback::default() };
        f.sub = 0;
        app.fallback_key(&mut f, key(' '));
        assert_eq!(on(&f).1.as_deref(), Some("haiku"), "past the listed default");
        f.fallbacks[0] = Fallback { backend: "claude".into(), login_profile: Some("a1".into()), ..Fallback::default() };
        let cfg = |f: &Form| {
            let mut cfg: crate::store::BotConfig = serde_json::from_value(
                json!({"id": "b", "name": "B", "backend": "claude", "loginProfile": "a1", "model": "opus"}),
            )
            .expect("a bot");
            cfg.fallbacks.clone_from(&f.fallbacks);
            cfg
        };
        crate::agent::init_runtime();
        crate::agent::fallback::check(&cfg(&f)).expect("the bot's own login, on the agent's default model");
        f.fallbacks[0].model = Some("opus".into());
        assert!(crate::agent::fallback::check(&cfg(&f)).is_err(), "the bot's own step again");
        f.fallbacks =
            vec![Fallback { backend: "claude".into(), login_profile: Some("a2".into()), ..Fallback::default() }; 2];
        f.fallbacks[1].model = Some("haiku".into());

        let bot = app.bots.get("b");
        let shown = |i: usize| crate::tui::view::step_item(&app, bot, i, &f.fallbacks[i], true);
        assert_eq!(shown(0), "1 Claude Code (New login profile) · default");
        assert_eq!(shown(1), "2 Claude Code (New login profile) · haiku (in use)", "in use by its place, not by login");
        assert!(crate::tui::view::rest_note(bot.expect("the bot"), "claude", Some("a1")).is_some());
        assert!(crate::tui::view::rest_note(bot.expect("the bot"), "claude", None).is_none(), "resting by login");
    }

    #[tokio::test]
    async fn thread_settings_give_the_threads_an_agent_and_fallbacks_of_their_own() {
        let mut app = test_app();
        app.backends = ["claude", "codex", "gemini"]
            .iter()
            .map(|id| json!({"id": id, "name": id, "available": true, "installed": true}))
            .collect();
        let bot = json!({"id": "b", "name": "Lead", "backend": "claude", "model": "opus",
            "fallbacks": [{"backend": "codex", "model": null}], "threadAgent": null, "threadFallbacks": []});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        let at = |field: Field| FIELDS.iter().position(|x| *x == field).expect("the field");
        assert!(app.field_shown(&f, Field::ThreadSettings) && !app.field_shown(&f, Field::ThreadAgent), "off");
        assert_eq!(f.changes().get("threadAgent"), None, "nothing changed yet");

        app.toggle_thread_settings(&mut f);
        let agent = f.thread_agent.clone().expect("on");
        assert_eq!(
            (agent.backend.as_str(), agent.model.as_deref()),
            ("claude", Some("opus")),
            "the bot's own to start"
        );
        assert_eq!(f.thread_fallbacks, f.fallbacks, "and its chain");
        app.cycle_thread_agent(&mut f, 1);
        let agents = |list: &[Fallback]| list.iter().map(|x| x.backend.clone()).collect::<Vec<_>>();
        assert_eq!(f.thread_agent.as_ref().map(|a| a.backend.as_str()), Some("codex"));
        assert_eq!(agents(&f.thread_fallbacks), [] as [String; 0], "the threads' own agent leaves their chain");
        f.field = at(Field::ThreadFallbacks);
        app.fallback_key(&mut f, KeyEvent::from(KeyCode::Char(' ')));
        assert_eq!(agents(&f.thread_fallbacks), ["claude"], "the next agent the threads' chain doesn't have");
        assert_eq!(agents(&f.fallbacks), ["codex"], "the chat's chain is its own");
        assert_eq!(f.changes()["threadAgent"]["backend"], "codex");

        app.toggle_thread_settings(&mut f);
        assert!(f.thread_agent.is_none() && f.thread_fallbacks.is_empty());
        let older = json!({"id": "o", "name": "Old", "backend": "claude"});
        app.bots.insert("o".into(), Bot::parse(&older).expect("a bot"));
        app.edit_bot_of("o");
        let Some(Overlay::Form(f)) = app.overlays.pop() else { panic!("the editor opens") };
        assert!(!app.field_shown(&f, Field::ThreadSettings), "an older host has no Thread settings");
        assert!(!f.dirty(), "nor sends it");
    }

    #[tokio::test]
    async fn a_members_failure_in_a_group_opens_that_members_fallbacks() {
        let mut app = test_app();
        for bot in [
            json!({"id": "ada", "name": "Ada", "backend": "claude"}),
            json!({"id": "g", "name": "Room", "kind": "group", "members": ["ada"]}),
        ] {
            app.bots.insert(bot["id"].as_str().expect("an id").into(), Bot::parse(&bot).expect("a bot"));
        }
        let notice = |data: serde_json::Value| {
            Entry::parse(&json!({"id": "n", "botId": "g", "seq": 1, "kind": "notice", "data": data}))
                .expect("an entry")
                .1
        };
        let failed = notice(json!({"text": "The agent failed", "addFallback": true, "author": "ada"}));
        assert_eq!(app.fallback_owner("g", &failed).map(|b| b.id.as_str()), Some("ada"));
        assert!(app.fallback_owner("g", &notice(json!({"addFallback": true}))).is_none(), "never the group");
        app.add_fallback("g", &failed);
        let Some(Overlay::Form(f)) = app.overlays.last() else { panic!("Ada's editor opens") };
        assert_eq!((f.bot_id.as_str(), FIELDS[f.field]), ("ada", Field::Fallbacks));
    }
}
