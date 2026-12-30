//! The bot settings form and the new/edit group chat form.

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use std::borrow::Cow;

use super::super::app::{
    AgentSwitch, App, Bot, COLOR_NAMES, COLORS, Editor, FIELDS, Field, Form, GroupField, GroupForm, IdlePart,
    ModelOption, RemoteBot, SHAPES, SandboxFolder, Scope, Threads, Toggle, network_label, tilde,
};
use super::super::l10n::{fill, keys, tr};
use super::super::manage::Page;
use super::super::md::{truncate, width as w, wrap};
use super::super::sheets::page_tabs;
use super::avatar::{Mood, avatar, large};
use super::buffer::{
    centered, frame_box, put, put_line, put_text, restyle, rput, scrolled, side_by_side, text_lines, u,
};
use super::chat::composer_lines;
use super::foot::{FIELD, buttons_foot, buttons_height, holds_note};
use super::overlay::input_line;
use super::project_settings;
use super::set_cursor;
use super::style::{bot_color, theme};
use super::time::{date, local};
use crate::store::{Limit, LimitKey, WorktreeMode};
use codync_mem::compaction::Threshold;

/// A worktree mode's name and its one line.
fn worktree_mode_text(mode: WorktreeMode) -> (&'static str, &'static str) {
    match mode {
        WorktreeMode::Off => ("Off", "Threads work in the project itself"),
        WorktreeMode::SideBySide => {
            ("Side by side", "A thread gets its own worktree when another thread works in the same repository")
        }
        WorktreeMode::Always => {
            ("Always", "Every thread works in a worktree of its own; your checkout is never touched")
        }
    }
}

/// A folder's last name, the whole path when it has none.
pub(super) fn folder_name(path: &str) -> String {
    std::path::Path::new(path).file_name().map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned())
}

/// A switch field's value.
fn switch(on: bool) -> String {
    let [yes, no] = if on { ["◉", "○"] } else { ["○", "◉"] };
    format!("{yes} {}   {no} {}", tr("On"), tr("Off"))
}

/// A switch that is on and the number it holds at. It leaves out the switch's other half, for a language's longer words
/// would push the number out of the form.
fn on_at(label: &str, number: &str) -> String {
    format!("◉ {}   {label} ‹ {number} ›", tr("On"))
}

/// What a field says of itself: its value, and a note to it: whose it is, or what keeps it from working.
#[derive(Debug, PartialEq)]
struct Said {
    value: Span<'static>,
    note: Option<Span<'static>>,
}

impl Said {
    fn new(value: impl Into<Cow<'static, str>>) -> Self {
        Self { value: Span::styled(value, theme().text), note: None }
    }

    /// One of several values the arrows go through.
    fn choice(value: &str) -> Self {
        Self::new(format!("‹ {value} ›"))
    }

    /// In place of a value there isn't.
    fn none(why: impl Into<Cow<'static, str>>) -> Self {
        Self { value: Span::styled(why, theme().dim), note: None }
    }

    /// A switch the user's agent settings may decide: the bot's own, or theirs, read only ("—" where they don't say).
    fn agent_switch(s: Option<AgentSwitch>) -> Self {
        match s {
            Some(AgentSwitch::Agent(on)) => {
                Self::new(on.map_or_else(|| "—".to_owned(), switch)).noted(Some(tr("From your agent's settings")))
            }
            s => Self::new(switch(s.and_then(AgentSwitch::on) == Some(true))),
        }
    }

    fn noted(self, note: Option<impl Into<Cow<'static, str>>>) -> Self {
        Self { note: note.map(|note| Span::styled(note, theme().text)), ..self }
    }

    /// Noted as something to look after.
    fn warned(self, note: Option<impl Into<Cow<'static, str>>>) -> Self {
        Self { note: note.map(|note| Span::styled(note, theme().amber)), ..self }
    }

    /// Its rows of `width` cells, all of it: the note after the value, or under it where both don't fit on a line.
    fn rows(&self, width: u16) -> Vec<Line<'static>> {
        let width = usize::from(width);
        let whole = |said: &Span<'static>| wrap(std::slice::from_ref(said), width, &[], &[]);
        let Some(note) = &self.note else { return whole(&self.value) };
        let beside = Line::from(vec![self.value.clone(), Span::styled("  · ", note.style), note.clone()]);
        if beside.width() <= width { vec![beside] } else { [whole(&self.value), whole(note)].concat() }
    }
}

/// What *Summarize long chats*' choices do, as every client says it.
pub(in crate::tui) const THRESHOLD_HELP: &str =
    "Auto leaves it to the agent once the chat fills up. The others do it sooner.";

/// What *Keep the cache warm* takes, as every client says it.
pub(in crate::tui) const WARMING_HELP: &str =
    "Recommended off. Keeping it warm takes extra requests, which use your plan.";

/// What Compact while idle runs, under it: the agent's own command ("On · Codync runs Claude Code's own /compact"), a
/// new session with a summary where it has none, Off, or that the user's agent settings decide it.
fn idle_detail(s: Option<AgentSwitch>, via: Option<&str>, agent: &str) -> String {
    match (s, via) {
        (Some(AgentSwitch::Agent(_)), _) => tr("From your agent's settings").into_owned(),
        (s, _) if s.and_then(AgentSwitch::on) != Some(true) => tr("Off").into_owned(),
        (_, None) => tr("On · a new session with a summary").into_owned(),
        (_, Some(command)) => {
            fill(&tr("On · Codync runs {agent}'s own {command}"), &[("agent", agent), ("command", command)])
        }
    }
}

/// A usage brake's value: the switch, then the percent it starts at while it's on.
fn brake_value(brake: Option<super::super::app::Brake>) -> String {
    match brake {
        Some(super::super::app::Brake { on: true, percent: Some(p) }) => on_at(&tr("Starts at"), &format!("{p}%")),
        b => switch(b.is_some_and(|b| b.on)),
    }
}

/// A limit's title and its one line.
pub(super) fn limit_text(key: LimitKey) -> (&'static str, &'static str) {
    match key {
        LimitKey::BackgroundNearLimit => (
            "Hold background work near usage limit",
            "Near the agent's usage limit, dreaming, the lead's scheduled check-ins and watchdog wake-ups wait. Off: they run at any usage.",
        ),
        LimitKey::WaitingRequests => {
            ("Limit waiting requests to bots", "Refuse the bot's requests to other bots while this many wait to start.")
        }
        LimitKey::WaitingTasks => {
            ("Limit waiting tasks", "The bot can't add more tasks to its box while this many wait to start.")
        }
        LimitKey::ConversationRounds => (
            "Limit conversation rounds",
            "How many times bots and threads, here or on other computers, can pass messages on in a row before one more to this bot stops.",
        ),
        LimitKey::FollowUpChain => (
            "Limit follow-ups in a row",
            "After this many follow-ups in a row without a word from you, the bot stops and asks you.",
        ),
        LimitKey::WaitingFollowUps => {
            ("Limit waiting follow-ups", "The bot can't set more follow-ups while this many wait.")
        }
        LimitKey::RoutineQueue => (
            "Limit queued routine runs",
            "A routine of this bot's refuses new runs while this many wait to start; a webhook tries again later.",
        ),
        LimitKey::CreatedBots => (
            "Limit bots it creates",
            "With Manage team on, the bot can't create more bots while this many made by it or by its bots are still there.",
        ),
        LimitKey::CreatedRoutines => (
            "Limit routines per change",
            "With Manage team on, one change by the bot saves at most this many routines.",
        ),
        LimitKey::WatchdogWakes => (
            "Space out watchdog wake-ups",
            "Wake the bot for one stuck thread at most once in this long. Off: as often as the watchdog looks, every 5 minutes.",
        ),
        LimitKey::GroupRounds => (
            "Limit rounds",
            "A room turn stops after this many rounds of members answering each other. Off: it goes on until no one is asked.",
        ),
        LimitKey::GroupReplies => ("Limit replies", "A room turn stops after this many replies in all."),
    }
}

