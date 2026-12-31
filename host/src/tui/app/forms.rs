//! The bot settings form.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::{Value, json};
use std::collections::BTreeMap;

use super::{
    After, AgentSwitch, App, Brake, COLORS, Editor, FIELDS, Field, Form, GroupField, GroupForm, IdlePart, MAX_THREADS,
    Overlay, Runs, SHAPES, Scope, Threads, Toggle, cycle, merge_toggles, pressed,
};
use crate::tui::l10n::{fill, tr};
use crate::tui::manage::Page;

impl App {
    pub(in crate::tui) fn edit_bot(&mut self) {
        if let Some(id) = self.selected.clone() {
            self.edit_bot_of(&id);
        }
    }

    /// Opens bot `id`'s settings (a group's: its name, about and members).
    pub(in crate::tui) fn edit_bot_of(&mut self, id: &str) {
        // A conversation has no settings of its own.
        let Some(b) = self.bots.get(id).filter(|b| !b.conversation).cloned() else { return };
        // A group another computer has is changed there.
        if let Some(owner) = &b.owned_by {
            self.flash(&fill(&tr("This group is on {computer}: change it there."), &[("computer", &owner.computer)]));
            return;
        }
        if b.group {
            self.overlays.push(Overlay::Group(GroupForm {
                group_id: Some(b.id.clone()),
                name: Editor::with(&b.name),
                about: Editor::with(&b.description),
                members: b.everyone().map(str::to_owned).collect(),
                limits: b
                    .limits
                    .iter()
                    .filter(|(k, _)| super::ui::GROUP_LIMITS.contains(k))
                    .map(|(k, l)| (*k, *l))
                    .collect(),
                field: GroupField::Name,
                cursor: 0,
                error: None,
                saving: false,
            }));
            self.load_elsewhere();
            return;
        }
        self.refresh_sandbox(&b.id);
        let mut f = Form {
            bot_id: b.id.clone(),
            name: Editor::with(&b.name),
            instructions: Editor::with(&b.description),
            backend: b.backend.clone(),
            login_profile: b.login_profile.clone(),
            model: Editor::with(b.model.as_deref().unwrap_or_default()),
            model_options: (b.model.clone().unwrap_or_default(), b.model_options.clone()),
            chat: Runs::chat(&b),
            fallbacks: b.fallbacks.clone(),
            self_fallbacks: b.self_fallbacks,
            has_thread_settings: b.thread_fallbacks.is_some(),
            thread_agent: b.thread_agent.clone(),
            thread_fallbacks: b.thread_fallbacks.clone().unwrap_or_default(),
            has_thread_options: self.thread_options,
            threads: Runs::threads(&b),
            cwd: if b.managed_workspace { String::new() } else { b.cwd.clone() },
            max_threads: b.max_threads,
            // A bot's own folder keeps all its work in one place: no switch there. With projects, the mode instead.
            thread_worktrees: b.thread_worktrees.filter(|_| b.git_repo && !b.managed_workspace && !self.projects),
            slow_near_limit: b.slow_near_limit,
            pause_near_limit: b.pause_near_limit,
            agent_messaging: b.agent_messaging,
            harness_mcp: b.harness_mcp,
            limits: b
                .limits
                .iter()
                .filter(|(k, _)| FIELDS.contains(&Field::Limit(**k)))
                .map(|(k, l)| (*k, *l))
                .collect(),
            projects: self.projects.then(|| b.projects.clone()),
            worktree_mode: b.worktree_mode.unwrap_or_default(),
            shared_folders: (self.projects && self.worktree_fill).then(|| b.shared_folders.clone()),
            project: 0,
            shared_name: Editor::default(),
            sandbox_item: Editor::default(),
            notify: b.notify,
            notification_level: b.notification_level,
            computer: b.computer,
            browser: b.browser,
            manage_team: b.manage_team,
            offered_to_network: b.offered_to_network,
            reachable_by_assistants: b.reachable_by_assistants,
            compaction_sizes: b.compaction_sizes.clone(),
            agent_compact_size: b.agent_compact_size,
            idle_compaction: b.idle_compaction,
            idle_compaction_via: b.idle_compaction_via.clone(),
            idle_choices: b.idle_choices.clone(),
            cache_warming: b.cache_warming,
            color: COLORS.iter().position(|c| *c == b.color).unwrap_or(7),
            shape: SHAPES.iter().position(|s| *s == b.shape).unwrap_or(0),
            connectors: b.connectors.iter().map(|id| Toggle { id: id.clone(), name: id.clone(), on: true }).collect(),
            skills: b.skills.iter().map(|id| Toggle { id: id.clone(), name: id.clone(), on: true }).collect(),
            field: 0,
            sub: 0,
            error: None,
            saving: false,
            opened: Value::Null,
        };
        merge_toggles(&mut f.connectors, &self.market.0);
        merge_toggles(&mut f.skills, &self.market.1);
        f.opened = f.body();
        self.want_models(&b.backend, b.login_profile.as_deref());
        self.refresh_scoped_modes(&b.id, &b.backend, b.login_profile.as_deref());
        // The threads' agent's list too: their Permissions are chosen from it.
        if let Some(agent) = &f.thread_agent {
            self.want_models(&agent.backend, agent.login_profile.as_deref());
            self.refresh_scoped_modes(&b.id, &agent.backend, agent.login_profile.as_deref());
        }
        self.overlays.push(Overlay::Form(Box::new(f)));
        self.call("connectors", json!({}), After::Connectors);
        self.call("skills", json!({}), After::Skills);
    }

