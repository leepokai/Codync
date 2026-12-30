//! The go-to palette: bots and actions.

use std::borrow::Cow;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

use super::super::app::{ACTIONS, Action, App, Click, FILTERS, GotoItem, Mark, palette_label};
use super::super::l10n::{fill, tr};
use super::super::md::width as w;
use super::avatar::avatar;
use super::buffer::{centered, frame_box, hline, put, put_line, restyle, rput, tabs, text_lines, u, window};
use super::foot::keys_foot;
use super::overlay::field_line;
use super::roster::preview;
use super::style::{glyph, theme};

/// The fewest cells a bot's last message shows in.
const PREVIEW: u16 = 20;

pub(super) fn goto(buf: &mut Buffer, area: Rect, app: &mut App, g: &super::super::app::Goto, items: &[GotoItem]) {
    let t = theme();
    let r = centered(area, 80, 24);
    let inner = frame_box(buf, r, t.text, t.panel, Some((tr("Go to").as_ref(), t.text)));
    // The picked row in full, under a rule of its own; the keys under that.
    let meta = items.get(g.cursor).and_then(|item| picked(app, item));
    let meta = Some((meta.map_or(" ".into(), Into::into), t.secondary));
    let body = keys_foot(buf, inner, meta, "↵ open · tab filter · ↑↓ move · esc close");
    let nbots = items.iter().filter(|i| matches!(i, GotoItem::Bot(_))).count();
    let found = format!("{nbots}/{}", app.bots.len());
    let x = rput(buf, inner.x, inner.right(), inner.y, &found, t.dim.patch(t.panel));
    field_line(buf, Rect::new(inner.x, inner.y, x - inner.x - 1, 1), inner.y, &g.query, "search bots", true);
    // Filter chips.
    let counts = app.counts();
    let chip = |(i, (label, mark)): (usize, &(&str, Option<Mark>))| {
        let n = match mark {
            Some(Mark::Need) => format!(" {}", counts[0]),
            Some(Mark::Work) => format!(" {}", counts[1]),
            Some(Mark::Unread) => format!(" {}", counts[2]),
            Some(Mark::Error) => format!(" {}", counts[3]),
            _ => String::new(),
        };
        (format!(" {}{n} ", tr(label)), if i == g.filter { t.btn_primary } else { t.secondary.patch(t.btn) })
    };
    let chips: Vec<(String, Style)> = FILTERS.iter().enumerate().map(chip).collect();
    // A short window has no line to leave free around them.
    let short = body.height < 12;
    let filters = inner.y + if short { 1 } else { 2 };
    let (chips, _) = tabs(buf, Rect::new(inner.x, filters, inner.width, 1), &chips, g.filter);
    app.hits.clicks.extend(chips.into_iter().map(|(i, r)| (r, Click::Filter(i))));
    let list_top = filters + if short { 1 } else { 2 };
    let bottom = if short { body.bottom() } else { body.bottom().saturating_sub(1) };
    if !short {
        hline(buf, inner.x, bottom, inner.width, t.line.patch(t.panel));
    }
    // The bots, a free line, then the actions under their title.
    let actions = items.iter().position(|i| !matches!(i, GotoItem::Bot(_)));
    let words: Vec<Vec<String>> = items.iter().map(|item| action_words(app, item, inner.width - 2)).collect();
    let mut lines = vec![];
    let mut next = 0;
    for (i, words) in words.iter().enumerate() {
        next += if actions != Some(i) {
            0
        } else if i > 0 {
            2
        } else {
            1
        };
        lines.push(next);
        next += words.len().max(1);
    }
    let list_h = usize::from(bottom.saturating_sub(list_top));
    let last = lines.get(g.cursor).map_or(0, |line| line + words[g.cursor].len().max(1) - 1);
    let off = window(last, list_h);
    // The row of the list's line `n`, while it shows.
    let row_of = |n: usize| n.checked_sub(off).filter(|&row| row < list_h).map(|row| list_top + u(row));
    if let Some(y) = actions.and_then(|at| row_of(lines[at] - 1)) {
        let title = t.dim.patch(t.panel).add_modifier(Modifier::BOLD);
        put(buf, inner.x, y, inner.width, tr("ACTIONS").as_ref(), title);
    }
    // In a narrow window a name has the row to itself: its agent, folder and last message show under the list.
    let wide = inner.width >= 47;
    let previews = inner.width >= 47 + PREVIEW;
    for (i, item) in items.iter().enumerate() {
        let sel = i == g.cursor;
        let base = if sel { t.sel } else { t.panel };
        let label = if sel { t.bold } else { t.secondary }.patch(base);
        for (j, words) in words[i].iter().enumerate() {
            let Some(y) = row_of(lines[i] + j) else { continue };
            if sel {
                restyle(buf, Rect::new(inner.x - 1, y, inner.width + 2, 1), t.sel);
            }
            let hint = if j == 0 { action_hint(app, item) } else { "".into() };
            let end = rput(buf, inner.x + 2 + inner.width / 2, inner.right(), y, &hint, t.dim.patch(base));
            put(buf, inner.x + 2, y, (end - u16::from(!hint.is_empty())).saturating_sub(inner.x + 2), words, label);
        }
        let Some(y) = row_of(lines[i]).filter(|_| words[i].is_empty()) else { continue };
        if sel {
            restyle(buf, Rect::new(inner.x - 1, y, inner.width + 2, 1), t.sel);
        }
        match item {
            GotoItem::Bot(id) => {
                let Some(b) = app.bots.get(id) else { continue };
                app.hits.clicks.push((Rect::new(inner.x - 1, y, inner.width + 2, 1), Click::Bot(id.clone())));
                let (gl, gs) = glyph(app, b.roster_mark());
                put(buf, inner.x, y, 1, gl, gs.patch(base));
                put_line(buf, inner.x + 2, y, 2, &avatar(app, b));
                put(buf, inner.x + 5, y, if wide { 10 } else { inner.width - 5 }, &b.name, t.bold.patch(base));
                if wide {
                    let kind = if b.group { tr("Group") } else { app.agent_name(&b.backend).into() };
                    put(buf, inner.x + 16, y, 11, &kind, t.secondary.patch(base));
                    let cwd = if b.group {
                        fill(&tr("{count} bots"), &[("count", &b.everyone().count().to_string())])
                    } else {
                        b.folder(&app.home)
                    };
                    let room = if previews { 18 } else { inner.width - 28 };
                    put(buf, inner.x + 28, y, room, &cwd, t.secondary.patch(base));
                }
                if previews {
                    let (pv, ps) = preview(b);
                    put(buf, inner.x + 47, y, inner.width - 47, &pv, ps.patch(base));
                }
            }
            GotoItem::Unhide(id) => {
                let name = app.bots.get(id).map_or("", |b| b.name.as_str());
                put(buf, inner.x + 2, y, inner.width - 2, &format!("{} {name}", tr("Unhide")), label);
            }
            GotoItem::Action(_) => {}
        }
    }
    if items.is_empty() {
        put(buf, inner.x, list_top, inner.width, tr("Nothing matches").as_ref(), t.dim.patch(t.panel));
    }
}