/// A limit's value: the switch, then its number while it's on (a percent, minutes, or a count).
pub(super) fn limit_value(key: LimitKey, l: Limit) -> String {
    if !l.on {
        return switch(false);
    }
    let (label, n) = match key {
        LimitKey::BackgroundNearLimit => (tr("Starts at"), format!("{}%", l.at)),
        LimitKey::WatchdogWakes => (tr("Every"), fill(&tr("{count} min"), &[("count", &l.at.to_string())])),
        _ => (tr("At most"), l.at.to_string()),
    };
    on_at(&label, &n)
}

/// A compaction threshold as the apps name it: a choice, or the size as "120K"; Auto with `own`, the size the agent
/// compacts at by the user's settings, after it ("Default · 400K").
pub(in crate::tui) fn compaction_label(at: Threshold, own: Option<u64>) -> String {
    match at {
        Threshold::Off => {
            own.map_or_else(|| tr("Auto (default)").into_owned(), |n| format!("{} · {}K", tr("Default"), n / 1000))
        }
        Threshold::Early => tr("Early").into_owned(),
        Threshold::NearLimit => tr("Near the limit").into_owned(),
        Threshold::Tokens(n) => format!("{}K", n / 1000),
    }
}

/// "Created by Lead · Oct 20" for a bot another bot created (`chat::manage`).
fn created_by(app: &App, id: &str) -> Option<String> {
    let bot = app.bots.get(id)?;
    let creator = app.bots.get(bot.created_by.as_deref()?).map_or_else(|| tr("A bot").into_owned(), |b| b.name.clone());
    Some(format!("{} {creator} · {}", tr("Created by"), date(local(bot.created_at).0)))
}

/// What a field is called.
fn field_label(f: &Form, field: Field) -> &'static str {
    match field {
        Field::Name => "Name",
        Field::Instructions => "Instructions",
        Field::Agent => "Agent",
        Field::LoginProfile => "Login profile",
        Field::Model => "Model",
        Field::ModelOptions => "Options",
        Field::Fast(Scope::Chat) => "Fast mode",
        Field::Fast(Scope::Threads) => "Threads' Fast mode",
        Field::Fallbacks => "Fallbacks",
        Field::SelfFallbacks => "Let the bot change its fallbacks",
        Field::ThreadSettings => "Thread settings",
        Field::ThreadAgent => "Threads' agent",
        Field::ThreadFallbacks => "Threads' fallbacks",
        Field::Projects => "Projects",
        Field::ProjectSettings => "Project agent settings",
        Field::SharedFolders => "Shared folders",
        Field::WorktreeMode => "Worktree mode",
        Field::Folder if f.projects.is_some() => "Own folder",
        Field::Folder => "Workspace",
        Field::Sandbox => "Sandbox",
        Field::SandboxFolders => "Folders it can change",
        Field::SandboxNetwork => "Sandbox network",
        Field::SandboxDomains => "Domains",
        Field::SandboxPorts => "Local ports",
        Field::AppThreads => "Outside apps' threads",
        Field::MaxThreads => "Threads at once",
        Field::ThreadWorktrees => "Worktree per thread",
        Field::SlowNearLimit => "Slow down near usage limit",
        Field::PauseNearLimit => "Pause bot-to-bot work near usage limit",
        Field::Limit(key) => limit_text(key).0,
        Field::AgentMessaging => "Allow the agent's own session messaging",
        Field::Permissions(Scope::Chat) => "Permissions",
        Field::Permissions(Scope::Threads) => "Threads' permissions",
        Field::Compaction(Scope::Chat) => "Summarize",
        Field::Compaction(Scope::Threads) => "Threads' summarize",
        Field::IdleCompaction => "Compact while idle",
        Field::Idle(IdlePart::Time) => "Idle time",
        Field::Idle(IdlePart::Size) => "Chat size",
        Field::CacheWarming => "Keep the cache warm",
        Field::Notify => "Notifications",
        Field::NotifyLevel => "Notification level",
        Field::Computer => "Use computer",
        Field::Browser => "Browser",
        Field::Team => "Manage team",
        Field::Network => "Network",
        Field::Assistants => "Assistants",
        Field::Color => "Color",
        Field::Shape => "Shape",
        Field::HarnessMcp => "Use the agent's MCP servers",
        Field::Connectors => "Connectors",
        Field::Skills => "Skills",
    }
}

/// The rows under the fields: the help, up to two, and the buttons.
const FOOTER: u16 = 3;

/// The fewest cells a value shows in: a switch, the longest of the choices.
pub(super) const VALUE: u16 = 30;

/// Where the form's fields stand: a value beside its label, or under it where it would have fewer than [`VALUE`] cells.
struct Columns {
    fx: u16,
    label_w: u16,
    vx: u16,
    vw: u16,
    under: bool,
}

impl Columns {
    /// The face's column and the labels'.
    const FACE: u16 = 20;
    const LABEL: u16 = 23;

    fn of(inner: Rect) -> Self {
        let face = if inner.width >= Self::FACE + Self::LABEL + VALUE { Self::FACE } else { 0 };
        let (fx, width) = (inner.x + face, inner.width - face);
        if width < Self::LABEL + VALUE {
            Self { fx, label_w: width, vx: fx + 2, vw: width.saturating_sub(2), under: true }
        } else {
            Self { fx, label_w: Self::LABEL - 1, vx: fx + Self::LABEL, vw: width - Self::LABEL, under: false }
        }
    }

    /// A field's label, whole, over as many lines as it takes.
    fn label(&self, f: &Form, field: Field) -> Vec<String> {
        text_lines(&tr(field_label(f, field)), self.label_w, usize::MAX)
    }

    /// The rows a field takes, with the free line after it (none where values stand under their labels).
    fn height(&self, app: &App, f: &Form, field: Field) -> u16 {
        let (label, value) = (u(self.label(f, field).len()), field_rows(app, f, field, self.vw));
        if self.under { label + value } else { label.max(value) + 1 }
    }
}

/// The rows a field's value takes in `vw` cells, with the details under it.
fn field_rows(app: &App, f: &Form, field: Field, vw: u16) -> u16 {
    match field {
        Field::Instructions => 3,
        // The arrows' folder has its line whether they are here or not, so the fields below don't move.
        Field::Projects | Field::SandboxFolders => 1 + u(details(app, f, field, vw).len()).max(1),
        _ => said(app, f, field).map_or(1, |said| u(said.rows(vw).len())) + u(details(app, f, field, vw).len()),
    }
}

/// The steps of a fallback list, then what adds one.
fn fallback_items(app: &App, f: &Form, field: Field) -> Vec<String> {
    let bot = app.bots.get(&f.bot_id);
    // "In use" is the chat's step: Thread settings' threads each run their own.
    let chat = field == Field::Fallbacks;
    let list = if chat { &f.fallbacks } else { &f.thread_fallbacks };
    let steps = list.iter().enumerate().map(|(j, x)| super::fallbacks::step_item(app, bot, j, x, chat));
    let add = app.can_add_fallback(f, chat).then(|| {
        // The bot's own agent on another login first: it resumes the same session.
        let suggested = app.suggested_step(f).filter(|_| f.current() == field);
        suggested.map_or_else(add_item, |step| {
            let step = super::fallbacks::step_label(app, &step);
            let add = fill(&tr("Add {name}"), &[("name", &step)]);
            format!("+ {add} · {}", tr("suggested · same session"))
        })
    });
    steps.chain(add).collect()
}

