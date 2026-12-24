//! A step's rows, under the working line and on a thread's page: narration, a thought, a tool call, a plan.

use std::borrow::Cow;

use ratatui::text::{Line, Span};

use super::super::app::{App, Bot, Entry, Kind, subagent_line, tilde};
use super::super::l10n::{fill, tr};
use super::super::md::{self, truncate, width as w};
use super::style::{spin, theme};
use super::transcript::user_line;

/// What a call of the agent's own does, by its ACP kind.
fn tool_label(kind: &str) -> &'static str {
    match kind {
        "execute" => "Terminal",
        "read" => "Read",
        "edit" => "Edit",
        "delete" => "Delete",
        "move" => "Move file",
        "search" => "Search",
        "think" => "Thinking",
        "fetch" => "Fetch",
        "switch_mode" => "Plan",
        _ => "Tool",
    }
}

/// Where a labeled call comes from, in the label column: the outside server's name, or the feature a Codync tool
/// acts on (the terminal's stand-in for the apps' symbol). An icon this build doesn't know reads as its server.
fn source_label(tool: &serde_json::Value) -> Cow<'_, str> {
    use crate::agent::bot::tool_label::ToolIcon as I;
    let server = || Cow::Borrowed(tool["server"].as_str().unwrap_or("MCP"));
    let Ok(icon) = serde_json::from_value::<I>(tool["icon"].clone()) else { return server() };
    let word = match icon {
        I::Mcp => return server(),
        I::Task => "Task",
        I::Thread => "Thread",
        I::Bot => "Bot",
        I::Network => "Network",
        I::Memory => "Memory",
        I::Routine => "Routine",
        I::Workflow => "Workflow",
        I::Connector => "Connectors",
        I::Login => "Login",
        I::Computer => "Computer",
        I::DevServer => "Server",
        I::Extensions => "Apps",
        I::Fallbacks
        | I::Decision
        | I::Question
        | I::Rename
        | I::React
        | I::Message
        | I::File
        | I::Artifact
        | I::Plan
        | I::Skill => "Chat",
    };
    tr(word)
}

/// A labeled call's arguments (secrets already hidden by the host), dim under its line: one `name: value` line each
/// in full, else all on one line. Another call's title already says what it does, so its arguments show only in full.
fn push_params(out: &mut Vec<Line<'static>>, input: &serde_json::Value, width: usize, full: bool) {
    let Some(map) = input.as_object().filter(|m| !m.is_empty()) else { return };
    let rows: Vec<String> =
        map.iter().map(|(k, v)| format!("{k}: {}", v.as_str().map_or_else(|| v.to_string(), str::to_owned))).collect();
    let pad = " ".repeat(TEXT);
    let lines = if full { rows } else { vec![rows.join(" · ")] };
    for row in lines {
        let row = row.replace('\n', " ");
        out.push(Line::from(Span::styled(
            format!("{pad}{}", truncate(&row, width.saturating_sub(TEXT + 1))),
            theme().dim,
        )));
    }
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
fn push_step(out: &mut Vec<Line<'static>>, app: &App, e: &Entry, width: usize, full: bool) {
    let t = theme();
    match e.kind {
        Kind::User => out.push(user_step(e, width, |text| vec![Span::styled(text, t.text)])),
        Kind::Thought | Kind::Agent => push_text(out, e, width, full),
        Kind::Tool => push_tool(out, app, e, width, full),
        Kind::Plan => push_plan(out, e, width),
        Kind::Decision => {
            out.push(asked_step(e, "Question", e.data["question"].as_str().unwrap_or_default(), width));
        }
        Kind::Permission => {
            out.push(asked_step(e, "Approval", &super::permission::shown_tool_title(&e.data, ""), width));
        }
        Kind::Notice => out.push(Line::from(vec![
            Span::styled(" · ", t.dim),
            Span::styled(truncate(&e.notice_text(), width.saturating_sub(4)), t.dim),
        ])),
        Kind::Other => {}
    }
}

/// A card that waited for the user: what it is (`kind`), what it asked and how it stands.
fn asked_step(e: &Entry, kind: &str, asked: &str, width: usize) -> Line<'static> {
    let t = theme();
    let stands = tr(match e.data["status"].as_str() {
        Some("answered") => "Answered",
        Some("expired") => "Expired",
        Some("cancelled") => "Cancelled",
        _ => "Waiting",
    });
    let kind = label(&tr(kind));
    let room = text_rest(&kind, width).saturating_sub(w(&stands) + 2);
    Line::from(vec![
        Span::styled(" ◆ ", t.amber),
        kind,
        Span::styled(truncate(asked, room), t.text),
        Span::styled(format!("  {stands}"), t.dim),
    ])
}

