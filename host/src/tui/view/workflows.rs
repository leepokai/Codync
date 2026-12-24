//! The workflow list, outline, and run. No canvas.

use std::borrow::Cow;

use super::super::app::App;
use super::super::l10n::{fill, tr};
use super::super::manage::{
    Lane, WorkflowEdit, WorkflowPage, WorkflowSheet, add_kinds, feeds, field_rows, kind_name, step_rows, trigger_name,
};
use super::super::md::{truncate, width as w};
use super::{centered, frame_box, put, put_keys, restyle, rput, theme, u, when, when_future};
use crate::workflows::{EditMode, Graph, Node, NodeKind, STEP_NAMES, edit_mode, field_str, reading_order, step_ranks};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

pub(in crate::tui::view) fn workflows(buf: &mut Buffer, area: Rect, app: &App, sheet: &WorkflowSheet) {
    if sheet.versions.is_some() {
        versions(buf, area, sheet);
        return;
    }
    match &sheet.page {
        WorkflowPage::List => list(buf, area, sheet),
        WorkflowPage::Detail(detail) => detail_page(buf, area, app, sheet, detail),
        WorkflowPage::Edit(edit) => edit_page(buf, area, app, sheet, edit),
        WorkflowPage::Add(add) => add_page(buf, area, app, sheet, &add.edit, add.cursor),
        WorkflowPage::Run(run) => run_page(buf, area, sheet, run),
    }
}

fn versions(buf: &mut Buffer, area: Rect, sheet: &WorkflowSheet) {
    let t = theme();
    let inner = frame(buf, area, &tr("Versions"));
    let Some(items) = &sheet.versions else { return };
    if items.is_empty() {
        put(buf, inner.x, inner.y, inner.width, &tr("No versions yet"), t.secondary.patch(t.panel));
        return;
    }
    let rows = usize::from(inner.height.saturating_sub(2));
    let start = sheet.version_cursor.saturating_sub(rows.saturating_sub(1));
    for (y, (i, item)) in (inner.y..).zip(items.iter().enumerate().skip(start).take(rows)) {
        let base = hilite(buf, inner, y, i == sheet.version_cursor);
        let kind = match item["kind"].as_str().unwrap_or("") {
            "run" => tr("Before the run"),
            "restore" => tr("Before restoring"),
            _ => tr("Autosaved"),
        };
        put(buf, inner.x, y, inner.width, &kind, base);
    }
    let y = inner.y + inner.height.saturating_sub(1);
    put_keys(buf, inner.x, y, inner.width, "↵ bring back this version · esc back", t.dim.patch(t.panel));
}

fn list(buf: &mut Buffer, area: Rect, sheet: &WorkflowSheet) {
    let t = theme();
    let inner = frame(buf, area, &tr("Workflows"));
    match &sheet.list.items {
        None => {
            put(buf, inner.x, inner.y, inner.width, &tr("Loading…"), t.dim.patch(t.panel));
        }
        Some(items) if items.is_empty() => {
            put(buf, inner.x, inner.y, inner.width, &tr("No workflows yet"), t.secondary.patch(t.panel));
            put(buf, inner.x, inner.y + 1, inner.width, &tr("New workflow"), t.text.patch(t.panel));
        }
        Some(items) => {
            let rows = usize::from(inner.height.saturating_sub(3));
            let start = sheet.list.cursor.saturating_sub(rows.saturating_sub(1));
            for (y, (i, item)) in (inner.y..).zip(items.iter().enumerate().skip(start).take(rows)) {
                let base = hilite(buf, inner, y, i == sheet.list.cursor);
                let status = row_status(item);
                let running = item["running"].as_str().is_some_and(|running| !running.is_empty());
                let ended = item["lastRun"]["endedAt"].as_i64().filter(|_| !running);
                let line = match (status.is_empty(), ended) {
                    (true, _) => String::new(),
                    (false, Some(ms)) => format!("{} · {}", tr(status), when(ms)),
                    (false, None) => tr(status).into_owned(),
                };
                let reserved = u(w(&line) + 1);
                let title = item["title"].as_str().map_or_else(|| tr("Workflow"), Cow::Borrowed);
                let id = short_id(item["id"].as_str().unwrap_or(""));
                let room = inner.width.saturating_sub(reserved);
                let mut id_budget = u16::try_from(id.chars().count()).unwrap_or(0);
                id_budget = id_budget.min(room / 2).min(room.saturating_sub(10));
                if id_budget < 8 {
                    id_budget = 0;
                }
                let title_budget = room.saturating_sub(if id_budget == 0 { 0 } else { id_budget.saturating_add(2) });
                let end = put(buf, inner.x, y, title_budget, &title, t.bold.patch(base));
                if id_budget >= 8 {
                    let id_x = end.saturating_add(2);
                    let id_max = inner.x.saturating_add(room).saturating_sub(id_x);
                    if id_max >= 8 {
                        put(buf, id_x, y, id_max, &truncate(&id, usize::from(id_max)), t.dim.patch(base));
                    }
                }
                if !line.is_empty() {
                    rput(buf, inner.right(), y, &line, t.secondary.patch(base));
                }
            }
        }
    }
    note(buf, inner, sheet, "j/k move · ↵ open · n new · r run · e edit · d delete · p pause · esc close");
}

