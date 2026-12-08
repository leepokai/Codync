//! A bot's event box: the line over the composer, a task's row on the Details page and the question which task
//! gives way. A task's thread is in `thread`.

use crate::hub::Dot;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Span;

use super::super::app::{App, Background, Bot, GroupChat, Origin, Source, WorkStatus, WorkTask, word};
use super::super::l10n::{fill, tr};
use super::super::manage::{CutIn, DetailRow, giving_way};
use super::super::md::{self, truncate, width as w};
use super::buffer::{centered, frame_box, put, put_line, restyle, rput, u};
use super::roster::{DOT, dot_style};
use super::style::{spin, theme};
use super::time::{elapsed, span};
use crate::chat::work::pull::{Pull, State};

/// Draws what `bot` does in the background on the line over `bottom` (the composer); where that line starts, or
/// `bottom` when it does nothing there.
pub(super) fn work_band(buf: &mut Buffer, r: Rect, bot: &Bot, bottom: u16, typing: bool) -> u16 {
    let Some(background) = Background::of(&bot.work).filter(|_| !bot.group) else { return bottom };
    let t = theme();
    let y = bottom.saturating_sub(1);
    let hint_x = rput(buf, r.right() - 1, y, &band_keys(typing, background.stops.is_some()), t.dim);
    let (glyph, style) = mark(background.needs_you);
    put(buf, r.x + 1, y, 1, glyph, style);
    let room = hint_x.saturating_sub(r.x + 5);
    put(
        buf,
        r.x + 3,
        y,
        room,
        &band_text(&background.what, &elapsed(background.since), usize::from(room)),
        t.secondary,
    );
    y
}

/// A clock while it works, the amber diamond while it waits on the user.
pub(super) fn mark(needs_you: bool) -> (&'static str, Style) {
    let t = theme();
    if needs_you { ("◆", t.amber) } else { ("◷", t.secondary) }
}

/// The band's keys; typing, they wait for esc. `X` stops the one task a thread has.
fn band_keys(typing: bool, stops: bool) -> String {
    let keys = [Some(tr("B opens")), stops.then(|| tr("X stops"))];
    let esc = typing.then_some("esc".into());
    esc.into_iter().chain(keys.into_iter().flatten()).collect::<Vec<_>>().join(" · ")
}

/// `Work · <what> · <time>` in `room` cells: the middle part gives way.
fn band_text(what: &str, time: &str, room: usize) -> String {
    let head = format!("{} · ", tr("Work"));
    let tail = if time.is_empty() { String::new() } else { format!(" · {time}") };
    format!("{head}{}{tail}", truncate(what, room.saturating_sub(w(&head) + w(&tail))))
}

/// How long a task has run, or ran; empty for one that never began.
fn time(task: &WorkTask) -> String {
    match (task.started_at, task.ended_at) {
        (Some(start), Some(end)) => span(start, end),
        (start, _) if task.status.live() => elapsed(start),
        _ => String::new(),
    }
}

/// A task's status in a word and its time.
pub(super) fn standing(task: &WorkTask) -> String {
    let (status, time) = (tr(word(task.status)), time(task));
    if time.is_empty() { status.into_owned() } else { format!("{status} · {time}") }
}

/// A pull request's number in its state's color, as GitHub colors it (a draft dim).
pub(super) fn pull_style(pr: &Pull) -> Style {
    let t = theme();
    match pr.state {
        State::Open => t.green,
        State::Draft => t.dim,
        State::Merged => t.purple,
        State::Closed => t.red,
    }
}

/// What the card of `task` waiting in `bot`'s chat (`App::card_of`) asks: an approval's title, a choice's question, the
/// agent a sign-in waits on.
fn asks(app: &App, bot: &str, task: &WorkTask) -> Option<String> {
    let card = app.card_of(bot, task)?;
    if let Some(agent) = card.data["connectionRequest"]["title"].as_str() {
        return Some(fill(&tr("Needs {agent} sign-in"), &[("agent", agent)]));
    }
    if let Some(tool) = card.data["tool"]["title"].as_str() {
        return Some(tr(tool).into_owned());
    }
    card.data["title"].as_str().or_else(|| card.data["question"].as_str()).map(str::to_owned)
}

