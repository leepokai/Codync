//! Drawing. Black and white: color comes only from the bots; amber means
//! "needs you" and red means an error. Every state also has its own glyph.

mod activity;
mod analytics;
mod avatar;
pub(super) mod browser;
mod buffer;
mod chat;
pub(super) mod computer_access;
mod connector;
mod conversation;
mod dev_servers;
mod fallbacks;
#[cfg(test)]
pub(super) mod fit;
mod foot;
mod form_rows;
mod forms;
mod goto;
mod help;
mod idle;
mod kofi;
mod lead_agent;
mod mcp_access;
mod network;
mod network_assistants;
mod network_rules;
mod new_bot;
mod overlay;
mod pair;
mod permission;
mod plan;
mod project_files;
mod project_settings;
mod queue;
mod requests;
mod roster;
mod sandbox;
mod skill;
mod step;
mod style;
mod task_words;
mod thread;
mod time;
mod transcript;
mod usage;
mod whats_new;
mod work;
mod workflows;

pub(super) use buffer::{
    centered, entries, frame_box, hline, paged, put, put_line, put_lines, put_text, restyle, rput, scroll_lines,
    scrolled, tabs, text_lines, u, window,
};
pub(super) use chat::composer_lines;
#[cfg(test)]
pub(super) use fallbacks::{rest_note, step_item, step_label};
#[cfg(test)]
pub(in crate::tui) use fallbacks::{rest_phrase, using_phrase};
pub(super) use foot::{Note, buttons_foot, keys_foot};
pub(super) use forms::compaction_label;
#[cfg(test)]
pub(in crate::tui) use forms::{THRESHOLD_HELP, WARMING_HELP};
pub(super) use overlay::{field_line, input_line};
pub(super) use style::{spin, theme};
pub(super) use time::when;
pub(super) use transcript::{file_size, unfoldable};
pub(super) use usage::{usage_services, when_future};
pub(super) use work::{reply_row, work_row};

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};

use super::app::{App, Click, Focus, Width, WorkStatus};
use super::l10n::{self, tr};
use super::md::{truncate, width as w};

use buffer::{fill, vline};
use chat::chat;
use overlay::overlays;
use roster::{compact_roster, roster};
use style::rgb;

pub fn draw(f: &mut Frame<'_>, app: &mut App) {
    let area = f.area();
    app.hits = super::app::Hits::default();
    app.width = match area.width {
        0..80 => Width::Narrow,
        80..100 => Width::Mid,
        _ => Width::Wide,
    };
    let buf = f.buffer_mut();
    buf.set_style(area, theme().text);
    if area.width < 40 || area.height < 12 {
        let c = app.counts();
        put(buf, 0, 0, area.width, &tr("Make the window bigger"), theme().bold);
        put(buf, 0, 1, area.width, &format!("◆{} ⠹{} ●{} ×{}", c[0], c[1], c[2], c[3]), theme().secondary);
        return;
    }
    let status = Rect::new(area.x, area.bottom() - 1, area.width, 1);
    let free = status_line(buf, status, app);
    let notice = notice(app, free, area.width - 2);
    let body = Rect::new(area.x, area.y, area.width, area.height - 1 - u(notice.len()));
    message(buf, Rect::new(area.x, body.bottom(), area.width, u(notice.len())), &notice);

    if app.width == Width::Narrow {
        if app.chat_page && app.selected.is_some() {
            chat(buf, body, app, true);
        } else {
            app.chat_page = false;
            if app.focus != Focus::Roster {
                app.focus = Focus::Roster;
            }
            roster(buf, body, app, true);
        }
    } else {
        let compact = app.compact || app.width == Width::Mid;
        let rw: u16 = if compact { 5 } else { 32 };
        let r = Rect::new(body.x, body.y, rw, body.height);
        if compact {
            compact_roster(buf, r, app);
        } else {
            roster(buf, r, app, false);
        }
        vline(buf, body.x + rw, body.y, body.height, theme().line);
        let main = Rect::new(body.x + rw + 1, body.y, body.width - rw - 1, body.height);
        chat(buf, main, app, false);
    }
    // A message with no room on the status line lies over the end of the page until it fades.
    if let Some((flash, _)) = app.hint.as_ref().filter(|(flash, _)| w(flash) > usize::from(free.width)) {
        let lines = text_lines(flash, area.width - 2, 4);
        message(buf, Rect::new(area.x, area.bottom() - u(lines.len()), area.width, u(lines.len())), &lines);
    }
    overlays(f, app);
    let buf = f.buffer_mut();
    toasts(buf, area, app);
    if let Some(pos) = take_cursor() {
        f.set_cursor_position(pos);
    }
}

thread_local! {
    static CURSOR: std::cell::Cell<Option<Position>> = const { std::cell::Cell::new(None) };
}

pub(super) fn set_cursor(p: Position) {
    CURSOR.with(|c| c.set(Some(p)));
}