fn detail_page(
    buf: &mut Buffer,
    area: Rect,
    app: &App,
    sheet: &WorkflowSheet,
    detail: &super::super::manage::WorkflowDetail,
) {
    let t = theme();
    let name = detail.body.as_ref().and_then(|b| b["title"].as_str()).map_or_else(|| tr("Workflow"), Cow::Borrowed);
    let title = format!("{name} · {}", short_id(&detail.id));
    let inner = frame(buf, area, &title);
    let running = detail.body.as_ref().and_then(|b| b["running"].as_str()).is_some_and(open_status);
    let action = if running { tr("Stop") } else { tr("Run now") };
    put(buf, inner.x, inner.y, inner.width / 2, action.as_ref(), t.bold.patch(t.panel));
    put(buf, inner.x + inner.width / 2, inner.y, inner.width / 2, &tr("Edit"), t.text.patch(t.panel));
    let mut y = inner.y + 2;
    if let Some(graph) = &detail.graph {
        let rows = step_rows(graph);
        let numbers = step_numbers(graph);
        let ranks = step_ranks(graph);
        let room = usize::from(inner.height.saturating_sub(6));
        let start = detail.cursor.saturating_sub(room.saturating_sub(1));
        for (i, row) in rows.iter().enumerate().skip(start).take(room) {
            if y >= inner.bottom().saturating_sub(4) {
                break;
            }
            let Some(node) = graph.nodes.iter().find(|n| n.id == row.id) else { continue };
            let base = hilite(buf, inner, y, i == detail.cursor);
            let name = step_name(app, node);
            let parents = parent_numbers(graph, &node.id, &numbers);
            let mine = numbers.iter().find(|(id, _)| id == &node.id).map(|(_, number)| number.to_string());
            let rank = ranks.iter().position(|rank| rank.iter().any(|id| id == &node.id)).unwrap_or(0);
            let pad = if sheet.lines { u16::try_from(rank.saturating_mul(2)).unwrap_or(0) } else { 0 };
            let x = inner.x.saturating_add(pad);
            if pad > 0 {
                put(buf, inner.x.saturating_add(pad.saturating_sub(2)), y, 2, "└", t.dim.patch(base));
            }
            let name_width = inner.width.saturating_sub(pad.saturating_add(16));
            put(buf, x, y, 3, mine.as_deref().unwrap_or(""), t.bold.patch(base));
            put(buf, x + 4, y, 12, &tr(kind_name(node.kind)), t.dim.patch(base));
            put(buf, x + 16, y, name_width, &truncate(&name, usize::from(name_width)), t.text.patch(base));
            y += 1;
            let summary = step_summary(app, graph, node, row.lane);
            if !summary.is_empty() && y < inner.bottom().saturating_sub(2) {
                put(
                    buf,
                    x + 16,
                    y,
                    inner.width.saturating_sub(pad.saturating_add(16)),
                    &truncate(&summary, usize::from(inner.width.saturating_sub(16))),
                    t.secondary.patch(t.panel),
                );
                y += 1;
            }
            if !parents.is_empty() && y < inner.bottom().saturating_sub(2) {
                let sources = source_line(&parents);
                put(
                    buf,
                    x + 16,
                    y,
                    inner.width.saturating_sub(pad.saturating_add(16)),
                    &truncate(&sources, usize::from(inner.width.saturating_sub(pad.saturating_add(16)))),
                    t.dim.patch(t.panel),
                );
                y += 1;
            }
        }
    } else {
        put(buf, inner.x, y, inner.width, &tr("Loading…"), t.dim.patch(t.panel));
    }
    if let Some(body) = &detail.body {
        if let Some(last) = body.get("lastRun").filter(|value| !value.is_null()) {
            let number = last["number"].as_i64().unwrap_or(0);
            let status = status_word(last["status"].as_str().unwrap_or(""));
            let line = format!("{} · {}", run_title(number), tr(status));
            put(
                buf,
                inner.x,
                inner.bottom() - 3,
                inner.width,
                &truncate(&line, usize::from(inner.width)),
                t.text.patch(t.panel),
            );
        }
        let revision = body["revision"].as_i64().unwrap_or(0);
        let saved = body["updatedAt"].as_i64().map(when).unwrap_or_default();
        let values = [("revision", revision.to_string()), ("time", saved)];
        let line =
            fill(&tr("Version {revision} · Saved {time}"), &values.each_ref().map(|(name, v)| (*name, v.as_str())));
        put(buf, inner.x, inner.bottom() - 2, inner.width, &line, t.dim.patch(t.panel));
    }
    let keys = if running {
        "j/k step · m mode · r run · s stop · e edit · d delete · p pause · ↵ last run · esc back"
    } else {
        "j/k step · m mode · r run · e edit · d delete · p pause · ↵ last run · esc back"
    };
    note(buf, inner, sheet, keys);
}

