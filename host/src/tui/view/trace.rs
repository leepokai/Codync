//! The trace pane: one turn's narration, thoughts, tools and plan.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};

use super::super::app::{App, Bot, Entry, Focus, Kind, Status, TraceMode, nested, subagent_line, tilde};
use super::super::l10n::tr;
use super::super::md::{self, truncate, width as w};
use super::buffer::{hline, put, put_line, rput, u};
use super::style::{spin, theme};
use super::transcript::{name_style, user_line};

pub(super) fn trace(buf: &mut Buffer, r: Rect, app: &mut App) {
    let t = theme();
    app.hits.trace = r;
    let full = app.trace == TraceMode::Full;
    let Some(b) = app.bot().cloned() else { return };
    let turns = app.lane_turns(&b.id);
    let latest = turns.last().copied().unwrap_or(0);
    let turn = app.trace_turn.unwrap_or(latest);
    let live = turn == latest && b.status == Status::Working && b.works_here();
    let nth = turns.iter().position(|x| *x == turn).map_or(0, |i| i + 1);
    let x = put(
        buf,
        r.x + 1,
        r.y,
        6,
        "TRACE",
        if app.focus == Focus::Trace { t.bold } else { t.secondary.add_modifier(Modifier::BOLD) },
    );
    let keys = if full { "{ } turns · esc close" } else { "{ } turns · T full" };
    // The keys hint only when the title leaves it room.
    let right = if r.width >= 64 { rput(buf, r.right() - 1, r.y, keys, t.dim) } else { r.right() };
    let title = if turns.is_empty() {
        format!("· {} · {}", b.name, tr("Chat"))
    } else {
        format!(
            "· {} · {} · {} / {}{}",
            b.name,
            tr("Chat"),
            tr("Turn {turn}").replace("{turn}", &nth.to_string()),
            turns.len(),
            if live { format!(" · {}", tr("Working")) } else { String::new() }
        )
    };
    let room = right.saturating_sub(x + 2);
    put(buf, x + 1, r.y, room, &truncate(&title, usize::from(room)), t.dim);
    hline(buf, r.x, r.y + 1, r.width, t.line);
    let body = Rect::new(r.x, r.y + 2, r.width, r.height.saturating_sub(2));
    let lines = build_trace(app, &b, turn, usize::from(body.width.saturating_sub(1)), full);
    let h = usize::from(body.height);
    let max = lines.len().saturating_sub(h);
    if live && app.focus != Focus::Trace {
        app.trace_scroll = max; // follow along while it works
    }
    app.trace_scroll = app.trace_scroll.min(max);
    for (i, l) in lines.iter().skip(app.trace_scroll).take(h).enumerate() {
        put_line(buf, body.x, body.y + u(i), body.width, l);
    }
    if lines.is_empty() {
        let empty = if turns.is_empty() { "Nothing yet." } else { "Nothing happened in this turn yet." };
        put(buf, body.x + 2, body.y, body.width.saturating_sub(2), &tr(empty), t.dim);
    }
}

fn tool_label(kind: &str) -> &str {
    match kind {
        "execute" => "bash",
        "other" => "tool",
        k => k,
    }
}

/// Where a labeled call comes from, in the label column: the outside server's name, or the feature a Codync tool
/// acts on (the terminal's stand-in for the apps' symbol). An icon this build doesn't know reads as its server.
fn source_label(tool: &serde_json::Value) -> String {
    use crate::agent::bot::tool_label::ToolIcon as I;
    let server = || tool["server"].as_str().unwrap_or("mcp").to_owned();
    let Ok(icon) = serde_json::from_value::<I>(tool["icon"].clone()) else { return server() };
    let word = match icon {
        I::Mcp => return server(),
        I::Task => "task",
        I::Thread => "thread",
        I::Bot => "bot",
        I::Network => "network",
        I::Memory => "memory",
        I::Routine => "routine",
        I::Workflow => "workflow",
        I::Connector => "connector",
        I::Login => "login",
        I::Computer => "computer",
        I::DevServer => "server",
        I::Extensions => "apps",
        I::Fallbacks
        | I::Decision
        | I::Question
        | I::Rename
        | I::React
        | I::Message
        | I::File
        | I::Artifact
        | I::Plan
        | I::Skill => "chat",
    };
    word.to_owned()
}