    pub(super) fn form_key(&mut self, mut f: Box<Form>, k: KeyEvent) -> Option<Overlay> {
        if let Some(page) = Page::Settings.step(k) {
            if f.dirty() {
                f.error = Some("Save with ^S first, or Esc to drop the changes.".into());
                return Some(Overlay::Form(f));
            }
            self.open_page(page);
            return None;
        }
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && k.code == KeyCode::Char('o') && !f.saving && self.custom_icons {
            let target = format!("bot:{}", f.bot_id);
            self.overlays.push(Overlay::Form(f));
            self.overlays.push(Overlay::Fields(Box::new(crate::tui::manage::icon_fields(target))));
            return None;
        }
        let field = f.current();
        if matches!(field, Field::Fallbacks | Field::ThreadFallbacks) && self.fallback_key(&mut f, k) {
            return Some(Overlay::Form(f));
        }
        if field == Field::Projects && f.project_key(k) {
            return Some(Overlay::Form(f));
        }
        if field == Field::SharedFolders
            && let Some(project) = self.shared_project(&f).map(str::to_owned)
            && f.shared_key(&project, k)
        {
            return Some(Overlay::Form(f));
        }
        if let Some(asks) = self.sandbox_key(&mut f, k) {
            if !asks {
                return Some(Overlay::Form(f));
            }
            let id = f.bot_id.clone();
            self.overlays.push(Overlay::Form(f));
            self.confirm_apps_bare(&id);
            return None;
        }
        match k.code {
            KeyCode::Esc => return None,
            KeyCode::Char('s') if ctrl => {
                self.save_form(&mut f);
            }
            KeyCode::Tab | KeyCode::Down => {
                f.field = self.step_field(&f, 1);
                f.sub = 0;
            }
            KeyCode::BackTab | KeyCode::Up => {
                f.field = self.step_field(&f, -1);
                f.sub = 0;
            }
            KeyCode::Enter
                if field == Field::Instructions && k.modifiers.intersects(KeyModifiers::SHIFT | KeyModifiers::ALT) =>
            {
                f.instructions.insert("\n");
            }
            KeyCode::Char('j') if ctrl && field == Field::Instructions => f.instructions.insert("\n"),
            // On a host with projects the field is the bot's home: copied, never changed.
            KeyCode::Char('c') if field == Field::Folder && f.projects.is_some() => {
                if let Some(b) = self.bots.get(&f.bot_id) {
                    super::copy(&b.cwd);
                    self.flash("Copied");
                }
            }
            KeyCode::Backspace | KeyCode::Delete if field == Field::Folder && f.projects.is_none() => f.cwd.clear(),
            // A project or a folder is added with the folder picker (recent, browse, or ^L a path).
            KeyCode::Enter if matches!(field, Field::Projects | Field::SandboxFolders) => {
                self.overlays.push(Overlay::Form(f));
                self.open_folder("");
                return None;
            }
            KeyCode::Enter if field == Field::Folder && f.projects.is_none() => {
                let start = f.cwd.clone();
                self.overlays.push(Overlay::Form(f));
                self.open_folder(&start);
                return None;
            }
            KeyCode::Enter if field == Field::ProjectSettings => {
                let id = f.bot_id.clone();
                self.overlays.push(Overlay::Form(f));
                self.open_project_files(&id);
                return None;
            }
            // A login profile is added and signed in on the agent's own sheet.
            KeyCode::Enter if matches!(field, Field::Agent | Field::LoginProfile) => {
                let backend = f.backend.clone();
                self.overlays.push(Overlay::Form(f));
                self.open_agent(&backend, false);
                return None;
            }
            // The bot's own agent again, while it runs on a fallback.
            KeyCode::Char('b') if field == Field::Agent && self.on_fallback(&f.bot_id) => {
                self.switch_back(&f.bot_id, None);
            }
            KeyCode::Char('i') if field == Field::Skills => {
                let id = f.skills.get(f.sub).map(|t| t.id.clone());
                let skill = self.plugins.1.iter().find(|v| v["id"].as_str() == id.as_deref()).cloned();
                self.overlays.push(Overlay::Form(f));
                if let Some(v) = skill {
                    self.open_skill(&v, false);
                }
                return None;
            }
            KeyCode::Left | KeyCode::Right if field == Field::Model => {
                let d: isize = if k.code == KeyCode::Left { -1 } else { 1 };
                self.want_models(&f.backend, f.login_profile.as_deref());
                if let Some(m) = self.cycle_model(&f.backend, f.login_profile.as_deref(), f.model.text.trim(), d) {
                    f.model = Editor::with(&m);
                }
            }
            KeyCode::Char('c') if field == Field::ThreadAgent => self.cycle_thread_login(&mut f),
            KeyCode::Char(c)
                if let Field::Compaction(scope) = field
                    && c.is_ascii_digit() =>
            {
                f.type_compaction(scope, Some(c));
            }
            KeyCode::Backspace if let Field::Compaction(scope) = field => f.type_compaction(scope, None),
            KeyCode::Char(c)
                if let Field::Idle(part) = field
                    && c.is_ascii_digit() =>
            {
                f.type_idle(part, Some(c));
            }
            KeyCode::Backspace if let Field::Idle(part) = field => f.type_idle(part, None),
            KeyCode::Char(c) if field == Field::MaxThreads && c.is_ascii_digit() => {
                let top = self.threads_limit.min(MAX_THREADS);
                f.max_threads = f.max_threads.map(|n| n.typed(c.to_digit(10).and_then(|d| u8::try_from(d).ok()), top));
            }
            KeyCode::Backspace if field == Field::MaxThreads => {
                f.max_threads = f.max_threads.map(|n| n.typed(None, self.threads_limit.min(MAX_THREADS)));
            }
            KeyCode::Enter => self.save_form(&mut f),
            KeyCode::Left | KeyCode::Right | KeyCode::Char(' ')
                if matches!(
                    field,
                    Field::Agent
                        | Field::LoginProfile
                        | Field::Fast(_)
                        | Field::SelfFallbacks
                        | Field::ThreadSettings
                        | Field::ThreadAgent
                        | Field::MaxThreads
                        | Field::SlowNearLimit
                        | Field::PauseNearLimit
                        | Field::Limit(_)
                        | Field::AgentMessaging
                        | Field::HarnessMcp
                        | Field::ThreadWorktrees
                        | Field::WorktreeMode
                        | Field::ProjectSettings
                        | Field::Permissions(_)
                        | Field::Compaction(_)
                        | Field::IdleCompaction
                        | Field::Idle(_)
                        | Field::CacheWarming
                        | Field::Notify
                        | Field::NotifyLevel
                        | Field::Computer
                        | Field::Browser
                        | Field::Team
                        | Field::Network
                        | Field::Assistants
                        | Field::Color
                        | Field::Shape
                        | Field::ModelOptions
                        | Field::Connectors
                        | Field::Skills
                ) =>
            {
                let d: isize = if k.code == KeyCode::Left { -1 } else { 1 };
                let space = k.code == KeyCode::Char(' ');
                match field {
                    Field::Agent if !space => {
                        let ids = self.agent_choices(&f.backend);
                        if !ids.is_empty() {
                            let i = ids.iter().position(|x| *x == f.backend).unwrap_or(0);
                            f.backend.clone_from(&ids[cycle(i, d, ids.len())]);
                            // Another agent's model ids mean nothing here, and a step is in the chain once.
                            f.model.clear();
                            f.model_options = Default::default();
                            f.login_profile = self.first_login(&f.backend);
                            let own = crate::store::Fallback {
                                backend: f.backend.clone(),
                                login_profile: f.login_profile.clone(),
                                ..Default::default()
                            };
                            f.fallbacks =
                                crate::agent::fallback::chain::behind_step(std::mem::take(&mut f.fallbacks), &own);
                            self.want_models(&f.backend, f.login_profile.as_deref());
                            self.want_scoped_modes(&f.bot_id, &f.backend, f.login_profile.as_deref());
                        }
                    }
                    Field::LoginProfile if !space => {
                        self.cycle_login_profile(&mut f, d);
                        self.want_models(&f.backend, f.login_profile.as_deref());
                        self.want_scoped_modes(&f.bot_id, &f.backend, f.login_profile.as_deref());
                    }
                    Field::Fast(scope) => f.toggle_fast(scope),
                    Field::SelfFallbacks => f.self_fallbacks = !f.self_fallbacks,
                    Field::ThreadSettings => self.toggle_thread_settings(&mut f),
                    Field::ThreadAgent if space => {
                        if let Some(agent) = f.thread_agent.as_mut() {
                            self.cycle_step_model(agent);
                        }
                    }
                    Field::ThreadAgent => self.cycle_thread_agent(&mut f, d),
                    Field::ThreadWorktrees => f.thread_worktrees = f.thread_worktrees.map(|on| !on),
                    // Space turns a brake on or off, ←→ move its percent while it's on.
                    Field::SlowNearLimit | Field::PauseNearLimit => {
                        let brake = if field == Field::SlowNearLimit {
                            &mut f.slow_near_limit
                        } else {
                            &mut f.pause_near_limit
                        };
                        *brake = brake.map(|b| match (space, b.on) {
                            (true, _) => Brake { on: !b.on, ..b },
                            (false, true) => b.stepped(d),
                            (false, false) => b,
                        });
                    }
                    // A limit the same way: space on or off, ←→ its number while it's on.
                    Field::Limit(key) => {
                        if let Some(l) = f.limits.get_mut(&key) {
                            *l = pressed(key.scale(), *l, space, d);
                        }
                    }
                    Field::WorktreeMode if !space => f.cycle_worktree_mode(d),
                    Field::ProjectSettings => self.toggle_project_settings(&f.bot_id),
                    // Unlimited or a number (typed), on a host that has Unlimited.
                    Field::MaxThreads if self.unlimited_threads => f.max_threads = f.max_threads.map(Threads::toggled),
                    Field::Permissions(scope) => self.cycle_mode(&mut f, scope, d),
                    Field::Compaction(scope) => f.cycle_compaction(scope, d),
                    Field::IdleCompaction => f.idle_compaction = f.idle_compaction.map(AgentSwitch::toggled),
                    Field::Idle(part) => f.step_idle(part, d),
                    Field::CacheWarming => f.cache_warming = f.cache_warming.map(AgentSwitch::toggled),
                    Field::Notify => f.notify = !f.notify,
                    Field::NotifyLevel => f.notification_level = super::notify_level::step(f.notification_level, d),
                    // One this computer can't do at all only turns off.
                    Field::Computer => {
                        f.computer = !f.computer && !crate::tui::view::computer_access::impossible(&self.screen);
                    }
                    Field::Browser => f.browser = !f.browser && crate::tui::view::browser::supported(&self.browser),
                    Field::Team => f.manage_team = f.manage_team.map(|on| !on),
                    Field::AgentMessaging => f.agent_messaging = f.agent_messaging.map(|on| !on),
                    Field::HarnessMcp => f.harness_mcp = f.harness_mcp.map(|on| !on),
                    Field::Network => f.offered_to_network = f.offered_to_network.map(|on| !on),
                    Field::Assistants => f.reachable_by_assistants = f.reachable_by_assistants.map(|on| !on),
                    Field::Color if !space => f.color = cycle(f.color, d, COLORS.len()),
                    Field::Shape if !space => f.shape = cycle(f.shape, d, SHAPES.len()),
                    Field::ModelOptions => {
                        let model = f.model.text.trim().to_owned();
                        let offered = self.model_settings(&f.backend, f.login_profile.as_deref(), &model);
                        if !space {
                            f.sub = cycle(f.sub, d, offered.len().max(1));
                        } else if let Some(o) = offered.get(f.sub) {
                            if f.model_options.0 != model {
                                f.model_options = (model, BTreeMap::new());
                            }
                            let now = f.model_options.1.get(&o.id).map(String::as_str);
                            let next = if o.reasoning && !o.values.is_empty() {
                                // The effort's next level; the agent's own one removes the override.
                                o.selection(cycle(o.shown_level(now), 1, o.values.len()))
                            } else {
                                // Default, then each value.
                                let ids: Vec<Option<&str>> = std::iter::once(None)
                                    .chain(o.values.iter().map(|(id, _)| Some(id.as_str())))
                                    .collect();
                                ids[cycle(ids.iter().position(|i| *i == now).unwrap_or(0), 1, ids.len())]
                            };
                            match next.map(str::to_owned) {
                                Some(next) => f.model_options.1.insert(o.id.clone(), next),
                                None => f.model_options.1.remove(&o.id),
                            };
                        }
                    }
                    Field::Connectors | Field::Skills => {
                        let list = if field == Field::Connectors { &mut f.connectors } else { &mut f.skills };
                        if space {
                            if let Some(t) = list.get_mut(f.sub) {
                                t.on = !t.on;
                            }
                        } else if !list.is_empty() {
                            f.sub = cycle(f.sub, d, list.len());
                        }
                    }
                    _ => {}
                }
            }
            _ => {
                let ed = match field {
                    Field::Name => Some(&mut f.name),
                    Field::Instructions => Some(&mut f.instructions),
                    Field::Model => Some(&mut f.model),
                    _ => None,
                };
                if let Some(ed) = ed {
                    ed.key(k);
                }
            }
        }
        Some(Overlay::Form(f))
    }

