//! Replies that fill the workflow list, the open page, and a run.

use serde_json::{Value, json};

use super::super::app::{App, Confirm, ConfirmAct, Editor, Overlay};
use super::super::l10n::{fill, tr};
use super::workflow_edit::step_rows;
use super::{Reply, Scroll, WorkflowDetail, WorkflowEdit, WorkflowPage, WorkflowReply, WorkflowRun, WorkflowSheet};
use crate::workflows::{EditMode, Graph, edit_mode};

impl App {
    pub(super) fn workflow_list_loaded(&mut self, v: &Value) {
        let Some(mut items) = v.get("workflows").and_then(Value::as_array).cloned() else { return };
        items.sort_by(|a, b| {
            open_status(b["running"].as_str())
                .cmp(&open_status(a["running"].as_str()))
                .then(b["updatedAt"].as_i64().unwrap_or(0).cmp(&a["updatedAt"].as_i64().unwrap_or(0)))
        });
        for overlay in &mut self.overlays {
            if let Overlay::Workflows(sheet) = overlay {
                sheet.list.cursor = sheet.list.cursor.min(items.len().saturating_sub(1));
                sheet.list.items = Some(items);
                return;
            }
        }
    }

    pub(super) fn workflow_opened(&mut self, id: &str, edit: bool, v: &Value) {
        let Some(body) = v.get("workflow").cloned() else { return };
        let opened = body["id"].as_str().unwrap_or(id).to_owned();
        if !id.is_empty() && opened != id {
            return;
        }
        let Ok(graph) = serde_json::from_value::<Graph>(body["graph"].clone()) else { return };
        for overlay in &mut self.overlays {
            let Overlay::Workflows(sheet) = overlay else { continue };
            if edit {
                let mut page = WorkflowEdit {
                    id: opened,
                    title: text(&body, "title"),
                    base: body["revision"].as_i64().unwrap_or(1),
                    graph,
                    source: text(&body, "source"),
                    phases: body["phases"]
                        .as_array()
                        .map(|items| items.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
                        .unwrap_or_default(),
                    cursor: 0,
                    field: 0,
                    scroll: Scroll::default(),
                    text: Editor::default(),
                    saving: false,
                    dirty: false,
                    leaving: false,
                };
                page.load_text();
                sheet.page = WorkflowPage::Edit(Box::new(page));
            } else {
                let runs = match &sheet.page {
                    WorkflowPage::Detail(d) if d.id == opened => d.runs.clone(),
                    _ => Vec::new(),
                };
                sheet.page = WorkflowPage::Detail(Box::new(WorkflowDetail {
                    id: opened,
                    preview: body.get("preview").and_then(|g| serde_json::from_value(g.clone()).ok()),
                    body: Some(body),
                    graph: Some(graph),
                    runs,
                    cursor: 0,
                    scroll: Scroll::default(),
                }));
            }
            return;
        }
    }

    pub(super) fn workflow_refreshed(&mut self, id: &str, v: &Value) {
        let Some(body) = v.get("workflow").cloned() else { return };
        if body["graph"].is_null() {
            self.patch_summary(&body);
            return;
        }
        let Ok(graph) = serde_json::from_value::<Graph>(body["graph"].clone()) else { return };
        for overlay in &mut self.overlays {
            let Overlay::Workflows(sheet) = overlay else { continue };
            if sheet.unsaved() {
                return;
            }
            if let WorkflowPage::Detail(d) = &mut sheet.page
                && d.id == id
            {
                d.preview = body.get("preview").and_then(|g| serde_json::from_value(g.clone()).ok());
                d.body = Some(body);
                d.graph = Some(graph);
            } else if let Some(edit) = sheet.edit_mut()
                && edit.id == id
            {
                edit.base = body["revision"].as_i64().unwrap_or(edit.base);
                edit.graph = graph;
                edit.load_text();
            }
            return;
        }
    }

    fn patch_summary(&mut self, summary: &Value) {
        let Some(id) = summary["id"].as_str() else { return };
        for overlay in &mut self.overlays {
            let Overlay::Workflows(sheet) = overlay else { continue };
            if let Some(items) = &mut sheet.list.items
                && let Some(row) = items.iter_mut().find(|row| row["id"].as_str() == Some(id))
            {
                *row = summary.clone();
            }
            if let WorkflowPage::Detail(d) = &mut sheet.page
                && d.id == id
                && let Some(body) = &mut d.body
            {
                for (key, value) in summary.as_object().into_iter().flatten() {
                    if key != "graph" {
                        body[key] = value.clone();
                    }
                }
            }
        }
    }

    pub(super) fn workflow_runs_loaded(&mut self, id: &str, v: &Value) {
        let runs = v["runs"].as_array().cloned().unwrap_or_default();
        for overlay in &mut self.overlays {
            if let Overlay::Workflows(sheet) = overlay
                && let WorkflowPage::Detail(d) = &mut sheet.page
                && d.id == id
            {
                d.runs = runs;
                return;
            }
        }
    }

    pub(super) fn workflow_saved(&mut self, id: &str, v: &Value) {
        let Some(index) = self.overlays.iter().position(|o| matches!(o, Overlay::Workflows(_))) else { return };
        let Overlay::Workflows(mut sheet) = self.overlays.remove(index) else { return };
        let again = apply_save(sheet.as_mut(), id, v);
        let follow =
            again.then(|| sheet.edit_mut().map(|edit| (edit.id.clone(), edit.base, edit.graph.clone()))).flatten();
        if let Some(edit) = sheet.edit_mut()
            && follow.is_some()
        {
            edit.saving = true;
            edit.dirty = false;
        }
        if let Some((wid, base, graph)) = follow
            && let Ok(graph) = serde_json::to_value(&graph)
        {
            self.overlays.insert(index, Overlay::Workflows(sheet));
            self.sheet(
                "saveWorkflowGraph",
                json!({"id": wid, "baseRevision": base, "graph": graph}),
                Reply::Workflow(WorkflowReply::Saved(wid)),
            );
            return;
        }
        if sheet.edit_ref().is_some_and(|edit| edit.leaving) {
            let id = sheet.edit_ref().map(|edit| edit.id.clone()).unwrap_or_default();
            sheet.versions = None;
            sheet.page = WorkflowPage::Detail(Box::new(WorkflowDetail::pending(id.clone())));
            self.overlays.insert(index, Overlay::Workflows(sheet));
            self.fetch_workflow(&id, false);
            return;
        }
        self.overlays.insert(index, Overlay::Workflows(sheet));
    }

    pub(super) fn workflow_started(&mut self, v: &Value) {
        let Some(run) = v.get("run").cloned() else { return };
        for overlay in &mut self.overlays {
            if let Overlay::Workflows(sheet) = overlay {
                sheet.review = None;
                let named = text(&run, "workflowId");
                let workflow =
                    if named.is_empty() { sheet.open_id().map(|(id, _)| id).unwrap_or_default() } else { named };
                let mut page = WorkflowRun { workflow, full: Some(run), ..WorkflowRun::default() };
                page.refresh_folds();
                sheet.page = WorkflowPage::Run(Box::new(page));
                return;
            }
        }
    }

    pub(super) fn workflow_run_loaded(&mut self, id: &str, v: &Value) {
        let Some(run) = v.get("run").cloned().or_else(|| v.get("step").map(|_| v.clone())) else { return };
        for overlay in &mut self.overlays {
            if let Overlay::Workflows(sheet) = overlay
                && let WorkflowPage::Run(page) = &mut sheet.page
                && (page.run.as_ref().is_none_or(|r| r["id"].as_str() == Some(id)) || text(&run, "id") == id)
            {
                if run.get("steps").is_some() {
                    page.full = Some(run);
                    page.refresh_folds();
                }
                return;
            }
        }
    }

    pub(super) fn workflow_deleted(&mut self, id: &str) {
        for overlay in &mut self.overlays {
            let Overlay::Workflows(sheet) = overlay else { continue };
            let watching = id.is_empty()
                || sheet.open_id().is_some_and(|(open, _)| open == id)
                || selected_id(sheet).as_deref() == Some(id);
            if watching {
                sheet.page = WorkflowPage::List;
                sheet.notice = Some("This workflow was deleted".into());
            }
            if let Some(items) = &mut sheet.list.items {
                items.retain(|row| row["id"].as_str() != Some(id) || id.is_empty());
                if id.is_empty() {
                    // The reply didn't name it; the next list replaces these rows.
                } else {
                    sheet.list.cursor = sheet.list.cursor.min(items.len().saturating_sub(1));
                }
            }
        }
        self.request_workflow_list();
    }
}

impl WorkflowRun {
    pub(in crate::tui) fn can_retry_selected(&self) -> bool {
        let Some(run) = &self.run else { return false };
        let step = &run["steps"][self.cursor];
        !self.workflow.starts_with("claude:")
            && step["canRetry"].as_bool().unwrap_or_else(|| step["status"] == "failed")
    }

