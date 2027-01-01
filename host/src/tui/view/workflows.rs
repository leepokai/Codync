//! The workflow list, outline, and run. No canvas.

use std::borrow::Cow;

use super::super::app::App;
use super::super::l10n::{fill, tr};
use super::super::manage::{
    Lane, Scroll, WorkflowEdit, WorkflowPage, WorkflowSheet, add_kinds, feeds, field_rows, kind_name, step_rows,
    trigger_name,
};
use super::super::md::width as w;
use super::buffer::{paged, side_by_side, text_lines};
use super::foot::key_lines;
use super::overlay::input_line;
use super::{centered, frame_box, keys_foot, put, put_text, restyle, rput, theme, u, when, when_future, window};
use crate::workflows::{EditMode, Graph, Node, NodeKind, STEP_NAMES, edit_mode, field_str, reading_order, step_ranks};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

/// The room a step's name keeps beside its kind; with less it goes under it.
const NAME: u16 = 24;

pub(in crate::tui::view) fn workflows(buf: &mut Buffer, area: Rect, app: &App, sheet: &WorkflowSheet) {
    if let Some(files) = &sheet.files {
        let inner = frame(buf, area, &tr("Files"));
        let path =
            |item: &serde_json::Value| item["path"].as_str().or(item["file"].as_str()).unwrap_or_default().to_owned();
        if let Some(preview) = &files.preview {
            let keys = if preview["changed"] == false {
                "↑↓ scroll · ↵ open · esc back"
            } else {
                "↑↓ scroll · a approve · esc back"
            };
            let inner = foot(buf, inner, sheet, None, keys);
            let mut text = path(&files.items[files.cursor]);
            text.push('\n');
            text.push_str(preview["script"].as_str().unwrap_or_default());
            if !preview["graph"].is_null() {
                text.push('\n');
                text.push_str(&preview["graph"].to_string());
            }
            let rows: Vec<_> = text.lines().flat_map(|line| text_lines(line, inner.width, usize::MAX)).collect();
            files.scroll.max.set(rows.len().saturating_sub(usize::from(inner.height)));
            files.scroll.page.set(usize::from(inner.height));
            let skip = files.scroll.at();
            for (y, line) in (inner.y..inner.bottom()).zip(rows.iter().skip(skip)) {
                put(buf, inner.x, y, inner.width, line, theme().panel);
            }
        } else {
            let inner = foot(buf, inner, sheet, None, "↑↓ move · ↵ review · esc back");
            let skip = window(files.cursor, usize::from(inner.height));
            for (y, (i, item)) in (inner.y..inner.bottom()).zip(files.items.iter().enumerate().skip(skip)) {
                let style = hilite(buf, inner, y, i == files.cursor);
                put(buf, inner.x, y, inner.width, &path(item), style);
            }
            if files.items.is_empty() && files.pending.is_none() && sheet.error.is_none() && inner.height > 0 {
                put(buf, inner.x, inner.y, inner.width, &tr("No workflows yet"), theme().panel);
            }
        }
        return;
    }
    if let Some(r) = &sheet.review {
        let t = theme();
        if let Some((field, editor)) = &r.setting {
            let label = match *field {
                "modelNames" => "Model",
                "stepsAtOnce" => "Steps at once",
                _ => "Workflow",
            };
            let inner = frame(buf, area, &tr(label));
            let inner = foot(buf, inner, sheet, None, "↵ save · esc back");
            if inner.height > 0 {
                input_line(buf, inner, inner.y, editor, "", true, false);
            }
            return;
        }
        let inner = frame(buf, area, &tr("Review"));
        let inner = foot(
            buf,
            inner,
            sheet,
            None,
            "←→ bot · i input · v script · o workflow · m model · c steps at once · ↑↓ scroll · 1 once · a always · esc back",
        );
        let mut lines =
            vec![format!("{} · {}", tr("Bot"), r.bots[r.selected].0), format!("{} · {}", tr("Input"), r.args.text)];
        if let Some(v) = &r.reply {
            lines.push(v["file"].as_str().unwrap_or_default().to_owned());
            lines.extend(v["children"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)));
            if r.script {
                lines.extend(v["script"].as_str().unwrap_or_default().lines().map(str::to_owned));
            } else if let Some(steps) = v["steps"].as_array() {
                for s in steps {
                    let chain = s["chain"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|c| {
                            format!(
                                "{} {}",
                                c["harness"].as_str().unwrap_or_default(),
                                c["model"].as_str().unwrap_or_default()
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(" → ");
                    lines.push(format!("{} · {chain}", s["label"].as_str().or(s["bot"].as_str()).unwrap_or_default()));
                }
            }
        }
        let rows: Vec<_> = lines.iter().flat_map(|s| text_lines(s, inner.width, 256)).collect();
        let skip = r.offset.min(rows.len().saturating_sub(usize::from(inner.height)));
        for (y, row) in (inner.y..inner.bottom()).zip(rows.iter().skip(skip)) {
            put(buf, inner.x, y, inner.width, row, t.panel);
        }
        if r.editing && inner.height > 0 {
            input_line(buf, inner, inner.y, &r.args, "", true, false);
        }
        return;
    }
    if sheet.versions.is_some() {
        versions(buf, area, sheet);
        return;
    }
    match &sheet.page {
        WorkflowPage::List => list(buf, area, app, sheet),
        WorkflowPage::Detail(detail) => detail_page(buf, area, app, sheet, detail),
        WorkflowPage::Edit(edit) => edit_page(buf, area, app, sheet, edit),
        WorkflowPage::Add(add) => add_page(buf, area, sheet, &add.edit, add.cursor),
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
    let inner = keys_foot(buf, inner, None, "↵ bring back this version · esc back");
    let rows = usize::from(inner.height);
    for (y, (i, item)) in (inner.y..).zip(items.iter().enumerate().skip(window(sheet.version_cursor, rows)).take(rows))
    {
        let base = hilite(buf, inner, y, i == sheet.version_cursor);
        let kind = match item["kind"].as_str().unwrap_or("") {
            "run" => tr("Before the run"),
            "restore" => tr("Before restoring"),
            _ => tr("Autosaved"),
        };
        put(buf, inner.x, y, inner.width, &kind, base);
    }
}

/// How a workflow's last run ended or stands, on the right of its row.
fn row_state(item: &serde_json::Value) -> String {
    let status = row_status(item);
    let running = item["running"].as_str().is_some_and(|running| !running.is_empty());
    match (status.is_empty(), item["lastRun"]["endedAt"].as_i64().filter(|_| !running)) {
        (true, _) => String::new(),
        (false, Some(ms)) => format!("{} · {}", tr(status), when(ms)),
        (false, None) => tr(status).into_owned(),
    }
}

fn list(buf: &mut Buffer, area: Rect, app: &App, sheet: &WorkflowSheet) {
    let t = theme();
    let inner = frame(buf, area, &tr("Workflows"));
    let title = |item: &serde_json::Value| {
        let mut name = item["title"].as_str().map_or_else(|| tr("Workflow").into_owned(), str::to_owned);
        if let Some(location) = item.get("location") {
            name.push_str(" · ");
            name.push_str(location["project"].as_str().unwrap_or(&tr("This computer")));
        }
        name
    };
    let picked = sheet.list.items.as_ref().and_then(|items| items.get(sheet.list.cursor));
    let cut = picked.filter(|item| w(&title(item)) + 2 + w(&row_state(item)) > usize::from(inner.width)).map(title);
    let keys = if picked.is_some_and(|r| r["id"].as_str().is_some_and(|id| id.starts_with("claude:"))) {
        "Read only"
    } else if !app.has_workflow_files() {
        "j/k move · ↵ open · n new · r run · e edit · d delete · p pause · esc close"
    } else {
        "j/k move · ↵ open · f files · n new · r run · e edit · d delete · p pause · esc close"
    };
    let inner = foot(buf, inner, sheet, cut.as_deref(), keys);
    match &sheet.list.items {
        None => {
            put(buf, inner.x, inner.y, inner.width, &tr("Loading…"), t.dim.patch(t.panel));
        }
        Some(items) if items.is_empty() => {
            put(buf, inner.x, inner.y, inner.width, &tr("No workflows yet"), t.secondary.patch(t.panel));
            put(buf, inner.x, inner.y + 1, inner.width, &tr("New workflow"), t.text.patch(t.panel));
        }
        Some(items) => {
            let rows = usize::from(inner.height);
            let shown = items.iter().enumerate().skip(window(sheet.list.cursor, rows)).take(rows);
            for (y, (i, item)) in (inner.y..).zip(shown) {
                let base = hilite(buf, inner, y, i == sheet.list.cursor);
                let state = row_state(item);
                let end = rput(buf, inner.x + 8, inner.right(), y, &state, t.secondary.patch(base));
                let end = if state.is_empty() { end } else { end - 2 };
                let x = put(buf, inner.x, y, end - inner.x, &title(item), t.bold.patch(base)) + 2;
                // Its ID only where all of it fits.
                let id = short_id(item["id"].as_str().unwrap_or(""));
                if usize::from(end.saturating_sub(x)) >= w(&id) {
                    put(buf, x, y, end - x, &id, t.dim.patch(base));
                }
            }
        }
    }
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
    let mut title = format!("{name} · {}", short_id(&detail.id));
    if let Some(location) = detail.body.as_ref().and_then(|item| item.get("location")) {
        title.push_str(" · ");
        title.push_str(location["project"].as_str().unwrap_or(&tr("This computer")));
    }
    let inner = frame(buf, area, &title);
    let running = detail.body.as_ref().and_then(|b| b["running"].as_str()).is_some_and(open_status);
    let shown = detail.preview.as_ref().or(detail.graph.as_ref());
    let rows = shown.map(step_rows).unwrap_or_default();
    let kind_of =
        |id: &str| shown.into_iter().flat_map(|g| &g.nodes).find(|n| n.id == id).map(|n| tr(kind_name(n.kind)));
    // As lines, a step stands two cells further in than the one that feeds it.
    let ranks = shown.filter(|_| sheet.lines).map(step_ranks).unwrap_or_default();
    let pad = |id: &str| 2 * u(ranks.iter().position(|rank| rank.iter().any(|one| one == id)).unwrap_or(0));
    // A number, the kind's column, then what the step is.
    let kind_w = u(rows.iter().filter_map(|row| kind_of(&row.id)).map(|kind| w(&kind)).max().unwrap_or_default());
    let under = inner.width < 4 + kind_w + 2 + 2 * u(ranks.len()) + NAME;
    let name_at = if under { 4 } else { 4 + kind_w + 2 };
    let picked = shown.zip(rows.get(detail.cursor));
    let picked = picked.and_then(|(graph, row)| graph.nodes.iter().find(|n| n.id == row.id));
    let cut = picked.map(|n| (step_name(app, n), inner.width.saturating_sub(name_at + pad(&n.id))));
    let picked = cut.filter(|(name, room)| w(name) > usize::from(*room)).map(|(name, _)| name);
    let keys = if running {
        "j/k step · m mode · r run · s stop · e edit · d delete · p pause · ↵ last run · esc back"
    } else {
        "j/k step · m mode · r run · e edit · d delete · p pause · ↵ last run · esc back"
    };
    let inner = foot(buf, inner, sheet, picked.as_deref(), keys);
    let action = tr(if running { "Stop" } else { "Run now" });
    let actions = [(action.into_owned(), t.bold.patch(t.panel)), (tr("Edit").into_owned(), t.text.patch(t.panel))];
    side_by_side(buf, inner, 3, &actions, 0);
    // The last run and the version have the two lines at the bottom; in a short window the steps have them.
    let short = inner.height < 10;
    let (above, below) = if short { (1, 0) } else { (2, 3) };
    let steps = Rect { y: inner.y + above, height: inner.height.saturating_sub(above + below), ..inner };
    if let Some(graph) = shown {
        let numbers = step_numbers(graph);
        paged(buf, steps, &detail.scroll, |buf, r| {
            let (mut y, mut on) = (r.y, r.y..r.y);
            for (i, row) in rows.iter().enumerate() {
                let Some(node) = graph.nodes.iter().find(|n| n.id == row.id) else { continue };
                let (top, chosen, pad) = (y, i == detail.cursor, pad(&node.id));
                let base = hilite(buf, r, y, chosen);
                if pad > 0 {
                    put(buf, r.x + pad - 2, y, 2, "└", t.dim.patch(base));
                }
                let x = r.x + pad;
                let mine = numbers.iter().find(|(id, _)| id == &node.id).map(|(_, number)| number.to_string());
                put(buf, x, y, 3, mine.as_deref().unwrap_or(""), t.bold.patch(base));
                put(buf, x + 4, y, r.right().saturating_sub(x + 4), &tr(kind_name(node.kind)), t.dim.patch(base));
                if under {
                    y += 1;
                    hilite(buf, r, y, chosen);
                }
                let x = x + name_at;
                let width = r.right().saturating_sub(x);
                put(buf, x, y, width, &step_name(app, node), t.text.patch(base));
                y += 1;
                let does = text_lines(&step_summary(app, graph, node, row.lane), width, 2);
                let from = key_lines(&source_line(&parent_numbers(graph, &node.id, &numbers)), width);
                let does = does.into_iter().map(|line| (line, t.secondary));
                for (line, style) in does.chain(from.into_iter().map(|line| (line, t.dim))) {
                    if !line.is_empty() {
                        put(buf, x, y, width, &line, style.patch(t.panel));
                        y += 1;
                    }
                }
                if chosen {
                    on = top..y;
                }
            }
            (on, y)
        });
    } else {
        put(buf, steps.x, steps.y, steps.width, &tr("Loading…"), t.dim.patch(t.panel));
    }
    if let Some(body) = detail.body.as_ref().filter(|_| !short) {
        if let Some(last) = body.get("lastRun").filter(|value| !value.is_null()) {
            let number = last["number"].as_i64().unwrap_or(0);
            let status = status_word(last["status"].as_str().unwrap_or(""));
            let line = format!("{} · {}", run_title(number), tr(status));
            put(buf, inner.x, inner.bottom() - 2, inner.width, &line, t.text.patch(t.panel));
        }
        let revision = body["revision"].as_i64().unwrap_or(0);
        let saved = body["updatedAt"].as_i64().map(when).unwrap_or_default();
        let values = [("revision", revision.to_string()), ("time", saved)];
        let line =
            fill(&tr("Version {revision} · Saved {time}"), &values.each_ref().map(|(name, v)| (*name, v.as_str())));
        put(buf, inner.x, inner.bottom() - 1, inner.width, &line, t.dim.patch(t.panel));
    }
}

fn edit_page(buf: &mut Buffer, area: Rect, app: &App, sheet: &WorkflowSheet, edit: &WorkflowEdit) {
    let t = theme();
    let title =
        if edit.id.is_empty() { edit.title.clone() } else { format!("{} · {}", edit.title, short_id(&edit.id)) };
    let inner = frame(buf, area, &title);
    let mode = edit_mode(&edit.graph, &edit.source);
    let (says, keys) = match mode {
        EditMode::Outline => ("", "j/k step · space next · [/] reorder · a add · x delete · ←→ change · esc back"),
        EditMode::Fields => (
            "This workflow was arranged on a computer. You can edit each step's settings.",
            "j/k step · space next · ←→ change · esc back",
        ),
        EditMode::Script => (
            "This workflow is a script. You can change its trigger. The steps appear when it runs.",
            "space next · esc back",
        ),
        EditMode::ReadOnly => ("Update Codync on this computer to edit this workflow.", "j/k step · esc back"),
    };
    // What is typed goes into the field: only these keys leave it.
    let keys =
        if mode != EditMode::ReadOnly && edit.text_field() { "↑↓ step · tab next · esc back" } else { keys };
    let inner = foot(buf, inner, sheet, None, keys);
    let rows = step_rows(&edit.graph);
    let fields = field_rows(app, edit);
    let label = u(fields.iter().map(|(label, _)| w(&tr(label))).max().unwrap_or_default()).clamp(8, inner.width / 2);
    paged(buf, inner, &edit.scroll, |buf, r| {
        let (mut y, mut on) = (r.y, r.y..r.y);
        if !says.is_empty() {
            y = put_text(buf, r, &tr(says), t.secondary.patch(t.panel));
            for phase in edit.phases.iter().filter(|_| mode == EditMode::Script) {
                put(buf, r.x, y, r.width, phase, t.text.patch(t.panel));
                y += 1;
            }
            y += 1;
        }
        for (i, row) in rows.iter().enumerate() {
            let Some(node) = edit.graph.nodes.iter().find(|n| n.id == row.id) else { continue };
            let sel = i == edit.cursor;
            let base = hilite(buf, r, y, sel);
            let name = format!("{}{}", lane_prefix(row.lane), step_name(app, node));
            put(buf, r.x, y, r.width, &name, if sel { t.bold } else { t.text }.patch(base));
            y += 1;
            if !sel {
                continue;
            }
            on = y - 1..y;
            for (f, (name, value)) in fields.iter().enumerate() {
                let focused = f == edit.field;
                put(buf, r.x + 2, y, label, &tr(name), if focused { t.bold } else { t.dim }.patch(t.panel));
                let x = r.x + 2 + label + 2;
                let value_at = Rect { x, width: r.right().saturating_sub(x), ..r };
                if focused && edit.text_field() {
                    input_line(buf, value_at, y, &edit.text, "", true, false);
                } else {
                    put(buf, x, y, value_at.width, value, t.text.patch(t.panel));
                }
                y += 1;
                if focused {
                    on = y - 2..y;
                }
            }
            if node.kind == NodeKind::Prompt && !feeds(&edit.graph, &node.id) {
                y = put_under(buf, r, y, &tr("This prompt doesn't feed a step"));
            }
        }
        (on, y)
    });
}

/// `says` whole from row `y` of `inner`, under the row it is about. Returns the row after it.
fn put_under(buf: &mut Buffer, inner: Rect, y: u16, says: &str) -> u16 {
    let t = theme();
    let r = Rect::new(inner.x + 2, y, inner.width.saturating_sub(2), inner.bottom().saturating_sub(y));
    put_text(buf, r, says, t.secondary.patch(t.panel))
}

fn add_page(buf: &mut Buffer, area: Rect, sheet: &WorkflowSheet, edit: &WorkflowEdit, cursor: usize) {
    let t = theme();
    let inner = frame(buf, area, &tr("New workflow"));
    let inner = foot(buf, inner, sheet, None, "j/k move · ↵ add · esc back");
    let has = crate::workflows::outline_of(&edit.graph).is_some_and(|o| o.condition.is_some());
    paged(buf, inner, &Scroll::default(), |buf, r| {
        let (mut y, mut on) = (r.y, r.y..r.y);
        for (i, kind) in add_kinds().iter().enumerate() {
            let top = y;
            let base = hilite(buf, r, y, i == cursor);
            put(buf, r.x, y, r.width, &tr(kind_name(*kind)), t.text.patch(base));
            y += 1;
            if *kind == NodeKind::Condition && has {
                y = put_under(buf, r, y, &tr("This workflow already has a condition"));
            }
            if i == cursor {
                on = top..y;
            }
        }
        (on, y)
    });
}

fn status_face(status: &str) -> ratatui::style::Style {
    let t = theme();
    match status {
        "done" => t.secondary,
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
    let native = page.workflow.starts_with("claude:");
    let heading = if native { "Claude Code".to_owned() } else { run_title(number) };
    let inner = frame(buf, area, &heading);
    let Some(run) = &page.run else {
        let inner = foot(buf, inner, sheet, None, "esc back");
        put(buf, inner.x, inner.y, inner.width, &tr("Loading…"), t.dim.patch(t.panel));
        return;
    };
    let steps = run["steps"].as_array().map_or(&[][..], Vec::as_slice);
    let title = |step: &serde_json::Value| run_step_name(step["title"].as_str().unwrap_or("")).into_owned();
    let state = |step: &serde_json::Value| match step["status"].as_str().unwrap_or("") {
        "done" => Cow::Borrowed("✓"),
        "running" => Cow::Borrowed("▶"),
        "approval" => Cow::Borrowed("?"),
        "failed" => Cow::Borrowed("✗"),
        "stopped" => Cow::Borrowed("■"),
        "skipped" => Cow::Borrowed("↷"),
        other => tr(status_word(other)),
    };
    let cut = steps.get(page.cursor).filter(|step| w(&title(step)) + 2 + w(&state(step)) > usize::from(inner.width));
    let keys = if native {
        "Read only"
    } else if page.can_retry_selected() {
        "j/k step · ↵ output · r try again · esc back"
    } else {
        "j/k step · ↵ output · y approve · u reject · s stop · esc back"
    };
    let inner = foot(buf, inner, sheet, cut.map(title).as_deref(), keys);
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
    let progress = progress(page.full.as_ref().unwrap_or(run)).unwrap_or_default();
    let end = rput(buf, inner.x + 4, inner.right(), inner.y, &progress, t.dim.patch(t.panel)).saturating_sub(2);
    let face = status_face(run["status"].as_str().unwrap_or(""));
    put(buf, inner.x, inner.y, end.saturating_sub(inner.x), &sub, face.patch(t.panel));
    let all = Rect { y: inner.y + 2, height: inner.height.saturating_sub(2), ..inner };
    paged(buf, all, &page.scroll, |buf, r| {
        let (mut y, mut on) = (r.y, r.y..r.y);
        for (i, step) in steps.iter().enumerate() {
            let (top, chosen) = (y, i == page.cursor);
            if let Some(phase) = step["phase"].as_str().filter(|s| !s.is_empty())
                && (i == 0 || steps[i - 1]["phase"] != phase)
            {
                put(buf, r.x, y, r.width, phase, t.secondary.patch(t.panel));
                y += 1;
            }
            let base = hilite(buf, r, y, chosen);
            let face = status_face(step["status"].as_str().unwrap_or(""));
            let end = rput(buf, r.x + 8, r.right(), y, &state(step), face.patch(base)).saturating_sub(2);
            put(buf, r.x, y, end.saturating_sub(r.x), &title(step), t.text.patch(base));
            y += 1;
            if let Some(agents) = step["agents"].as_array().filter(|list| !list.is_empty()) {
                let names = agents.iter().filter_map(serde_json::Value::as_str).collect::<Vec<_>>().join(" → ");
                put(buf, r.x + 2, y, r.width.saturating_sub(2), &names, t.secondary.patch(t.panel));
                y += 1;
            }
            if let (Some(start), Some(end)) = (step["startedAt"].as_i64(), step["endedAt"].as_i64()) {
                let elapsed = format!("{}s", end.saturating_sub(start).max(0) / 1000);
                put(buf, r.x + 2, y, r.width.saturating_sub(2), &elapsed, t.secondary.patch(t.panel));
                y += 1;
            }
            if let Some(counts) = step["moreStates"].as_object() {
                let open = step["id"].as_str().is_some_and(|id| page.unfolded.contains(id));
                let toggle = if open { tr("Show less") } else { tr("Show more") };
                let counts = counts
                    .iter()
                    .map(|(state, n)| format!("{n} {}", tr(status_word(state))))
                    .collect::<Vec<_>>()
                    .join(" · ");
                put(buf, r.x, y, r.width, &format!("␣ {toggle} · {counts}"), t.secondary.patch(t.panel));
                y += 1;
            }
            let output = step["output"].as_str();
            if chosen && page.output {
                let whole = output.map(Cow::Borrowed).or_else(|| step["error"].as_str().map(tr)).unwrap_or_default();
                let activity =
                    page.activity.as_ref().filter(|(id, body)| step["id"] == id.as_str() && !body.is_empty());
                if !whole.trim().is_empty() {
                    y = put_under(buf, r, y, whole.trim());
                }
                // interface-text-ok: this is the verbatim agent transcript
                if let Some((_, body)) = activity {
                    y = put_under(buf, r, y, body);
                }
            } else if let Some(first) =
                output.and_then(|text| text.lines().next()).map(str::trim).filter(|l| !l.is_empty())
            {
                put(buf, r.x + 2, y, r.width.saturating_sub(2), first, t.secondary.patch(t.panel));
                y += 1;
            }
            if chosen {
                on = top..y;
            }
        }
        (on, y)
    });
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

/// The keys on the last lines, over them what went wrong or was done, else the picked row's words where the row `cut`s
/// them. Returns the area left for the page.
fn foot(buf: &mut Buffer, inner: Rect, sheet: &WorkflowSheet, cut: Option<&str>, keys: &str) -> Rect {
    let t = theme();
    let said = sheet.error.as_deref().map(|error| (tr(error), t.red));
    let said = said.or_else(|| sheet.notice.as_deref().map(|notice| (tr(notice), t.secondary)));
    keys_foot(buf, inner, said.or_else(|| cut.map(|words| (words.into(), t.bold))), keys)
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
        "lost" => "Interrupted",
        "stopped" => "Stopped",
        "skipped" => "Skipped",
        _ => "",
    }
}

fn open_status(status: &str) -> bool {
    matches!(status, "running" | "approval" | "stopping")
}

fn step_name(app: &App, node: &Node) -> String {
    if let Some(tag) = field_str(&node.fields, "previewKind") {
        if let Some(title) = first_line(field_str(&node.fields, "label")) {
            return title;
        }
        return tr(match tag {
            "runtime" => "Determined at runtime",
            "stop" => "Stop",
            "return" => "Return",
            "catch" => "On error",
            _ => kind_name(node.kind),
        })
        .into_owned();
    }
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
        .join(" · ")
}

fn step_summary(app: &App, graph: &Graph, node: &Node, lane: Lane) -> String {
    if node.fields.contains_key("previewKind") {
        return node
            .fields
            .get("sourceLine")
            .and_then(serde_json::Value::as_u64)
            .map(|n| format!("{}L{n}", lane_prefix(lane)))
            .unwrap_or_default();
    }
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
    let graph =
        run["graph"].as_object().filter(|_| !steps.iter().any(|s| s["phase"].as_str().is_some_and(|p| !p.is_empty())));
    let total = graph
        .and_then(|g| g.get("nodes"))
        .and_then(|n| n.as_array())
        .filter(|nodes| !nodes.is_empty())
        .map_or(steps.len(), |nodes| {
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
    use crossterm::event::KeyCode;
    use serde_json::json;

    use super::*;
    use crate::routines::Trigger;
    use crate::tui::app::{Overlay, screen, test_app};
    use crate::tui::l10n::set_language;
    use crate::tui::manage::{WorkflowDetail, WorkflowRun};
    use crate::workflows::default_graph;

    /// What the smallest window shows of `app`'s workflows.
    fn shown(app: &App) -> String {
        let Some(Overlay::Workflows(sheet)) = app.overlays.last() else { panic!("the workflows are open") };
        let area = Rect::new(0, 0, 40, 12);
        screen(area, |buf| workflows(buf, area, app, sheet)).concat()
    }

    fn on(page: WorkflowPage) -> App {
        let mut app = test_app();
        app.overlays.push(Overlay::Workflows(Box::new(WorkflowSheet { page, ..WorkflowSheet::default() })));
        app
    }

    #[tokio::test]
    async fn an_older_host_does_not_open_the_files_chooser() {
        let mut app = on(WorkflowPage::List);
        app.host_version = "2.67.0".into();
        app.on_key(KeyCode::Char('f').into());
        let Some(Overlay::Workflows(sheet)) = app.overlays.last() else { unreachable!() };
        assert!(sheet.files.is_none());
        assert!(!app.has_workflow_files());
        app.host_version = "2.67.1".into();
        assert!(app.has_workflow_files());
    }

    #[tokio::test]
    async fn a_file_list_error_does_not_claim_there_are_no_workflows() {
        let mut app = on(WorkflowPage::List);
        let Some(Overlay::Workflows(sheet)) = app.overlays.last_mut() else { unreachable!() };
        sheet.files.get_or_insert_default();
        sheet.error = Some("Unavailable".into());
        let screen = shown(&app);
        assert!(screen.contains("Unavailable") && !screen.contains("No workflows yet"), "{screen}");
    }

    #[tokio::test]
    async fn workflow_retry_hint_follows_the_selected_attempt() {
        let run = json!({"id":"r","status":"failed","steps":[
            {"id":"a","status":"failed","canRetry":false}, {"id":"b","status":"failed"}
        ]});
        let mut app = on(WorkflowPage::Run(Box::new(WorkflowRun { run: Some(run), ..WorkflowRun::default() })));
        assert!(!shown(&app).contains("try again"));
        app.on_key(KeyCode::Down.into());
        assert!(shown(&app).contains("try again"), "{}", shown(&app));
    }

    #[tokio::test]
    async fn completed_steps_use_a_check_instead_of_repeating_done() {
        let run = json!({"id":"r","number":1,"status":"running","steps":[{"id":"a","title":"Plan","status":"done"}]});
        let app = on(WorkflowPage::Run(Box::new(WorkflowRun { run: Some(run), ..WorkflowRun::default() })));
        let screen = shown(&app);
        assert!(screen.contains("Plan") && screen.contains('✓') && !screen.contains("Done"), "{screen}");
    }

    #[tokio::test]
    async fn expanded_activity_keeps_the_failure_reason_visible() {
        let steps = json!([{"id":"s","title":"Check","status":"failed","error":"Timed out"}]);
        let run = json!({"id":"r","number":1,"status":"failed","steps":steps});
        let app = on(WorkflowPage::Run(Box::new(WorkflowRun {
            run: Some(run),
            output: true,
            activity: Some(("s".into(), "Checked file".into())),
            ..WorkflowRun::default()
        })));
        let screen = shown(&app);
        assert!(screen.contains("Timed out") && screen.contains("Checked file"), "{screen}");
    }

    #[tokio::test]
    async fn a_long_output_can_be_read_to_its_end_in_a_small_window() {
        let output = (1..=40).map(|i| format!("line {i}.")).collect::<Vec<_>>().join("\n");
        let steps = json!([{"id": "s", "title": "Write the notes", "status": "done", "output": output}]);
        let run = json!({"id": "r", "number": 3, "status": "done", "steps": steps});
        let mut app = on(WorkflowPage::Run(Box::new(WorkflowRun { run: Some(run), ..WorkflowRun::default() })));
        assert!(!shown(&app).contains("line 2."), "one line of it until it is opened");
        app.on_key(KeyCode::Enter.into());
        assert!(shown(&app).contains("line 2."), "{}", shown(&app));
        for _ in 0..40 {
            app.on_key(KeyCode::Down.into());
            shown(&app);
        }
        assert!(shown(&app).contains("line 40."), "{}", shown(&app));
    }

    #[tokio::test]
    async fn the_picked_step_stays_in_view_with_what_it_does() {
        let node = |i: usize| {
            let (kind, fields) = match i {
                0 => ("trigger", json!({"trigger": "manual"})),
                _ => ("agent", json!({"task": format!("Task {i}.")})),
            };
            json!({"id": format!("n{i}"), "kind": kind, "at": {"x": 0, "y": i * 100}, "fields": fields})
        };
        let edge = |i: usize| json!({"id": format!("e{i}"), "from": format!("n{i}"), "to": format!("n{}", i + 1), "type": "text"});
        let (nodes, edges) = ((0..=6).map(node).collect::<Vec<_>>(), (0..6).map(edge).collect::<Vec<_>>());
        let graph = serde_json::from_value(json!({"nodes": nodes, "edges": edges, "strokes": []})).expect("a graph");
        let pending = WorkflowDetail::pending("w".into());
        let mut app = on(WorkflowPage::Detail(Box::new(WorkflowDetail { graph: Some(graph), ..pending })));
        assert!(!shown(&app).contains("Task 6."), "more steps than rows");
        for _ in 0..6 {
            app.on_key(KeyCode::Down.into());
        }
        let last = shown(&app);
        assert!(last.contains("Task 6.") && last.contains("From step 5"), "{last}");
    }

    #[tokio::test]
    async fn a_low_window_reads_a_step_to_its_end() {
        let task = "Read every note of the week and write what changed in a few lines";
        let graph = serde_json::from_value(json!({
            "nodes": [
                {"id": "a", "kind": "trigger", "at": {"x": 0, "y": 0}, "fields": {"trigger": "manual"}},
                {"id": "b", "kind": "agent", "at": {"x": 0, "y": 100}, "fields": {"task": "Look."}},
                {"id": "c", "kind": "agent", "at": {"x": 0, "y": 200}, "fields": {"task": task}},
            ],
            "edges": [
                {"id": "e", "from": "a", "to": "b", "type": "text"},
                {"id": "f", "from": "b", "to": "c", "type": "text"},
            ],
            "strokes": [],
        }))
        .expect("a graph");
        let pending = WorkflowDetail::pending("w".into());
        let mut app = on(WorkflowPage::Detail(Box::new(WorkflowDetail { graph: Some(graph), ..pending })));
        for _ in 0..2 {
            shown(&app);
            app.on_key(KeyCode::Down.into());
        }
        let first = shown(&app);
        assert!(first.contains("Read every note") && !first.contains("From step 1"), "{first}");
        app.on_key(KeyCode::PageDown.into());
        assert!(shown(&app).contains("From step 1"), "{}", shown(&app));
    }

    #[test]
    fn a_schedule_says_when_it_runs_next() {
        let at = crate::store::now_ms() + 3 * 3_600_000;
        let step = json!({"id": "t", "kind": "trigger", "at": {"x": 0, "y": 0}, "fields": {}});
        let mut node: Node = serde_json::from_value(step).unwrap();
        assert_eq!(next_run(&node), "Schedule");
        node.schedule = Some(Trigger::Once { at });
        assert_eq!(next_run(&node), when_future(at), "the time, not “now”");
    }

    #[tokio::test]
    async fn a_step_that_starts_on_a_schedule_is_not_called_manual() {
        let mut graph = default_graph();
        graph.nodes[0].fields.insert("trigger".into(), "schedule".into());
        let pending = WorkflowDetail::pending("w".into());
        let shown = shown(&on(WorkflowPage::Detail(Box::new(WorkflowDetail { graph: Some(graph), ..pending }))));
        assert!(shown.contains("Trigger") && shown.contains("Schedule"), "{shown}");
        assert!(!shown.contains("Manual"), "{shown}");
    }

    #[tokio::test]
    async fn folded_steps_still_count_towards_run_progress() {
        let steps = vec![json!({"title":"Read","status":"done","phase":"Check"}); 51];
        let full = json!({"number":1,"status":"done","graph":{"nodes":[]},"steps":steps});
        let mut visible = full.clone();
        visible["steps"].as_array_mut().unwrap().truncate(50);
        let page = WorkflowRun { full: Some(full), run: Some(visible), ..WorkflowRun::default() };
        let app = on(WorkflowPage::Run(Box::new(page)));
        assert!(shown(&app).contains("51/51"));
    }

    #[tokio::test]
    async fn a_phase_is_shown_once_above_the_steps_and_their_handoff() {
        let run = json!({"number":1,"status":"done","steps":[
            {"phase":"Verify","title":"Read","agents":["Claude","Codex"],"status":"done"},
            {"phase":"Verify","title":"Check","status":"done"}
        ]});
        let app = on(WorkflowPage::Run(Box::new(WorkflowRun { run: Some(run), ..WorkflowRun::default() })));
        let text = shown(&app);
        assert_eq!(text.matches("Verify").count(), 1, "{text}");
        assert!(text.contains("Claude → Codex"), "{text}");
    }

    #[tokio::test]
    async fn a_run_names_its_steps_in_the_terminals_language() {
        set_language("zh-Hant");
        let steps = json!([
            {"title": "Schedule", "status": "done"},
            {"title": "Settings", "status": "done"},
            {"title": "Send the report?", "status": "approval"},
        ]);
        let run = json!({"number": 1, "status": "approval", "steps": steps});
        let app = on(WorkflowPage::Run(Box::new(WorkflowRun { run: Some(run), ..WorkflowRun::default() })));
        // A wide letter takes two cells, the second a space.
        let text = shown(&app).replace(' ', "");
        assert!(text.contains("日程"), "{text}");
        let own = text.contains("Settings") && text.contains("Sendthereport?");
        assert!(own, "someone's own words stay as written, also where a phrase says the same: {text}");
    }
}
