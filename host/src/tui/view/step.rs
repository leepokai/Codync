//! A step's rows, under the working line and on a thread's page: narration, a thought, a tool call, a plan.

use ratatui::text::{Line, Span};

use super::super::app::{App, Bot, Entry, Kind, subagent_line, tilde};
use super::super::l10n::tr;
use super::super::md::{self, truncate, width as w};
use super::style::{spin, theme};
use super::transcript::user_line;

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
        out.push(Line::from(Span::styled(format!("   … {} more lines", n - max), t.dim)));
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