fn edit_page(buf: &mut Buffer, area: Rect, app: &App, sheet: &WorkflowSheet, edit: &WorkflowEdit) {
    let t = theme();
    let title =
        if edit.id.is_empty() { edit.title.clone() } else { format!("{} · {}", edit.title, short_id(&edit.id)) };
    let inner = frame(buf, area, &title);
    let mode = edit_mode(&edit.graph, &edit.source);
    let mut y = inner.y;
    if mode == EditMode::Fields {
        let line = tr("This workflow was arranged on a computer. You can edit each step's settings.");
        put(
            buf,
            inner.x,
            y,
            inner.width,
            &truncate(line.as_ref(), usize::from(inner.width)),
            t.secondary.patch(t.panel),
        );
        y += 2;
    } else if mode == EditMode::Script {
        let line = tr("This workflow is a script. You can change its trigger. The steps appear when it runs.");
        put(
            buf,
            inner.x,
            y,
            inner.width,
            &truncate(line.as_ref(), usize::from(inner.width)),
            t.secondary.patch(t.panel),
        );
        y += 1;
        for phase in &edit.phases {
            if y + 1 >= inner.bottom().saturating_sub(2) {
                break;
            }
            put(buf, inner.x, y, inner.width, &truncate(phase, usize::from(inner.width)), t.text.patch(t.panel));
            y += 1;
        }
        y += 1;
    } else if mode == EditMode::ReadOnly {
        let line = tr("Update Codync on this computer to edit this workflow.");
        put(
            buf,
            inner.x,
            y,
            inner.width,
            &truncate(line.as_ref(), usize::from(inner.width)),
            t.secondary.patch(t.panel),
        );
        y += 2;
    }
    let rows = step_rows(&edit.graph);
    let fields = field_rows(app, edit);
    let label_w = u(fields.iter().map(|(label, _)| w(&tr(label))).max().unwrap_or(0) + 2).max(10);
    let used = y.saturating_sub(inner.y).saturating_add(4);
    let room = usize::from(inner.height.saturating_sub(used));
    let start = edit.cursor.saturating_sub(room.saturating_sub(1));
    for (i, row) in rows.iter().enumerate().skip(start).take(room.max(1)) {
        if y + 1 >= inner.bottom().saturating_sub(2) {
            break;
        }
        let Some(node) = edit.graph.nodes.iter().find(|n| n.id == row.id) else { continue };
        let sel = i == edit.cursor;
        let base = hilite(buf, inner, y, sel);
        let prefix = lane_prefix(row.lane);
        let name = step_name(app, node);
        put(buf, inner.x, y, inner.width, &format!("{prefix}{name}"), if sel { t.bold } else { t.text }.patch(base));
        y += 1;
        if sel {
            for (f, (label, value)) in fields.iter().enumerate() {
                if y >= inner.bottom().saturating_sub(2) {
                    break;
                }
                let on = f == edit.field;
                put(buf, inner.x + 2, y, label_w, &tr(label), if on { t.bold } else { t.dim }.patch(t.panel));
                let shown = if on && edit.text_field() { edit.text.text.as_str() } else { value.as_str() };
                let room = inner.width.saturating_sub(label_w + 2);
                let shown = truncate(shown, usize::from(room));
                put(buf, inner.x + 2 + label_w, y, room, &shown, t.text.patch(t.panel));
                y += 1;
            }
            if node.kind == NodeKind::Prompt && !feeds(&edit.graph, &node.id) {
                let line = tr("This prompt doesn't feed a step");
                put(
                    buf,
                    inner.x + 2,
                    y,
                    inner.width.saturating_sub(2),
                    &truncate(line.as_ref(), usize::from(inner.width.saturating_sub(2))),
                    t.secondary.patch(t.panel),
                );
                y += 1;
            }
        }
    }
    let keys = match mode {
        EditMode::Outline => "j/k step · space next · [/] reorder · a add · x delete · ←→ change · esc back",
        EditMode::Fields => "j/k step · space next · ←→ change · esc back",
        EditMode::ReadOnly => "j/k step · esc back",
        EditMode::Script => "space next · esc back",
    };
    note(buf, inner, sheet, keys);
}

