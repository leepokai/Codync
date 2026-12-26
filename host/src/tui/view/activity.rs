//! The current activity and how many steps the turn has taken: with thinking details on, `>` (or a
//! click) unfolds them under it.

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::super::app::{Answering, App, Bot, Click, Entry, nested, running_turn, working_steps};
use super::super::l10n::{fill, tr};
use super::super::md::{truncate, width as w};
use super::buffer::u;
use super::step::push_nested;
use super::style::{spin, theme};
use super::time::elapsed;
use super::transcript::{Built, gap, name_style};

/// The most lines the unfolded steps take: the newest.
const STEP_LINES: usize = 14;

/// `details`: this terminal's thinking details choice (`super::super::details`).
pub(super) fn activity(out: &mut Built, app: &App, bot: &Bot, entries: &[&Entry], width: usize, details: bool) {
    let t = theme();
    gap(out);
    out.lines.push(Line::from(Span::styled(format!(" {}", bot.name), name_style(&bot.color))));
    let steps = working_steps(entries);
    let open = details
        && app.steps_open.as_ref().is_some_and(|(id, turn)| id == &bot.id && Some(*turn) == running_turn(entries));
    let text = if bot.activity.is_empty() { tr("Working…") } else { tr(&bot.activity) };
    let mut row = vec![
        Span::styled(format!(" {} ", spin(app)), t.secondary),
        Span::styled(truncate(text.as_ref(), width.saturating_sub(8)), t.secondary),
    ];
    let mut hint = format!("   {}", fill(&tr("{count} steps"), &[("count", &steps.len().to_string())]));
    if details {
        out.buttons.push((out.lines.len(), 0, u(width), Click::Steps));
        row.push(Span::styled(if open { "  v" } else { "  >" }, t.dim));
        hint = format!("{hint} · > {}", tr(if open { "Hide steps" } else { "Show steps" }));
    }
    out.lines.push(Line::from(row));
    out.lines.push(Line::from(Span::styled(hint, t.dim)));
    if open {
        push_steps(out, app, &steps, width);
    }
}

/// The unfolded steps, the newest of them.
fn push_steps(out: &mut Built, app: &App, steps: &[&Entry], width: usize) {
    let t = theme();
    // Claude's thinking text arrives as its thinking ends, so a turn can have no steps yet.
    if steps.is_empty() {
        out.lines.push(Line::from(Span::styled(format!("   {}", tr("Nothing yet.")), t.dim)));
    }
    let mut lines = vec![];
    for (e, depth) in nested(steps, |e| e) {
        push_nested(&mut lines, app, e, depth, width, false);
    }
    let earlier = lines.len().saturating_sub(STEP_LINES);
    if earlier > 0 {
        let earlier = fill(&tr("{count} more lines"), &[("count", &earlier.to_string())]);
        out.lines.push(Line::from(Span::styled(format!("   … {earlier}"), t.dim)));
    }
    out.lines.extend(lines.into_iter().skip(earlier));
}

/// Who is answering in the group or on the page `b`, a line each, and whoever goes last and sums up, from the start.
/// With `details`, `>` unfolds what each has done so far under its line.
pub(super) fn answering(out: &mut Built, app: &App, b: &Bot, entries: &[&Entry], width: usize, details: bool) {
    let t = theme();
    gap(out);
    let opened = app.steps_open.as_ref().filter(|(id, _)| details && id == &b.id).map(|(_, since)| *since);
    for one in &b.answering {
        // Each turn starts folded.
        let open = one.started_at.zip(opened).is_some_and(|(started, since)| started <= since);
        let (mark, does, tone) = doing(app, one);
        let since = Some(elapsed(one.started_at)).filter(|since| one.working && !since.is_empty());
        let since = since.map(|since| format!("  {since}")).unwrap_or_default();
        let chevron = if !details || !one.working {
            ""
        } else if open {
            "  v"
        } else {
            "  >"
        };
        let color = one.party.bot.as_ref().and_then(|bot| app.bots.get(bot)).map_or("gray", |bot| bot.color.as_str());
        // The name gives way to no more than half: what it does says why the group waits.
        let room = width.saturating_sub(w(&mark) + w(&since) + w(chevron) + 2);
        let name = truncate(&one.party.name, (room / 2).max(room.saturating_sub(w(&does))));
        let does = truncate(&does, room.saturating_sub(w(&name)));
        if !chevron.is_empty() {
            out.buttons.push((out.lines.len(), 0, u(width), Click::Steps));
        }
        out.lines.push(Line::from(vec![
            Span::styled(mark, tone),
            Span::styled(name, name_style(color)),
            Span::styled(format!("  {does}"), tone),
            Span::styled(since, t.dim),
            Span::styled(chevron, t.dim),
        ]));
        if open && one.working {
            push_steps(out, app, &steps_of(one, entries), width);
        }
    }
}