/// The lines of `vw` cells under a field's value: the picked folder's whole path, a fallback longer than its row, the
/// project's settings in use, what this computer's sandbox can't hold.
fn details(app: &App, f: &Form, field: Field, vw: u16) -> Vec<(String, Style)> {
    let t = theme();
    let bot = app.bots.get(&f.bot_id);
    let picked = f.current() == field;
    let lines = match field {
        Field::ProjectSettings => {
            let settings = bot.and_then(|b| b.project_settings.as_ref());
            settings.map(|s| project_settings::detail_lines(app, s)).unwrap_or_default()
        }
        Field::Sandbox => bot.map(|b| super::sandbox::lines(app, b)).unwrap_or_default(),
        Field::Fallbacks | Field::ThreadFallbacks if picked => {
            let step = fallback_items(app, f, field).into_iter().nth(f.sub);
            step.filter(|step| w(step) > usize::from(vw)).map(|step| (step, t.dim)).into_iter().collect()
        }
        Field::Projects => {
            let path = f.projects.as_deref().and_then(|projects| projects.get(f.sub)).filter(|_| picked);
            path.map(|path| (tilde(path, &app.home), t.dim)).into_iter().collect()
        }
        // And why it stays read only.
        Field::SandboxFolders => {
            let folder = bot.and_then(Bot::held_by_codync).and_then(|s| s.folders.get(f.sub)).filter(|_| picked);
            let line = |folder: &SandboxFolder| {
                let path = tilde(&folder.path, &app.home);
                (folder.refused.as_ref().map_or(path.clone(), |why| format!("{path} · {}", tr(why))), t.dim)
            };
            folder.map(line).into_iter().collect()
        }
        // Of the folder the bot has: one picked here and not saved yet isn't known.
        Field::Folder if f.projects.is_none() => {
            let saved = bot.filter(|b| f.cwd == if b.managed_workspace { "" } else { &b.cwd });
            saved.and_then(Bot::git_line).map(|line| (tr(line).into_owned(), t.dim)).into_iter().collect()
        }
        _ => vec![],
    };
    let rows = |(line, style): (String, Style)| text_lines(&line, vw, usize::MAX).into_iter().map(move |l| (l, style));
    lines.into_iter().flat_map(rows).collect()
}

/// What a field says of itself; none for the ones shown another way: a text being typed, a list, the swatches.
fn said(app: &App, f: &Form, field: Field) -> Option<Said> {
    let bot = app.bots.get(&f.bot_id);
    let sandbox = bot.and_then(|b| b.sandbox.as_ref());
    let resting = |agent: &str, login: Option<&str>, model: Option<&str>| {
        bot.and_then(|b| super::fallbacks::rest_note(b, agent, login, model))
    };
    let newer = || update_host(app);
    Some(match field {
        Field::Agent => {
            let model = Some(f.model.text.trim());
            Said::choice(&app.agent_name(&f.backend)).warned(resting(&f.backend, f.login_profile.as_deref(), model))
        }
        Field::ThreadAgent => {
            let agent = f.thread_agent.as_ref()?;
            let note = resting(&agent.backend, agent.login_profile.as_deref(), agent.model.as_deref());
            Said::choice(&super::fallbacks::step_label(app, agent)).warned(note)
        }
        Field::LoginProfile => {
            let own = app
                .login_profiles(&f.backend)
                .into_iter()
                .flatten()
                .find(|a| a["id"].as_str() == f.login_profile.as_deref());
            let name = match (&f.login_profile, own.and_then(|a| a["name"].as_str())) {
                (None, _) => app.default_login_profile_name(&f.backend),
                (Some(_), Some(name)) => name.to_owned(),
                (Some(_), None) => tr("New login profile").into_owned(),
            };
            let signed_out = f.login_profile.is_some() && own.is_none_or(|a| a["signedIn"] != true);
            Said::choice(&name).warned(signed_out.then(|| tr("Not signed in")))
        }
        Field::ModelOptions => {
            let (login, model) = (f.login_profile.as_deref(), f.model.text.trim());
            if !app.model_settings(&f.backend, login, model).is_empty() {
                return None;
            }
            let models = app.models_for(&f.backend, login).and_then(Option::as_ref);
            let error = models.and_then(|models| models.iter().find(|m| m.id == model)?.options_error.as_deref());
            Said::none(tr(error.unwrap_or("None")).into_owned())
        }
        Field::Fast(scope) => {
            let (backend, login_profile) = f.agent_of(scope);
            // Known once the agent's model list loads, or once the bot's own sessions say (the chat's).
            let shown = bot.is_some_and(|b| scope == Scope::Chat && b.backend == f.backend && b.fast_shown());
            let missing = !shown
                && matches!(app.models_for(backend, login_profile), Some(Some(_)))
                && !app.has_fast_mode(backend, login_profile);
            Said::new(switch(f.runs(scope).fast)).noted(missing.then(|| tr("not offered by this agent")))
        }
        Field::SelfFallbacks => Said::new(switch(f.self_fallbacks)),
        Field::ThreadSettings => Said::new(switch(f.thread_agent.is_some())),
        Field::ProjectSettings => Said::new(switch(project_settings::on(bot?.project_settings.as_ref()?))),
        Field::Sandbox => {
            let label = sandbox?.label(&app.agent_name(&bot?.backend));
            let said = if sandbox?.fixed("").is_some() { Said::new(label) } else { Said::choice(&label) };
            said.noted(Some(tr("Beta")))
        }
        Field::SandboxNetwork => {
            Said::choice(&tr(network_label(bot.and_then(Bot::held_by_codync)?.network.unwrap_or_default())))
        }
        Field::AppThreads => {
            let isolated = sandbox?.apps_isolated();
            Said::new(switch(isolated)).noted((!isolated).then(|| tr("Not isolated")))
        }
        Field::WorktreeMode => Said::choice(&tr(worktree_mode_text(f.worktree_mode).0)),
        Field::MaxThreads => Said::choice(&match f.max_threads {
            Some(Threads::AtMost(n)) => format!("{} {n}", tr("At most")),
            Some(Threads::Unlimited) => tr("Unlimited").into_owned(),
            None => String::new(),
        }),
        Field::SlowNearLimit | Field::PauseNearLimit => Said::new(brake_value(f.brake(field))),
        Field::Limit(key) => Said::new(f.limit(field).map(|l| limit_value(key, l)).unwrap_or_default()),
        Field::ThreadWorktrees => Said::new(switch(f.thread_worktrees == Some(true))),
        Field::AgentMessaging => Said::new(switch(f.agent_messaging == Some(true))),
        Field::HarnessMcp => Said::new(switch(f.harness_mcp == Some(true))),
        Field::Permissions(scope) => Said::choice(&app.mode_choice(f, scope).label),
        Field::Compaction(scope) => match f.runs(scope).compaction {
            Some(at) => Said::choice(&compaction_label(at, f.own_size(scope))),
            None => Said::none("—"),
        },
        Field::IdleCompaction | Field::CacheWarming => Said::agent_switch(f.agent_switch(field)),
        Field::Idle(part) => Said::choice(&f.idle_choices().map(|c| super::idle::value(c, part)).unwrap_or_default()),
        Field::Computer => {
            Said::new(switch(f.computer)).noted(Some(super::computer_access::status(&app.screen, app.online)))
        }
        Field::Browser if app.browser.is_null() => Said::new(newer()),
        Field::Browser => Said::new(switch(f.browser)).noted(super::browser::state(&app.browser).filter(|_| f.browser)),
        Field::Team => Said::new(f.manage_team.map_or_else(newer, switch)),
        Field::Network => {
            let apart = f.offered_to_network.is_some() && app.network["joined"] != true;
            Said::new(f.offered_to_network.map_or_else(newer, switch))
                .noted(apart.then(|| tr("this computer isn't in a network")))
        }
        Field::Assistants => {
            let off = f.reachable_by_assistants.is_some() && app.network["assistants"] != true;
            Said::new(f.reachable_by_assistants.map_or_else(newer, switch))
                .noted(off.then(|| tr("cloud assistants are off here")))
        }
        Field::Notify => Said::new(switch(f.notify)),
        Field::NotifyLevel => Said::choice(&tr(super::super::app::bot_level_name(f.notification_level))),
        Field::Shape => Said::choice(&tr(SHAPES[f.shape])),
        Field::Connectors if f.connectors.is_empty() => Said::none(tr("Nothing installed")),
        Field::Skills if f.skills.is_empty() => Said::none(tr("Nothing installed")),
        Field::Name
        | Field::Instructions
        | Field::Model
        | Field::Fallbacks
        | Field::ThreadFallbacks
        | Field::Projects
        | Field::SharedFolders
        | Field::Folder
        | Field::SandboxFolders
        | Field::SandboxDomains
        | Field::SandboxPorts
        | Field::Color
        | Field::Connectors
        | Field::Skills => return None,
    })
}