fn add_page(buf: &mut Buffer, area: Rect, app: &App, sheet: &WorkflowSheet, edit: &WorkflowEdit, cursor: usize) {
    let t = theme();
    let inner = frame(buf, area, &tr("New workflow"));
    let has = crate::workflows::outline_of(&edit.graph).is_some_and(|o| o.condition.is_some());
    let mut y = inner.y;
    for (i, kind) in add_kinds().iter().enumerate() {
        let base = hilite(buf, inner, y, i == cursor);
        put(buf, inner.x, y, inner.width, &tr(kind_name(*kind)), t.text.patch(base));
        if *kind == NodeKind::Condition && has {
            y += 1;
            let line = tr("This workflow already has a condition");
            put(buf, inner.x + 2, y, inner.width.saturating_sub(2), line.as_ref(), t.secondary.patch(t.panel));
        }
        y += 1;
    }
    let _ = app;
    note(buf, inner, sheet, "j/k move · ↵ add · esc back");
}

fn status_face(status: &str) -> ratatui::style::Style {
    let t = theme();
    match status {
        "done" => t.green,
        "failed" => t.red,
        "approval" => t.amber,
        "running" | "stopping" => t.bold,
        _ => t.secondary,
    }
}

/// A run step's title: the computer's own name for it in the terminal's language, someone's own words as they are.
fn run_step_name(title: &str) -> Cow<'_, str> {
    if STEP_NAMES.contains(&title) { tr(title) } else { title.into() }
}