fn take_cursor() -> Option<Position> {
    CURSOR.with(std::cell::Cell::take)
}

/// What to update, while that has no room on the status line (its `free` cells): over it, whole, until it's done.
fn notice(app: &App, free: Rect, width: u16) -> Vec<String> {
    let standing = standing(app).filter(|text| w(text) > usize::from(free.width));
    standing.map_or(vec![], |text| text_lines(&text, width, 4))
}

fn standing(app: &App) -> Option<String> {
    app.mismatch.as_ref().filter(|_| app.online).map(|m| super::app::mismatch_text(m, &app.host))
}

/// `lines` of the program's own words over `r`.
fn message(buf: &mut Buffer, r: Rect, lines: &[String]) {
    let t = theme();
    fill(buf, r, t.panel);
    for (y, line) in (r.top()..r.bottom()).zip(lines) {
        put(buf, r.x + 1, y, r.width - 1, line, t.amber.patch(t.panel));
    }
}

/// The last line: the mode, the host, how many bots wait, work, have news or failed, then the usage and the keys. The
/// keys and the counts stay whole, the host's name gets what they leave. A message, or what to update, takes the usage's
/// place; returns the cells there are for it.
fn status_line(buf: &mut Buffer, r: Rect, app: &mut App) -> Rect {
    let t = theme();
    fill(buf, r, t.panel);
    let insert = app.typing && app.overlays.is_empty();
    let pill = format!(" {} ", if insert { tr("INSERT") } else { tr("NAV") });
    let pill_style = if insert {
        Style::default().fg(t.on_color).bg(rgb(0xF0A030)).add_modifier(Modifier::BOLD)
    } else {
        t.btn_primary
    };
    let pill_style = if t.color { pill_style } else { t.sel };
    let mut x = put(buf, r.x, r.y, r.width, &pill, pill_style) + 1;
    let c = app.counts();
    let state = match (app.online, app.mismatch.is_some()) {
        (false, _) => Some((tr("Offline"), t.amber)),
        (true, true) => Some((tr("Needs update"), t.red)),
        _ => None,
    };
    let counts = c.iter().filter(|n| **n > 0).map(|n| 4 + w(&n.to_string())).sum::<usize>();
    let fixed = u(counts + state.as_ref().map_or(0, |(word, _)| w(word) + 2));
    // The longest of the keys' forms that leaves the counts their place.
    let room = r.right().saturating_sub(1 + x + fixed);
    let hints = if insert {
        [l10n::keys("↵ send · esc NAV"), l10n::keys("esc NAV")]
    } else {
        [nav_hint(app), l10n::keys("? keys")]
    };
    let hint = hints.into_iter().find(|hint| w(hint) <= usize::from(room)).unwrap_or_default();
    let right = rput(buf, x, r.right() - 1, r.y, &hint, t.dim.patch(t.panel)).saturating_sub(3);
    let host = if app.host.is_empty() { "codync" } else { &app.host };
    let room = right.saturating_sub(x + fixed + 2).min(24);
    if usize::from(room) >= w(host).min(8) {
        x = put(buf, x, r.y, room, host, t.bold.patch(t.panel)) + 2;
    }
    let marks = [("◆", t.amber, 1), ("⠹", t.secondary, 2), ("●", t.bold, 3), ("×", t.red, 4)];
    // How the computer stands is said whole, before a count that leaves it no room.
    let word = state.as_ref().map_or(0, |(word, _)| u(w(word)) + 2);
    for (i, (g, s, filter)) in marks.into_iter().enumerate() {
        if c[i] == 0 || x + 2 + u(w(&c[i].to_string())) + word > r.right() {
            continue;
        }
        let start = x;
        x = put(buf, x, r.y, 2, g, s.patch(t.panel)) + 1;
        x = put(buf, x, r.y, 4, &c[i].to_string(), t.secondary.patch(t.panel)) + 2;
        app.hits.clicks.push((Rect::new(start, r.y, x - start, 1), Click::Filter(filter)));
    }
    if let Some((word, style)) = state {
        x = put(buf, x, r.y, r.right().saturating_sub(x), &word, style.patch(t.panel)) + 2;
    }
    let free = Rect::new(x, r.y, right.saturating_sub(x), 1);
    match app.hint.as_ref().map(|(flash, _)| flash.clone()).or_else(|| standing(app)) {
        Some(said) if w(&said) <= usize::from(free.width) => {
            put(buf, x, r.y, free.width, &said, t.amber.patch(t.panel));
        }
        None if r.width >= 100 => usage_bars(buf, free, app),
        Some(_) | None => {}
    }
    free
}