/// The line under the fields: why saving failed, else what the focused field does.
fn field_help(app: &App, f: &Form, agent_name: &str) -> Option<(String, Style)> {
    let t = theme();
    if let Some(e) = &f.error {
        return Some((tr(e).into_owned(), t.red));
    }
    let line = match f.current() {
        Field::Agent => {
            let using = app.bots.get(&f.bot_id).and_then(|b| super::fallbacks::using_line(app, b))?;
            return Some((format!("{using} · {}", keys("b switch back")), t.amber));
        }
        Field::Fast(scope) => match app.bots.get(&f.bot_id).and_then(Bot::fast_refusal).filter(|_| scope == Scope::Chat) {
            Some(why) => return Some((why, t.amber)),
            None => tr("Faster replies for more usage, on models that offer it (Claude Code, Codex)").into_owned(),
        },
        Field::Browser if !app.browser.is_null() => super::browser::note(&app.browser),
        Field::Computer => tr("Set up on the computer: Codync → Settings → Computer access").into_owned(),
        Field::Fallbacks => tr("If {agent} runs out of usage or can't answer, the bot carries on with the next one. Chat, memory and workspace carry over.")
            .replace("{agent}", agent_name),
        Field::SelfFallbacks => {
            tr("Let the bot change its fallbacks: it can set this list itself, for example when you ask it to.").into_owned()
        }
        Field::ThreadSettings => {
            tr("Threads run on an agent, model and fallbacks of their own, apart from the chat's.").into_owned()
        }
        Field::ThreadFallbacks => {
            let agent = f.thread_agent.as_ref().map(|a| app.agent_name(&a.backend)).unwrap_or_default();
            tr("If {agent} runs out of usage or can't answer, threads carry on with the next one.").replace("{agent}", &agent)
        }
        Field::Permissions(scope) => app.mode_choice(f, scope).note.unwrap_or_default(),
        Field::Compaction(scope) if f.runs(scope).compaction.is_none() => {
            tr("Shows once the agent reports how full the chat is").into_owned()
        }
        Field::Compaction(scope) => {
            let about = tr(THRESHOLD_HELP);
            // The threads' on another agent than the chat's take the three choices alone.
            let sizes = match f.sizes(scope) {
                Some(s) => format!("{} {}K–{}K", tr("Or type a size in K:"), s.min / 1000, s.max / 1000),
                None if scope == Scope::Threads && f.agent_of(scope).0 != f.backend => String::new(),
                None => tr("Sizes show after the bot's next reply").into_owned(),
            };
            [about.into_owned(), sizes].join(" ").trim_end().to_owned()
        }
        Field::IdleCompaction => {
            // What runs is the saved bot's agent's, as `idleCompactionVia` is, not one the form switches to.
            let saved = app.bots.get(&f.bot_id).map_or_else(|| agent_name.to_owned(), |b| app.agent_name(&b.backend));
            idle_detail(f.idle_compaction, f.idle_compaction_via.as_deref(), &saved)
        }
        Field::Idle(part) => super::idle::help(f.idle_choices()?, part, f.sizes(Scope::Chat)),
        Field::CacheWarming => tr(WARMING_HELP).into_owned(),
        Field::ThreadWorktrees => {
            tr("Threads that work at once in this repository each get their own branch.").into_owned()
        }
        // The Limits fields have no headings: each line names its group.
        Field::SlowNearLimit => format!(
            "{} · {}",
            tr("Near usage limit"),
            tr("Near the agent's usage limit, run one thread at a time. Off: up to Threads at once.")
        ),
        Field::PauseNearLimit => format!(
            "{} · {}",
            tr("Near usage limit"),
            tr("Near an agent's usage limit, work bots hand each other without you pauses until you press Continue.")
        ),
        Field::Limit(key) => {
            let group = if key == LimitKey::BackgroundNearLimit { tr("Near usage limit") } else { tr("Work without you") };
            format!("{group} · {}", tr(limit_text(key).1))
        }
        Field::HarnessMcp => {
            let hint = f.harness_mcp.filter(|on| !on)
                .and_then(|_| app.backends.iter().find(|b| b["id"] == f.backend))
                .and_then(|b| b["agentMcpOffHint"].as_str());
            tr(hint.unwrap_or("Off asks the agent to skip servers from its account, plugins and settings where supported. Codync connectors stay available.")).into_owned()
        }
        Field::AgentMessaging => format!(
            "{} · {}",
            tr("Work without you"),
            tr("The agent's own tools can message its other sessions on this computer, outside Codync, where you don't see them. Off: bots and threads talk only through Codync.")
        ),
        Field::WorktreeMode => tr(worktree_mode_text(f.worktree_mode).1).into_owned(),
        Field::ProjectSettings => [
            tr("Live links: edits in the project apply here. Off removes the links; the project's files stay."),
            tr("Enter lists the files"),
        ]
        .join(" · "),
        Field::Sandbox => {
            let bot = app.bots.get(&f.bot_id)?;
            let sandbox = bot.sandbox.as_ref()?;
            let agent = app.agent_name(&bot.backend);
            sandbox.fixed(&agent).unwrap_or_else(|| sandbox.about(&agent))
        }
        Field::SandboxNetwork => app.bots.get(&f.bot_id)?.sandbox.as_ref()?.network_about(),
        Field::SandboxDomains => {
            tr("A domain such as example.com. *.example.com covers its subdomains.").into_owned()
        }
        Field::SandboxPorts => tr("A port on this computer the bot may connect to: 11434 for Ollama, 1234 for LM Studio, or your own server's.").into_owned(),
        Field::AppThreads => app.bots.get(&f.bot_id)?.sandbox.as_ref()?.apps_about(),
        Field::SharedFolders => {
            tr("Linked into each new worktree, so installed packages don't have to be installed again.").into_owned()
        }
        Field::Team => {
            tr("Let this bot create bots and change any bot's setup, its own included. The bots it creates can too.").into_owned()
        }
        Field::Notify => tr("Get notified when this bot finishes or needs you").into_owned(),
        Field::Network => tr("Offered to the network: bots on your other computers can see and message this bot.").into_owned(),
        Field::Assistants => {
            tr("Reachable by cloud assistants: ChatGPT or Claude in your Codync account can see and message this bot.")
                .into_owned()
        }
        _ => return None,
    };
    Some((line, t.dim))
}