    fn save_form(&mut self, f: &mut Form) {
        if f.saving {
            return;
        }
        if f.name.text.trim().is_empty() {
            f.error = Some("Name your bot".into());
            return;
        }
        let mut body = f.changes();
        body["id"] = f.bot_id.clone().into();
        f.saving = true;
        f.error = None;
        self.call("updateBot", body, After::Saved);
    }

    /// Whether bot `id` runs on a fallback now.
    pub(in crate::tui) fn on_fallback(&self, id: &str) -> bool {
        self.bots.get(id).is_some_and(super::Bot::on_fallback)
    }

    /// Agents a bot on agent `on` can switch to, the ones installed on this computer first: those with a login to run on,
    /// and its own.
    pub(super) fn agent_choices(&self, on: &str) -> Vec<String> {
        let mut v: Vec<&Value> = self
            .backends
            .iter()
            .filter(|b| b["available"].as_bool().unwrap_or(false) || b["registry"].is_string())
            .filter(|b| b["id"].as_str().is_some_and(|id| id == on || !self.logins(id).is_empty()))
            .collect();
        v.sort_by_key(|b| !b["installed"].as_bool().unwrap_or(false));
        v.iter().filter_map(|b| b["id"].as_str().map(str::to_owned)).collect()
    }
}

impl Form {
    /// The bot as this form would save it.
    fn body(&self) -> Value {
        let model = self.model.text.trim();
        let mut body = json!({
            "name": self.name.text.trim(),
            "description": self.instructions.text.trim(),
            "backend": self.backend,
            "loginProfile": self.login_profile,
            "cwd": self.cwd,
            "maxThreads": self.max_threads.map(Threads::to_wire),
            "threadWorktrees": self.thread_worktrees,
            "slowNearLimit": self.slow_near_limit.map(|b| b.on),
            "slowNearLimitPercent": self.slow_near_limit.and_then(|b| b.percent),
            "pauseNearLimit": self.pause_near_limit.map(|b| b.on),
            "pauseNearLimitPercent": self.pause_near_limit.and_then(|b| b.percent),
            "agentMessaging": self.agent_messaging,
            "limits": self.limits,
            "mode": self.chat.mode,
            "model": if model.is_empty() { Value::Null } else { model.into() },
            "modelOptions": self.model_options().cloned().unwrap_or_default(),
            "fastMode": self.chat.fast,
            "fallbacks": self.fallbacks,
            "selfFallbacks": self.self_fallbacks,
            "notify": self.notify,
            "notificationLevel": self.notification_level,
            "computer": self.computer,
            "browser": self.browser,
            "manageTeam": self.manage_team.unwrap_or_default(),
            "offeredToNetwork": self.offered_to_network.unwrap_or(true),
            "reachableByAssistants": self.reachable_by_assistants.unwrap_or(true),
            "compaction": self.compaction_saved(Scope::Chat),
            "idleCompaction": self.idle_compaction.and_then(AgentSwitch::own),
            "idleCompactionAfter": self.idle_saved(IdlePart::Time),
            "idleCompactionSize": self.idle_saved(IdlePart::Size),
            "cacheWarming": self.cache_warming.and_then(AgentSwitch::own),
            "avatarColor": COLORS[self.color],
            "avatarShape": SHAPES[self.shape],
            "connectors": self.connectors.iter().filter(|t| t.on).map(|t| t.id.clone()).collect::<Vec<_>>(),
            "skills": self.skills.iter().filter(|t| t.on).map(|t| t.id.clone()).collect::<Vec<_>>(),
        });
        if let Some(keep) = self.harness_mcp {
            body["harnessMcp"] = keep.into();
        }
        // Only to a host with projects; it never gets a folder or the old switch, which it would read as a project and
        // as a mode.
        if let (Some(projects), Some(fields)) = (&self.projects, body.as_object_mut()) {
            fields.remove("cwd");
            fields.remove("threadWorktrees");
            fields.insert("projects".into(), json!(projects));
            fields.insert("worktreeMode".into(), json!(self.worktree_mode));
            if let Some(shared) = &self.shared_folders {
                fields.insert("sharedFolders".into(), json!(shared));
            }
        }
        // Only to a host that has Thread settings.
        if self.has_thread_settings {
            body["threadAgent"] = json!(self.thread_agent);
            body["threadFallbacks"] = json!(self.thread_fallbacks);
        }
        // Only to a host that has the threads' own, which Thread settings off leaves to the chat's.
        if self.has_thread_options {
            let on = self.thread_agent.is_some();
            body["threadMode"] = json!(self.threads.mode.as_ref().filter(|_| on));
            body["threadFastMode"] = json!(on.then_some(self.threads.fast));
            body["threadCompaction"] = json!(self.compaction_saved(Scope::Threads).filter(|_| on));
        }
        body
    }