/// The mark of `one`'s line, what it does and their style.
fn doing(app: &App, one: &Answering) -> (String, String, Style) {
    let t = theme();
    let (mark, does) = match () {
        () if one.needs_you => {
            let asks = if one.activity.is_empty() { "Needs you" } else { &one.activity };
            return (" ◆ ".into(), tr(asks).into_owned(), t.amber);
        }
        () if one.working && one.activity.is_empty() => (format!(" {} ", spin(app)), tr("Working…")),
        () if one.working => (format!(" {} ", spin(app)), tr(&one.activity)),
        () if one.sums_up => (" · ".into(), tr("Sums up at the end")),
        () => (" · ".into(), tr("Waiting")),
    };
    (mark, does.into_owned(), t.secondary)
}

/// What `one` has done in the turn it is in.
fn steps_of<'a>(one: &Answering, entries: &[&'a Entry]) -> Vec<&'a Entry> {
    let since = one.started_at.unwrap_or(i64::MAX);
    let its = |e: &&Entry| e.data["author"] == one.party.id.as_str() && e.created_at >= since && e.is_working_step();
    entries.iter().copied().filter(its).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::{
        app::{Kind, Msg},
        net::Client,
    };
    use serde_json::json;

    fn render(app: &App, entries: &[Entry]) -> (String, usize) {
        render_with(app, entries, true)
    }

    fn render_with(app: &App, entries: &[Entry], details: bool) -> (String, usize) {
        let mut out = Built::default();
        activity(&mut out, app, &app.bots["bot"], &entries.iter().collect::<Vec<_>>(), 80, details);
        (out.lines.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n"), out.buttons.len())
    }

    #[test]
    fn without_thinking_details_the_line_does_not_unfold() {
        let (tx, _) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new("http://127.0.0.1:1", None), tx, String::new());
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "bot", "name": "Bot", "activity": "Terminal"}})));
        let entries = [Entry {
            id: "tool".into(),
            seq: 1,
            turn: 1,
            kind: Kind::Tool,
            data: json!({"title": "rg TODO", "bookkeeping": false}),
            created_at: 0,
        }];
        app.steps_open = Some(("bot".into(), 1));
        let (text, buttons) = render_with(&app, &entries, false);
        assert!(text.contains("1 steps"));
        assert!(!text.contains("Show steps") && !text.contains("Hide steps") && !text.contains("rg TODO"));
        assert_eq!(buttons, 0);
    }

    #[test]
    fn steps_unfold_under_the_activity_for_the_running_turn() {
        let (tx, _) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new("http://127.0.0.1:1", None), tx, String::new());
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {
            "id": "bot", "name": "Bot", "activity": "Searching files…"
        }})));
        let entries = [
            Entry { id: "old".into(), seq: 1, turn: 1, kind: Kind::Tool, data: json!({}), created_at: 0 },
            Entry {
                id: "tool".into(),
                seq: 2,
                turn: 2,
                kind: Kind::Tool,
                data: json!({"title": "rg TODO", "bookkeeping": false}),
                created_at: 0,
            },
            Entry {
                id: "thought".into(),
                seq: 3,
                turn: 2,
                kind: Kind::Thought,
                data: json!({"text": "Looking for the parser"}),
                created_at: 0,
            },
            Entry {
                id: "queued".into(),
                seq: 4,
                turn: 3,
                kind: Kind::User,
                data: json!({"status": "queued"}),
                created_at: 0,
            },
        ];
        let (folded, buttons) = render(&app, &entries);
        assert!(folded.contains("Searching files…"));
        assert!(folded.contains("2 steps · > Show steps"));
        assert!(!folded.contains("Looking for the parser") && !folded.contains("rg TODO"));
        assert_eq!(buttons, 1);

        app.steps_open = Some(("bot".into(), 2));
        let (open, _) = render(&app, &entries);
        assert!(open.contains("> Hide steps"));
        assert!(open.contains("rg TODO") && open.contains("Looking for the parser"));

        // A new turn starts folded.
        app.steps_open = Some(("bot".into(), 1));
        assert!(!render(&app, &entries).0.contains("rg TODO"));
    }

    #[test]
    fn a_turn_without_steps_unfolds_to_nothing_yet() {
        let (tx, _) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new("http://127.0.0.1:1", None), tx, String::new());
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "bot", "name": "Bot", "activity": "Thinking…"}})));
        let entries =
            [Entry { id: "u".into(), seq: 1, turn: 1, kind: Kind::User, data: json!({"text": "hi"}), created_at: 0 }];
        let (folded, buttons) = render(&app, &entries);
        assert!(folded.contains("Thinking…  >") && folded.contains("> Show steps") && !folded.contains("Nothing yet."));
        assert_eq!(buttons, 1);
        app.steps_open = Some(("bot".into(), 1));
        assert!(render(&app, &entries).0.contains("Nothing yet."));
    }

    #[test]
    fn a_subagents_steps_unfold_indented_under_its_launch_with_what_it_cost() {
        let (tx, _) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new("http://127.0.0.1:1", None), tx, String::new());
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "bot", "name": "Bot", "activity": "Thinking…"}})));
        let tool = |id: &str, seq, data: serde_json::Value| Entry {
            id: id.into(),
            seq,
            turn: 1,
            kind: Kind::Tool,
            data,
            created_at: 0,
        };
        let entries = [
            tool(
                "launch",
                1,
                json!({"toolCallId": "a1", "title": "Count files", "toolKind": "think",
                "status": "completed", "bookkeeping": false,
                "subagent": {"kind": "general-purpose", "tokens": 42310, "durationMs": 6287}}),
            ),
            tool(
                "other",
                2,
                json!({"toolCallId": "m1", "title": "Read notes.md", "toolKind": "read",
                "status": "completed", "bookkeeping": false}),
            ),
            tool(
                "child",
                3,
                json!({"toolCallId": "c1", "parent": "a1", "title": "ls -la", "toolKind": "execute",
                "status": "completed", "bookkeeping": false}),
            ),
        ];
        app.steps_open = Some(("bot".into(), 1));
        let (text, _) = render(&app, &entries);
        let lines: Vec<&str> = text.lines().collect();
        let at =
            |needle: &str| lines.iter().position(|l| l.contains(needle)).unwrap_or_else(|| panic!("{needle}: {text}"));
        assert_eq!(at("general-purpose · 42.3k tokens · 6 s"), at("Count files") + 1);
        assert!(at("ls -la") < at("Read notes.md"));
        assert!(lines[at("ls -la")].starts_with("   ✓ "), "{text}");
        assert!(lines[at("Read notes.md")].starts_with(" ✓ "), "{text}");
    }

    #[test]
    fn a_labeled_mcp_call_reads_as_its_sentence_with_its_source_and_arguments() {
        let (tx, _) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new("http://127.0.0.1:1", None), tx, String::new());
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "bot", "name": "Bot", "activity": "Thinking…"}})));
        let entry = |id: &str, seq, data: serde_json::Value| Entry {
            id: id.into(),
            seq,
            turn: 1,
            kind: Kind::Tool,
            data,
            created_at: 0,
        };
        let entries = [
            entry(
                "task",
                1,
                json!({"title": "mcp__chat__add_task", "toolKind": "other", "status": "completed", "bookkeeping": false,
                "tool": {"server": "chat", "name": "add_task", "title": "Add task: Fix login", "icon": "task"},
                "input": {"title": "Fix login", "brief": "Keep the return URL"}}),
            ),
            entry(
                "pr",
                2,
                json!({"title": "mcp__github__create_pull_request", "toolKind": "other", "status": "in_progress",
                "bookkeeping": false, "tool": {"server": "github", "name": "create_pull_request",
                "title": "GitHub · Create pull request", "icon": "mcp", "site": "github.com"}}),
            ),
        ];
        app.steps_open = Some(("bot".into(), 1));
        let (text, _) = render(&app, &entries);
        assert!(text.contains("Task     Add task: Fix login"), "{text}");
        assert!(text.contains("title: Fix login · brief: Keep the return URL"), "{text}");
        assert!(text.contains("github   GitHub · Create pull request"), "{text}");
        assert!(!text.contains("mcp__"), "{text}");
    }

    #[test]
    fn all_who_answer_at_once_have_a_line_and_the_one_that_sums_up_says_so() {
        let (tx, _) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new("http://127.0.0.1:1", None), tx, String::new());
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "g", "name": "Ship room", "kind": "group", "answering": [
            {"id": "a", "name": "Ada", "bot": "a", "working": true, "sumsUp": false, "activity": "Searching files…", "startedAt": 10},
            {"id": "b", "name": "Bo", "bot": "b", "working": true, "sumsUp": false, "needsYou": true},
            {"id": "d", "name": "Di", "bot": "d", "working": true, "needsYou": true, "activity": "Asks: Which day?"},
            {"id": "c", "name": "Cy", "bot": "c", "working": false, "sumsUp": true}]}})));
        let step = |id: &str, author: &str, at| Entry {
            id: id.into(),
            seq: at,
            turn: 3,
            kind: Kind::Tool,
            data: json!({"title": id, "author": author, "bookkeeping": false}),
            created_at: at,
        };
        let entries = [step("rg OLD", "a", 5), step("rg TODO", "a", 12), step("cargo test", "b", 13)];
        let entries: Vec<&Entry> = entries.iter().collect();
        let render = |app: &App, details| {
            let mut out = Built::default();
            answering(&mut out, app, &app.bots["g"], &entries, 80, details);
            out.lines.iter().map(ToString::to_string).collect::<Vec<_>>()
        };
        let folded = render(&app, false);
        assert_eq!(folded.len(), 4, "{folded:?}");
        assert!(folded[0].contains("Ada  Searching files…  "), "{folded:?}");
        assert_eq!(folded[1], " ◆ Bo  Needs you");
        assert_eq!(folded[2], " ◆ Di  Asks: Which day?");
        assert_eq!(folded[3], " · Cy  Sums up at the end");
        app.steps_open = Some(("g".into(), 10));
        let open = render(&app, true).join("\n");
        assert!(open.contains("rg TODO") && !open.contains("rg OLD"), "only of the turn it is in: {open}");
    }
}