/// What stands in the place of a setting this computer's Codync is too old for.
fn update_host(app: &App) -> String {
    fill(&tr("Update Codync on {host}"), &[("host", &app.host)])
}

/// What stands after a list's items, for one more.
fn add_item() -> String {
    format!("+ {}", tr("Add"))
}

/// A list the user types into: its items, the one at `picked` marked (none: the field isn't the focused one), then what
/// is being typed, or `example` while there is nothing. Where it ends.
#[expect(clippy::too_many_arguments, reason = "a drawing helper: where, what and how")]
fn typed_list(
    buf: &mut Buffer,
    vx: u16,
    y: u16,
    right: u16,
    items: &[String],
    (typed, example): (&Editor, &str),
    picked: Option<usize>,
    base: Style,
) -> u16 {
    let t = theme();
    let active = picked.is_some();
    let picked = picked.filter(|_| typed.text.is_empty());
    let mut row: Vec<(String, Style)> = items
        .iter()
        .enumerate()
        .map(|(j, item)| (item.clone(), if picked == Some(j) { picked_style() } else { t.text }.patch(base)))
        .collect();
    if active || items.is_empty() {
        let add = add_item();
        let (text, style) = match (typed.text.as_str(), items.is_empty()) {
            ("", true) => (example, t.dim),
            ("", false) => (add.as_str(), t.dim),
            (typed, _) => (typed, t.bold),
        };
        row.push((text.to_owned(), style.patch(base)));
    }
    let shown = Rect::new(vx, y, right.saturating_sub(vx), 1);
    let (cells, end) = side_by_side(buf, shown, 2, &row, picked.unwrap_or(row.len() - 1));
    if let Some((_, at)) = cells.last().filter(|(j, _)| active && *j == items.len()) {
        set_cursor(Position::new(at.right().min(at.x + u(w(&typed.text[..typed.cursor]))), y));
    }
    end
}

/// The item of a list the arrows are on.
fn picked_style() -> Style {
    theme().bold.add_modifier(Modifier::UNDERLINED)
}

/// The settings form's keys: what the focused field takes, then moving on.
fn form_keys(f: &Form) -> &'static str {
    match f.current() {
        Field::Folder if f.projects.is_some() => "c copy · tab next",
        Field::Folder => "↵ choose a folder · ⌫ own folder · tab next",
        Field::Projects => "←→ select · ↵ add · d make default · x remove · tab next",
        Field::SandboxFolders => "←→ select · ↵ add · x remove · tab next",
        Field::SharedFolders | Field::SandboxDomains => "type a name · ↵ add · ←→ select · ⌫ remove · tab next",
        Field::SandboxPorts => "type a number · ↵ add · ←→ select · ⌫ remove · tab next",
        Field::Connectors => "←→ move · space on/off · tab next",
        Field::ModelOptions => "←→ move · space change · tab next",
        Field::SlowNearLimit | Field::PauseNearLimit if f.brake(f.current()).is_some_and(|b| b.on) => {
            "space on/off · ←→ starts at · tab next"
        }
        Field::Limit(_) if f.limit(f.current()).is_some_and(|l| l.on) => "space on/off · ←→ change · tab next",
        Field::MaxThreads if matches!(f.max_threads, Some(Threads::AtMost(_))) => {
            "←→ change · type a number · tab next"
        }
        Field::IdleCompaction | Field::CacheWarming
            if f.agent_switch(f.current()).is_some_and(|s| s.own().is_none()) =>
        {
            "tab next"
        }
        Field::SlowNearLimit
        | Field::PauseNearLimit
        | Field::Limit(_)
        | Field::AgentMessaging
        | Field::HarnessMcp
        | Field::IdleCompaction
        | Field::CacheWarming => "space on/off · tab next",
        Field::Idle(IdlePart::Time) => "←→ change · type a number · tab next",
        Field::Skills => "←→ move · space on/off · i details · tab next",
        Field::Agent => "←→ change · ↵ set up · tab next",
        Field::LoginProfile => "←→ change · ↵ add login profile · tab next",
        Field::Model => "←→ select · or type its id",
        Field::Fallbacks | Field::ThreadFallbacks => {
            let steps = if f.current() == Field::Fallbacks { &f.fallbacks } else { &f.thread_fallbacks };
            if f.sub < steps.len() {
                "←→ select · space model · a agent · c login profile · [/] reorder · x remove"
            } else {
                "←→ select · space add · tab next"
            }
        }
        Field::ThreadAgent => "←→ agent · space model · c login profile · tab next",
        Field::Fast(_)
        | Field::SelfFallbacks
        | Field::ThreadSettings
        | Field::MaxThreads
        | Field::ThreadWorktrees
        | Field::WorktreeMode
        | Field::Sandbox
        | Field::SandboxNetwork
        | Field::AppThreads
        | Field::Color
        | Field::Shape
        | Field::Permissions(_)
        | Field::Compaction(_)
        | Field::Idle(IdlePart::Size)
        | Field::Notify
        | Field::NotifyLevel
        | Field::Computer
        | Field::Browser
        | Field::Team
        | Field::Network
        | Field::Assistants => "←→ change · tab next",
        Field::ProjectSettings => "←→ change · ↵ files · tab next",
        Field::Instructions => "⇧↵ new line · tab next",
        Field::Name => "tab next · ^s save",
    }
}