/// A labeled call's arguments (secrets already hidden by the host), dim under its line: one `name: value` line each
/// in full, else all on one line. Another call's title already says what it does, so its arguments show only in full.
fn push_params(out: &mut Vec<Line<'static>>, input: &serde_json::Value, width: usize, full: bool) {
    let Some(map) = input.as_object().filter(|m| !m.is_empty()) else { return };
    let rows: Vec<String> =
        map.iter().map(|(k, v)| format!("{k}: {}", v.as_str().map_or_else(|| v.to_string(), str::to_owned))).collect();
    let pad = " ".repeat(12);
    let lines = if full { rows } else { vec![rows.join(" · ")] };
    for row in lines {
        let row = row.replace('\n', " ");
        out.push(Line::from(Span::styled(format!("{pad}{}", truncate(&row, text_rest(width))), theme().dim)));
    }
}

fn build_trace(app: &App, b: &Bot, turn: i64, width: usize, full: bool) -> Vec<Line<'static>> {
    let mut out: Vec<Line<'static>> = vec![];
    let Some(map) = app.entries.get(&b.id) else { return out };
    let mut speaker: Option<&str> = None;
    let entries: Vec<&Entry> = map.values().filter(|e| e.turn == turn).collect();
    for (e, depth) in nested(&entries, |e| e) {
        // In a group, each member's steps under its name.
        if b.group && e.kind != Kind::User {
            let author = e.data["author"].as_str();
            if author.is_some() && author != speaker {
                speaker = author;
                // A thread isn't listed: its bot and its title, as a message it wrote here names them.
                let from =
                    map.values().find(|e| e.data["author"].as_str() == author && e.data["fromThread"].is_object());
                let from = from.map(|e| &e.data["fromThread"]);
                let owner = from.and_then(|from| from["botId"].as_str());
                let listed = author.and_then(|a| app.bots.get(a)).or_else(|| app.bots.get(owner?));
                let (name, color) =
                    listed.map_or_else(|| (app.author_name(author), "gray"), |b| (b.name.clone(), &b.color));
                let mut head = vec![Span::styled(format!(" {name}"), name_style(color))];
                if let Some(title) = from.and_then(|from| from["title"].as_str()).filter(|title| !title.is_empty()) {
                    head.push(Span::styled(format!(" · {}", truncate(title, text_rest(width))), theme().dim));
                }
                out.push(Line::from(head));
            }
        }
        push_nested(&mut out, app, e, depth, width, full);
    }
    out
}

/// A step's lines, a subagent's indented under the call that launched it.
pub(super) fn push_nested(out: &mut Vec<Line<'static>>, app: &App, e: &Entry, depth: usize, width: usize, full: bool) {
    let mut lines = vec![];
    push_step(&mut lines, app, e, width.saturating_sub(2 * depth), full);
    out.extend(lines.into_iter().map(|line| nested_line(line, depth)));
}