/// An action's label, whole, over the lines it takes in `width` cells beside its hint; no lines for a bot's row.
fn action_words(app: &App, item: &GotoItem, width: u16) -> Vec<String> {
    let GotoItem::Action(a) = item else { return vec![] };
    let Some((label, ..)) = ACTIONS.iter().find(|x| x.2 == *a) else { return vec![] };
    // A hint that is a name ends in "…" before it takes half the row.
    let hint = u(w(&action_hint(app, item))).min(width - width / 2 - 1);
    text_lines(&palette_label(label, *a), width - if hint > 0 { hint + 1 } else { 0 }, usize::MAX)
}

/// What stands at the end of an action's row: its key, or how it is set.
fn action_hint<'a>(app: &'a App, item: &GotoItem) -> Cow<'a, str> {
    let GotoItem::Action(a) = item else { return "".into() };
    match a {
        Action::Analytics => on_off(app.analytics),
        Action::AutoOrder => on_off(app.auto_order),
        Action::AutoResend => on_off(app.auto_resend),
        // The computer's choice now.
        Action::ThreadKeep(days) if app.thread_keep_days == Some(*days) => "✓".into(),
        Action::NotifyLevel(level) if app.notification_level == *level => "✓".into(),
        Action::ComputerName => app.host.as_str().into(),
        Action::Language => super::super::l10n::language_title(),
        Action::ThinkingDetails => on_off(Some(super::super::details::enabled())),
        Action::RoutineRuns => on_off(Some(super::super::routine_runs::shown())),
        _ => ACTIONS.iter().find(|x| x.2 == *a).map_or("", |x| x.1).into(),
    }
}

/// The picked row in words: a bot's name, its agent and folder, or a group's members.
fn picked(app: &App, item: &GotoItem) -> Option<String> {
    let GotoItem::Bot(id) = item else { return None };
    let b = app.bots.get(id)?;
    if b.group {
        let names: Vec<String> = b.everyone().map(|m| app.author_name(Some(m))).collect();
        return Some(format!("{} · {} · {}", b.name, tr("Group chat"), names.join(", ")));
    }
    Some(format!("{} · {} · {}", b.name, app.agent_name(&b.backend), b.folder(&app.home)))
}

/// A switch's hint in the palette: blank until the host says where it stands.
fn on_off(v: Option<bool>) -> Cow<'static, str> {
    match v {
        Some(true) => tr("On"),
        Some(false) => tr("Off"),
        None => "".into(),
    }
}