pub(super) fn form_view(buf: &mut Buffer, area: Rect, app: &App, f: &Form) {
    let t = theme();
    let r = centered(area, 91, 42);
    let title = app.bots.get(&f.bot_id).map_or_else(|| f.name.text.clone(), |b| b.name.clone());
    let inner = frame_box(buf, r, t.text, t.panel, Some((&title, t.text)));
    let inner = page_tabs(buf, inner, Page::Settings);
    let agent_name = app.agent_name(&f.backend);
    let help = field_help(app, f, &agent_name);
    let save = if f.saving { "Saving…" } else { "↵ Save" };
    let hint = form_keys(f);
    let hint = match hint.rsplit_once(" · ").filter(|(_, last)| app.custom_icons && !last.starts_with("or ")) {
        // Just before the last key: the first to go where they don't all fit.
        Some((keys, last)) => format!("{keys} · ^o custom icon · {last}"),
        None if app.custom_icons => format!("^o custom icon · {hint}"),
        None => hint.to_owned(),
    };
    let columns = Columns::of(inner);
    // A short window has no line to leave free over the first field.
    let free = u16::from(inner.height > 8);
    // Beside its label a field ends in a free line, which the focused one needs no room for; under them there is none.
    let spare = u16::from(!columns.under);
    // In a window too short for all of it, what a field does isn't said; what went wrong always is.
    let field = free + columns.height(app, f, f.current()) - spare;
    let help = help.filter(|(line, _)| f.error.is_some() || holds_note(inner, field, save, &hint, line));
    let help = help.map(|(line, style)| (line.into(), style));
    let body = buttons_foot(buf, inner, save, &hint, help);
    // The fields keep their places while the help under them is of the usual length.
    let bottom = body.bottom().min(inner.bottom().saturating_sub(FOOTER));
    let Columns { fx, label_w, vx, vw, under } = columns;
    if fx > inner.x {
        // The face and its captions stay above the footer in a short terminal.
        for (y, row) in (inner.y + 1..bottom).zip(large(SHAPES[f.shape], COLORS[f.color], Mood::Idle)) {
            put_line(buf, inner.x + 1, y, 17, &row.patch_style(t.panel));
        }
        let mut y = inner.y + 11;
        for (caption, style) in [(COLOR_NAMES[f.color], t.secondary), (SHAPES[f.shape], t.dim)] {
            let lines = text_lines(&tr(caption), 18, usize::MAX);
            if y + u(lines.len()) <= bottom {
                y = put_text(buf, Rect::new(inner.x + 1, y, 18, u(lines.len())), &tr(caption), style.patch(t.panel));
            }
        }
    }
    let mut y = inner.y + free;
    // The form can outgrow the terminal: it starts as far down as keeps the focused field, all its rows, in sight.
    let room = bottom.saturating_sub(y);
    let shown = |field: &Field| app.field_shown(f, *field);
    let height = |fields: &[Field]| fields.iter().filter(|x| shown(x)).map(|x| columns.height(app, f, *x)).sum::<u16>();
    let mut first = 0;
    while first < f.field && height(&FIELDS[first..=f.field]) > room + spare {
        first += 1;
    }
    for (i, field) in FIELDS.iter().enumerate().skip(first).filter(|(_, field)| shown(field)) {
        let active = i == f.field;
        let base = if active { t.sel } else { t.panel };
        let label = columns.label(f, *field);
        for (y, line) in (y..bottom).zip(&label) {
            put(buf, fx, y, label_w, line, if active { t.bold } else { t.secondary }.patch(t.panel));
        }
        let next = y + columns.height(app, f, *field);
        y += if under { u(label.len()) } else { 0 };
        if y >= bottom {
            break;
        }
        let rows = field_rows(app, f, *field, vw);
        let row = Rect::new(vx, y, vw, 1);
        // The items of a list, the arrows' one always in sight.
        let show_items = |buf: &mut Buffer, items: &[(String, Style)]| {
            let items: Vec<(String, Style)> = items
                .iter()
                .enumerate()
                .map(|(j, (item, style))| {
                    let picked = if active && j == f.sub { style.patch(picked_style()) } else { *style };
                    (item.clone(), picked.patch(base))
                })
                .collect();
            side_by_side(buf, row, 2, &items, if active { f.sub } else { 0 });
        };
        if active {
            restyle(buf, Rect::new(vx.saturating_sub(1), y, vw + 1, rows.min(bottom.saturating_sub(y))), t.sel);
        }
        let text_field = |buf: &mut Buffer, e: &Editor, placeholder: &str, y: u16| {
            if e.text.is_empty() {
                for (y, line) in (y..bottom).zip(text_lines(placeholder, vw, usize::from(rows))) {
                    put(buf, vx, y, vw, &line, t.dim.patch(base));
                }
                if active {
                    set_cursor(Position::new(vx, y));
                }
            } else {
                let (lines, cur) = composer_lines(e, usize::from(vw.saturating_sub(1)).max(1));
                let below = (y..bottom).take(usize::from(rows));
                let first = cur.1.saturating_sub(below.len() - 1);
                for (y, l) in below.zip(lines.iter().skip(first)) {
                    put(buf, vx, y, vw, l, t.text.patch(base));
                }
                if active {
                    set_cursor(Position::new(vx + u(cur.0), y + u(cur.1 - first)));
                }
            }
        };
        let said = said(app, f, *field).map(|said| said.rows(vw)).unwrap_or_default();
        for (y, line) in (y..bottom).zip(said) {
            let line: Vec<_> = line.spans.into_iter().map(|s| Span::styled(s.content, s.style.patch(base))).collect();
            put_line(buf, vx, y, vw, &Line::from(line));
        }
        let details = details(app, f, *field, vw);
        for (y, (line, style)) in (y + rows - u(details.len())..bottom).zip(&details) {
            put(buf, vx, y, vw, line, style.patch(base));
        }
        match field {
            Field::Name => {
                text_field(buf, &f.name, tr("Name").as_ref(), y);
                if let Some(by) = created_by(app, &f.bot_id)
                    && w(&f.name.text) + w(&by) + 2 < usize::from(vw)
                {
                    rput(buf, vx, inner.right(), y, &by, t.dim.patch(base));
                }
            }
            Field::Instructions => {
                let hint = tr("e.g. Reviews PRs. Never pushes without asking.");
                text_field(buf, &f.instructions, &hint, y);
            }
            Field::Model => {
                text_field(buf, &f.model, &tr("Default"), y);
                let hint = match app.models_for(&f.backend, f.login_profile.as_deref()) {
                    Some(None) => tr("Loading available models").into_owned(),
                    Some(Some(list)) if !list.is_empty() => {
                        let id = f.model.text.trim();
                        list.iter()
                            .find(|m| m.id == id)
                            .map_or_else(|| format!("‹ › {}", list.len()), |m| format!("‹ {} ›", m.title()))
                    }
                    _ => String::new(),
                };
                if !hint.is_empty() && w(&f.model.text).max(w(&tr("Default"))) + w(&hint) + 2 < usize::from(vw) {
                    rput(buf, vx, inner.right(), y, &hint, t.dim.patch(base));
                }
            }
            Field::ModelOptions => {
                let offered = app.model_settings(&f.backend, f.login_profile.as_deref(), f.model.text.trim());
                let option = |o: &ModelOption| {
                    let picked = f.model_options().and_then(|p| p.get(&o.id));
                    let value = if o.reasoning && !o.values.is_empty() {
                        // The effort names the level in use, never "default".
                        tr(&o.values[o.shown_level(picked.map(String::as_str))].1)
                    } else {
                        let chosen = picked.or(o.default.as_ref());
                        let name = chosen.map(|v| {
                            o.values.iter().find(|(id, _)| id == v).map_or(v.as_str(), |(_, name)| name.as_str())
                        });
                        match (picked, name) {
                            (None, Some(name)) => fill(&tr("Default · {name}"), &[("name", &tr(name))]).into(),
                            (_, Some(name)) => tr(name),
                            _ => tr("Default"),
                        }
                    };
                    (format!("{} ‹{value}›", tr(&o.name)), t.text)
                };
                show_items(buf, &offered.iter().map(option).collect::<Vec<_>>());
            }
            Field::Fallbacks | Field::ThreadFallbacks => {
                let items = fallback_items(app, f, *field).into_iter().map(|item| (item, t.text));
                show_items(buf, &items.collect::<Vec<_>>());
            }
            Field::Projects => {
                let projects = f.projects.as_deref().unwrap_or_default();
                let mut items: Vec<String> = projects.iter().map(|p| folder_name(p)).collect();
                if let Some(first) = items.first_mut() {
                    *first = format!("{first} · {}", tr("Default"));
                }
                items.push(add_item());
                show_items(buf, &items.into_iter().map(|item| (item, t.text)).collect::<Vec<_>>());
            }
            Field::SandboxFolders => {
                let folders = app.bots.get(&f.bot_id).and_then(Bot::held_by_codync).map(|s| s.folders.as_slice());
                let folders = folders.unwrap_or_default();
                let label = |folder: &SandboxFolder| {
                    (super::sandbox::folder_label(folder), if folder.refused.is_some() { t.amber } else { t.text })
                };
                show_items(buf, &folders.iter().map(label).collect::<Vec<_>>());
            }
            Field::SandboxDomains | Field::SandboxPorts => {
                if let Some(s) = app.bots.get(&f.bot_id).and_then(Bot::held_by_codync) {
                    let (items, example) = if *field == Field::SandboxDomains {
                        (s.domains.clone(), "registry.npmjs.org")
                    } else {
                        (s.local_ports.iter().map(u16::to_string).collect(), "11434")
                    };
                    typed_list(
                        buf,
                        vx,
                        y,
                        inner.right(),
                        &items,
                        (&f.sandbox_item, example),
                        active.then_some(f.sub),
                        base,
                    );
                }
            }
            Field::SharedFolders => {
                let project = app.shared_project(f).unwrap_or_default();
                let names =
                    f.shared_folders.as_ref().and_then(|s| s.get(project)).map(Vec::as_slice).unwrap_or_default();
                let x = typed_list(
                    buf,
                    vx,
                    y,
                    inner.right(),
                    names,
                    (&f.shared_name, "node_modules"),
                    active.then_some(f.sub),
                    base,
                );
                // Whose folders these are.
                let name = folder_name(project);
                if usize::from(x.saturating_sub(vx)) + w(&name) + 16 < usize::from(vw) {
                    rput(buf, x, inner.right(), y, &name, t.dim.patch(base));
                }
            }
            Field::Folder if f.projects.is_some() => {
                let home = app.bots.get(&f.bot_id).map(|b| tilde(&b.cwd, &app.home)).unwrap_or_default();
                put(buf, vx, y, vw, &home, t.text.patch(base));
            }
            Field::Folder => {
                put(
                    buf,
                    vx,
                    y,
                    vw,
                    &format!(
                        "{}  ▸",
                        truncate(
                            &if f.cwd.is_empty() { tr("Own folder").into_owned() } else { tilde(&f.cwd, &app.home) },
                            usize::from(vw.saturating_sub(4))
                        )
                    ),
                    t.text.patch(base),
                );
            }
            Field::Color => {
                let mut x = vx;
                for (ci, c) in COLORS.iter().enumerate() {
                    let s = if t.color { Style::default().bg(bot_color(c)) } else { t.text };
                    let mark = if ci == f.color { "◆ " } else { "  " };
                    x = put(buf, x, y, 2, mark, s.fg(t.on_color)) + 1;
                }
            }
            Field::Connectors | Field::Skills => {
                let tools = if *field == Field::Connectors { &f.connectors } else { &f.skills };
                let toggle = |tool: &Toggle| (format!("{} {}", if tool.on { "☑" } else { "☐" }, tool.name), t.text);
                show_items(buf, &tools.iter().map(toggle).collect::<Vec<_>>());
            }
            // What the others say is drawn above.
            _ => {}
        }
        y = next;
        if y >= bottom {
            break;
        }
    }
}