/// `line` indented as a step `depth` calls deep.
fn nested_line(mut line: Line<'static>, depth: usize) -> Line<'static> {
    if depth > 0 {
        line.spans.insert(0, Span::raw(" ".repeat(2 * depth)));
    }
    line
}

/// One entry's lines: a glyph, its kind and text. `full` shows a tool's whole diff and output,
/// otherwise their ends.
pub(super) fn push_step(out: &mut Vec<Line<'static>>, app: &App, e: &Entry, width: usize, full: bool) {
    let t = theme();
    match e.kind {
        Kind::User => out.push(user_step(e, width, |text| vec![Span::styled(text, t.text)])),
        Kind::Thought | Kind::Agent => push_text(out, e, width, full),
        Kind::Tool => push_tool(out, app, e, width, full),
        Kind::Plan => push_plan(out, e, width),
        Kind::Decision => {
            let st = e.data["status"].as_str().unwrap_or_default();
            out.push(Line::from(vec![
                Span::styled(" ◆ ", t.amber),
                label("asked"),
                Span::styled(
                    truncate(e.data["question"].as_str().unwrap_or_default(), text_rest(width).saturating_sub(12)),
                    t.text,
                ),
                Span::styled(format!("  {st}"), t.dim),
            ]));
        }
        Kind::Permission => {
            let st = e.data["status"].as_str().unwrap_or_default();
            out.push(Line::from(vec![
                Span::styled(" ◆ ", t.amber),
                label("asked"),
                Span::styled(
                    truncate(&super::permission::shown_tool_title(&e.data, ""), text_rest(width).saturating_sub(12)),
                    t.text,
                ),
                Span::styled(format!("  {st}"), t.dim),
            ]));
        }
        Kind::Notice => out.push(Line::from(vec![
            Span::styled(" · ", t.dim),
            Span::styled(truncate(&e.notice_text(), width.saturating_sub(4)), t.dim),
        ])),
        Kind::Other => {}
    }
}

/// A message of the user's: a step's line, its text (cut to `width`) in the spans `spans_of` makes of it.
fn user_step(e: &Entry, width: usize, spans_of: impl FnOnce(String) -> Vec<Span<'static>>) -> Line<'static> {
    let text = truncate(&user_line(e), text_rest(width));
    Line::from([Span::styled(" › ", theme().dim), label("you")].into_iter().chain(spans_of(text)).collect::<Vec<_>>())
}

/// A message of the user's in one of `bot`'s threads, `depth` calls deep: a step's line, the commands it named standing
/// out as the apps' capsules do in a thread's bubble.
pub(super) fn thread_user_step(app: &App, bot: &Bot, e: &Entry, depth: usize, width: usize) -> Line<'static> {
    let t = theme();
    let line = user_step(e, width.saturating_sub(2 * depth), |text| {
        let pieces = app.thread_capsule_pieces(bot, &text, crate::market::Words::of(&e.data));
        pieces
            .into_iter()
            .map(|(capsule, s)| Span::styled(s.to_owned(), if capsule { t.chip() } else { t.text }))
            .collect()
    });
    nested_line(line, depth)
}

/// A step's kind, padded to the text column.
fn label(s: &str) -> Span<'static> {
    Span::styled(format!("{s}{} ", " ".repeat(8_usize.saturating_sub(w(s)))), theme().secondary)
}

/// The room a step's text has after its glyph and label.
fn text_rest(width: usize) -> usize {
    width.saturating_sub(13)
}

/// A thought or the bot's text: wrapped in full, else its first line.
fn push_text(out: &mut Vec<Line<'static>>, e: &Entry, width: usize, full: bool) {
    let t = theme();
    let (g, lab) = if e.kind == Kind::Thought {
        ("✱", "thought")
    } else if e.is_final() {
        ("●", "reply")
    } else {
        ("✱", "says")
    };
    let s = if e.kind == Kind::Thought { t.dim } else { t.text };
    if full {
        let first = [Span::styled(format!(" {g} "), t.dim), label(lab)];
        let rest = [Span::raw(" ".repeat(12))];
        out.extend(md::wrap(&[Span::styled(e.text().trim().to_owned(), s)], width, &first, &rest));
    } else {
        out.push(Line::from(vec![
            Span::styled(format!(" {g} "), t.dim),
            label(lab),
            Span::styled(truncate(e.text().trim(), text_rest(width)), s),
        ]));
    }
}

/// A tool call: its status, kind and title, then its diffs and output.
fn push_tool(out: &mut Vec<Line<'static>>, app: &App, e: &Entry, width: usize, full: bool) {
    let t = theme();
    let (g, gs) = match e.data["status"].as_str() {
        Some("completed") => ("✓".to_owned(), t.green),
        Some("failed") => ("×".to_owned(), t.red),
        _ => (spin(app).to_owned(), t.secondary),
    };
    let tool = &e.data["tool"];
    let kind = match tool["title"].as_str() {
        Some(_) => source_label(tool),
        None => tool_label(e.data["toolKind"].as_str().unwrap_or("tool")).to_owned(),
    };
    let title = super::permission::shown_tool_title(&e.data, "Tool");
    out.push(Line::from(vec![
        Span::styled(format!(" {g} "), gs),
        label(&kind),
        Span::styled(truncate(&title, text_rest(width)), t.text),
    ]));
    if full || tool.is_object() {
        push_params(out, &e.data["input"], width, full);
    }
    if let Some(line) = subagent_line(&e.data) {
        out.push(Line::from(Span::styled(format!("{}{}", " ".repeat(12), truncate(&line, text_rest(width))), t.dim)));
    }
    let (diff_max, out_max) = if full { (400, 400) } else { (14, 6) };
    for d in e.data["diffs"].as_array().into_iter().flatten() {
        push_diff(out, app, d, width, diff_max);
    }
    push_output(out, e.data["output"].as_str().unwrap_or_default(), width, out_max);
}