fn run_page(buf: &mut Buffer, area: Rect, sheet: &WorkflowSheet, page: &super::super::manage::WorkflowRun) {
    let t = theme();
    let number = page.run.as_ref().and_then(|r| r["number"].as_i64()).unwrap_or(0);
    let inner = frame(buf, area, &run_title(number));
    let Some(run) = &page.run else {
        put(buf, inner.x, inner.y, inner.width, &tr("Loading…"), t.dim.patch(t.panel));
        note(buf, inner, sheet, "esc back");
        return;
    };
    let status = tr(status_word(run["status"].as_str().unwrap_or("")));
    let sub = match run["status"].as_str() {
        Some("done") => {
            let time = run["endedAt"].as_i64().map(when).unwrap_or_default();
            let dur = match (run["startedAt"].as_i64(), run["endedAt"].as_i64()) {
                (Some(start), Some(end)) => format!("{}s", ((end - start) / 1000).max(0)),
                _ => String::new(),
            };
            format!("{status} · {time} · {dur}")
        }
        _ => status.into_owned(),
    };
    put(buf, inner.x, inner.y, inner.width, &sub, status_face(run["status"].as_str().unwrap_or("")).patch(t.panel));
    if let Some(progress) = progress(run) {
        rput(buf, inner.right(), inner.y, &progress, t.dim.patch(t.panel));
    }
    let steps = run["steps"].as_array().map_or(&[][..], Vec::as_slice);
    let room = usize::from(inner.height.saturating_sub(4));
    let start = page.cursor.saturating_sub(room.saturating_sub(1));
    let mut y = inner.y + 2;
    for (i, step) in steps.iter().enumerate().skip(start).take(room) {
        if y >= inner.bottom().saturating_sub(1) {
            break;
        }
        let base = hilite(buf, inner, y, i == page.cursor);
        let name = run_step_name(step["title"].as_str().unwrap_or(""));
        put(buf, inner.x, y, inner.width.saturating_sub(14), &name, t.text.patch(base));
        let face = status_face(step["status"].as_str().unwrap_or(""));
        rput(buf, inner.right(), y, &tr(status_word(step["status"].as_str().unwrap_or(""))), face.patch(base));
        y += 1;
        let open = i == page.cursor && page.output;
        let preview = if open {
            ""
        } else {
            step["output"].as_str().and_then(|text| text.lines().next().map(str::trim)).unwrap_or("")
        };
        if !preview.is_empty() && y < inner.bottom().saturating_sub(1) {
            put(
                buf,
                inner.x + 2,
                y,
                inner.width.saturating_sub(2),
                &truncate(preview, usize::from(inner.width.saturating_sub(2))),
                t.secondary.patch(t.panel),
            );
            y += 1;
        }
        if open {
            let output = step["output"].as_str().map(Cow::Borrowed);
            let body = output.or_else(|| step["error"].as_str().map(tr)).unwrap_or_default();
            if !body.is_empty() && y < inner.bottom().saturating_sub(1) {
                put(
                    buf,
                    inner.x + 2,
                    y,
                    inner.width.saturating_sub(2),
                    &truncate(&body, usize::from(inner.width.saturating_sub(2))),
                    t.secondary.patch(t.panel),
                );
                y += 1;
            }
        }
    }
    note(buf, inner, sheet, "j/k step · ↵ output · y approve · u reject · s stop · r try again · esc back");
}

fn frame(buf: &mut Buffer, area: Rect, title: &str) -> Rect {
    let t = theme();
    let r = centered(area, area.width.saturating_sub(4).min(88), area.height.saturating_sub(2).min(32));
    frame_box(buf, r, t.text, t.panel, Some((title, t.text)))
}

fn hilite(buf: &mut Buffer, inner: Rect, y: u16, sel: bool) -> ratatui::style::Style {
    let t = theme();
    if sel {
        restyle(buf, Rect::new(inner.x.saturating_sub(1), y, inner.width.saturating_add(2), 1), t.sel);
        t.sel
    } else {
        t.panel
    }
}

fn note(buf: &mut Buffer, inner: Rect, sheet: &WorkflowSheet, keys: &str) {
    let t = theme();
    let by = inner.bottom() - 1;
    if let Some(text) = sheet.error.as_deref().or(sheet.notice.as_deref()) {
        let shown = tr(text);
        put(
            buf,
            inner.x,
            by.saturating_sub(1),
            inner.width,
            &truncate(shown.as_ref(), usize::from(inner.width)),
            if sheet.error.is_some() { t.red } else { t.secondary }.patch(t.panel),
        );
    }
    put_keys(buf, inner.x, by, inner.width, keys, t.dim.patch(t.panel));
}

fn row_status(item: &serde_json::Value) -> &'static str {
    let status = item["running"].as_str().filter(|s| !s.is_empty()).or(item["lastRun"]["status"].as_str());
    status.map(status_word).unwrap_or_default()
}

