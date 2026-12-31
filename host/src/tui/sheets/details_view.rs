//! A bot's Details page: what it does. Threads (the tasks its threads work on now), the event box (what waits for
//! one), what it does later, its routines, and what ended in the last day (`docs/features/work/in-the-apps.md`).

use ratatui::style::Style;
use serde_json::Value;

use super::{
    App, Buffer, Rect, centered, frame_box, keys_foot, name_of, outside_note, page_tabs, paged, put, put_text, row,
    rput, s, text_lines, theme,
};

use crate::tui::l10n::{fill, tr};
use crate::tui::manage::{DetailRow, DetailSection, DetailsPage, Offers, Page, WorkAct, has_webhook};
use crate::tui::view::{reply_row, when_future, work_row};

/// What the page draws, top to bottom.
enum Part<'a> {
    Gap,
    Heading(&'a DetailSection<'a>),
    /// A row the cursor moves over, by its place among them.
    Row(usize, &'a DetailRow<'a>),
    /// A place of the bot not in use.
    Free,
    Note(&'static str),
}

/// The page's parts: each section under its heading, a gap between two. In Threads the free rows follow the seated
/// threads, and a gap sets the rows outside the limit apart under them.
fn parts<'a>(l: &DetailsPage, sections: &'a [DetailSection<'a>]) -> Vec<Part<'a>> {
    let mut out = vec![];
    let mut at = 0;
    for section in sections {
        if !out.is_empty() {
            out.push(Part::Gap);
        }
        out.push(Part::Heading(section));
        let (seated, outside): (Vec<_>, Vec<_>) = section.rows.iter().partition(|row| !row.outside());
        for row in seated {
            out.push(Part::Row(at, row));
            at += 1;
        }
        out.extend((0..section.free).map(|_| Part::Free));
        if !outside.is_empty() {
            out.push(Part::Gap);
        }
        for row in outside {
            out.push(Part::Row(at, row));
            at += 1;
        }
        if section.title == "Routines" && section.rows.is_empty() {
            let none = "No routines. n sets one up here, or ask the bot in chat.";
            out.push(Part::Note(if l.routines.is_some() { none } else { "Loading…" }));
        }
    }
    out
}

/// The keys of the picked row, for the page's last line.
fn keys(picked: Option<&DetailRow<'_>>, offers: Offers) -> String {
    match picked {
        Some(DetailRow::FollowUp(_)) => "x cancel follow-up · esc close".into(),
        Some(DetailRow::Routine(r)) if has_webhook(r) => {
            // What a line too long for the page drops goes last: the keys every routine shows.
            "↵ edit · x delete · space on/off · w copy command · W replace key · r run now · n new · esc close".into()
        }
        Some(DetailRow::Routine(_)) => "n new · ↵ edit · x delete · space on/off · r run now · esc close".into(),
        Some(row) => WorkAct::keys(row, offers).into_iter().chain(["esc close"]).collect::<Vec<_>>().join(" · "),
        None => "n new · esc close".into(),
    }
}

pub fn draw(buf: &mut Buffer, area: Rect, app: &App, l: &DetailsPage) {
    let t = theme();
    let r = centered(area, 90, 34);
    let title = name_of(app, &l.bot);
    let inner = frame_box(buf, r, t.text, t.panel, Some((&title, t.text)));
    let inner = page_tabs(buf, inner, Page::Details);
    let sections = l.sections(app.box_of(&l.bot));
    let parts = parts(l, &sections);
    let picked = parts.iter().find_map(|part| match part {
        Part::Row(at, row) if *at == l.cursor => Some(*row),
        _ => None,
    });
    let note = outside_note(picked).map(|note| (note.into(), t.secondary));
    let inner = keys_foot(buf, inner, note, &keys(picked, Offers::of(app.bots.get(&l.bot))));
    paged(buf, inner, &l.scroll, |buf, r| {
        let (mut y, mut on) = (r.y, r.y..r.y);
        for part in &parts {
            let top = y;
            y = match part {
                Part::Gap => y + 1,
                Part::Heading(section) => {
                    let x = put(buf, r.x, y, r.width, &tr(section.title), t.bold.patch(t.panel));
                    put(buf, x + 2, y, r.right().saturating_sub(x + 2), &section.count, t.dim.patch(t.panel));
                    y + 1
                }
                Part::Free => {
                    put(buf, r.x, y, r.width, &format!("· {}", tr("Free")), t.dim.patch(t.panel));
                    y + 1
                }
                Part::Note(note) => {
                    let rest = Rect { y, height: r.bottom().saturating_sub(y), ..r };
                    put_text(buf, rest, &tr(note), t.secondary.patch(t.panel))
                }
                Part::Row(i, item) => detail_row(buf, r, y, *i == l.cursor, app, l, item),
            };
            if matches!(part, Part::Row(i, _) if *i == l.cursor) {
                on = top..y;
            }
        }
        (on, y)
    });
}

/// Draws a row the cursor moves over from row `y` on; returns the row after it.
fn detail_row(
    buf: &mut Buffer,
    r: Rect,
    y: u16,
    selected: bool,
    app: &App,
    l: &DetailsPage,
    item: &DetailRow<'_>,
) -> u16 {
    match item {
        DetailRow::FollowUp(follow_up) => follow_up_row(buf, r, y, selected, follow_up),
        DetailRow::Routine(it) => routine_row(buf, r, y, selected, it, &l.runs),
        DetailRow::GroupChat(reply) => {
            let base = row(buf, r, y, selected);
            reply_row(buf, r, y, (selected, base), app, reply);
            y + 1
        }
        item => {
            let base = row(buf, r, y, selected);
            work_row(buf, r, y, (selected, base), app, item);
            y + 1
        }
    }
}

/// A follow-up the bot set for itself: a clock where a routine has its on/off dot, what it is for (whole while it is
/// picked, else what fits on a line) and when it happens. Returns the row after it.
fn follow_up_row(buf: &mut Buffer, inner: Rect, mut y: u16, selected: bool, follow_up: &Value) -> u16 {
    let t = theme();
    let (note, room) = (s(follow_up, "note"), inner.width.saturating_sub(2));
    let first = || vec![note.lines().next().unwrap_or_default().to_owned()];
    let words = if selected { text_lines(note, room, usize::MAX) } else { first() };
    for (i, words) in words.iter().enumerate() {
        let base = row(buf, inner, y, selected);
        put(buf, inner.x, y, 2, if i == 0 { "◷" } else { "" }, t.dim.patch(base));
        put(buf, inner.x + 2, y, room, words, t.bold.patch(base));
        y += 1;
    }
    let at = follow_up["at"].as_i64().unwrap_or_default();
    let when = if at <= crate::store::now_ms() {
        tr("Follow-up due now").into_owned()
    } else {
        fill(&tr("Follow-up at {time}"), &[("time", &when_future(at))])
    };
    put(buf, inner.x + 2, y, room, &when, t.secondary.patch(t.panel));
    y + 1
}

/// What a routine's row says under its name: when it runs, or what keeps it from running.
fn routine_words(it: &Value) -> (String, Style) {
    let t = theme();
    let triggers = it["triggerDescriptions"].as_array().into_iter().flatten().filter_map(Value::as_str);
    let when = triggers.map(|text| tr(text).into_owned()).collect::<Vec<_>>().join(" · ");
    match (waiting_for(it), it["lastError"].as_str()) {
        (Some(waiting), _) => (waiting, t.red),
        (None, Some(e)) => (format!("{when} · {}", tr(e)), t.red),
        (None, None) => (when, t.secondary),
    }
}

/// A routine: whether it is on, its name and when it runs next, over [`routine_words`]. Returns the row after it.
fn routine_row(buf: &mut Buffer, inner: Rect, y: u16, selected: bool, it: &Value, runs: &[Value]) -> u16 {
    let t = theme();
    let base = row(buf, inner, y, selected);
    let on = it["enabled"] == true;
    put(buf, inner.x, y, 2, if on { "●" } else { "○" }, if on { t.bold } else { t.dim }.patch(base));
    // A retry still waiting comes before the schedule's next run.
    let retry = runs
        .iter()
        .find(|r| r["routineId"] == it["id"] && r["status"] == "pending")
        .and_then(|r| r["notBefore"].as_i64());
    let next = retry
        .map(|ms| fill(&tr("Retrying at {time}"), &[("time", &when_future(ms))]))
        .or_else(|| it["nextRunAt"].as_i64().map(|ms| fill(&tr("Next {when}"), &[("when", &when_future(ms))])))
        .unwrap_or_else(|| if on { String::new() } else { tr("Off").into_owned() });
    let end = rput(buf, inner.x + 16, inner.right(), y, &next, t.dim.patch(base));
    put(buf, inner.x + 2, y, end.saturating_sub(inner.x + 4), s(it, "name"), t.bold.patch(base));
    let (words, style) = routine_words(it);
    let under = Rect::new(inner.x + 2, y + 1, inner.width.saturating_sub(2), inner.bottom().saturating_sub(y + 1));
    // One without words keeps the line.
    put_text(buf, under, &words, style.patch(t.panel)).max(y + 2)
}

/// A routine waiting for its agent (`needsSetup`): what the user has to do, as its row's second line.
fn waiting_for(it: &Value) -> Option<String> {
    let need = &it["needsSetup"];
    let name = need["name"].as_str()?;
    let text =
        if need["setup"] == "install" { "Waiting for {agent} to be installed" } else { "Waiting for {agent} sign-in" };
    Some(tr(text).replace("{agent}", name))
}

#[cfg(test)]
mod tests {
    use crossterm::event::KeyCode;
    use serde_json::json;

    use super::*;
    use crate::tui::app::{Msg, Overlay, Threads, screen, test_app};

    fn page(app: &App, list: &DetailsPage) -> Vec<String> {
        let area = Rect::new(0, 0, 100, 36);
        screen(area, |buf| draw(buf, area, app, list))
    }

    #[tokio::test]
    async fn the_page_lists_follow_ups_above_the_routines_with_a_clock_and_when() {
        let app = test_app();
        let routine = json!({"id": "r", "name": "Morning summary", "enabled": true,
            "triggerDescriptions": ["Every day at 09:00"]});
        let list = DetailsPage {
            bot: "b".into(),
            routines: Some(vec![routine]),
            follow_ups: vec![json!({"id": "f", "at": 0, "note": "Check the build\nthen the deploy"})],
            ..Default::default()
        };
        let lines = page(&app, &list);
        let at = |text: &str| lines.iter().position(|line| line.contains(text));
        let note = at("◷ Check the build").expect("the note's first line, after its clock");
        assert_eq!(at("Later"), Some(note - 1), "under its heading");
        assert_eq!(at("then the deploy"), Some(note + 1), "the picked one shows its whole note");
        assert_eq!(at("Follow-up due now"), Some(note + 2));
        assert!(at("● Morning summary") > Some(note), "the routines come after");
        assert!(at("x cancel follow-up").is_some(), "the keys of what is picked");
        // An idle bot's page has no threads, no box, and no agent or instructions: those are in Settings.
        for gone in ["Threads", "Event box", "Free", "Recent", "i edits", "default model"] {
            assert_eq!(at(gone), None, "{gone}");
        }
    }

    #[tokio::test]
    async fn a_routine_waiting_for_its_agent_says_so_in_place_of_its_schedule() {
        let app = test_app();
        let routine = json!({"id": "r", "name": "Morning summary", "enabled": true,
            "triggerDescriptions": ["Every day at 09:00"], "needsSetup": {"agent": "claude", "name": "Claude Code",
            "setup": "sign_in"}});
        let list = DetailsPage { bot: "b".into(), routines: Some(vec![routine]), ..Default::default() };
        let lines = page(&app, &list);
        assert!(lines.iter().any(|line| line.contains("Waiting for Claude Code sign-in")), "{lines:#?}");
        assert!(!lines.iter().any(|line| line.contains("Every day at 09:00")));
    }

    #[tokio::test]
    async fn a_routines_keys_say_how_to_delete_it_and_name_a_webhook_only_where_it_has_one() {
        let app = test_app();
        let keys = |trigger: &str| {
            let routine =
                json!({"id": "r", "name": "Morning summary", "enabled": true, "triggers": [{"type": trigger}]});
            let list = DetailsPage { bot: "b".into(), routines: Some(vec![routine]), ..Default::default() };
            page(&app, &list).concat()
        };
        let [scheduled, hooked] = ["schedule", "webhook"].map(keys);
        assert!(scheduled.contains("x delete") && !scheduled.contains("copy command"), "{scheduled}");
        assert!(["x delete", "w copy command", "W replace key"].iter().all(|key| hooked.contains(key)), "{hooked}");
    }

    #[tokio::test]
    async fn the_page_is_the_timeline_of_what_the_bot_does() {
        let mut app = test_app();
        let work = json!([
            {"id": "w", "title": "Write docs", "status": "working", "activity": "Reading files", "thread": "thread-w"},
            {"id": "n", "title": "Fix login", "status": "needsYou", "thread": "thread-n"},
            {"id": "q1", "title": "Refactor", "status": "waiting", "wait": {"kind": "next"}},
            {"id": "q2", "title": "Cleanup", "status": "waiting", "wait": {"kind": "behind", "ahead": 1}},
            {"id": "q3", "title": "Notes", "status": "waiting", "wait": {"kind": "after"}},
            {"id": "d", "title": "Old", "status": "done", "thread": "thread-d"},
            {"id": "f", "title": "Broken", "status": "failed", "result": "it could not start"},
        ]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "b", "name": "B", "work": work, "maxThreads": 3}})));
        let mut list = DetailsPage { bot: "b".into(), routines: Some(vec![]), ..Default::default() };
        let lines = page(&app, &list);
        let at = |text: &str| lines.iter().position(|line| line.contains(text)).unwrap_or_else(|| panic!("{text}"));
        let threads = at("Threads  2 / 3");
        assert_eq!(at("◆ Fix login · Needs you"), threads + 1, "what needs you first");
        assert_eq!(at("⠋ Write docs · Reading files"), threads + 2);
        assert_eq!(at("· Free"), threads + 3, "one faint row for the place not in use");
        let waiting = at("Event box  3");
        assert_eq!(waiting, threads + 5);
        assert_eq!(at("1 Refactor · Next up"), waiting + 1);
        assert_eq!(at("2 Cleanup · 1 ahead"), waiting + 2);
        assert_eq!(at("3 Notes · Follows what it works on"), waiting + 3);
        let routines = at("Routines");
        assert_eq!(at("No routines."), routines + 1);
        let recent = at("Recent");
        assert!(recent > routines);
        assert_eq!(at("○ Old · Done"), recent + 1);
        assert_eq!(at("! Broken · it could not start"), recent + 2);
        assert!(lines.iter().any(|line| line.contains("↵ open · X stop · esc")), "a thread's keys");

        // The picked row's keys: the first in line cuts in only while every place is taken.
        list.cursor = 2;
        assert!(page(&app, &list).iter().any(|line| line.contains("D drop · esc") && !line.contains("cut in")));
        list.cursor = 3;
        assert!(page(&app, &list).iter().any(|line| line.contains("F first · D drop · esc")));
        list.cursor = 6;
        assert!(page(&app, &list).iter().any(|line| line.contains("D drop · A try again · esc")));
        let mut full = app.bots["b"].clone();
        full.max_threads = Some(Threads::AtMost(2));
        app.bots.insert("b".into(), full);
        list.cursor = 2;
        let lines = page(&app, &list);
        assert!(lines.iter().any(|line| line.contains("C cut in · D drop · esc")), "{lines:?}");
        assert!(
            lines.iter().any(|line| line.contains("Threads  2 / 2")) && !lines.iter().any(|line| line.contains("Free"))
        );
    }

    #[tokio::test]
    async fn rows_outside_the_limit_follow_the_free_rows_after_a_blank_line_with_an_info_mark() {
        let mut app = test_app();
        let group = json!({"type": "bot", "bot": {"id": "g", "name": "Crew", "kind": "group", "members": ["b"]}});
        app.on_msg(Msg::Event(group));
        let work = json!([
            {"id": "u", "title": "Mine", "status": "working", "thread": "thread-u", "seat": false},
            {"id": "w", "title": "Write docs", "status": "working", "thread": "thread-w", "seat": true},
        ]);
        let replies = json!([{"group": "g", "status": "working", "activity": "Reading", "startedAt": 1}]);
        let bot = json!({"id": "b", "name": "B", "work": work, "maxThreads": 2, "groupChats": replies});
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": bot})));
        let mut list = DetailsPage { bot: "b".into(), routines: Some(vec![]), ..Default::default() };
        let lines = page(&app, &list);
        let at = |lines: &[String], text: &str| {
            lines.iter().position(|line| line.contains(text)).unwrap_or_else(|| panic!("{text}: {lines:?}"))
        };
        let threads = at(&lines, "Threads  1 / 2");
        assert_eq!(at(&lines, "Write docs"), threads + 1);
        assert!(!lines[threads + 1].contains('ⓘ'), "a seated thread has no mark");
        assert_eq!(at(&lines, "· Free"), threads + 2);
        assert_eq!(lines[threads + 3].trim_matches(|c| c == '│' || c == ' '), "", "a blank line");
        assert_eq!(at(&lines, "Mine"), threads + 4);
        assert_eq!(at(&lines, "Crew"), threads + 5);
        assert!(lines[threads + 4].trim_end_matches(['│', ' ']).ends_with('ⓘ'), "{}", lines[threads + 4]);
        assert!(lines[threads + 5].trim_end_matches(['│', ' ']).ends_with('ⓘ'));
        assert!(!lines.iter().any(|line| line.contains("It doesn't take")), "only for a picked row outside");

        // Picking one says what its mark means; the cursor goes seated, then outside.
        list.cursor = 1;
        let lines = page(&app, &list);
        let note = at(&lines, "ⓘ Outside the limit: It doesn't take one of the bot's seats");
        assert!(lines[note + 1].contains("beside the threads that do."), "the whole note: {lines:?}");
        assert_eq!(at(&lines, "↵ open · X stop · esc"), note + 2, "over the keys");
    }

    #[tokio::test]
    async fn a_long_page_scrolls_to_keep_the_picked_row_in_sight() {
        let mut app = test_app();
        let work: Vec<Value> = (0..40)
            .map(|i| json!({"id": format!("q{i}"), "title": format!("Item {i}"), "status": "waiting"}))
            .collect();
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "b", "name": "B", "work": work}})));
        let mut list = DetailsPage { bot: "b".into(), routines: Some(vec![]), ..Default::default() };
        assert!(page(&app, &list).iter().any(|line| line.contains("Threads  0 / 3")), "from the top");
        list.cursor = 39;
        let lines = page(&app, &list);
        assert!(lines.iter().any(|line| line.contains("40 Item 39")), "{lines:?}");
        assert!(!lines.iter().any(|line| line.contains("Threads")), "the top scrolled away");
    }

    #[tokio::test]
    async fn a_follow_up_longer_than_the_window_shows_from_its_first_line_and_reads_on() {
        let mut app = test_app();
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "b", "name": "B"}})));
        let note: Vec<String> = (1..=9).map(|i| format!("Look at build {i}.")).collect();
        app.overlays.push(Overlay::Details(DetailsPage {
            bot: "b".into(),
            routines: Some(vec![]),
            follow_ups: vec![json!({"id": "f", "at": 0, "note": note.join("\n")})],
            ..Default::default()
        }));
        let shown = |app: &App| {
            let Some(Overlay::Details(list)) = app.overlays.last() else { panic!("the page is open") };
            let area = Rect::new(0, 0, 40, 12);
            screen(area, |buf| draw(buf, area, app, list)).join("\n")
        };
        assert!(shown(&app).contains("◷ Look at build 1."), "{}", shown(&app));
        assert!(!shown(&app).contains("Look at build 9."));
        for _ in 0..3 {
            app.on_key(KeyCode::PageDown.into());
        }
        assert!(shown(&app).contains("Look at build 9."), "{}", shown(&app));
    }
}