/// Where a task came from, before its title: the routine mark for a routine's run, the asking bot's name for a
/// request from a bot on this computer; nothing for the bot's own work.
fn source_mark(app: &App, task: &WorkTask) -> Option<String> {
    match task.source.as_ref()? {
        Source::Routine => Some("↻".into()),
        Source::Request(from) => app.bots.get(from.as_deref()?).map(|b| format!("{} ›", truncate(&b.name, 12))),
    }
}

/// A task's mark, and what its row says after the title: a thread that needs the user says what its card asks.
fn mark_and_line(app: &App, bot: &str, row: &DetailRow<'_>, task: &WorkTask) -> (String, Style, String, Style) {
    let t = theme();
    match (row, task.status) {
        (DetailRow::Waiting(place, _), _) => (place.to_string(), t.secondary, task.line(), t.secondary),
        (_, WorkStatus::NeedsYou) => {
            let ask = asks(app, bot, task).filter(|ask| !ask.is_empty());
            ("◆".into(), t.amber, ask.unwrap_or_else(|| task.line()), t.amber)
        }
        // The mark doubles as the dot of a thread the user started: solid while unseen, then quiet. A thread a bot
        // started has no seen state ([notification dots](../../../../docs/design/notification-dots.md)).
        (_, WorkStatus::Failed | WorkStatus::Stopped) => {
            let seen = task.origin == Origin::User && task.dot.is_none();
            let mark = if seen { t.dot_failed.add_modifier(ratatui::style::Modifier::DIM) } else { t.dot_failed };
            ("!".into(), mark, task.line(), t.red)
        }
        (_, WorkStatus::Done) if task.dot == Some(Dot::Unread) => {
            (DOT.into(), dot_style(Dot::Unread), task.line(), t.secondary)
        }
        (_, WorkStatus::Done) => ("○".into(), t.dim, task.line(), t.secondary),
        _ => (spin(app).into(), t.secondary, task.line(), t.secondary),
    }
}

/// A group chat's row on the Details page, on `base`: its mark, the group's name, what it does, its time.
pub(in crate::tui) fn reply_row(
    buf: &mut Buffer,
    inner: Rect,
    y: u16,
    (selected, base): (bool, Style),
    app: &App,
    reply: &GroupChat,
) {
    let t = theme();
    let needs_you = reply.status == WorkStatus::NeedsYou;
    let (glyph, glyph_style) = if needs_you { ("◆", t.amber) } else { (spin(app), t.secondary) };
    let x = put(buf, inner.x, y, 3, glyph, glyph_style.patch(base)) + 1;
    let edge = outside_mark(buf, inner, y, base);
    let end = rput(buf, edge, y, &elapsed(reply.started_at), t.dim.patch(base)).saturating_sub(1);
    // One not in this terminal's roster (yet) reads as a group chat, as on the apps.
    let name = app.bots.get(&reply.group).map_or_else(|| tr("Group chat").into_owned(), |g| g.name.clone());
    let title = if selected { t.bold } else { t.text };
    let x =
        put(buf, x, y, end.saturating_sub(x), &truncate(&name, usize::from(end.saturating_sub(x))), title.patch(base));
    let line = reply.line();
    let room = usize::from(end.saturating_sub(x + 3));
    if room > 3 {
        let style = if needs_you { t.amber } else { t.secondary };
        put(buf, x, y, 3, " · ", t.dim.patch(base));
        put(buf, x + 3, y, u(room), &truncate(line.lines().next().unwrap_or_default(), room), style.patch(base));
    }
}

/// At the end of a row outside the thread limit: a faint ⓘ (picking the row says what it means). Returns where the
/// rest of the row's right side ends.
fn outside_mark(buf: &mut Buffer, inner: Rect, y: u16, base: Style) -> u16 {
    rput(buf, inner.right(), y, "ⓘ", theme().dim.patch(base)).saturating_sub(1)
}