fn status_word(status: &str) -> &'static str {
    match status {
        "running" | "stopping" => "Running",
        "approval" => "Needs you",
        "done" => "Done",
        "failed" => "Failed",
        "stopped" => "Stopped",
        "skipped" => "Skipped",
        _ => "",
    }
}

fn open_status(status: &str) -> bool {
    matches!(status, "running" | "approval" | "stopping")
}

fn step_name(app: &App, node: &Node) -> String {
    match node.kind {
        NodeKind::Trigger => trigger_name(node).into_owned(),
        NodeKind::Prompt => first_line(field_str(&node.fields, "text")).unwrap_or_else(|| tr("Prompt").into_owned()),
        NodeKind::Agent => bot_name(app, field_str(&node.fields, "botId")).unwrap_or_else(|| tr("Agent").into_owned()),
        NodeKind::Condition => tr("Condition").into_owned(),
        NodeKind::Approval => {
            first_line(field_str(&node.fields, "question")).unwrap_or_else(|| tr("Approval").into_owned())
        }
        NodeKind::Output if field_str(&node.fields, "target") == Some("chat") => {
            bot_name(app, field_str(&node.fields, "botId")).unwrap_or_else(|| tr("Choose a bot").into_owned())
        }
        NodeKind::Output => tr("Notification").into_owned(),
        _ => tr("Note").into_owned(),
    }
}

fn step_numbers(graph: &Graph) -> Vec<(String, usize)> {
    let mut numbers = Vec::new();
    for id in reading_order(graph) {
        let Some(node) = graph.nodes.iter().find(|node| node.id == id) else { continue };
        if node.kind == NodeKind::Trigger || node.kind.is_annotation() {
            continue;
        }
        numbers.push((id, numbers.len() + 1));
    }
    numbers
}

fn run_title(number: i64) -> String {
    fill(&tr("Run {number}"), &[("number", &number.to_string())])
}

fn short_id(id: &str) -> String {
    id.chars().take(8).collect()
}

fn parent_numbers(graph: &Graph, id: &str, numbers: &[(String, usize)]) -> Vec<usize> {
    let mut seen = Vec::new();
    let mut marks = Vec::new();
    for edge in &graph.edges {
        if edge.to != id || seen.iter().any(|from: &String| from == &edge.from) {
            continue;
        }
        seen.push(edge.from.clone());
        if let Some((_, number)) = numbers.iter().find(|(node, _)| node == &edge.from) {
            marks.push(*number);
        }
    }
    marks
}

fn source_line(parents: &[usize]) -> String {
    parents
        .iter()
        .map(|number| fill(&tr("From step {number}"), &[("number", &number.to_string())]))
        .collect::<Vec<_>>()
        .join("  ")
}

fn step_summary(app: &App, graph: &Graph, node: &Node, lane: Lane) -> String {
    let body = match node.kind {
        NodeKind::Trigger if field_str(&node.fields, "trigger") == Some("schedule") => next_run(node),
        NodeKind::Trigger => trigger_name(node).into_owned(),
        NodeKind::Agent => first_line(field_str(&node.fields, "task")).unwrap_or_else(|| {
            if bot_name(app, field_str(&node.fields, "botId")).is_some() {
                tr("Do this step with the input.").into_owned()
            } else {
                tr("Choose a bot").into_owned()
            }
        }),
        NodeKind::Output if field_str(&node.fields, "target") == Some("chat") => {
            bot_name(app, field_str(&node.fields, "botId")).unwrap_or_else(|| tr("Choose a bot").into_owned())
        }
        NodeKind::Output => tr("Notification").into_owned(),
        NodeKind::Prompt if !feeds(graph, &node.id) => tr("This prompt doesn't feed a step").into_owned(),
        _ => String::new(),
    };
    if body.is_empty() { body } else { format!("{}{body}", lane_prefix(lane)) }
}

fn bot_name(app: &App, id: Option<&str>) -> Option<String> {
    id.and_then(|id| app.bots.get(id)).map(|b| b.name.clone())
}