/// A file's diff: its path and counts, then its first `max` patch lines.
fn push_diff(out: &mut Vec<Line<'static>>, app: &App, d: &serde_json::Value, width: usize, max: usize) {
    let t = theme();
    let stat = format!("+{} −{}", d["added"].as_u64().unwrap_or(0), d["removed"].as_u64().unwrap_or(0));
    let path = tilde(d["path"].as_str().unwrap_or_default(), &app.home);
    out.push(Line::from(vec![
        Span::raw("   "),
        Span::styled(truncate(&path, width.saturating_sub(12)), t.bold),
        Span::styled(format!("  {stat}"), t.secondary),
    ]));
    let start = d["startLine"].as_u64().unwrap_or(1);
    out.push(Line::from(Span::styled(format!("   @@ line {start} @@"), t.dim)));
    let patch = d["patch"].as_str().unwrap_or_default();
    let n = patch.lines().count();
    for l in patch.lines().take(max) {
        let s = if l.starts_with('+') {
            t.added
        } else if l.starts_with('-') {
            t.removed
        } else {
            t.secondary
        };
        let body = truncate(l, width.saturating_sub(4));
        let pad = width.saturating_sub(4 + w(&body));
        out.push(Line::from(vec![Span::raw("   "), Span::styled(format!("{body}{}", " ".repeat(pad)), s)]));
    }
    if n > max {
        out.push(Line::from(Span::styled(format!("   … {} more lines · T shows everything", n - max), t.dim)));
    }
}

/// A tool's output: its last `max` lines.
fn push_output(out: &mut Vec<Line<'static>>, output: &str, width: usize, max: usize) {
    let t = theme();
    let lines: Vec<&str> = output.trim_end().lines().collect();
    let skip = lines.len().saturating_sub(max);
    if skip > 0 {
        out.push(Line::from(Span::styled(format!("           … {skip} earlier lines"), t.dim)));
    }
    for l in &lines[skip..] {
        out.push(Line::from(vec![
            Span::raw("           "),
            Span::styled(truncate(l, width.saturating_sub(12)), t.dim),
        ]));
    }
}

/// A plan: how many of its items are done, then each item.
fn push_plan(out: &mut Vec<Line<'static>>, e: &Entry, width: usize) {
    let t = theme();
    let items = e.data["entries"].as_array().cloned().unwrap_or_default();
    let done = items.iter().filter(|i| i["status"] == "completed").count();
    out.push(Line::from(vec![
        Span::styled(" ☐ ", t.secondary),
        label(&tr("Plan")),
        Span::styled(format!("{done}/{}", items.len()), t.text),
    ]));
    for i in &items {
        let (g, s) = match i["status"].as_str() {
            Some("completed") => ("✓", t.green),
            Some("in_progress") => ("▸", t.bold),
            _ => ("☐", t.dim),
        };
        out.push(Line::from(vec![
            Span::raw("   "),
            Span::styled(format!("{g} "), s),
            Span::styled(truncate(i["content"].as_str().unwrap_or_default(), width.saturating_sub(6)), t.secondary),
        ]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::Msg;
    use crate::tui::net::Client;
    use serde_json::json;

    #[test]
    fn a_threads_steps_carry_its_bots_name_and_its_title() {
        let (tx, _) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new("http://127.0.0.1:1", None), tx, String::new());
        app.on_msg(Msg::Event(json!({"type":"bot","bot":{"id":"a","name":"Egan"}})));
        app.on_msg(Msg::Event(json!({"type":"bot","bot":{"id":"c","name":"Talk","kind":"group","members":["a","t"]}})));
        for (seq, kind, data) in [
            (1, "tool", json!({"author": "t", "title": "Read auth.rs", "status": "completed"})),
            (
                2,
                "agent",
                json!({"author": "t", "text": "Done.", "final": true,
                "fromThread": {"taskId": "t1", "title": "Fix login", "botId": "a"}}),
            ),
        ] {
            let entry = json!({"id": format!("e{seq}"), "botId": "c", "seq": seq, "rev": seq, "turn": 1, "kind": kind,
                "createdAt": seq, "updatedAt": seq, "data": data});
            app.on_msg(Msg::Event(json!({"type": "entry", "rev": seq, "entry": entry})));
        }
        let lines = build_trace(&app, &app.bots["c"], 1, 80, false);
        assert_eq!(lines[0].to_string(), " Egan · Fix login");
        assert!(lines.iter().all(|line| !line.to_string().contains("deleted bot")));
    }
}
