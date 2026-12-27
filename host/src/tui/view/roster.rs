//! The bot list, full and compact.

use crate::hub::Dot;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;

use super::super::app::{
    App, Bot, Click, Focus, Mark, Reach, RosterLine, Status, WorkStatus, counts, cursor_line, roster_lines, stops,
};
use super::super::l10n::{self, keys, tr};
use super::super::md::{self, truncate, width as w};
use super::avatar::{avatar, avatar_large};
use super::buffer::{fill, hline, put, put_line, restyle, rput, u};
use super::foot::key_lines;
use super::style::{glyph, theme};
use super::time::{elapsed, when};

pub(super) fn roster(buf: &mut Buffer, r: Rect, app: &mut App, narrow: bool) {
    let t = theme();
    app.hits.roster = r;
    let focused = app.focus == Focus::Roster || narrow;
    let bots: Vec<Bot> = app.roster().into_iter().cloned().collect();
    let hidden: Vec<Bot> = app.hidden_bots().into_iter().cloned().collect();
    let x0 = r.x;
    let wd = r.width;
    if narrow {
        fill(buf, Rect::new(r.x, r.y, r.width, 1), t.panel);
    }
    let chats = if bots.len() == 1 { tr("1 chat") } else { tr("{count} chats") };
    let chats = chats.replace("{count}", &bots.len().to_string());
    let end = rput(buf, x0 + 1, r.right() - 1, r.y, &chats, t.dim).saturating_sub(1);
    let host = if app.host.is_empty() { "codync" } else { &app.host };
    put(buf, x0 + 1, r.y, end.saturating_sub(x0 + 1), host, t.bold);
    if !narrow {
        hline(buf, x0, r.y + 1, wd, t.line);
    }
    let top = r.y + if narrow { 1 } else { 2 };
    let hints = if narrow { vec![] } else { key_lines(&keys("n new bot · m group · ^k go to"), wd - 1) };
    let bottom = r.bottom().saturating_sub(u(hints.len().max(1)));
    if bots.is_empty() && hidden.is_empty() {
        let msg: Vec<(String, Style)> = if let Some(e) = &app.error {
            let mut m = vec![(tr(e).into_owned(), t.amber)];
            if app.offers_install() {
                m.push((tr("Press I to install and start it here.").into_owned(), t.bold));
            }
            m
        } else if !app.online {
            vec![(tr("Connecting…").into_owned(), t.secondary)]
        } else {
            vec![(tr("No bots yet").into_owned(), t.text), (keys("n create your first bot"), t.dim)]
        };
        let mut y = top + 1;
        for (m, s) in msg {
            for l in md::wrap(&[Span::styled(m, s)], usize::from(wd.saturating_sub(2)), &[], &[]) {
                put_line(buf, x0 + 1, y, wd - 2, &l);
                y += 1;
            }
            y += 1;
        }
    }
    // Lines: a label takes one row, a bot two and a gap.
    let (lines, cursor) = lines_of(app, &bots, &hidden);
    let mut rows: Vec<u16> = vec![];
    let mut y = 0u16;
    for line in &lines {
        rows.push(y);
        y += extent(line).0;
    }
    let view_h = bottom.saturating_sub(top);
    let offset = cursor.map_or(0, |i| rows[i] + extent(&lines[i]).0).saturating_sub(view_h);
    let bar = if focused { t.bold } else { t.secondary };
    for (i, (line, &ry)) in lines.iter().zip(&rows).enumerate() {
        let Some(yy) = (top + ry).checked_sub(offset) else { continue };
        if ry < offset || yy + extent(line).1 > bottom {
            continue;
        }
        if let Some(click) = line.click() {
            app.hits.clicks.push((Rect::new(x0, yy, wd, extent(line).1), click));
        }
        let cursor_bar = (cursor == Some(i)).then_some(bar);
        match line {
            RosterLine::Label(l) => {
                put(buf, x0 + 1, yy, wd, &tr(l).to_uppercase(), t.dim.add_modifier(Modifier::BOLD));
            }
            RosterLine::Section { name, bots: count, dot, folded, .. } => {
                let dot = dot.filter(|_| *folded);
                section_row(buf, Rect::new(x0, yy, wd, 1), cursor_bar, name, *count, dot, *folded);
            }
            RosterLine::Hidden { bots: count, open, .. } => {
                section_row(buf, Rect::new(x0, yy, wd, 1), cursor_bar, &tr("Hidden"), *count, None, !open);
            }
            RosterLine::Bot(b) => bot_row(buf, Rect::new(x0, yy, wd, 2), app, b, cursor_bar),
        }
    }
    for (y, line) in (bottom..).zip(&hints) {
        put(buf, x0 + 1, y, wd - 1, line, t.dim);
    }
}