    /// The limit a limit field edits; `None` for other fields or a host without it.
    pub fn limit(&self, field: Field) -> Option<crate::store::Limit> {
        if let Field::Limit(key) = field { self.limits.get(&key).copied() } else { None }
    }

    /// The switch Compact while idle or Keep the cache warm edits; `None` for other fields or where the bot has none.
    pub fn agent_switch(&self, field: Field) -> Option<AgentSwitch> {
        match field {
            Field::IdleCompaction => self.idle_compaction,
            Field::CacheWarming => self.cache_warming,
            _ => None,
        }
    }

    /// The usage brake a brake field edits; `None` for other fields or a host without it.
    pub fn brake(&self, field: Field) -> Option<Brake> {
        match field {
            Field::SlowNearLimit => self.slow_near_limit,
            Field::PauseNearLimit => self.pause_near_limit,
            _ => None,
        }
    }

    /// Whether anything changed since the form opened.
    pub fn dirty(&self) -> bool {
        self.body() != self.opened
    }

    /// What changed since the form opened, as `updateBot` takes it: a change made elsewhere meanwhile (a bot that
    /// manages the team, another device) stays.
    pub(super) fn changes(&self) -> Value {
        let mut body = self.body();
        if let (Some(now), Some(opened)) = (body.as_object_mut(), self.opened.as_object()) {
            now.retain(|key, value| opened.get(key) != Some(value));
            // Only the limits that changed: the host keeps the others as they are.
            if let (Some(limits), Some(was)) =
                (now.get_mut("limits").and_then(Value::as_object_mut), opened["limits"].as_object())
            {
                limits.retain(|key, value| was.get(key) != Some(value));
            }
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::super::{AgentModel, Bot, test_app};
    use super::*;
    use codync_mem::compaction::Threshold;

    #[tokio::test]
    async fn a_brake_turns_on_with_space_and_steps_its_percent_within_the_hosts_range() {
        let mut app = test_app();
        let bot = json!({"id": "b", "backend": "claude", "pauseNearLimit": false, "pauseNearLimitPercent": 90});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        f.field = FIELDS.iter().position(|x| *x == Field::PauseNearLimit).expect("the brake field");
        let mut press = |f, code| match app.form_key(f, KeyEvent::from(code)) {
            Some(Overlay::Form(f)) => f,
            _ => panic!("the editor stays"),
        };
        let f = press(f, KeyCode::Left);
        assert_eq!(f.changes(), json!({}), "off, the arrows leave its percent alone");
        let f = press(f, KeyCode::Char(' '));
        assert_eq!(f.changes(), json!({"pauseNearLimit": true}));
        let f = press(f, KeyCode::Left);
        assert_eq!(f.changes()["pauseNearLimitPercent"], 85);
        let f = (0..4).fold(f, |f, _| press(f, KeyCode::Right));
        assert_eq!(f.changes()["pauseNearLimitPercent"], 95, "stops at the top");
    }

    #[tokio::test]
    async fn use_the_computer_only_turns_off_where_the_computer_cant_do_it() {
        let mut app = test_app();
        app.screen =
            json!({"capabilities": [{"feature": "computerUse", "level": "unsupported", "reason": "noDisplay"}]});
        for (on, after) in [(false, false), (true, false)] {
            let bot = json!({"id": "b", "backend": "claude", "computer": on});
            app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
            app.selected = Some("b".into());
            app.edit_bot();
            let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
            f.field = FIELDS.iter().position(|x| *x == Field::Computer).expect("the field");
            let Some(Overlay::Form(f)) = app.form_key(f, KeyEvent::from(KeyCode::Char(' '))) else { panic!("stays") };
            assert_eq!(f.computer, after);
        }
    }

    #[tokio::test]
    async fn agent_mcp_is_omitted_on_old_hosts_and_changes_independently_of_connectors() {
        let mut app = test_app();
        for bot in
            [json!({"id": "b", "backend": "claude"}), json!({"id": "b", "backend": "claude", "harnessMcp": true})]
        {
            app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
            app.selected = Some("b".into());
            app.edit_bot();
            let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
            assert_eq!(app.field_shown(&f, Field::HarnessMcp), bot.get("harnessMcp").is_some());
            if f.harness_mcp.is_none() {
                assert!(f.body().get("harnessMcp").is_none());
                continue;
            }
            f.field = FIELDS.iter().position(|x| *x == Field::HarnessMcp).expect("the field");
            let Some(Overlay::Form(f)) = app.form_key(f, KeyEvent::from(KeyCode::Char(' '))) else { panic!("stays") };
            assert_eq!(f.changes(), json!({"harnessMcp": false}));
        }
    }

    #[tokio::test]
    async fn the_agents_own_session_messaging_shows_only_where_the_host_offers_it_and_turns_on_with_space() {
        let mut app = test_app();
        for (id, bot) in [
            ("b", json!({"id": "b", "backend": "claude", "agentMessaging": false})),
            ("c", json!({"id": "c", "backend": "codex", "agentMessaging": null})),
        ] {
            app.bots.insert(id.into(), Bot::parse(&bot).expect("a bot"));
        }
        app.selected = Some("c".into());
        app.edit_bot();
        let Some(Overlay::Form(f)) = app.overlays.pop() else { panic!("the editor opens") };
        assert!(!app.field_shown(&f, Field::AgentMessaging), "an agent with none Codync can close");
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        assert!(app.field_shown(&f, Field::AgentMessaging));
        f.field = FIELDS.iter().position(|x| *x == Field::AgentMessaging).expect("the field");
        let Some(Overlay::Form(f)) = app.form_key(f, KeyEvent::from(KeyCode::Char(' '))) else { panic!("stays") };
        assert_eq!(f.changes(), json!({"agentMessaging": true}));
    }

    #[tokio::test]
    async fn compact_while_idle_and_keep_the_cache_warm_show_only_where_the_host_offers_them_and_turn_over_with_space()
    {
        let mut app = test_app();
        for (id, bot) in [
            (
                "b",
                json!({"id": "b", "backend": "claude", "compaction": "off", "idleCompaction": true,
                "cacheWarming": false}),
            ),
            (
                "c",
                json!({"id": "c", "backend": "codex", "compaction": null, "idleCompaction": null,
                "cacheWarming": null}),
            ),
        ] {
            app.bots.insert(id.into(), Bot::parse(&bot).expect("a bot"));
        }
        app.selected = Some("c".into());
        app.edit_bot();
        let Some(Overlay::Form(f)) = app.overlays.pop() else { panic!("the editor opens") };
        assert!(!app.field_shown(&f, Field::IdleCompaction), "Codync doesn't summarize this agent's chats");
        assert!(!app.field_shown(&f, Field::CacheWarming), "an agent without keep-warm pings");
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        for (field, sent) in [
            (Field::IdleCompaction, json!({"idleCompaction": false})),
            (Field::CacheWarming, json!({"idleCompaction": false, "cacheWarming": true})),
        ] {
            assert!(app.field_shown(&f, field));
            f.field = FIELDS.iter().position(|x| *x == field).expect("the field");
            let Some(Overlay::Form(next)) = app.form_key(f, KeyEvent::from(KeyCode::Char(' '))) else {
                panic!("stays")
            };
            f = next;
            assert_eq!(f.changes(), sent);
        }
    }

    #[tokio::test]
    async fn a_switch_set_in_the_agents_own_settings_shows_read_only_and_space_leaves_it() {
        let mut app = test_app();
        let bot = json!({"id": "b", "backend": "claude", "compaction": "off", "idleCompaction": false,
            "idleCompactionFrom": "agent", "cacheWarming": null, "cacheWarmingFrom": "agent"});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        assert_eq!(f.idle_compaction, Some(AgentSwitch::Agent(Some(false))));
        assert_eq!(f.cache_warming, Some(AgentSwitch::Agent(None)), "unknown, still shown");
        for field in [Field::IdleCompaction, Field::CacheWarming] {
            assert!(app.field_shown(&f, field));
            f.field = FIELDS.iter().position(|x| *x == field).expect("the field");
            let Some(Overlay::Form(next)) = app.form_key(f, KeyEvent::from(KeyCode::Char(' '))) else {
                panic!("stays")
            };
            f = next;
            assert_eq!(f.changes(), json!({}), "Codync doesn't change the agent's settings");
        }
    }

    #[tokio::test]
    async fn a_limit_turns_on_with_space_sends_only_itself_and_steps_within_its_scale() {
        use crate::store::{Limit, LimitKey};
        let mut app = test_app();
        let limits = json!({"waitingTasks": {"on": false, "at": 20}, "followUpChain": {"on": true, "at": 24},
            "groupRounds": {"on": false, "at": 3}});
        let bot = json!({"id": "b", "backend": "claude", "limits": limits});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        assert!(!app.field_shown(&f, Field::Limit(LimitKey::GroupRounds)), "a group's limit isn't a bot's");
        assert!(!app.field_shown(&f, Field::Limit(LimitKey::RoutineQueue)), "one the host didn't send");
        f.field = FIELDS.iter().position(|x| *x == Field::Limit(LimitKey::WaitingTasks)).expect("the limit field");
        let mut press = |f, code| match app.form_key(f, KeyEvent::from(code)) {
            Some(Overlay::Form(f)) => f,
            _ => panic!("the editor stays"),
        };
        let f = press(f, KeyCode::Right);
        assert_eq!(f.changes(), json!({}), "off, the arrows leave its number alone");
        let f = press(f, KeyCode::Char(' '));
        assert_eq!(f.changes(), json!({"limits": {"waitingTasks": {"on": true, "at": 20}}}), "only the one changed");
        let f = (0..30).fold(f, |f, _| press(f, KeyCode::Right));
        assert_eq!(
            f.limit(Field::Limit(LimitKey::WaitingTasks)),
            Some(Limit { on: true, at: 100 }),
            "stops at the top"
        );
    }

    /// Every limit the apps show is set here too: a bot's in its form, a group's in its own.
    #[test]
    fn every_limit_has_a_field() {
        let missing: Vec<_> = crate::store::LimitKey::ALL
            .into_iter()
            .filter(|key| !FIELDS.contains(&Field::Limit(*key)) && !crate::tui::app::ui::GROUP_LIMITS.contains(key))
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[tokio::test]
    async fn a_host_without_limits_shows_no_limit_fields() {
        let mut app = test_app();
        app.bots.insert("b".into(), Bot::parse(&json!({"id": "b", "backend": "claude"})).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(f)) = app.overlays.pop() else { panic!("the editor opens") };
        assert!(FIELDS.iter().filter(|x| matches!(x, Field::Limit(_))).all(|x| !app.field_shown(&f, *x)));
        assert_eq!(f.changes(), json!({}));
    }

    #[tokio::test]
    async fn a_host_with_only_slow_near_limit_keeps_the_switch() {
        let mut app = test_app();
        let bot = json!({"id": "b", "backend": "claude", "slowNearLimit": true});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(f)) = app.overlays.pop() else { panic!("the editor opens") };
        assert_eq!(f.brake(Field::SlowNearLimit), Some(Brake { on: true, percent: None }));
        assert_eq!(f.brake(Field::PauseNearLimit), None);
    }

    #[tokio::test]
    async fn changing_agent_clears_default_model_effort() {
        let mut app = test_app();
        app.backends = vec![json!({"id": "claude", "available": true}), json!({"id": "codex", "available": true})];
        let bot = json!({"id": "b", "backend": "claude", "modelOptions": {"effort": "high"}});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("editor opens") };
        f.field = FIELDS.iter().position(|x| *x == Field::Agent).expect("agent field");
        let Some(Overlay::Form(f)) = app.form_key(f, KeyEvent::from(KeyCode::Right)) else { panic!("editor stays") };
        assert_ne!(f.backend, "claude");
        assert!(f.model_options.1.is_empty());
    }

    #[tokio::test]
    async fn model_options_cycle_and_belong_to_their_model() {
        let mut app = test_app();
        let grok = json!({"id": "grok", "name": "Grok", "options": [
            {"id": "fast", "name": "Fast", "values": [{"id": "false", "name": "Off"}, {"id": "true", "name": "On"}]}]});
        app.models.insert(("cursor".into(), None), Some(AgentModel::parse(&grok).into_iter().collect()));
        let bot = json!({"id": "b", "backend": "cursor", "model": "grok", "modelOptions": {"fast": "false"}});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        f.field = FIELDS.iter().position(|x| *x == Field::ModelOptions).expect("an options field");
        let space = KeyEvent::from(KeyCode::Char(' '));
        let Some(Overlay::Form(f)) = app.form_key(f, space) else { panic!("the editor stays") };
        assert_eq!(f.model_options().and_then(|o| o.get("fast")).map(String::as_str), Some("true"));
        let Some(Overlay::Form(mut f)) = app.form_key(f, space) else { panic!("the editor stays") };
        assert!(f.model_options().is_some_and(BTreeMap::is_empty), "back to the agent's default");
        f.model = Editor::with("other");
        assert!(f.model_options().is_none(), "another model starts without settings");
    }

    #[tokio::test]
    async fn effort_cycles_its_levels_and_the_agents_own_removes_the_override() {
        let mut app = test_app();
        let opus = json!({"id": "opus", "name": "Opus", "options": [{"id": "effort", "name": "Effort", "kind": "reasoning",
            "default": "medium", "values": [{"id": "low", "name": "Low"}, {"id": "medium", "name": "Medium"}, {"id": "high", "name": "High"}]}]});
        app.models.insert(("claude".into(), None), Some(AgentModel::parse(&opus).into_iter().collect()));
        let bot = json!({"id": "b", "backend": "claude", "model": "opus", "modelOptions": {"effort": "high"}});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        f.field = FIELDS.iter().position(|x| *x == Field::ModelOptions).expect("an options field");
        let space = KeyEvent::from(KeyCode::Char(' '));
        let effort = |f: &Form| f.model_options().and_then(|o| o.get("effort")).cloned();
        let Some(Overlay::Form(f)) = app.form_key(f, space) else { panic!("the editor stays") };
        assert_eq!(effort(&f).as_deref(), Some("low"), "from High round to Low, no Default stop");
        let Some(Overlay::Form(f)) = app.form_key(f, space) else { panic!("the editor stays") };
        assert_eq!(effort(&f), None, "the agent's own level removes the override");
        let Some(Overlay::Form(f)) = app.form_key(f, space) else { panic!("the editor stays") };
        assert_eq!(effort(&f).as_deref(), Some("high"));
    }

    #[tokio::test]
    async fn a_save_sends_only_what_the_form_changed() {
        let mut app = test_app();
        let bot = json!({"id": "b", "name": "Lead", "backend": "claude", "model": "sonnet"});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        assert_eq!(f.changes(), json!({}));
        f.notify = false;
        assert_eq!(f.changes(), json!({"notify": false}), "a model changed elsewhere meanwhile stays");
    }

    /// Feeds `keys` to the editor, which must stay open.
    fn press(app: &mut App, mut f: Box<Form>, keys: impl IntoIterator<Item = KeyCode>) -> Box<Form> {
        for key in keys {
            let Some(Overlay::Form(next)) = app.form_key(f, KeyEvent::from(key)) else { panic!("the editor stays") };
            f = next;
        }
        f
    }

    /// The editor of a Claude Code bot on `compaction`, at the compaction field, in a window of up to 260K.
    fn compaction_editor(app: &mut App, compaction: &Value) -> Box<Form> {
        let bot = json!({"id": "b", "name": "B", "backend": "claude", "compaction": compaction,
            "compactionTokens": {"min": 50_000, "max": 260_000, "step": 10_000, "presets": [100_000, 200_000]}});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        f.field = FIELDS.iter().position(|x| *x == Field::Compaction(Scope::Chat)).expect("a compaction field");
        f
    }

    #[tokio::test]
    async fn the_compaction_threshold_steps_through_choices_then_sizes() {
        let mut app = test_app();
        let f = compaction_editor(&mut app, &json!("off"));
        let f = press(&mut app, f, [KeyCode::Right]);
        assert_eq!(f.changes(), json!({"compaction": "early"}), "auto first, then Codync's own");
        let f = press(&mut app, f, [KeyCode::Right, KeyCode::Right]);
        assert_eq!(f.changes(), json!({"compaction": 100_000}));
        let f = press(&mut app, f, [KeyCode::Left, KeyCode::Left, KeyCode::Left]);
        assert_eq!(f.changes(), json!({}));
        assert_eq!(f.compaction_choices(Scope::Chat).len(), 5, "auto, early, near the limit, 100K, 200K");

        for (key, next) in [(KeyCode::Right, 200_000), (KeyCode::Left, 100_000)] {
            let f = compaction_editor(&mut app, &json!(150_000));
            let f = press(&mut app, f, [key]);
            assert_eq!(f.changes(), json!({"compaction": next}), "a size of one's own steps from its place");
        }

        let other = json!({"id": "g", "name": "G", "backend": "gemini", "compaction": null});
        app.bots.insert("g".into(), Bot::parse(&other).expect("a bot"));
        app.selected = Some("g".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        f.field = FIELDS.iter().position(|x| *x == Field::Compaction(Scope::Chat)).expect("a compaction field");
        let f = press(&mut app, f, [KeyCode::Right]);
        assert_eq!(f.changes(), json!({}), "nothing to choose where Codync doesn't summarize");
    }

    #[tokio::test]
    async fn a_typed_size_is_fitted_on_save() {
        let mut app = test_app();
        let f = compaction_editor(&mut app, &json!("off"));
        let f = press(&mut app, f, "35490".chars().map(KeyCode::Char));
        assert_eq!(f.chat.compaction, Some(Threshold::Tokens(3_549_000)), "as typed, four digits at most");
        let f = press(&mut app, f, [KeyCode::Backspace]);
        assert_eq!(f.changes(), json!({"compaction": 260_000}), "held to the largest size the window takes");
        let f = press(&mut app, f, [KeyCode::Backspace; 3].into_iter().chain("155".chars().map(KeyCode::Char)));
        assert_eq!(f.changes(), json!({"compaction": 160_000}), "to the nearest 10K");
    }

    #[tokio::test]
    async fn threads_at_once_is_unlimited_or_a_typed_number_on_a_host_that_has_the_box() {
        let mut app = test_app();
        let at = FIELDS.iter().position(|x| *x == Field::MaxThreads).expect("a threads field");
        let bot = json!({"id": "b", "name": "B", "backend": "claude", "maxThreads": 5});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        assert!(app.field_shown(&f, Field::MaxThreads));
        f.field = at;
        // A host with the wider limit: digits are typed after the number, up to it; past it the digit starts again.
        app.threads_limit = 99;
        let f = press(&mut app, f, [KeyCode::Char('2')]);
        assert_eq!(f.changes(), json!({"maxThreads": 52}), "typed after the 5");
        let f = press(&mut app, f, [KeyCode::Char('7')]);
        assert_eq!(f.changes(), json!({"maxThreads": 7}), "527 is past 99: starts again");
        let f = press(&mut app, f, [KeyCode::Char('0')]);
        assert_eq!(f.changes(), json!({"maxThreads": 70}));
        let f = press(&mut app, f, [KeyCode::Backspace; 2]);
        assert_eq!(f.changes(), json!({"maxThreads": 1}), "never 0");
        // A host with the old limit holds it at six.
        app.threads_limit = 6;
        let f = press(&mut app, f, [KeyCode::Char('9')]);
        assert_eq!(f.changes(), json!({"maxThreads": 6}));

        // A host that has Unlimited: ←→ switch between it (null) and a number, which starts at 3.
        app.unlimited_threads = true;
        let f = press(&mut app, f, [KeyCode::Right]);
        assert_eq!(f.changes(), json!({"maxThreads": null}));
        app.overlays.push(Overlay::Form(f));
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 60)).expect("terminal");
        terminal.draw(|frame| crate::tui::view::draw(frame, &mut app)).expect("draw the form");
        let drawn: String = terminal.backend().buffer().content().iter().map(ratatui::buffer::Cell::symbol).collect();
        assert!(drawn.contains("‹ Unlimited ›"), "{drawn}");
        let Some(Overlay::Form(f)) = app.overlays.pop() else { panic!("the editor is open") };
        let f = press(&mut app, f, [KeyCode::Char('4')]);
        assert_eq!(f.changes(), json!({"maxThreads": null}), "digits wait for a number");
        let f = press(&mut app, f, [KeyCode::Left]);
        assert_eq!(f.changes(), json!({"maxThreads": 3}));
        app.unlimited_threads = false;

        // A host from before the box: no field to step to, and nothing sent.
        let old = json!({"id": "o", "name": "Old", "backend": "claude"});
        app.bots.insert("o".into(), Bot::parse(&old).expect("a bot"));
        app.selected = Some("o".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        let folder = FIELDS.iter().position(|x| *x == Field::Folder).expect("a folder field");
        f.field = folder;
        let f = press(&mut app, f, [KeyCode::Tab]);
        assert_eq!(
            f.field,
            at + 14,
            "past the fields it doesn't have: Worktree per thread, this one, the two usage brakes, the ten limits and \
             the agent's own session messaging"
        );
        let f = press(&mut app, f, [KeyCode::BackTab]);
        assert_eq!((f.field, f.changes()), (folder, json!({})));
    }

    #[tokio::test]
    async fn worktree_per_thread_shows_only_for_a_project_in_a_git_repository_on_a_host_that_has_it() {
        let mut app = test_app();
        let at = FIELDS.iter().position(|x| *x == Field::ThreadWorktrees).expect("a worktrees field");
        let mut editor = |id: &str, more: Value| {
            let mut bot = json!({"id": id, "name": "B", "backend": "claude", "maxThreads": 3});
            bot.as_object_mut().expect("an object").extend(more.as_object().cloned().unwrap_or_default());
            app.bots.insert(id.into(), Bot::parse(&bot).expect("a bot"));
            app.selected = Some(id.into());
            app.edit_bot();
            let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
            let shown = app.field_shown(&f, Field::ThreadWorktrees);
            f.field = at;
            (shown, press(&mut app, f, [KeyCode::Right]).changes())
        };
        assert_eq!(
            editor("a", json!({"gitRepo": true, "threadWorktrees": true})),
            (true, json!({"threadWorktrees": false}))
        );
        assert_eq!(
            editor("b", json!({"gitRepo": true, "threadWorktrees": false})),
            (true, json!({"threadWorktrees": true}))
        );
        assert_eq!(
            editor("c", json!({"gitRepo": false, "threadWorktrees": true})),
            (false, json!({})),
            "no repository"
        );
        assert_eq!(editor("d", json!({"gitRepo": true})), (false, json!({})), "a host before worktrees");
        assert_eq!(
            editor("e", json!({"gitRepo": true, "threadWorktrees": true, "managedWorkspace": true})),
            (false, json!({})),
            "the bot's own folder"
        );
    }

    #[test]
    fn the_line_under_the_folder_says_which_of_the_three_it_is() {
        let line = |more: Value| {
            let mut bot = json!({"id": "a", "name": "B", "backend": "claude"});
            bot.as_object_mut().expect("an object").extend(more.as_object().cloned().unwrap_or_default());
            Bot::parse(&bot).expect("a bot").git_line()
        };
        let on = json!({"threadWorktrees": true, "gitRepo": true});
        assert_eq!(line(on), Some("Git repository"), "a host that doesn't say has git");
        assert_eq!(
            line(json!({"threadWorktrees": true, "gitRepo": false, "gitInstalled": true})),
            Some("Not a git repository")
        );
        assert_eq!(
            line(json!({"threadWorktrees": true, "gitRepo": true, "gitInstalled": false})),
            Some("Git isn't installed on this computer")
        );
        assert_eq!(line(json!({"gitRepo": true})), None, "a host before worktrees");
    }

    #[tokio::test]
    async fn the_network_switches_need_a_host_that_has_them() {
        let mut app = test_app();
        let old = json!({"id": "a", "name": "Old", "backend": "claude"});
        let new = json!({"id": "b", "name": "New", "backend": "claude", "offeredToNetwork": true, "reachableByAssistants": true});
        for bot in [&old, &new] {
            app.bots.insert(bot["id"].as_str().unwrap().into(), Bot::parse(bot).expect("a bot"));
        }
        for (id, offered) in [("a", None), ("b", Some(false))] {
            app.selected = Some(id.into());
            app.edit_bot();
            let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
            f.field = FIELDS.iter().position(|x| *x == Field::Network).unwrap();
            let keep = app.form_key(f, KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
            let Some(Overlay::Form(f)) = keep else { panic!("the form stays") };
            assert_eq!(f.offered_to_network, offered);
            let changed = f.changes();
            assert_eq!(changed.get("offeredToNetwork").cloned(), offered.map(Value::from), "{changed}");
        }
    }

    #[tokio::test]
    async fn a_bot_on_another_login_asks_for_that_logins_models() {
        let (base, mut requests) = super::super::recording_host().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(crate::tui::net::Client::new(&base, Some("token")), tx, String::new());
        let bot = json!({"id": "b", "backend": "claude", "loginProfile": "pro-7"});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        let request = loop {
            let request = super::super::next_request(&mut requests).await;
            if request.starts_with("POST /api/agentModels") {
                break request;
            }
        };
        assert!(request.contains(r#""loginProfile":"pro-7""#), "{request}");
        assert!(matches!(app.models_for("claude", Some("pro-7")), Some(None)), "its list is loading");
        assert!(app.models_for("claude", None).is_none(), "the default login's list is another one");
    }

    #[tokio::test]
    async fn a_bot_whose_threads_run_on_another_agent_asks_for_that_agents_models() {
        let (base, mut requests) = super::super::recording_host().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(crate::tui::net::Client::new(&base, Some("token")), tx, String::new());
        let bot = json!({"id": "b", "backend": "claude", "threadAgent": {"backend": "codex"}});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.selected = Some("b".into());
        app.edit_bot();
        loop {
            let request = super::super::next_request(&mut requests).await;
            if request.starts_with("POST /api/agentModels") && request.contains(r#""backend":"codex""#) {
                break;
            }
        }
        assert!(app.models_for("codex", None).is_some(), "the threads' Permissions list loads");
    }
}