fn first_line(text: Option<&str>) -> Option<String> {
    let text = text.map(str::trim).filter(|t| !t.is_empty())?;
    text.lines().next().map(str::to_owned)
}

/// The path of a condition a step is on, before its name: "Yes · ".
fn lane_prefix(lane: Lane) -> String {
    let path = match lane {
        Lane::Yes => tr("Yes"),
        Lane::No => tr("No"),
        Lane::After => tr("Then"),
        Lane::Trigger | Lane::Main | Lane::Condition | Lane::Loose => return String::new(),
    };
    format!("{path} · ")
}

fn next_run(node: &Node) -> String {
    node.schedule
        .as_ref()
        .and_then(|trigger| trigger.next(crate::store::now_ms()).ok().flatten())
        .map_or_else(|| tr("Schedule").into_owned(), when_future)
}

fn progress(run: &serde_json::Value) -> Option<String> {
    let steps = run["steps"].as_array()?;
    let graph = run["graph"].as_object();
    let total = graph.and_then(|g| g.get("nodes")).and_then(|n| n.as_array()).map_or(steps.len(), |nodes| {
        nodes.iter().filter(|n| !matches!(n["kind"].as_str(), Some("text" | "note" | "shape"))).count()
    });
    let done = steps
        .iter()
        .filter(|s| matches!(s["status"].as_str(), Some("done" | "failed" | "skipped" | "stopped")))
        .count();
    Some(format!("{done}/{total}"))
}

#[cfg(test)]
mod tests {
    use super::super::super::app::{Overlay, screen, test_app};
    use super::super::super::l10n::set_language;
    use super::super::super::manage::{WorkflowDetail, WorkflowRun};
    use super::*;
    use crate::routines::Trigger;
    use crate::workflows::default_graph;

    /// What a window shows of the page, a wide letter's second cell left out.
    fn shown(page: WorkflowPage) -> String {
        let mut app = test_app();
        app.host_version = "1".into();
        app.workflows = true;
        app.open_workflows();
        let Some(Overlay::Workflows(mut sheet)) = app.overlays.pop() else { panic!("the workflows are open") };
        sheet.page = page;
        let area = Rect::new(0, 0, 90, 24);
        screen(area, |buf| workflows(buf, area, &app, &sheet)).concat().replace(' ', "")
    }

    #[test]
    fn a_schedule_says_when_it_runs_next() {
        let at = crate::store::now_ms() + 3 * 3_600_000;
        let step = serde_json::json!({"id": "t", "kind": "trigger", "at": {"x": 0, "y": 0}, "fields": {}});
        let mut node: Node = serde_json::from_value(step).unwrap();
        assert_eq!(next_run(&node), "Schedule");
        node.schedule = Some(Trigger::Once { at });
        assert_eq!(next_run(&node), when_future(at), "the time, not “now”");
    }

    #[tokio::test]
    async fn a_step_that_starts_on_a_schedule_is_not_called_manual() {
        let mut graph = default_graph();
        graph.nodes[0].fields.insert("trigger".into(), "schedule".into());
        let detail = WorkflowDetail { graph: Some(graph), ..WorkflowDetail::pending("w".into()) };
        let shown = shown(WorkflowPage::Detail(Box::new(detail)));
        assert!(shown.contains("Trigger") && shown.contains("Schedule"), "{shown}");
        assert!(!shown.contains("Manual"), "{shown}");
    }

    #[tokio::test]
    async fn a_run_names_its_steps_in_the_terminals_language() {
        set_language("zh-Hant");
        let steps = serde_json::json!([
            {"title": "Schedule", "status": "done"},
            {"title": "Settings", "status": "done"},
            {"title": "Send the report?", "status": "approval"},
        ]);
        let shown = shown(WorkflowPage::Run(Box::new(WorkflowRun {
            workflow: "w".into(),
            run: Some(serde_json::json!({"number": 1, "status": "approval", "steps": steps})),
            cursor: 0,
            output: false,
        })));
        assert!(shown.contains("日程"), "{shown}");
        let own = shown.contains("Settings") && shown.contains("Sendthereport?");
        assert!(own, "someone's own words stay as written, also where a phrase says the same: {shown}");
    }
}