/// The roster's lines for `bots` and `hidden` (copies of `app`'s, so drawing can record hits on `app`) and the
/// cursor's line: the selection found among them, never the plain box.
fn lines_of<'a>(app: &App, bots: &'a [Bot], hidden: &'a [Bot]) -> (Vec<RosterLine<'a>>, Option<usize>) {
    let lines = roster_lines(
        &bots.iter().collect::<Vec<_>>(),
        &hidden.iter().collect::<Vec<_>>(),
        &app.folded,
        app.hidden_open,
    );
    let selected = app.selected.as_ref().and_then(|s| bots.iter().chain(hidden).find(|b| &b.id == s));
    let cursor = cursor_line(&lines, selected);
    (lines, cursor)
}

/// (rows a line takes in the list, rows it draws): a bot has a gap row below it.
fn extent(line: &RosterLine<'_>) -> (u16, u16) {
    if matches!(line, RosterLine::Bot(_)) { (3, 2) } else { (1, 1) }
}

/// A section's label row, `▾ name (bots)`: the name is cut so `(bots)` and a gap before the unread
/// badge (shown while folded) always fit.
fn section_row(
    buf: &mut Buffer,
    row: Rect,
    bar: Option<Style>,
    name: &str,
    bots: usize,
    dot: Option<Dot>,
    folded: bool,
) {
    let t = theme();
    if let Some(bar) = bar {
        mark_cursor(buf, row, bar);
    }
    let badge = if dot.is_some() { DOT.to_owned() } else { String::new() };
    let room = usize::from(row.width.saturating_sub(2)).saturating_sub(w(&badge) + usize::from(!badge.is_empty()));
    let tail = format!(" ({bots})");
    let name = truncate(name, room.saturating_sub(2 + w(&tail)));
    let label = format!("{} {name}{tail}", if folded { "▸" } else { "▾" });
    put(buf, row.x + 1, row.y, u(room), &label, t.dim.add_modifier(Modifier::BOLD));
    if let Some(dot) = dot {
        rput(buf, row.x + 1, row.right() - 1, row.y, &badge, dot_style(dot));
    }
}

/// The notification dot ([notification dots](../../../../docs/design/notification-dots.md)): one glyph, no count.
pub(in crate::tui) const DOT: &str = "●";

/// A dot's colour: amber needs you, red failed, white (the bold ink) unread.
pub(in crate::tui) fn dot_style(dot: Dot) -> Style {
    let t = theme();
    match dot {
        Dot::NeedsYou => t.amber,
        Dot::Failed => t.dot_failed,
        Dot::Unread => t.bold,
    }
}

/// A bot's two rows: its two-row avatar (the lead's star in its corner), name, status glyph and time, then its
/// preview and unread badge.
fn bot_row(buf: &mut Buffer, row: Rect, app: &mut App, b: &Bot, bar: Option<Style>) {
    let t = theme();
    let (x0, y) = (row.x, row.y);
    if let Some(bar) = bar {
        mark_cursor(buf, row, bar);
    }
    let [top, bottom] = avatar_large(app, b);
    put_line(buf, x0 + 2, y, 4, &top);
    put_line(buf, x0 + 2, y + 1, 4, &bottom);
    let mark = b.roster_mark();
    let time = if b.status == Status::Working { elapsed(b.started_at) } else { when(b.last_at) };
    let name_x = x0 + 7;
    let tx = rput(buf, name_x, row.right() - 1, y, &time, if b.unread > 0 { t.bold } else { t.dim });
    let gx = tx.saturating_sub(2);
    // Unread says so with the row's dot; its status glyph would say it twice.
    if mark != Mark::Unread {
        let (g, gs) = glyph(app, mark);
        put(buf, gx, y, 1, g, gs);
    }
    // The lead's star is the avatar's bottom-right corner.
    if b.lead {
        app.hits.clicks.push((Rect::new(x0 + 5, y + 1, 1, 1), Click::LeadAgent));
    }
    let named = put(buf, name_x, y, gx.saturating_sub(name_x + 1), &b.name, t.bold);
    if let Some(place) = App::place(b) {
        put(buf, named + 1, y, gx.saturating_sub(named + 2), &place, t.secondary);
    }
    let (pv, ps) = preview(b);
    let badge = if b.dot.is_some() { DOT } else { "" };
    let room = usize::from(row.width.saturating_sub(9)).saturating_sub(w(badge) + usize::from(!badge.is_empty()));
    put(buf, x0 + 7, y + 1, u(room), &truncate(&pv, room), ps);
    if let Some(dot) = b.dot {
        rput(buf, name_x, row.right() - 1, y + 1, badge, dot_style(dot));
    }
    // A hidden bot's row (the Hidden section's) is dimmed.
    if b.hidden {
        restyle(buf, row, Style::default().add_modifier(Modifier::DIM));
    }
}