/// The first provider that has usage numbers, at the right end of `r`: its name and up to two of its windows, narrowest
/// first, as many as have room.
fn usage_bars(buf: &mut Buffer, r: Rect, app: &App) {
    let t = theme();
    let mut providers = app.usage["providers"].as_array().into_iter().flatten();
    let Some(p) = providers.find(|p| p["windows"].as_array().is_some_and(|w| !w.is_empty())) else { return };
    let mut right = r.right();
    for win in p["windows"].as_array().into_iter().flatten().take(2).collect::<Vec<_>>().into_iter().rev() {
        let pct = win["percent"].as_f64().unwrap_or(0.0).clamp(0.0, 100.0);
        let label = short_window(win["label"].as_str().unwrap_or_default());
        let segment = format!("{label} ▰▰▰▰▰▰▰▰ {pct:.0}%");
        let Some(sx) = right.checked_sub(u(w(&segment))).filter(|sx| *sx >= r.x) else { return };
        let on = filled(pct, 8);
        let mut px = put(buf, sx, r.y, 8, &format!("{label} "), t.dim.patch(t.panel));
        let bar_style = if pct >= 80.0 { t.amber } else { t.text };
        px = put(buf, px, r.y, 8, &"▰".repeat(on), bar_style.patch(t.panel));
        px = put(buf, px, r.y, 8, &"▱".repeat(8 - on.min(8)), t.line.patch(t.panel));
        put(buf, px, r.y, 6, &format!(" {pct:.0}%"), t.secondary.patch(t.panel));
        right = sx.saturating_sub(3);
    }
    let name = p["name"].as_str().unwrap_or_default().to_lowercase();
    if right + 1 >= r.x + u(w(&name)) {
        rput(buf, r.x, right + 1, r.y, &name, t.dim.patch(t.panel));
    }
}

/// The status line's keys outside typing: `E` for the page of every bot's work, with how many tasks are worked on,
/// only while some bot has work (`App::any_work`: a live or waiting task, or an open plan).
fn nav_hint(app: &App) -> String {
    if !app.any_work() {
        return l10n::keys("? keys");
    }
    let shown = app.bots.values().filter(|b| !b.hidden);
    let working = shown.flat_map(|b| &b.work).filter(|i| i.status == WorkStatus::Working).count();
    let count = if working == 0 { String::new() } else { format!(" {working}") };
    format!("{}{count} · {}", l10n::keys("E work"), l10n::keys("? keys"))
}

/// How many of `n` bar cells a percentage fills (rounded).
fn filled(pct: f64, n: u32) -> usize {
    (0..n).filter(|&i| (f64::from(i) + 0.5) * 100.0 / f64::from(n) < pct).count()
}

fn short_window(label: &str) -> String {
    let l = label.to_lowercase();
    if l.contains('5') && l.contains('h') {
        "5h".into()
    } else if l.contains("week") || l.contains('7') {
        "wk".into()
    } else {
        truncate(label, 6)
    }
}

fn toasts(buf: &mut Buffer, area: Rect, app: &App) {
    let t = theme();
    let mut y = area.y + 1;
    for toast in &app.toasts {
        let text = format!("{}  {}", if toast.need { "◆" } else { "●" }, toast.text);
        let hint = l10n::keys(if toast.need { "! open" } else { "u open" });
        let bw = u(w(&text) + w(&hint) + 7).min(area.width.saturating_sub(2));
        let r = Rect::new(area.right().saturating_sub(bw + 1), y, bw, 3);
        let inner = frame_box(buf, r, if toast.need { t.amber } else { t.line }, t.panel, None);
        let end = rput(buf, inner.x, inner.right(), inner.y, &hint, t.dim.patch(t.panel)).saturating_sub(2);
        put(buf, inner.x, inner.y, end.saturating_sub(inner.x), &text, t.bold.patch(t.panel));
        if toast.need {
            put(buf, inner.x, inner.y, 1, "◆", t.amber.patch(t.panel));
        }
        y += 3;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::{HelpSheet, Msg, screen, test_app};
    use serde_json::json;

    #[tokio::test]
    async fn e_shows_only_while_some_bot_has_live_or_waiting_tasks() {
        let mut app = test_app();
        let area = Rect::new(0, 0, 130, 44);
        let keys =
            |app: &App| screen(area, |buf| help::help(buf, area, &HelpSheet::default(), app.any_work())).join("\n");
        let bot = |app: &mut App, statuses: &[&str]| {
            let work: Vec<_> = statuses.iter().map(|s| json!({"id": s, "title": s, "status": s})).collect();
            app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        };
        bot(&mut app, &["done", "failed"]);
        assert_eq!(nav_hint(&app), "? keys");
        assert!(!keys(&app).contains("Every bot's work"));
        assert!(keys(&app).contains("Rename / remove section"), "the section's key stays");

        bot(&mut app, &["waiting"]);
        assert_eq!(nav_hint(&app), "E work · ? keys", "nothing worked on yet: no count");
        bot(&mut app, &["working", "needsYou", "waiting"]);
        assert_eq!(nav_hint(&app), "E work 1 · ? keys", "how many tasks are worked on");
        assert!(keys(&app).contains("Every bot's work"));
    }
}