/// A message of the user's: a step's line, its text (cut to `width`) in the spans `spans_of` makes of it.
fn user_step(e: &Entry, width: usize, spans_of: impl FnOnce(String) -> Vec<Span<'static>>) -> Line<'static> {
    let you = label(&tr("You"));
    let text = truncate(&user_line(e), text_rest(&you, width));
    Line::from([Span::styled(" › ", theme().dim), you].into_iter().chain(spans_of(text)).collect::<Vec<_>>())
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

/// The text column: after a glyph and a kind of up to 8 cells.
const TEXT: usize = 12;

/// A step's kind, padded to the text column.
fn label(s: &str) -> Span<'static> {
    Span::styled(format!("{s}{} ", " ".repeat((TEXT - 4).saturating_sub(w(s)))), theme().secondary)
}

/// The room a step's text has after its glyph and its `label`, which a long word makes wider.
fn text_rest(label: &Span, width: usize) -> usize {
    width.saturating_sub(4 + label.width())
}

/// A thought or the bot's text: wrapped in full, else its first line.
fn push_text(out: &mut Vec<Line<'static>>, e: &Entry, width: usize, full: bool) {
    let t = theme();
    let (g, kind) = if e.kind == Kind::Thought {
        ("✱", tr("Thinking"))
    } else if e.is_final() {
        ("●", tr("Reply"))
    } else {
        ("✱", tr("Says"))
    };
    let kind = label(&kind);
    let s = if e.kind == Kind::Thought { t.dim } else { t.text };
    if full {
        let first = [Span::styled(format!(" {g} "), t.dim), kind];
        let rest = [Span::raw(" ".repeat(TEXT))];
        out.extend(md::wrap(&[Span::styled(e.text().trim().to_owned(), s)], width, &first, &rest));
    } else {
        let text = truncate(e.text().trim(), text_rest(&kind, width));
        out.push(Line::from(vec![Span::styled(format!(" {g} "), t.dim), kind, Span::styled(text, s)]));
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
    let kind = label(&match tool["title"].as_str() {
        Some(_) => source_label(tool),
        None => tr(tool_label(e.data["toolKind"].as_str().unwrap_or_default())),
    });
    let title = truncate(&super::permission::shown_tool_title(&e.data, "Tool"), text_rest(&kind, width));
    out.push(Line::from(vec![Span::styled(format!(" {g} "), gs), kind, Span::styled(title, t.text)]));
    if full || tool.is_object() {
        push_params(out, &e.data["input"], width, full);
    }
    if let Some(line) = subagent_line(&e.data) {
        let line = truncate(&line, width.saturating_sub(TEXT + 1));
        out.push(Line::from(Span::styled(format!("{}{line}", " ".repeat(TEXT)), t.dim)));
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
    out.push(Line::from(Span::styled(format!("   @@ +{start} @@"), t.dim)));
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
        let more = fill(&tr("{count} more lines"), &[("count", &(n - max).to_string())]);
        out.push(Line::from(Span::styled(format!("   … {more}"), t.dim)));
    }
}

/// A tool's output: its last `max` lines.
fn push_output(out: &mut Vec<Line<'static>>, output: &str, width: usize, max: usize) {
    let t = theme();
    let lines: Vec<&str> = output.trim_end().lines().collect();
    let skip = lines.len().saturating_sub(max);
    if skip > 0 {
        let earlier = fill(&tr("{count} more lines"), &[("count", &skip.to_string())]);
        out.push(Line::from(Span::styled(format!("           … {earlier}"), t.dim)));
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