/// A one-line preview without Markdown punctuation: its first line (also how a reply's quote shows).
pub(super) fn plain(s: &str) -> String {
    let line = s.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    line.trim_start_matches(['#', '>', '-', '*', ' ']).replace("**", "").replace('`', "")
}

pub(super) fn preview(b: &Bot) -> (String, Style) {
    let (text, style) = preview_raw(b);
    (plain(&text), style)
}

fn preview_raw(b: &Bot) -> (String, Style) {
    let t = theme();
    if let Some(owner) = b.owned_by.as_ref().filter(|owner| owner.reach == Reach::Away) {
        return (l10n::fill(&tr("{computer} is away"), &[("computer", &owner.computer)]), t.secondary);
    }
    // The most pressing first: it needs the user (its chat, then a task of its box), what its chat does, how many
    // tasks work and wait; else the row reads as usual.
    let background = counts(&b.work);
    match b.mark() {
        Mark::Need => (
            if b.activity.is_empty() { tr("Needs approval").into_owned() } else { tr(&b.activity).into_owned() },
            t.amber,
        ),
        _ if b.work.iter().any(|i| i.status == WorkStatus::NeedsYou) => (tr("Needs you").into_owned(), t.amber),
        Mark::Work => (
            if b.activity.is_empty() { tr("Working…").into_owned() } else { tr(&b.activity).into_owned() },
            t.secondary,
        ),
        _ if !background.is_empty() => (background, t.secondary),
        Mark::Error => {
            (if b.last_message.is_empty() { tr("Something went wrong").into_owned() } else { b.last_line() }, t.red)
        }
        Mark::Unread => (b.last_line(), t.text),
        Mark::Idle if b.last_message.is_empty() => (tr("No messages yet.").into_owned(), t.dim),
        Mark::Idle => (b.last_line(), t.secondary),
    }
}

pub(super) fn compact_roster(buf: &mut Buffer, r: Rect, app: &mut App) {
    let t = theme();
    app.hits.roster = r;
    let bots: Vec<Bot> = app.roster().into_iter().cloned().collect();
    let hidden: Vec<Bot> = app.hidden_bots().into_iter().cloned().collect();
    let (lines, cursor) = lines_of(app, &bots, &hidden);
    let cells = stops(&lines);
    let at = cells.iter().position(|&(i, _)| Some(i) == cursor).unwrap_or(0);
    let per = 2u16;
    let view = r.height.saturating_sub(1) / per;
    let offset = (u(at) + 1).saturating_sub(view);
    for (n, &(i, _)) in cells.iter().enumerate().skip(usize::from(offset)) {
        let y = r.y + 1 + (u(n) - offset) * per;
        if y >= r.bottom() {
            break;
        }
        let row = Rect::new(r.x, y, r.width, 1);
        // A folded section's cell unfolds it, like its label in the full roster.
        if let Some(click) = lines[i].click() {
            app.hits.clicks.push((row, click));
        }
        if cursor == Some(i) {
            mark_cursor(buf, row, if app.focus == Focus::Roster { t.bold } else { t.secondary });
        }
        match &lines[i] {
            RosterLine::Section { bots: count, dot, .. } => {
                compact_section(buf, row, *count, dot.map(|d| (DOT, dot_style(d))));
            }
            RosterLine::Hidden { bots: count, .. } => compact_section(buf, row, *count, None),
            RosterLine::Bot(b) => {
                put_line(buf, r.x + 1, y, 2, &avatar(app, b));
                let (g, gs) = glyph(app, b.roster_mark());
                put(buf, r.x + 3, y, 1, g, gs);
                if b.lead && y + 1 < r.bottom() {
                    put(buf, r.x + 2, y + 1, 1, "★", t.amber);
                    app.hits.clicks.push((Rect::new(r.x + 2, y + 1, 1, 1), Click::LeadAgent));
                }
            }
            RosterLine::Label(_) => {}
        }
    }
}

/// A folded section in the compact strip: `▸`, its bot count and the highest dot among its bots.
fn compact_section(buf: &mut Buffer, row: Rect, bots: usize, unread: Option<(&str, Style)>) {
    let t = theme();
    let x = put(buf, row.x + 1, row.y, 1, "▸", t.dim);
    let x = put(buf, x, row.y, 2, &bots.to_string(), t.dim.add_modifier(Modifier::BOLD));
    if let Some((g, style)) = unread {
        put(buf, x, row.y, 1, g, style);
    }
}