pub(super) fn group_view(buf: &mut Buffer, area: Rect, app: &App, g: &GroupForm) {
    let t = theme();
    let bots = app.group_candidates(g);
    // The bot on row `i`, when it is of another computer.
    let elsewhere = |i: usize| bots.get(i).and_then(|b| app.elsewhere_in(g, &b.id));
    // A new group gets its About afterwards, in the editor.
    let about = g.group_id.is_some();
    let limits: Vec<(LimitKey, Limit)> = g.limits.iter().map(|(k, l)| (*k, *l)).collect();
    let title = tr(if about { "Group chat" } else { "New group chat" });
    let save = if g.saving {
        "Saving…"
    } else if about {
        "↵ Save"
    } else {
        "↵ Create"
    };
    let keys = match g.field {
        GroupField::Bots => "↑↓ move · space select · tab next",
        GroupField::Limit(key) if g.limits.get(&key).is_some_and(|l| l.on) => "space on/off · ←→ change · tab next",
        GroupField::Limit(_) => "space on/off · tab next",
        _ => "tab next",
    };
    let help = match (&g.error, g.field) {
        (Some(e), _) => (tr(e), t.red),
        (None, GroupField::Limit(key)) => (tr(limit_text(key).1), t.dim),
        (None, GroupField::Bots) if elsewhere(g.cursor).is_some_and(|one| one.cloud) => {
            (tr("A cloud computer: its provider can read what is said in the group."), t.dim)
        }
        (None, GroupField::Bots) if elsewhere(g.cursor).is_some() => {
            (tr("A bot on another computer takes part once you allow it there."), t.dim)
        }
        _ => (super::transcript::who_answers(), t.dim),
    };
    let width = centered(area, 74, 0).width.saturating_sub(4);
    // A limit's switch stands beside its title, or under it in a narrow window.
    let title_w = 22;
    let limit_rows = if width < title_w + VALUE { 2 } else { 1 };
    let limit_y = if about { 4 } else { 2 };
    let top = limit_y + if limits.is_empty() { 0 } else { u(limits.len()) * limit_rows + 1 };
    let rows = top + 1 + u(bots.len().max(1));
    let r = centered(area, 74, (rows + buttons_height(width, save, keys, Some(help.clone())) + 3).max(16));
    let inner = frame_box(buf, r, t.text, t.panel, Some((title.as_ref(), t.text)));
    let help = Some(help).filter(|(line, _)| g.error.is_some() || holds_note(inner, FIELD, save, keys, line));
    let body = buttons_foot(buf, inner, save, keys, help);
    let focus = match g.field {
        GroupField::Name => 0,
        GroupField::About => 2,
        GroupField::Limit(key) => {
            limit_y + u(limits.iter().position(|(k, _)| *k == key).unwrap_or_default() + 1) * limit_rows - 1
        }
        GroupField::Bots => top + 1 + u(g.cursor),
    };
    scrolled(buf, body, rows, focus, |buf, inner| {
        let label = |on: bool| if on { t.bold } else { t.secondary }.patch(t.panel);
        let on_bots = g.field == GroupField::Bots;
        put(buf, inner.x, inner.y, 8, tr("Name").as_ref(), label(g.field == GroupField::Name));
        let default = app.group_default_name(&g.members);
        let fallback = tr("Name your group");
        let placeholder = if default.is_empty() { fallback.as_ref() } else { default.as_str() };
        input_line(
            buf,
            Rect::new(inner.x + 8, inner.y, inner.width.saturating_sub(8), 1),
            inner.y,
            &g.name,
            placeholder,
            g.field == GroupField::Name,
            false,
        );
        if about {
            put(buf, inner.x, inner.y + 2, 8, &tr("About"), label(g.field == GroupField::About));
            input_line(
                buf,
                Rect::new(inner.x + 8, inner.y + 2, inner.width.saturating_sub(8), 1),
                inner.y + 2,
                &g.about,
                &format!("{}{}", tr("What this group works on"), tr(" (optional)")),
                g.field == GroupField::About,
                false,
            );
        }
        // Its limits: title, then the switch and number.
        for (i, (key, l)) in limits.iter().enumerate() {
            let on = g.field == GroupField::Limit(*key);
            let y = inner.y + limit_y + u(i) * limit_rows;
            let (x, title_w) =
                if limit_rows == 1 { (inner.x + title_w, title_w - 1) } else { (inner.x + 2, inner.width) };
            put(buf, inner.x, y, title_w, &tr(limit_text(*key).0), label(on));
            let value = limit_value(*key, *l);
            put(buf, x, y + limit_rows - 1, inner.right().saturating_sub(x), &value, t.text.patch(t.panel));
        }
        let picked = format!("{} · {}", tr("Bots"), g.members.len());
        put(buf, inner.x, inner.y + top, inner.width, &picked, label(on_bots));
        if bots.is_empty() {
            put(
                buf,
                inner.x,
                inner.y + top + 1,
                inner.width,
                tr("No bots yet. Create a bot first.").as_ref(),
                t.dim.patch(t.panel),
            );
        }
        for (y, (i, b)) in (inner.y + top + 1..).zip(bots.iter().enumerate()) {
            let sel = on_bots && i == g.cursor;
            let base = if sel { t.sel } else { t.panel };
            if sel {
                restyle(buf, Rect::new(inner.x - 1, y, inner.width + 2, 1), t.sel);
            }
            let on = g.members.contains(&b.id);
            put(buf, inner.x, y, 2, if on { "☑" } else { "☐" }, if on { t.bold } else { t.dim }.patch(base));
            put_line(buf, inner.x + 2, y, 2, &avatar(app, b));
            // Where it works: its folder, or its computer.
            let place = elsewhere(i).map_or_else(
                || b.work_folder().map_or_else(|| tr("Own folder").into_owned(), folder_name),
                RemoteBot::line,
            );
            let x = rput(buf, inner.right() - inner.width / 3, inner.right(), y, &place, t.dim.patch(base)) - 1;
            put(buf, inner.x + 5, y, x - inner.x - 5, &b.name, if sel { t.bold } else { t.text }.patch(base));
        }
    });
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::tui::app::{Overlay, screen, test_app};
    use crate::tui::l10n::set_language;

    const LANGUAGES: [&str; 11] = ["en", "zh-Hans", "zh-Hant", "ja", "ko", "fr", "de", "es", "pt-BR", "ru", "it"];

    /// The settings of a bot with `more` set, `field` picked, as a window of `width` columns shows them on a host that
    /// takes custom icons.
    fn settings(field: Field, more: &Value, width: u16) -> Vec<String> {
        let mut app = test_app();
        app.custom_icons = true;
        let mut bot = json!({"id": "b", "name": "B", "backend": "claude"});
        bot.as_object_mut().expect("an object").extend(more.as_object().cloned().unwrap_or_default());
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.edit_bot_of("b");
        let Some(Overlay::Form(mut form)) = app.overlays.pop() else { panic!("the editor opens") };
        form.field = FIELDS.iter().position(|f| *f == field).expect("a field of the form");
        let area = Rect::new(0, 0, width, 44);
        screen(area, |buf| form_view(buf, area, &app, &form))
    }

    #[tokio::test]
    async fn mcp_limits_follow_the_selected_agent_only_when_off() {
        set_language("en");
        let mut app = test_app();
        app.backends = vec![json!({"id":"claude"}), json!({"id":"codex"})];
        crate::agent::mcp_status::annotate(&mut app.backends);
        let bot = json!({"id":"b","name":"B","backend":"claude","harnessMcp":false});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("bot"));
        app.edit_bot_of("b");
        let Some(Overlay::Form(mut form)) = app.overlays.pop() else { panic!("editor opens") };
        form.field = FIELDS.iter().position(|f| *f == Field::HarnessMcp).expect("switch");
        let help = |app: &App, f: &Form| field_help(app, f, "").expect("hint").0;
        assert!(help(&app, &form).starts_with("Claude Code skips"));
        form.backend = "codex".into();
        assert!(help(&app, &form).starts_with("Codex disables"));
        form.harness_mcp = Some(true);
        let general = help(&app, &form);
        assert!(general.contains("Codync connectors"));
        form.harness_mcp = Some(false);
        app.backends.clear();
        assert_eq!(help(&app, &form), general);
    }

    #[tokio::test]
    async fn a_limits_number_shows_beside_its_switch_in_every_language() {
        let limits = FIELDS.iter().filter_map(|field| {
            let Field::Limit(key) = field else { return None };
            let most = key.scale().max;
            Some((*field, json!({"limits": {key.as_str(): {"on": true, "at": most}}}), most))
        });
        let brakes = [(Field::SlowNearLimit, "slowNearLimit"), (Field::PauseNearLimit, "pauseNearLimit")];
        let brakes = brakes.map(|(field, key)| (field, json!({key: true, format!("{key}Percent"): 95}), 95));
        for (field, more, number) in limits.chain(brakes) {
            for language in LANGUAGES {
                set_language(language);
                let lines = settings(field, &more, 80);
                assert!(lines.iter().any(|line| line.contains(&format!("‹ {number}"))), "{language}: {lines:#?}");
            }
        }
    }

    #[tokio::test]
    async fn the_icon_key_gives_way_to_the_picked_fields_own_keys() {
        for language in LANGUAGES {
            set_language(language);
            let lines = settings(Field::Skills, &json!({}), 100);
            // A wide letter's second cell reads as a space.
            let own = keys("space on/off").replace(' ', "");
            assert!(lines.iter().any(|line| line.replace(' ', "").contains(&own)), "{language}: {lines:#?}");
        }
    }

    #[tokio::test]
    async fn what_a_field_says_stays_inside_the_forms_frame() {
        let open = json!({"sandbox": {"hold": "off", "isolateApps": false, "inEffect": "off"}});
        for language in LANGUAGES {
            set_language(language);
            for line in settings(Field::AppThreads, &open, 80) {
                let line = line.trim_end();
                assert!(line.is_empty() || line.ends_with(['╮', '│', '╯']), "{language}: {line}");
            }
        }
    }

    #[test]
    fn a_switch_from_the_agents_settings_says_so_and_an_unknown_one_shows_a_dash() {
        let said = |s: AgentSwitch, width: u16| -> Vec<String> {
            Said::agent_switch(Some(s)).rows(width).iter().map(Line::to_string).collect()
        };
        assert_eq!(said(AgentSwitch::Bot(true), 60), [switch(true)]);
        let theirs = tr("From your agent's settings");
        let off = AgentSwitch::Agent(Some(false));
        assert_eq!(said(off, 60), [format!("{}  · {theirs}", switch(false))]);
        assert_eq!(said(AgentSwitch::Agent(None), 60), [format!("—  · {theirs}")]);
        assert_eq!(said(off, 30), [switch(false), theirs.into_owned()], "under it where both don't fit on a line");
    }

    #[test]
    fn compact_while_idle_says_what_runs() {
        // English, whatever language other tests switch to: only the names and the command are checked.
        let on = Some(AgentSwitch::Bot(true));
        assert!(idle_detail(on, Some("/compress"), "Qwen Code").contains("Qwen Code"));
        assert!(idle_detail(on, Some("/compress"), "Qwen Code").ends_with("/compress"), "the command the agent lists");
        assert_eq!(idle_detail(on, None, "Gemini CLI"), tr("On · a new session with a summary"));
        assert_eq!(idle_detail(Some(AgentSwitch::Bot(false)), Some("/compact"), "Claude Code"), tr("Off"));
        let agents = Some(AgentSwitch::Agent(Some(true)));
        assert_eq!(idle_detail(agents, Some("/compact"), "Claude Code"), tr("From your agent's settings"));
    }

    #[test]
    fn auto_shows_the_size_the_agent_compacts_at_on_its_own() {
        // The words are translated (and other tests switch the language), the size isn't.
        assert!(compaction_label(Threshold::Off, Some(400_000)).ends_with(" · 400K"));
        assert!(!compaction_label(Threshold::Off, None).contains('·'));
        assert_eq!(compaction_label(Threshold::Tokens(300_000), Some(400_000)), "300K");
    }

    #[tokio::test]
    async fn the_icon_key_doesnt_part_what_the_model_field_takes() {
        set_language("en");
        let shown = settings(Field::Model, &json!({}), 100).concat();
        assert!(shown.contains("←→ select · or type its id") && shown.contains("^o custom icon"), "{shown}");
    }
}