    pub(super) fn refresh_folds(&mut self) {
        let Some(mut run) = self.full.clone() else { return };
        if let Some(steps) = run["steps"].as_array_mut() {
            let selected = self.run.as_ref().and_then(|r| r["steps"][self.cursor]["id"].as_str());
            steps.retain(|step| step["foldedUnder"].as_str().is_none_or(|id| self.unfolded.contains(id)));
            self.cursor = selected
                .and_then(|id| steps.iter().position(|s| s["id"] == id))
                .unwrap_or_else(|| self.cursor.min(steps.len().saturating_sub(1)));
        }
        self.run = Some(run);
    }
}

impl WorkflowSheet {
    pub(super) fn edit_ref(&self) -> Option<&WorkflowEdit> {
        match &self.page {
            WorkflowPage::Edit(edit) => Some(edit),
            WorkflowPage::Add(add) => Some(&add.edit),
            _ => None,
        }
    }

    pub(super) fn unsaved(&self) -> bool {
        self.edit_ref().is_some_and(|e| e.dirty || e.saving)
    }

    pub(in crate::tui) fn open_id(&self) -> Option<(String, Option<String>)> {
        match &self.page {
            WorkflowPage::Detail(d) => Some((d.id.clone(), None)),
            WorkflowPage::Edit(e) => Some((e.id.clone(), None)),
            WorkflowPage::Add(a) => Some((a.edit.id.clone(), None)),
            WorkflowPage::Run(r) => {
                Some((r.workflow.clone(), r.run.as_ref().and_then(|run| run["id"].as_str().map(str::to_owned))))
            }
            WorkflowPage::List => None,
        }
    }
}

pub(super) struct DetailSnap {
    pub id: String,
    pub title: String,
    pub steps: usize,
    pub running: bool,
    pub enabled: bool,
    pub run: Option<String>,
}

pub(super) fn detail_snapshot(sheet: &WorkflowSheet) -> Option<DetailSnap> {
    let WorkflowPage::Detail(d) = &sheet.page else { return None };
    Some(DetailSnap {
        id: d.id.clone(),
        title: d.body.as_ref().map(|b| text(b, "title")).unwrap_or_default(),
        steps: d.preview.as_ref().or(d.graph.as_ref()).map_or(0, |g| step_rows(g).len()),
        running: d.body.as_ref().is_some_and(|b| open_status(b["running"].as_str())),
        enabled: d.body.as_ref().is_none_or(|b| b["enabled"].as_bool().unwrap_or(true)),
        run: d.runs.first().and_then(|r| r["id"].as_str().map(str::to_owned)),
    })
}

pub(super) struct RunSnap {
    pub workflow: String,
    pub steps: usize,
    pub run_id: Option<String>,
    pub step_id: Option<String>,
    pub approval: Option<String>,
    pub can_retry: bool,
    pub question: String,
}

pub(super) fn run_snapshot(sheet: &WorkflowSheet) -> Option<RunSnap> {
    let WorkflowPage::Run(page) = &sheet.page else { return None };
    let steps = page.run.as_ref().and_then(|r| r["steps"].as_array());
    let current = steps.and_then(|s| s.get(page.cursor));
    let waits = |step: &&Value| step["status"] == "approval";
    // The picked step where it waits for an answer, else the first that does.
    let approval = current.filter(waits).or_else(|| steps.and_then(|s| s.iter().find(waits)));
    let id = |v: &Value| v["id"].as_str().map(str::to_owned);
    Some(RunSnap {
        workflow: page.workflow.clone(),
        steps: steps.map_or(0, Vec::len),
        run_id: page.run.as_ref().and_then(id),
        step_id: current.and_then(id),
        approval: approval.and_then(id),
        can_retry: page.can_retry_selected(),
        question: approval.and_then(|s| s["title"].as_str()).unwrap_or("Approve this step?").to_owned(),
    })
}

fn apply_save(sheet: &mut WorkflowSheet, id: &str, v: &Value) -> bool {
    let Some(edit) = sheet.edit_mut() else {
        if v["conflict"].as_bool().unwrap_or(false) {
            sheet.notice = Some("This workflow was edited somewhere else".into());
        }
        return false;
    };
    if edit.id != id {
        return false;
    }
    edit.saving = false;
    if v["conflict"].as_bool().unwrap_or(false) {
        if let Some(body) = v.get("workflow")
            && let Ok(graph) = serde_json::from_value::<Graph>(body["graph"].clone())
        {
            edit.graph = graph;
            edit.base = body["revision"].as_i64().unwrap_or(edit.base);
            edit.cursor = 0;
            edit.field = 0;
            edit.dirty = false;
            edit.load_text();
        }
        sheet.notice = Some("This workflow was edited somewhere else".into());
        sheet.error = None;
        return false;
    }
    if v["ok"].as_bool().unwrap_or(false) {
        edit.base = v["revision"].as_i64().unwrap_or(edit.base);
        if edit.dirty {
            edit.dirty = false;
            return true;
        }
    }
    false
}

pub(super) fn edit_from_detail(sheet: &WorkflowSheet) -> Option<WorkflowEdit> {
    let WorkflowPage::Detail(d) = &sheet.page else { return None };
    let graph = d.graph.clone()?;
    let source = d.body.as_ref().map(|b| text(b, "source")).unwrap_or_default();
    if edit_mode(&graph, &source) == EditMode::ReadOnly {
        return None;
    }
    let mut edit = WorkflowEdit {
        id: d.id.clone(),
        title: d.body.as_ref().map_or_else(|| tr("Workflow").into_owned(), |b| text(b, "title")),
        base: d.body.as_ref().and_then(|b| b["revision"].as_i64()).unwrap_or(1),
        graph,
        source,
        phases: d
            .body
            .as_ref()
            .and_then(|b| b["phases"].as_array())
            .map(|items| items.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
            .unwrap_or_default(),
        cursor: 0,
        field: 0,
        scroll: Scroll::default(),
        text: Editor::default(),
        saving: false,
        dirty: false,
        leaving: false,
    };
    edit.load_text();
    Some(edit)
}

pub(super) fn selected(sheet: &WorkflowSheet) -> Option<&Value> {
    sheet.list.items.as_ref()?.get(sheet.list.cursor)
}

pub(super) fn selected_id(sheet: &WorkflowSheet) -> Option<String> {
    selected(sheet).and_then(|item| item["id"].as_str().map(str::to_owned))
}

pub(super) fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or("").to_owned()
}

pub(super) fn open_status(status: Option<&str>) -> bool {
    matches!(status, Some("running" | "approval" | "stopping"))
}

pub(super) fn delete_confirm(id: &str, title: &str) -> Confirm {
    Confirm {
        title: fill(&tr("Delete {name}?"), &[("name", title)]),
        detail: "Delete workflow".into(),
        note: String::new(),
        button: "Delete workflow",
        act: ConfirmAct::DeleteWorkflow(id.to_owned()),
        scroll: Scroll::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::{next_request, recording_host, test_app};
    use crate::tui::net::Client;
    use crossterm::event::KeyCode;

    #[tokio::test]
    async fn workflow_retry_targets_only_the_selected_step_the_host_allows() {
        let (base, mut requests) = recording_host().await;
        let mut app = test_app();
        app.client = Client::new(&base, Some("token"));
        let run = json!({"id":"run","steps":[
            {"id":"old","status":"failed","canRetry":false}, {"id":"latest","status":"failed","canRetry":true}
        ]});
        let page = WorkflowPage::Run(Box::new(WorkflowRun { run: Some(run), ..WorkflowRun::default() }));
        let sheet = WorkflowSheet { page, ..WorkflowSheet::default() };
        assert!(!run_snapshot(&sheet).unwrap().can_retry);
        app.overlays.push(Overlay::Workflows(Box::new(sheet)));
        app.on_key(KeyCode::Char('r').into());
        app.on_key(KeyCode::Down.into());
        app.on_key(KeyCode::Char('r').into());
        let request = next_request(&mut requests).await;
        assert!(request.starts_with("POST /api/retryWorkflowStep ") && request.contains(r#""stepId":"latest""#));
    }

    #[tokio::test]
    async fn last_run_opens_even_when_history_arrives_before_the_workflow() {
        let mut app = test_app();
        app.host_version = "1".into();
        app.workflows = true;
        app.open_workflows();
        app.workflow_list_loaded(&json!({"workflows":[{"id":"w"}]}));
        app.on_key(KeyCode::Enter.into());
        app.workflow_runs_loaded("w", &json!({"runs":[{"id":"r"}]}));
        app.workflow_opened("w", false, &json!({"workflow":{"id":"w","graph":crate::workflows::default_graph()}}));
        app.on_key(KeyCode::Enter.into());
        let Some(Overlay::Workflows(sheet)) = app.overlays.last() else { panic!("the workflows are open") };
        assert!(matches!(&sheet.page, WorkflowPage::Run(page) if page.workflow == "w"));
    }

    #[tokio::test]
    async fn deleting_a_workflow_keeps_claude_runs_in_the_list() {
        let (base, mut requests) = recording_host().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new(&base, Some("token")), tx, String::new());
        app.host_version = "1".into();
        app.workflows = true;
        app.open_workflows();
        let opened = next_request(&mut requests).await;
        assert!(opened.contains(r#""includeNative":true"#));
        app.on_workflow_event(&json!({"change":"deleted","workflowId":"w"}));
        let reloaded = next_request(&mut requests).await;
        assert!(reloaded.starts_with("POST /api/workflows ") && reloaded.contains(r#""includeNative":true"#));
    }

    #[tokio::test]
    async fn rejecting_a_step_names_the_one_that_waits_not_the_picked_one() {
        let mut app = test_app();
        app.host_version = "1".into();
        app.workflows = true;
        app.open_workflows();
        let steps = json!([
            {"id": "a", "title": "Schedule", "status": "done"},
            {"id": "b", "title": "Send the report?", "status": "approval"},
        ]);
        let Some(Overlay::Workflows(sheet)) = app.overlays.last_mut() else { panic!("the workflows are open") };
        sheet.page = WorkflowPage::Run(Box::new(WorkflowRun {
            workflow: "w".into(),
            run: Some(json!({"id": "r", "number": 1, "status": "approval", "steps": steps})),
            ..WorkflowRun::default()
        }));
        app.on_key(KeyCode::Char('u').into());
        let Some(Overlay::Confirm(asks)) = app.overlays.last() else { panic!("it asks before it rejects") };
        assert_eq!(asks.detail, "Send the report?");
    }
}