/// The cursor's rows: a selection tint and a bar in the first cell of each.
fn mark_cursor(buf: &mut Buffer, row: Rect, bar: Style) {
    restyle(buf, row, theme().sel);
    for y in row.top()..row.bottom() {
        put(buf, row.x, y, 1, "▌", bar);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_section_name_gives_way_to_the_count_and_leaves_a_gap_before_the_dot() {
        let row = Rect::new(0, 0, 24, 1);
        let mut buf = Buffer::empty(row);
        section_row(&mut buf, row, None, &"n".repeat(40), 12, Some(Dot::NeedsYou), true);
        let text = (0..row.width).map(|x| buf[(x, 0)].symbol()).collect::<String>();
        assert_eq!(text, " ▸ nnnnnnnnnnnn… (12) ● ");
        // A card waits on the user (#366): the needs-you colour, never a count.
        assert_eq!(buf[(row.width - 2, 0)].fg, dot_style(Dot::NeedsYou).fg.expect("amber"));
        assert_ne!(dot_style(Dot::NeedsYou), dot_style(Dot::Unread));
        assert_ne!(dot_style(Dot::Failed), theme().red, "the soft red, not the error red");
    }

    #[test]
    fn a_row_is_marked_by_how_the_bot_stands_outside_its_chat() {
        let bot = |more: serde_json::Value| {
            let mut bot = serde_json::json!({"id": "a", "status": "idle", "unread": 2});
            bot.as_object_mut().expect("an object").extend(more.as_object().cloned().unwrap_or_default());
            Bot::parse(&bot).expect("a bot with an id parses")
        };
        let background = bot(serde_json::json!({"outside": {"status": "working", "startedAt": 5}}));
        assert_eq!((background.roster_mark(), background.mark()), (Mark::Work, Mark::Unread), "only its box works");
        let asked = bot(serde_json::json!({"status": "working", "outside": {"status": "needsYou"}}));
        assert_eq!((asked.roster_mark(), asked.mark()), (Mark::Need, Mark::Work), "a task waits on a card");
        assert_eq!(bot(serde_json::json!({"outside": {"status": "idle"}})).roster_mark(), Mark::Unread);
        let older = bot(serde_json::json!({"status": "needsInput"}));
        assert_eq!(older.roster_mark(), Mark::Need, "a host before `outside`: the chat's own status");
        assert_eq!(bot(serde_json::json!({"outside": {"status": "napping"}})).roster_mark(), Mark::Unread, "unknown");
    }

    #[test]
    fn a_row_previews_the_most_pressing_thing_first() {
        let line = |status: &str, items: &[&str]| {
            let work: Vec<_> =
                items.iter().map(|s| serde_json::json!({"id": s, "title": "Fix login", "status": s})).collect();
            let bot = serde_json::json!({"id": "a", "status": status, "lastMessage": "On it.", "work": work});
            preview(&Bot::parse(&bot).expect("a bot with an id parses")).0
        };
        assert_eq!(line("idle", &["working", "working", "waiting", "waiting", "waiting"]), "2 working · 3 waiting");
        assert_eq!(line("idle", &["working", "done"]), "1 working", "either part alone when the other is zero");
        assert_eq!(line("idle", &["waiting", "waiting", "failed"]), "2 waiting");
        assert_eq!(line("needsYou", &["needsYou", "working"]), "Needs approval", "the chat's own card first");
        assert_eq!(line("needsInput", &["working"]), "Needs approval", "a host before 2.57.0");
        assert_eq!(line("idle", &["working", "needsYou", "waiting"]), "Needs you", "then a task that needs you");
        assert_eq!(line("working", &["working", "needsYou"]), "Needs you");
        assert_eq!(line("working", &["working", "waiting"]), "Working…", "then the chat's own activity");
        assert_eq!(line("idle", &["done", "stopped", "later"]), "On it.", "nothing live or waiting: the last message");
        assert_eq!(line("idle", &[]), "On it.", "a host from before the box");
    }

    #[test]
    fn a_folded_section_is_one_cell_row_in_the_compact_strip() {
        let row = Rect::new(0, 0, 5, 1);
        for (bots, unread, text) in [(3, None, " ▸3  "), (12, Some(("●", Style::new())), " ▸12●")] {
            let mut buf = Buffer::empty(row);
            compact_section(&mut buf, row, bots, unread);
            let cells = (0..row.width).map(|x| buf[(x, 0)].symbol()).collect::<String>();
            assert_eq!(cells, text);
        }
    }
}