/// A task's row on the Details page, on `base` (its background): its mark or place in line, its title, what it
/// does or why it waits, its pull request's number and its time.
pub(in crate::tui) fn work_row(
    buf: &mut Buffer,
    inner: Rect,
    y: u16,
    (selected, base): (bool, Style),
    app: &App,
    bot: &str,
    row: &DetailRow<'_>,
) {
    let (DetailRow::Plan(task) | DetailRow::Thread(task) | DetailRow::Waiting(_, task) | DetailRow::Recent(task)) = row
    else {
        return;
    };
    let t = theme();
    let (glyph, glyph_style, line, line_style) = mark_and_line(app, bot, row, task);
    // A place in line past the ninth is two cells wide.
    let mut x = put(buf, inner.x, y, 3, &glyph, glyph_style.patch(base)) + 1;
    if let Some(source) = source_mark(app, task) {
        x = put(buf, x, y, 14, &source, t.dim.patch(base)) + 1;
    }
    let edge = if row.outside() { outside_mark(buf, inner, y, base) } else { inner.right() };
    let mut right = rput(buf, edge, y, &time(task), t.dim.patch(base));
    // Its pull request's number in its state's color, before the time.
    if let Some(pr) = &task.pr {
        let gap = u16::from(right < edge);
        right = rput(buf, right - gap, y, &format!("#{}", pr.number), pull_style(pr).patch(base));
    }
    // A plan's latest saved version, before the time.
    if let Some(doc) = &task.plan_doc {
        let gap = u16::from(right < edge);
        right = rput(buf, right - gap, y, &format!("v{}", doc.version), t.secondary.patch(base));
    }
    let end = right.saturating_sub(1);
    let title = if selected { t.bold } else { t.text };
    let mut x = put(
        buf,
        x,
        y,
        end.saturating_sub(x),
        &truncate(&task.title, usize::from(end.saturating_sub(x))),
        title.patch(base),
    );
    // Its thread runs on a fallback: `b` on the thread page switches back.
    if task.fallback.is_some() && end > x + 2 {
        x = put(buf, x, y, 2, " ↪", t.dim.patch(base));
    }
    let room = usize::from(end.saturating_sub(x + 3));
    if room > 3 {
        put(buf, x, y, 3, " · ", t.dim.patch(base));
        put(buf, x + 3, y, u(room), &truncate(line.lines().next().unwrap_or_default(), room), line_style.patch(base));
    }
}

