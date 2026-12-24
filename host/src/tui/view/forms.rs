//! The bot settings form and the new/edit group chat form.

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;

use super::super::app::{
    AgentSwitch, App, Bot, COLOR_NAMES, COLORS, Editor, FIELDS, Field, Form, GroupField, GroupForm, IdlePart, SHAPES,
    Scope, Threads, network_label, tilde,
};
use super::super::l10n::{fill, keys, tr};
use super::super::manage::Page;
use super::super::md::{truncate, width as w, wrap};
use super::super::sheets::page_tabs;
use super::avatar::{Mood, avatar, large};
use super::buffer::{centered, form_footer, frame_box, put, put_line, restyle, rput, u};
use super::chat::composer_lines;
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

/// A switch the user's agent settings may decide: the bot's own, or theirs read only with a note ("—" where they don't
/// say).
fn agent_switch_value(s: Option<AgentSwitch>) -> String {
    match s {
        Some(AgentSwitch::Agent(on)) => {
            let on = on.map_or_else(|| "—".to_owned(), switch);
            format!("{on}  · {}", tr("From your agent's settings"))
        }
        s => switch(s.and_then(AgentSwitch::on) == Some(true)),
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

/// The rows under the fields: the help, up to two, and the buttons.
const FOOTER: u16 = 3;

/// The rows a field's value takes.
fn field_rows(app: &App, f: &Form, field: Field) -> u16 {
    match field {
        Field::Instructions => 3,
        Field::ProjectSettings => {
            let settings = app.bots.get(&f.bot_id).and_then(|b| b.project_settings.as_ref());
            1 + settings.map_or(0, |s| u(project_settings::detail_lines(app, s).len()))
        }
        Field::Sandbox => 1 + app.bots.get(&f.bot_id).map_or(0, |b| u(super::sandbox::lines(app, b).len())),
        Field::SandboxFolders => 2,
        _ => 1,
    }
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
    let mut x = vx;
    for (j, item) in items.iter().enumerate() {
        let s = if picked == Some(j) { t.bold.add_modifier(Modifier::UNDERLINED) } else { t.text };
        if x + u(w(item)) >= right {
            put(buf, x, y, 2, "…", t.dim.patch(base));
            break;
        }
        x = put(buf, x, y, u(w(item)), item, s.patch(base)) + 2;
    }
    if active || items.is_empty() {
        let add = add_item();
        let (text, style) = match (typed.text.as_str(), items.is_empty()) {
            ("", true) => (example, t.dim),
            ("", false) => (add.as_str(), t.dim),
            (typed, _) => (typed, t.bold),
        };
        let end = put(buf, x, y, right.saturating_sub(x), text, style.patch(base));
        if active {
            let at = if typed.text.is_empty() { x } else { end.min(x + u(w(&typed.text[..typed.cursor]))) };
            set_cursor(Position::new(at, y));
        }
    }
    x
}

pub(super) fn form_view(buf: &mut Buffer, area: Rect, app: &App, f: &Form) {
    let t = theme();
    let r = centered(area, 91, 42);
    let title = app.bots.get(&f.bot_id).map_or_else(|| f.name.text.clone(), |b| b.name.clone());
    let inner = frame_box(buf, r, t.text, t.panel, Some((&title, t.text)));
    let inner = page_tabs(buf, inner, Page::Settings);
    let wide = inner.width >= 70;
    let fx = if wide { inner.x + 20 } else { inner.x };
    if wide {
        // The face and its captions stay above the footer in a short terminal.
        let bottom = inner.bottom().saturating_sub(FOOTER);
        for (y, row) in (inner.y + 1..bottom).zip(large(SHAPES[f.shape], COLORS[f.color], Mood::Idle)) {
            put_line(buf, inner.x + 1, y, 17, &row.patch_style(t.panel));
        }
        for (dy, caption, style) in [(11, COLOR_NAMES[f.color], t.secondary), (12, SHAPES[f.shape], t.dim)] {
            if inner.y + dy < bottom {
                put(buf, inner.x + 1, inner.y + dy, 18, &tr(caption), style.patch(t.panel));
            }
        }
    }
    let label_w = 23u16;
    let vx = fx + label_w;
    let vw = inner.right().saturating_sub(vx);
    let mut y = inner.y + 1;
    let agent_name = app.agent_name(&f.backend);
    // The form can outgrow the terminal: it starts as far down as keeps the focused field, all its rows, in sight.
    let room = inner.bottom().saturating_sub(FOOTER).saturating_sub(y);
    let shown = |field: &Field| app.field_shown(f, *field);
    let height = |fields: &[Field]| fields.iter().filter(|x| shown(x)).map(|x| field_rows(app, f, *x) + 1).sum::<u16>();
    let mut first = 0;
    while first < f.field && height(&FIELDS[first..=f.field]) > room + 1 {
        first += 1;
    }
    for (i, field) in FIELDS.iter().enumerate().skip(first).filter(|(_, field)| shown(field)) {
        let active = i == f.field;
        let base = if active { t.sel } else { t.panel };
        let lab = match field {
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
            Field::Limit(key) => limit_text(*key).0,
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
            Field::Team => "Manage team",
            Field::Network => "Network",
            Field::Assistants => "Assistants",
            Field::Color => "Color",
            Field::Shape => "Shape",
            Field::Connectors => "Connectors",
            Field::Skills => "Skills",
        };
        let label = truncate(&tr(lab), usize::from(label_w) - 1);
        put(buf, fx, y, label_w, &label, if active { t.bold } else { t.secondary }.patch(t.panel));
        let rows = field_rows(app, f, *field);
        let bottom = inner.bottom().saturating_sub(FOOTER);
        if active {
            restyle(buf, Rect::new(vx.saturating_sub(1), y, vw + 1, rows.min(bottom.saturating_sub(y))), t.sel);
        }
        let text_field = |buf: &mut Buffer, e: &Editor, placeholder: &str, y: u16| {
            if e.text.is_empty() {
                put(buf, vx, y, vw, placeholder, t.dim.patch(base));
                if active {
                    set_cursor(Position::new(vx, y));
                }
            } else {
                let (lines, cur) = composer_lines(e, usize::from(vw.saturating_sub(1)).max(1));
                let first = cur.1.saturating_sub(usize::from(rows) - 1);
                for (j, l) in lines.iter().skip(first).take(usize::from(rows)).enumerate() {
                    put(buf, vx, y + u(j), vw, l, t.text.patch(base));
                }
                if active {
                    set_cursor(Position::new(vx + u(cur.0), y + u(cur.1 - first)));
                }
            }
        };
        match field {
            Field::Name => {
                text_field(buf, &f.name, tr("Name").as_ref(), y);
                if let Some(by) = created_by(app, &f.bot_id)
                    && w(&f.name.text) + w(&by) + 2 < usize::from(vw)
                {
                    rput(buf, inner.right(), y, &by, t.dim.patch(base));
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
                if !hint.is_empty() && w(&f.model.text) + w(&hint) + 2 < usize::from(vw) {
                    rput(buf, inner.right(), y, &hint, t.dim.patch(base));
                }
            }
            Field::Fast(scope) => {
                let s = switch(f.runs(*scope).fast);
                let (backend, login_profile) = f.agent_of(*scope);
                // Known once the agent's model list loads, or once the bot's own sessions say (the chat's).
                let saved = app.bots.get(&f.bot_id).filter(|b| *scope == Scope::Chat && b.backend == f.backend);
                let offered = match app.models_for(backend, login_profile) {
                    _ if saved.is_some_and(Bot::fast_shown) => String::new(),
                    Some(Some(_)) if !app.has_fast_mode(backend, login_profile) => {
                        format!("  · {}", tr("not offered by this agent"))
                    }
                    _ => String::new(),
                };
                put(buf, vx, y, vw, &format!("{s}{offered}"), t.text.patch(base));
            }
            Field::ModelOptions => {
                let offered = app.model_settings(&f.backend, f.login_profile.as_deref(), f.model.text.trim());
                if offered.is_empty() {
                    let error = app
                        .models_for(&f.backend, f.login_profile.as_deref())
                        .and_then(Option::as_ref)
                        .and_then(|models| models.iter().find(|m| m.id == f.model.text.trim()))
                        .and_then(|model| model.options_error.as_deref());
                    put(buf, vx, y, vw, &tr(error.unwrap_or("None")), t.dim.patch(base));
                }
                let mut x = vx;
                for (j, o) in offered.iter().enumerate() {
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
                    let item = format!("{} ‹{value}›", tr(&o.name));
                    let s = if active && j == f.sub { t.bold.add_modifier(Modifier::UNDERLINED) } else { t.text };
                    if x + u(w(&item)) >= inner.right() {
                        put(buf, x, y, 2, "…", t.dim.patch(base));
                        break;
                    }
                    x = put(buf, x, y, u(w(&item)), &item, s.patch(base)) + 2;
                }
            }
            Field::Agent => {
                put(buf, vx, y, vw, &format!("‹ {agent_name} ›"), t.text.patch(base));
                let bot = app.bots.get(&f.bot_id);
                if let Some(note) =
                    bot.and_then(|b| super::fallbacks::rest_note(b, &f.backend, f.login_profile.as_deref()))
                {
                    rput(buf, inner.right(), y, &note, t.amber.patch(base));
                }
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
                put(buf, vx, y, vw, &format!("‹ {name} ›"), t.text.patch(base));
                if f.login_profile.is_some() && own.is_none_or(|a| a["signedIn"] != true) {
                    rput(buf, inner.right(), y, &tr("Not signed in"), t.amber.patch(base));
                }
            }
            Field::Fallbacks | Field::ThreadFallbacks => {
                let bot = app.bots.get(&f.bot_id);
                // "In use" is the chat's step: Thread settings' threads each run their own.
                let chat = *field == Field::Fallbacks;
                let list = if chat { &f.fallbacks } else { &f.thread_fallbacks };
                let mut items: Vec<String> =
                    list.iter().enumerate().map(|(j, x)| super::fallbacks::step_item(app, bot, j, x, chat)).collect();
                if app.can_add_fallback(f, chat) {
                    // The bot's own agent on another login first: it resumes the same session.
                    let suggested = app.suggested_step(f).filter(|_| active);
                    items.push(suggested.map_or_else(add_item, |step| {
                        let step = super::fallbacks::step_label(app, &step);
                        let add = fill(&tr("Add {name}"), &[("name", &step)]);
                        format!("+ {add} · {}", tr("suggested · same session"))
                    }));
                }
                // A long chain starts as far along as keeps the focused item on screen, after a "…".
                let room = usize::from(inner.right().saturating_sub(vx));
                let from = if active { first_shown(&items, f.sub, room) } else { 0 };
                let mut x = vx;
                if from > 0 {
                    x = put(buf, x, y, 1, "…", t.dim.patch(base)) + 2;
                }
                for (j, item) in items.iter().enumerate().skip(from) {
                    let s = if active && j == f.sub { t.bold.add_modifier(Modifier::UNDERLINED) } else { t.text };
                    if x + u(w(item)) >= inner.right() {
                        put(buf, x, y, 2, "…", t.dim.patch(base));
                        break;
                    }
                    x = put(buf, x, y, u(w(item)), item, s.patch(base)) + 2;
                }
            }
            Field::SelfFallbacks => {
                put(buf, vx, y, vw, &switch(f.self_fallbacks), t.text.patch(base));
            }
            Field::ThreadSettings => {
                put(buf, vx, y, vw, &switch(f.thread_agent.is_some()), t.text.patch(base));
            }
            Field::ThreadAgent => {
                if let Some(agent) = &f.thread_agent {
                    let label = super::fallbacks::step_label(app, agent);
                    put(buf, vx, y, vw, &format!("‹ {label} ›"), t.text.patch(base));
                    let bot = app.bots.get(&f.bot_id);
                    if let Some(note) =
                        bot.and_then(|b| super::fallbacks::rest_note(b, &agent.backend, agent.login_profile.as_deref()))
                    {
                        rput(buf, inner.right(), y, &note, t.amber.patch(base));
                    }
                }
            }
            Field::Projects => {
                let list = f.projects.as_deref().unwrap_or_default();
                let mut items: Vec<String> = list.iter().map(|p| folder_name(p)).collect();
                if let Some(first) = items.first_mut() {
                    *first = format!("{first} · {}", tr("Default"));
                }
                let mut x = vx;
                for (j, item) in items.iter().chain([&add_item()]).enumerate() {
                    let picked = active && j == f.sub && j < list.len();
                    let s = if picked { t.bold.add_modifier(Modifier::UNDERLINED) } else { t.text };
                    if x + u(w(item)) >= inner.right() {
                        put(buf, x, y, 2, "…", t.dim.patch(base));
                        break;
                    }
                    x = put(buf, x, y, u(w(item)), item, s.patch(base)) + 2;
                }
                // The picked one's full path, on the line under the field.
                if let Some(path) = list.get(f.sub).filter(|_| active)
                    && y + 1 < inner.bottom().saturating_sub(FOOTER)
                {
                    put(buf, vx, y + 1, vw, &tilde(path, &app.home), t.dim.patch(t.panel));
                }
            }
            Field::ProjectSettings => {
                if let Some(s) = app.bots.get(&f.bot_id).and_then(|b| b.project_settings.as_ref()) {
                    put(buf, vx, y, vw, &switch(project_settings::on(s)), t.text.patch(base));
                    for (j, (line, style)) in project_settings::detail_lines(app, s).into_iter().enumerate() {
                        let row = y + 1 + u(j);
                        if row >= bottom {
                            break;
                        }
                        put(buf, vx, row, vw, &truncate(&line, usize::from(vw)), style.patch(base));
                    }
                }
            }
            Field::Sandbox => {
                if let Some((bot, s)) = app.bots.get(&f.bot_id).and_then(|b| Some((b, b.sandbox.as_ref()?))) {
                    let label = s.label(&app.agent_name(&bot.backend));
                    let value = if s.fixed("").is_some() { label } else { format!("‹ {label} ›") };
                    let x = put(buf, vx, y, vw, &value, t.text.patch(base));
                    put(buf, x + 2, y, 10, &tr("Beta"), t.dim.patch(base));
                    for (row, (line, style)) in (y + 1..bottom).zip(super::sandbox::lines(app, bot)) {
                        put(buf, vx, row, vw, &truncate(&line, usize::from(vw)), style.patch(base));
                    }
                }
            }
            Field::SandboxFolders => {
                let list = app.bots.get(&f.bot_id).and_then(Bot::held_by_codync).map(|s| s.folders.as_slice());
                let list = list.unwrap_or_default();
                let mut x = vx;
                for (j, folder) in list.iter().enumerate() {
                    let item = super::sandbox::folder_label(folder);
                    let style = if folder.refused.is_some() { t.amber } else { t.text };
                    let picked = active && j == f.sub;
                    let style = if picked { style.add_modifier(Modifier::UNDERLINED | Modifier::BOLD) } else { style };
                    if x + u(w(&item)) >= inner.right() {
                        put(buf, x, y, 2, "…", t.dim.patch(base));
                        break;
                    }
                    x = put(buf, x, y, u(w(&item)), &item, style.patch(base)) + 2;
                }
                // The picked one's full path, and why it stays read only.
                if let Some(folder) = list.get(f.sub).filter(|_| active && y + 1 < bottom) {
                    let path = tilde(&folder.path, &app.home);
                    let line = folder.refused.as_ref().map_or(path.clone(), |why| format!("{path} · {}", tr(why)));
                    put(buf, vx, y + 1, vw, &truncate(&line, usize::from(vw)), t.dim.patch(base));
                }
            }
            Field::SandboxNetwork => {
                if let Some(s) = app.bots.get(&f.bot_id).and_then(Bot::held_by_codync) {
                    let label = tr(network_label(s.network.unwrap_or_default()));
                    put(buf, vx, y, vw, &format!("‹ {label} ›"), t.text.patch(base));
                }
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
            Field::AppThreads => {
                if let Some(s) = app.bots.get(&f.bot_id).and_then(|b| b.sandbox.as_ref()) {
                    let x = put(buf, vx, y, vw, &switch(s.apps_isolated()), t.text.patch(base));
                    if !s.apps_isolated() {
                        let room = inner.right().saturating_sub(x + 2);
                        put(buf, x + 2, y, room, &tr("Not isolated"), t.amber.patch(base));
                    }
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
                    rput(buf, inner.right(), y, &name, t.dim.patch(base));
                }
            }
            Field::WorktreeMode => {
                let label = tr(worktree_mode_text(f.worktree_mode).0);
                put(buf, vx, y, vw, &format!("‹ {label} ›"), t.text.patch(base));
            }
            Field::Folder if f.projects.is_some() => {
                let home = app.bots.get(&f.bot_id).map(|b| tilde(&b.cwd, &app.home)).unwrap_or_default();
                put(buf, vx, y, vw, &truncate(&home, usize::from(vw)), t.text.patch(base));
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
                // Of the folder the bot has: one picked here and not saved yet isn't known.
                let saved = app.bots.get(&f.bot_id).filter(|b| f.cwd == if b.managed_workspace { "" } else { &b.cwd });
                if let Some(line) = saved.and_then(Bot::git_line)
                    && y + 1 < inner.bottom().saturating_sub(FOOTER)
                {
                    put(buf, vx, y + 1, vw, &tr(line), t.dim.patch(t.panel));
                }
            }
            Field::MaxThreads => {
                let n = match f.max_threads {
                    Some(Threads::AtMost(n)) => format!("{} {n}", tr("At most")),
                    Some(Threads::Unlimited) => tr("Unlimited").into_owned(),
                    None => String::new(),
                };
                put(buf, vx, y, vw, &format!("‹ {n} ›"), t.text.patch(base));
            }
            Field::SlowNearLimit | Field::PauseNearLimit => {
                put(buf, vx, y, vw, &brake_value(f.brake(*field)), t.text.patch(base));
            }
            Field::Limit(key) => {
                let value = f.limit(*field).map(|l| limit_value(*key, l)).unwrap_or_default();
                put(buf, vx, y, vw, &value, t.text.patch(base));
            }
            Field::ThreadWorktrees => {
                put(buf, vx, y, vw, &switch(f.thread_worktrees == Some(true)), t.text.patch(base));
            }
            Field::AgentMessaging => {
                put(buf, vx, y, vw, &switch(f.agent_messaging == Some(true)), t.text.patch(base));
            }
            Field::Permissions(scope) => {
                put(buf, vx, y, vw, &format!("‹ {} ›", app.mode_choice(f, *scope).label), t.text.patch(base));
            }
            Field::Compaction(scope) => {
                let (value, style) = match f.runs(*scope).compaction {
                    Some(at) => (format!("‹ {} ›", compaction_label(at, f.own_size(*scope))), t.text),
                    None => ("—".to_owned(), t.dim),
                };
                put(buf, vx, y, vw, &value, style.patch(base));
            }
            Field::IdleCompaction | Field::CacheWarming => {
                put(buf, vx, y, vw, &agent_switch_value(f.agent_switch(*field)), t.text.patch(base));
            }
            Field::Idle(part) => {
                let value = f.idle_choices().map(|c| super::idle::value(c, *part)).unwrap_or_default();
                put(buf, vx, y, vw, &format!("‹ {value} ›"), t.text.patch(base));
            }
            Field::Computer => {
                let s = switch(f.computer);
                let status = super::computer_access::status(&app.screen, app.online);
                put(buf, vx, y, vw, &format!("{s}  · {status}"), t.text.patch(base));
            }
            Field::Team => {
                let s = f.manage_team.map_or_else(|| update_host(app), switch);
                put(buf, vx, y, vw, &s, t.text.patch(base));
            }
            Field::Network | Field::Assistants => {
                let (on, applies, off_here) = if *field == Field::Network {
                    (f.offered_to_network, app.network["joined"] == true, "this computer isn't in a network")
                } else {
                    (f.reachable_by_assistants, app.network["assistants"] == true, "cloud assistants are off here")
                };
                let s = on.map_or_else(|| update_host(app), switch);
                let s = if on.is_some() && !applies { format!("{s}  · {}", tr(off_here)) } else { s };
                put(buf, vx, y, vw, &s, t.text.patch(base));
            }
            Field::Notify => {
                put(buf, vx, y, vw, &switch(f.notify), t.text.patch(base));
            }
            Field::NotifyLevel => {
                let level = tr(super::super::app::bot_level_name(f.notification_level));
                put(buf, vx, y, vw, &format!("‹ {level} ›"), t.text.patch(base));
            }
            Field::Color => {
                let mut x = vx;
                for (ci, c) in COLORS.iter().enumerate() {
                    let s = if t.color { Style::default().bg(bot_color(c)) } else { t.text };
                    let mark = if ci == f.color { "◆ " } else { "  " };
                    x = put(buf, x, y, 2, mark, s.fg(t.on_color)) + 1;
                }
            }
            Field::Shape => {
                put(buf, vx, y, vw, &format!("‹ {} ›", tr(SHAPES[f.shape])), t.text.patch(base));
            }
            Field::Connectors | Field::Skills => {
                let list = if *field == Field::Connectors { &f.connectors } else { &f.skills };
                if list.is_empty() {
                    put(buf, vx, y, vw, &tr("Nothing installed"), t.dim.patch(base));
                } else {
                    let mut x = vx;
                    for (j, tg) in list.iter().enumerate() {
                        let item = format!("{} {}", if tg.on { "☑" } else { "☐" }, tg.name);
                        let s = if active && j == f.sub { t.bold.add_modifier(Modifier::UNDERLINED) } else { t.text };
                        if x + u(w(&item)) >= inner.right() {
                            put(buf, x, y, 2, "…", t.dim.patch(base));
                            break;
                        }
                        x = put(buf, x, y, u(w(&item)), &item, s.patch(base)) + 2;
                    }
                }
            }
        }
        y += rows + 1;
        if y >= inner.bottom().saturating_sub(FOOTER) {
            break;
        }
    }
    let by = inner.bottom() - 1;
    if let Some((line, style)) = field_help(app, f, &agent_name) {
        let lines = wrap(&[Span::styled(line, style.patch(t.panel))], usize::from(inner.width), &[], &[]);
        let shown = &lines[..lines.len().min(usize::from(FOOTER - 1))];
        for (j, l) in shown.iter().enumerate() {
            put_line(buf, inner.x, by.saturating_sub(u(shown.len() - j)), inner.width, l);
        }
    }
    let save = if f.saving { tr("Saving…").into_owned() } else { format!("↵ {}", tr("Save")) };
    let hint = match f.current() {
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
        | Field::Team
        | Field::Network
        | Field::Assistants => "←→ change · tab next",
        Field::ProjectSettings => "←→ change · ↵ files · tab next",
        Field::Instructions => "⇧↵ new line · tab next",
        Field::Name => "tab next · ^s save",
    };
    let hint = match hint.rsplit_once(" · ").filter(|(_, last)| app.custom_icons && !last.starts_with("or ")) {
        // Just before the last key: the first to go where the line is too long.
        Some((keys, last)) => format!("{keys} · ^o custom icon · {last}"),
        None if app.custom_icons => format!("^o custom icon · {hint}"),
        None => hint.to_owned(),
    };
    form_footer(buf, inner, &save, &hint);
}

/// What a setting this host is too old for says in place of its value.
fn update_host(app: &App) -> String {
    fill(&tr("Update Codync on {host}"), &[("host", &app.host)])
}

pub(super) fn group_view(buf: &mut Buffer, area: Rect, app: &App, g: &GroupForm) {
    let t = theme();
    let bots = app.group_candidates(&g.members);
    // A new group gets its About afterwards, in the editor.
    let about = g.group_id.is_some();
    let limits: Vec<(LimitKey, Limit)> = g.limits.iter().map(|(k, l)| (*k, *l)).collect();
    let limit_y = if about { 4 } else { 2 };
    let top = limit_y + if limits.is_empty() { 0 } else { u(limits.len()) + 1 };
    let r = centered(area, 74, u(bots.len() + 8).saturating_add(top).max(16));
    let title = tr(if about { "Group chat" } else { "New group chat" });
    let inner = frame_box(buf, r, t.text, t.panel, Some((title.as_ref(), t.text)));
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
    // Its limits, one row each: title, then the switch and number.
    for (y, (key, l)) in (inner.y + limit_y..).zip(&limits) {
        let on = g.field == GroupField::Limit(*key);
        put(buf, inner.x, y, 22, &tr(limit_text(*key).0), label(on));
        put(buf, inner.x + 22, y, inner.width.saturating_sub(22), &limit_value(*key, *l), t.text.patch(t.panel));
    }
    let bots_label = format!("{} · {}", tr("Bots"), g.members.len());
    put(buf, inner.x, inner.y + top, inner.width, &bots_label, label(on_bots));
    let list_h = usize::from(inner.height.saturating_sub(top + 5));
    let off = g.cursor.saturating_sub(list_h.saturating_sub(1));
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
    for (y, (i, b)) in (inner.y + top + 1..).zip(bots.iter().enumerate().skip(off).take(list_h)) {
        let sel = on_bots && i == g.cursor;
        let base = if sel { t.sel } else { t.panel };
        if sel {
            restyle(buf, Rect::new(inner.x - 1, y, inner.width + 2, 1), t.sel);
        }
        let on = g.members.contains(&b.id);
        put(buf, inner.x, y, 2, if on { "☑" } else { "☐" }, if on { t.bold } else { t.dim }.patch(base));
        put_line(buf, inner.x + 2, y, 2, &avatar(app, b));
        put(buf, inner.x + 5, y, inner.width / 2, &b.name, if sel { t.bold } else { t.text }.patch(base));
        let folder = b.work_folder().map_or_else(|| tr("Own folder").into_owned(), folder_name);
        rput(buf, inner.right(), y, &truncate(&folder, usize::from(inner.width / 3)), t.dim.patch(base));
    }
    let by = inner.bottom() - 1;
    if let Some(e) = &g.error {
        put(buf, inner.x, by - 1, inner.width, &tr(e), t.red.patch(t.panel));
    } else if let GroupField::Limit(key) = g.field {
        put(buf, inner.x, by - 1, inner.width, &tr(limit_text(key).1), t.dim.patch(t.panel));
    } else {
        put(
            buf,
            inner.x,
            by - 1,
            inner.width,
            tr("Everyone answers in turn unless you @mention someone.").as_ref(),
            t.dim.patch(t.panel),
        );
    }
    let save = if g.saving {
        tr("Saving…").into_owned()
    } else {
        format!("↵ {}", tr(if about { "Save" } else { "Create" }))
    };
    let hint = match g.field {
        GroupField::Bots => "↑↓ move · space select · tab next",
        GroupField::Limit(key) if g.limits.get(&key).is_some_and(|l| l.on) => "space on/off · ←→ change · tab next",
        GroupField::Limit(_) => "space on/off · tab next",
        _ => "tab next",
    };
    form_footer(buf, inner, &save, hint);
}

/// The first of `items` (each followed by two columns) to draw so that item `focus` fits in `room` columns, a "…" and
/// its two columns before it when that isn't the first.
fn first_shown(items: &[String], focus: usize, room: usize) -> usize {
    if items.is_empty() {
        return 0;
    }
    let width = |range: &[String]| range.iter().map(|i| w(i) + 2).sum::<usize>();
    let focus = focus.min(items.len() - 1);
    (0..=focus).find(|&from| width(&items[from..=focus]) + if from > 0 { 3 } else { 0 } < room).unwrap_or(focus)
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
    async fn the_icon_key_doesnt_part_what_the_model_field_takes() {
        set_language("en");
        let shown = settings(Field::Model, &json!({}), 100).concat();
        assert!(shown.contains("←→ select · or type its id") && shown.contains("^o custom icon"), "{shown}");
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
    fn a_long_chain_starts_where_its_focused_item_fits() {
        assert_eq!(first_shown(&[], 0, 60), 0);
        let items: Vec<String> = (1..=8).map(|i| format!("{i} Claude Code · model-{i}")).collect();
        assert_eq!(first_shown(&items, 0, 60), 0);
        let from = first_shown(&items, 7, 60);
        assert!(from > 0 && from <= 7, "{from}");
        let width: usize = items[from..].iter().map(|i| w(i) + 2).sum::<usize>() + 3;
        assert!(width < 60, "the last one fits");
    }

    #[test]
    fn a_switch_from_the_agents_settings_says_so_and_an_unknown_one_shows_a_dash() {
        assert_eq!(agent_switch_value(Some(AgentSwitch::Bot(true))), switch(true));
        assert_eq!(
            agent_switch_value(Some(AgentSwitch::Agent(Some(false)))),
            format!("{}  · From your agent's settings", switch(false))
        );
        assert_eq!(agent_switch_value(Some(AgentSwitch::Agent(None))), "—  · From your agent's settings");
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
}