/// The question a first-in-line task asks when every place is taken: one row per thread that may give way (the
/// bot's own work), the picked one does.
pub(super) fn cut_in(buf: &mut Buffer, area: Rect, app: &App, c: &CutIn) {
    let t = theme();
    let work = app.box_of(&c.bot).work;
    let threads = giving_way(work);
    let r = centered(area, 76, u(threads.len()) + 8);
    let cutting = work.iter().find(|i| i.id == c.task).map_or("", |i| i.title.as_str());
    let title = fill(&tr("Let \"{title}\" cut in"), &[("title", &truncate(cutting, 40))]);
    let inner = frame_box(buf, r, t.text, t.panel, Some((&title, t.text)));
    if inner.height < 5 {
        return;
    }
    let why =
        tr("Every thread is busy. Pick the task that gives way: its thread closes and the task starts again later.");
    let why =
        md::wrap(&[Span::styled(why.into_owned(), t.secondary.patch(t.panel))], usize::from(inner.width), &[], &[]);
    let mut y = inner.y;
    for l in why.iter().take(2) {
        put_line(buf, inner.x, y, inner.width, l);
        y += 1;
    }
    y += 1;
    let cursor = c.cursor.min(threads.len().saturating_sub(1));
    for (i, task) in threads.into_iter().enumerate().take(usize::from(inner.bottom().saturating_sub(y + 2))) {
        let selected = i == cursor;
        if selected {
            restyle(buf, Rect::new(inner.x - 1, y, inner.width + 2, 1), t.sel);
        }
        let base = if selected { t.sel } else { t.panel };
        work_row(buf, inner, y, (selected, base), app, &c.bot, &DetailRow::Thread(task));
        y += 1;
    }
    let keys = format!(" ↵ {} · esc {}", tr("Cut in"), tr("Cancel"));
    put(buf, inner.x, inner.bottom() - 1, inner.width, &keys, t.dim.patch(t.panel));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::{Msg, screen, test_app};
    use serde_json::json;

    /// Bot `a` with this `work`.
    fn bot(app: &mut App, work: &serde_json::Value) {
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
    }

    #[test]
    fn the_band_says_what_runs_and_cuts_the_middle_to_fit() {
        assert_eq!(band_text("Reading files", "1m05s", 60), "Work · Reading files · 1m05s");
        assert_eq!(band_text("Needs you · 2 working", "", 60), "Work · Needs you · 2 working");
        assert_eq!(band_text("Reading the whole repository", "12s", 36), "Work · Reading the whole repo… · 12s");
        assert_eq!(band_keys(false, true), "B opens · X stops");
        assert_eq!(band_keys(false, false), "B opens", "several tasks, or none a thread has: the page stops them");
        assert_eq!(band_keys(true, true), "esc · B opens · X stops", "typing: the keys wait for esc");
    }

    #[tokio::test]
    async fn the_band_sits_over_the_composer_under_the_queued_messages() {
        let mut app = test_app();
        bot(
            &mut app,
            &json!([{"id": "i", "title": "Fix login", "status": "needsYou", "activity": "Editing"},
            {"id": "j", "title": "Docs", "status": "waiting"}]),
        );
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": {"id": "q", "botId": "a", "seq": 1, "kind": "user",
            "turn": 1, "data": {"text": "and the tests", "status": "queued"}}})));
        app.host_version = "2.39.0".into();
        let bot = app.bots["a"].clone();
        let area = Rect::new(0, 0, 70, 4);
        let mut top = 0;
        let rows = screen(area, |buf| {
            let band = work_band(buf, area, &bot, 4, false);
            top = super::super::queue::queue_band(buf, area, &app, &bot, band, false);
        });
        assert_eq!(top, 2, "one row each");
        assert!(rows[2].starts_with(" › and the tests"), "{rows:?}");
        assert!(rows[3].starts_with(" ◆ Work · Needs you · 1 waiting"), "{rows:?}");
        assert!(rows[3].ends_with("B opens · X stops "), "{rows:?}");

        // Nothing live or waiting, and never in a group: no row.
        let idle =
            Bot::parse(&json!({"id": "b", "name": "B", "work": [{"id": "i", "status": "done"}]})).expect("a bot");
        let mut group = bot.clone();
        group.group = true;
        screen(area, |buf| {
            assert_eq!(work_band(buf, area, &idle, 4, false), 4);
            assert_eq!(work_band(buf, area, &group, 4, false), 4);
        });
    }

    #[tokio::test]
    async fn a_row_shows_its_mark_title_line_and_time() {
        let mut app = test_app();
        bot(
            &mut app,
            &json!([
                {"id": "n", "title": "Fix login", "status": "needsYou", "thread": "thread-n"},
                {"id": "w", "title": "Write docs", "status": "working", "activity": "Reading files",
                    "fallback": {"step": 1, "agent": "codex", "head": {"agent": "claude"}}},
                {"id": "q", "title": "Refactor", "status": "waiting", "wait": {"kind": "behind", "ahead": 1}},
                {"id": "d", "title": "Old", "status": "done", "startedAt": 1000, "endedAt": 66_000, "result": "All good."},
                {"id": "f", "title": "Broken", "status": "failed", "result": "it could not start: no agent\nmore"},
                {"id": "p", "title": "Ship it", "status": "done", "startedAt": 1000, "endedAt": 66_000,
                    "pr": {"number": 42, "url": "https://github.com/o/r/pull/42", "state": "merged"}},
            ]),
        );
        // A sign-in card that holds the task's message, older than the approval its running turn now waits on.
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": {"id": "sign-in", "botId": "a", "seq": 1,
            "kind": "notice", "turn": 1, "data": {"text": "Needs you to sign in.", "task": "n",
            "connectionRequest": {"kind": "agent", "status": "pending", "title": "Kimi Code", "botId": "a",
            "entryIds": ["m1"]}}}})));
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": {"id": "card", "botId": "a", "seq": 2,
            "kind": "permission", "turn": 1, "data": {"status": "pending", "title": "Run tests", "options": [],
            "thread": {"id": "thread-n", "title": "Fix login"}, "task": "n"}}})));
        let work = app.bots["a"].work.clone();
        let area = Rect::new(0, 0, 60, 6);
        let rows = [
            DetailRow::Thread(&work[0]),
            DetailRow::Thread(&work[1]),
            DetailRow::Waiting(2, &work[2]),
            DetailRow::Recent(&work[3]),
            DetailRow::Recent(&work[4]),
            DetailRow::Recent(&work[5]),
        ];
        let mut number = None;
        let lines = screen(area, |buf| {
            for (y, row) in rows.iter().enumerate() {
                work_row(buf, area, u(y), (false, Style::new()), &app, "a", row);
            }
            number = (0..area.width).find(|&x| buf[(x, 5)].symbol() == "#").map(|x| buf[(x, 5)].fg);
        });
        let lines: Vec<&str> = lines.iter().map(|l| l.trim_end()).collect();
        assert_eq!(lines[0], "◆ Fix login · Run tests", "what its card asks");
        assert_eq!(lines[1], "⠋ Write docs ↪ · Reading files", "a thread on a fallback");
        assert_eq!(lines[2], "2 Refactor · 1 ahead");
        assert!(lines[3].starts_with("○ Old · Done") && lines[3].ends_with("1m05s"), "{lines:?}");
        assert_eq!(lines[4], "! Broken · it could not start: no agent", "why, on one line");
        assert!(lines[5].starts_with("○ Ship it · Done") && lines[5].ends_with(" #42 1m05s"), "{lines:?}");
        assert_eq!(number, theme().purple.fg, "its pull request's number in its state's color");
    }

    #[tokio::test]
    async fn a_threads_mark_doubles_as_its_dot_when_the_user_started_it() {
        let mut app = test_app();
        bot(
            &mut app,
            &json!([
                {"id": "f", "title": "T", "status": "failed", "origin": "user", "dot": "failed"},
                {"id": "s", "title": "T", "status": "stopped", "origin": "user"},
                {"id": "d", "title": "T", "status": "done", "origin": "user", "dot": "unread"},
                {"id": "b", "title": "T", "status": "failed", "origin": "bot"},
            ]),
        );
        let work = app.bots["a"].work.clone();
        let mark = |i: usize| {
            let (glyph, style, _, _) = mark_and_line(&app, "a", &DetailRow::Recent(&work[i]), &work[i]);
            (glyph, style)
        };
        let t = theme();
        assert_eq!(mark(0), ("!".into(), t.dot_failed), "unseen: solid coral");
        assert_eq!(mark(1), ("!".into(), t.dot_failed.add_modifier(ratatui::style::Modifier::DIM)), "seen: dimmed");
        assert_eq!(mark(2), (DOT.into(), dot_style(Dot::Unread)), "finished, unseen: the white dot");
        assert_eq!(mark(3), ("!".into(), t.dot_failed), "a bot's thread has no seen state: never dimmed");
    }

    #[tokio::test]
    async fn a_row_says_where_its_task_came_from_and_what_a_choice_card_asks() {
        let mut app = test_app();
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "mika", "name": "Mika"}})));
        bot(
            &mut app,
            &json!([
                {"id": "r", "title": "Morning summary", "status": "working", "source": {"kind": "routine", "id": "r1"}},
                {"id": "m", "title": "Review the PR", "status": "needsYou", "source": {"kind": "request", "id": "mika"}},
                {"id": "e", "title": "Elsewhere", "status": "waiting", "source": {"kind": "request"}},
                {"id": "g", "title": "Gone", "status": "waiting", "source": {"kind": "request", "id": "deleted"}},
                {"id": "o", "title": "Own", "status": "working", "source": {"kind": "later"}},
                {"id": "s", "title": "Login", "status": "needsYou"},
            ]),
        );
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": {"id": "sign-in", "botId": "a", "seq": 2,
            "kind": "notice", "turn": 1, "data": {"text": "Needs you to sign in.", "task": "s",
            "connectionRequest": {"kind": "agent", "status": "pending", "title": "Kimi Code", "botId": "a",
            "entryIds": ["m1"]}}}})));
        // Its fallback was signed out too: a newer card, but Kimi Code's holds the task's message.
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": {"id": "sign-in-2", "botId": "a", "seq": 3,
            "kind": "notice", "turn": 1, "data": {"text": "Needs you to sign in.", "task": "s",
            "connectionRequest": {"kind": "agent", "status": "pending", "title": "Codex", "botId": "a",
            "entryIds": []}}}})));
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": {"id": "card", "botId": "a", "seq": 1,
            "kind": "notice", "turn": 1, "data": {"decision": true, "status": "pending", "question": "Squash or merge?",
            "choices": ["Squash", "Merge"], "thread": {"id": "thread-m", "title": "Review the PR"}, "task": "m"}}})));
        let work = app.bots["a"].work.clone();
        let rows = [
            DetailRow::Thread(&work[0]),
            DetailRow::Thread(&work[1]),
            DetailRow::Waiting(1, &work[2]),
            DetailRow::Waiting(2, &work[3]),
            DetailRow::Thread(&work[4]),
            DetailRow::Thread(&work[5]),
        ];
        let area = Rect::new(0, 0, 60, 6);
        let lines = screen(area, |buf| {
            for (y, row) in rows.iter().enumerate() {
                work_row(buf, area, u(y), (false, Style::new()), &app, "a", row);
            }
        });
        let lines: Vec<&str> = lines.iter().map(|l| l.trim_end()).collect();
        assert_eq!(lines[0], "⠋ ↻ Morning summary · Working", "a routine's run");
        assert_eq!(lines[1], "◆ Mika › Review the PR · Squash or merge?", "the asking bot, and the choice's question");
        assert_eq!(lines[2], "1 Elsewhere · Waiting", "a bot on another computer: nothing");
        assert_eq!(lines[3], "2 Gone · Waiting", "a bot no longer here: nothing");
        assert_eq!(lines[4], "⠋ Own · Working", "a source this terminal doesn't know reads as the bot's own");
        assert_eq!(lines[5], "◆ Login · Needs Kimi Code sign-in", "the agent its sign-in card in the chat waits on");
    }

    #[tokio::test]
    async fn cutting_in_asks_which_thread_gives_way() {
        let mut app = test_app();
        bot(
            &mut app,
            &json!([
                {"id": "w", "title": "Write docs", "status": "working", "activity": "Reading files"},
                {"id": "n", "title": "Fix login", "status": "needsYou"},
                {"id": "q", "title": "Refactor", "status": "waiting"},
            ]),
        );
        let area = Rect::new(0, 0, 90, 20);
        let ask = CutIn { bot: "a".into(), task: "q".into(), cursor: 0 };
        let lines = screen(area, |buf| cut_in(buf, area, &app, &ask));
        let at = |text: &str| lines.iter().position(|line| line.contains(text));
        assert!(at("Let \"Refactor\" cut in").is_some(), "{lines:?}");
        assert!(at("Every thread is busy. Pick the task that gives way:").is_some(), "{lines:?}");
        let first = at("◆ Fix login · Needs you").expect("what needs you first");
        assert_eq!(at("⠋ Write docs · Reading files"), Some(first + 1));
        assert!(at("↵ Cut in · esc Cancel").is_some());

        // A routine's run and another bot's request are stopped, never set aside: the dialog doesn't list them.
        bot(
            &mut app,
            &json!([
                {"id": "w", "title": "Write docs", "status": "working"},
                {"id": "r", "title": "Morning summary", "status": "working", "source": {"kind": "routine", "id": "r1"}},
                {"id": "m", "title": "Review the PR", "status": "working", "source": {"kind": "request"}},
                {"id": "q", "title": "Refactor", "status": "waiting"},
            ]),
        );
        let lines = screen(area, |buf| cut_in(buf, area, &app, &ask));
        let listed = |text: &str| lines.iter().any(|line| line.contains(text));
        assert!(listed("⠋ Write docs") && !listed("Morning summary") && !listed("Review the PR"), "{lines:?}");
    }
}
