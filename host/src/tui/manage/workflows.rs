//! Workflows on this computer: the list, a step outline, and a run.
//! The host's `Workflows` methods answer the same JSON the other clients use.

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

use super::super::app::{App, Confirm, ConfirmAct, Editor, Overlay};
use super::super::l10n::tr;
use super::workflow_sync::{
    delete_confirm, detail_snapshot, edit_from_detail, open_status, run_snapshot, selected, selected_id, text,
};
use super::{Reply, Scroll, WorkflowReply, ctrl};
use crate::workflows::Graph;

#[derive(Default)]
pub struct WorkflowList {
    pub items: Option<Vec<Value>>,
    pub cursor: usize,
}

pub struct WorkflowDetail {
    pub id: String,
    pub body: Option<Value>,
    pub graph: Option<Graph>,
    pub preview: Option<Graph>,
    pub runs: Vec<Value>,
    pub cursor: usize,
    pub scroll: Scroll,
}

impl WorkflowDetail {
    pub(in crate::tui) fn pending(id: String) -> Self {
        Self { id, body: None, graph: None, preview: None, runs: Vec::new(), cursor: 0, scroll: Scroll::default() }
    }
}

pub struct WorkflowEdit {
    pub id: String,
    pub title: String,
    pub base: i64,
    pub graph: Graph,
    pub source: String,
    pub phases: Vec<String>,
    pub cursor: usize,
    pub field: usize,
    pub scroll: Scroll,
    pub text: Editor,
    pub saving: bool,
    pub dirty: bool,
    /// The editor stays up until its last save lands, then the sheet returns to the detail page.
    pub leaving: bool,
}

pub struct WorkflowAdd {
    pub edit: WorkflowEdit,
    pub cursor: usize,
}

#[derive(Default)]
pub struct WorkflowRun {
    pub workflow: String,
    pub run: Option<Value>,
    pub cursor: usize,
    pub output: bool,
    pub activity: Option<(String, String)>,
    pub unfolded: std::collections::HashSet<String>,
    pub full: Option<Value>,
    pub requested: Option<(String, String, Instant)>,
    pub reading_activity: bool,
    pub scroll: Scroll,
}

#[derive(Default)]
pub enum WorkflowPage {
    #[default]
    List,
    Detail(Box<WorkflowDetail>),
    Edit(Box<WorkflowEdit>),
    Add(Box<WorkflowAdd>),
    Run(Box<WorkflowRun>),
}

#[derive(Default)]
pub struct WorkflowSheet {
    pub files: Option<super::workflow_files::Files>,
    pub review: Option<super::workflow_review::Review>,
    pub list: WorkflowList,
    pub page: WorkflowPage,
    pub notice: Option<String>,
    pub error: Option<String>,
    pub versions: Option<Vec<Value>>,
    pub version_cursor: usize,
    /// Line view indents each step under the one that feeds it. Otherwise sources are labels.
    pub lines: bool,
}

impl WorkflowSheet {
    pub(in crate::tui) fn text_editor(&mut self) -> Option<&mut Editor> {
        if let Some(r) = &mut self.review {
            if let Some((_, editor)) = &mut r.setting {
                return Some(editor);
            }
            return r.editing.then_some(&mut r.args);
        }
        let edit = match &mut self.page {
            WorkflowPage::Edit(edit) => edit.as_mut(),
            WorkflowPage::Add(add) => &mut add.edit,
            _ => return None,
        };
        edit.text_field().then_some(&mut edit.text)
    }

    pub(super) fn edit_mut(&mut self) -> Option<&mut WorkflowEdit> {
        match &mut self.page {
            WorkflowPage::Edit(edit) => Some(edit),
            WorkflowPage::Add(add) => Some(&mut add.edit),
            _ => None,
        }
    }
}

impl WorkflowRun {
    fn activity_due(&mut self, now: Instant) -> Option<(String, bool)> {
        let step = &self.run.as_ref()?["steps"][self.cursor];
        if !self.output || step["supportsActivity"] != true {
            self.requested = None;
            self.activity = None;
            return None;
        }
        let id = step["id"].as_str()?;
        let status = step["status"].as_str()?;
        if let Some((previous, state, when)) = &self.requested
            && previous == id
            && state == status
            && (self.reading_activity || status != "running" || now.duration_since(*when) < Duration::from_secs(3))
        {
            return None;
        }
        let opened = self.requested.as_ref().is_none_or(|(previous, _, _)| previous != id);
        self.reading_activity = true;
        self.requested = Some((id.to_owned(), status.to_owned(), now));
        Some((id.to_owned(), opened))
    }
}

impl App {
    /// Only the expanded step on the visible page needs its latest messages.
    pub(in crate::tui) fn refresh_workflow_activity(&mut self, now: Instant) {
        let Some(Overlay::Workflows(sheet)) = self.overlays.last_mut() else { return };
        let WorkflowPage::Run(page) = &mut sheet.page else { return };
        if let Some((id, opened)) = page.activity_due(now) {
            self.sheet(
                "workflowStepEntries",
                json!({"stepId":id,"opened":opened}),
                Reply::Workflow(WorkflowReply::Activity(id, now)),
            );
        }
    }

    pub(super) fn request_workflow_list(&self) {
        self.sheet("workflows", json!({"includeNative":true}), Reply::Workflow(WorkflowReply::List));
    }

    pub(in crate::tui) fn open_workflows(&mut self) {
        if self.host_version.is_empty() {
            self.flash("Connecting…");
            return;
        }
        if !self.workflows {
            self.flash("Update Codync on this computer to edit this workflow.");
            return;
        }
        self.request_workflow_list();
        self.overlays.push(Overlay::Workflows(Box::default()));
    }

    /// A `workflow` event is not a protocol error. An open page loads again.
    pub(in crate::tui) fn on_workflow_event(&mut self, v: &Value) {
        if !self.overlays.iter().any(|o| matches!(o, Overlay::Workflows(_))) {
            return;
        }
        let id = v["workflowId"].as_str().unwrap_or("");
        match v["change"].as_str() {
            Some("deleted") => self.workflow_deleted(id),
            Some("graph" | "enabled" | "run" | "step" | "phase") => self.reload_workflows(),
            _ => {}
        }
    }

    pub(in crate::tui) fn reload_workflows(&mut self) {
        if !self.overlays.iter().any(|o| matches!(o, Overlay::Workflows(_))) {
            return;
        }
        self.request_workflow_list();
        let open = self.overlays.iter().find_map(|o| match o {
            Overlay::Workflows(s) => s.open_id(),
            _ => None,
        });
        if let Some((id, run)) = open {
            if id.starts_with("claude:") {
                self.sheet("workflowRun", json!({"runId":id}), Reply::Workflow(WorkflowReply::Run(id)));
                return;
            }
            self.sheet(
                "workflow",
                json!({"id": id, "reveal": false}),
                Reply::Workflow(WorkflowReply::Refresh(id.clone())),
            );
            if let Some(run) = run {
                self.sheet("workflowRun", json!({"runId": run}), Reply::Workflow(WorkflowReply::Run(run)));
            } else {
                self.sheet("workflowRuns", json!({"id": id, "limit": 20}), Reply::Workflow(WorkflowReply::Runs(id)));
            }
        }
    }

    pub(in crate::tui) fn workflows_key(&mut self, mut sheet: WorkflowSheet, k: KeyEvent) -> Option<Overlay> {
        if sheet.files.is_some() {
            self.files_key(&mut sheet, k);
            return Some(Overlay::Workflows(Box::new(sheet)));
        }
        if sheet.review.is_some() {
            self.review_key(&mut sheet, k);
            return Some(Overlay::Workflows(Box::new(sheet)));
        }
        if sheet.versions.is_some() {
            return self.workflow_versions_key(sheet, k);
        }
        match sheet.page {
            WorkflowPage::List => self.workflow_list_key(sheet, k),
            WorkflowPage::Detail(_) => self.workflow_detail_key(sheet, k),
            WorkflowPage::Edit(_) => Some(self.workflow_edit_key(sheet, k)),
            WorkflowPage::Add(_) => Some(self.workflow_add_key(sheet, k)),
            WorkflowPage::Run(_) => self.workflow_run_key(sheet, k),
        }
    }

    pub(in crate::tui) fn workflow_reply(&mut self, reply: WorkflowReply, v: &Value) {
        match reply {
            WorkflowReply::List => self.workflow_list_loaded(v),
            WorkflowReply::Open { id, edit } => self.workflow_opened(&id, edit, v),
            WorkflowReply::Refresh(id) => self.workflow_refreshed(&id, v),
            WorkflowReply::Runs(id) => self.workflow_runs_loaded(&id, v),
            WorkflowReply::Saved(id) => self.workflow_saved(&id, v),
            WorkflowReply::ReviewSettings(token) => {
                let mut refresh = None;
                for overlay in &mut self.overlays {
                    if let Overlay::Workflows(sheet) = overlay
                        && let Some(r) = &mut sheet.review
                        && r.token == token
                    {
                        r.sending = false;
                        sheet.error = None;
                        if r.setting.take().is_some() {
                            r.reply = None;
                            r.token = uuid::Uuid::new_v4().to_string();
                            refresh = Some((r.body.clone(), r.token.clone()));
                        } else {
                            let field = if v.get("modelNames").is_some() { "modelNames" } else { "stepsAtOnce" };
                            r.setting = Some((field, Editor::with(&v[field].to_string())));
                        }
                        break;
                    }
                }
                if let Some((body, token)) = refresh {
                    self.sheet("previewWorkflowRun", body, Reply::Workflow(WorkflowReply::Review(token)));
                }
            }
            WorkflowReply::Files(token) => self.file_answer(&token, v),
            WorkflowReply::Review(token) => {
                for overlay in &mut self.overlays {
                    if let Overlay::Workflows(sheet) = overlay
                        && let Some(r) = &mut sheet.review
                        && r.token == token
                    {
                        r.reply = Some(v.clone());
                        sheet.error = None;
                        break;
                    }
                }
            }
            WorkflowReply::Started => self.workflow_started(v),
            WorkflowReply::Run(id) => self.workflow_run_loaded(&id, v),
            WorkflowReply::Activity(step, sent) => {
                for overlay in &mut self.overlays {
                    if let Overlay::Workflows(sheet) = overlay
                        && let WorkflowPage::Run(page) = &mut sheet.page
                        && page.output
                        && page.requested.as_ref().is_some_and(|(_, _, when)| *when == sent)
                        && page.run.as_ref().is_some_and(|r| r["steps"][page.cursor]["id"] == step)
                    {
                        page.reading_activity = false;
                        page.activity = Some((step, text(v, "text")));
                        break;
                    }
                }
            }
            WorkflowReply::Deleted => self.workflow_deleted(""),
            WorkflowReply::Versions(id) => self.workflow_versions_loaded(&id, v),
        }
    }

    fn workflow_versions_loaded(&mut self, id: &str, v: &Value) {
        let items = v["versions"].as_array().cloned().unwrap_or_default();
        for overlay in &mut self.overlays {
            if let Overlay::Workflows(sheet) = overlay
                && sheet.open_id().is_some_and(|(open, _)| open == id)
            {
                sheet.versions = Some(items);
                sheet.version_cursor = 0;
                return;
            }
        }
    }

    fn workflow_versions_key(&mut self, mut sheet: WorkflowSheet, k: KeyEvent) -> Option<Overlay> {
        let n = sheet.versions.as_ref().map_or(0, Vec::len);
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => sheet.versions = None,
            KeyCode::Char('j') | KeyCode::Down => {
                sheet.version_cursor = (sheet.version_cursor + 1).min(n.saturating_sub(1));
            }
            KeyCode::Char('k') | KeyCode::Up => sheet.version_cursor = sheet.version_cursor.saturating_sub(1),
            KeyCode::Enter => {
                let picked = sheet
                    .versions
                    .as_ref()
                    .and_then(|items| items.get(sheet.version_cursor))
                    .and_then(|item| item["id"].as_str().map(str::to_owned));
                let workflow = sheet.open_id().map(|(id, _)| id);
                if let (Some(version_id), Some(id)) = (picked, workflow) {
                    self.overlays.push(Overlay::Workflows(Box::new(sheet)));
                    self.sheet(
                        "restoreWorkflowVersion",
                        json!({"id": id, "versionId": version_id}),
                        Reply::Workflow(WorkflowReply::Refresh(id)),
                    );
                    return None;
                }
            }
            _ => {}
        }
        Some(Overlay::Workflows(Box::new(sheet)))
    }

    pub(in crate::tui) fn workflow_failed(&mut self, reply: &WorkflowReply, error: &str) {
        let deleted = error == "This workflow was deleted";
        for overlay in &mut self.overlays {
            if let Overlay::Workflows(sheet) = overlay {
                if let Some(edit) = sheet.edit_mut() {
                    edit.saving = false;
                }
                if let WorkflowReply::Review(token) | WorkflowReply::ReviewSettings(token) = reply
                    && sheet.review.as_ref().is_none_or(|r| r.token != *token)
                {
                    continue;
                }
                if let Some(r) = &mut sheet.review
                    && matches!(reply, WorkflowReply::Started | WorkflowReply::ReviewSettings(_))
                {
                    r.sending = false;
                }
                if let WorkflowReply::Files(token) = reply {
                    let Some(files) = &mut sheet.files else { continue };
                    if files.pending.as_ref() != Some(token) {
                        continue;
                    }
                    files.pending = None;
                }
                if let WorkflowReply::Activity(_, sent) = reply {
                    let WorkflowPage::Run(page) = &mut sheet.page else { continue };
                    if page.requested.as_ref().is_none_or(|(_, _, when)| when != sent) {
                        continue;
                    }
                    page.reading_activity = false;
                }
                sheet.error = Some(error.to_owned());
                if let WorkflowReply::List = reply
                    && sheet.list.items.is_none()
                {
                    sheet.list.items = Some(Vec::new());
                }
            }
        }
        if deleted {
            self.workflow_deleted("");
        }
    }

    fn workflow_list_key(&mut self, mut sheet: WorkflowSheet, k: KeyEvent) -> Option<Overlay> {
        if k.code == KeyCode::Char('f') && self.has_workflow_files() {
            self.list_sources(&mut sheet);
            return Some(Overlay::Workflows(Box::new(sheet)));
        }
        let n = sheet.list.items.as_ref().map_or(0, Vec::len);
        if let Some(id) = selected_id(&sheet).filter(|id| id.starts_with("claude:")) {
            match k.code {
                KeyCode::Enter => {
                    sheet.page =
                        WorkflowPage::Run(Box::new(WorkflowRun { workflow: id.clone(), ..WorkflowRun::default() }));
                    self.sheet("workflowRun", json!({"runId":id}), Reply::Workflow(WorkflowReply::Run(id)));
                    return Some(Overlay::Workflows(Box::new(sheet)));
                }
                KeyCode::Char('e' | 'p' | 'r' | 'd') => return Some(Overlay::Workflows(Box::new(sheet))),
                _ => {}
            }
        }
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => return None,
            KeyCode::Char('j') | KeyCode::Down => sheet.list.cursor = (sheet.list.cursor + 1).min(n.saturating_sub(1)),
            KeyCode::Char('k') | KeyCode::Up => sheet.list.cursor = sheet.list.cursor.saturating_sub(1),
            KeyCode::Char('n') => self.create_workflow(),
            KeyCode::Enter => {
                if let Some(id) = selected_id(&sheet) {
                    sheet.page = WorkflowPage::Detail(Box::new(WorkflowDetail::pending(id.clone())));
                    self.fetch_workflow(&id, false);
                }
            }
            KeyCode::Char('e') => {
                if let Some(id) = selected_id(&sheet) {
                    self.fetch_workflow(&id, true);
                }
            }
            KeyCode::Char('r') => {
                if let Some(id) = selected_id(&sheet) {
                    self.run_workflow(&mut sheet, &id);
                }
            }
            KeyCode::Char('p') => {
                if let Some(item) = selected(&sheet).cloned() {
                    let id = text(&item, "id");
                    let enabled = !item["enabled"].as_bool().unwrap_or(true);
                    self.sheet(
                        "setWorkflowEnabled",
                        json!({"id": id, "enabled": enabled}),
                        Reply::Workflow(WorkflowReply::Refresh(id)),
                    );
                }
            }
            KeyCode::Char('d') => {
                if let Some(id) = selected_id(&sheet) {
                    let title = selected(&sheet).map(|item| text(item, "title")).unwrap_or_default();
                    self.overlays.push(Overlay::Workflows(Box::new(sheet)));
                    self.overlays.push(Overlay::Confirm(delete_confirm(&id, &title)));
                    return None;
                }
            }
            _ => {}
        }
        Some(Overlay::Workflows(Box::new(sheet)))
    }

    fn workflow_detail_key(&mut self, mut sheet: WorkflowSheet, k: KeyEvent) -> Option<Overlay> {
        let Some(snapshot) = detail_snapshot(&sheet) else { return Some(Overlay::Workflows(Box::new(sheet))) };
        if let WorkflowPage::Detail(d) = &mut sheet.page
            && d.scroll.rows_key(&mut d.cursor, snapshot.steps, k)
        {
            return Some(Overlay::Workflows(Box::new(sheet)));
        }
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => sheet.page = WorkflowPage::List,
            KeyCode::Char('e') => {
                let edit = edit_from_detail(&sheet);
                if let Some(edit) = edit {
                    sheet.page = WorkflowPage::Edit(Box::new(edit));
                }
            }
            KeyCode::Char('r') => self.run_workflow(&mut sheet, &snapshot.id),
            KeyCode::Char('s') if snapshot.running => self.stop_open(&sheet),
            KeyCode::Char('p') => {
                let id = snapshot.id.clone();
                self.sheet(
                    "setWorkflowEnabled",
                    json!({"id": id, "enabled": !snapshot.enabled}),
                    Reply::Workflow(WorkflowReply::Refresh(id)),
                );
            }
            KeyCode::Char('m') => sheet.lines = !sheet.lines,
            KeyCode::Char('v') => {
                let id = snapshot.id.clone();
                self.sheet("workflowVersions", json!({"id": id}), Reply::Workflow(WorkflowReply::Versions(id)));
            }
            KeyCode::Char('d') => {
                self.overlays.push(Overlay::Workflows(Box::new(sheet)));
                self.overlays.push(Overlay::Confirm(delete_confirm(&snapshot.id, &snapshot.title)));
                return None;
            }
            KeyCode::Enter => {
                if let Some(run) = snapshot.run {
                    let page = WorkflowRun { workflow: snapshot.id, ..WorkflowRun::default() };
                    sheet.page = WorkflowPage::Run(Box::new(page));
                    self.sheet("workflowRun", json!({"runId": run}), Reply::Workflow(WorkflowReply::Run(run)));
                }
            }
            _ => {}
        }
        Some(Overlay::Workflows(Box::new(sheet)))
    }

    fn workflow_run_key(&mut self, mut sheet: WorkflowSheet, k: KeyEvent) -> Option<Overlay> {
        let Some(snap) = run_snapshot(&sheet) else { return Some(Overlay::Workflows(Box::new(sheet))) };
        if k.code == KeyCode::Char(' ')
            && let WorkflowPage::Run(page) = &mut sheet.page
            && let Some(step) = page.run.as_ref().map(|r| &r["steps"][page.cursor])
            && step["moreStates"].is_object()
            && let Some(key) = step["id"].as_str()
        {
            if !page.unfolded.remove(key) {
                page.unfolded.insert(key.to_owned());
            }
            page.refresh_folds();
            return Some(Overlay::Workflows(Box::new(sheet)));
        }
        if snap.workflow.starts_with("claude:") {
            match k.code {
                KeyCode::Esc | KeyCode::Char('q') => sheet.page = WorkflowPage::List,
                _ => {
                    if let WorkflowPage::Run(run) = &mut sheet.page {
                        run.scroll.rows_key(&mut run.cursor, snap.steps, k);
                    }
                }
            }
            return Some(Overlay::Workflows(Box::new(sheet)));
        }
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                sheet.page = WorkflowPage::Detail(Box::new(WorkflowDetail::pending(snap.workflow.clone())));
                self.fetch_workflow(&snap.workflow, false);
            }
            KeyCode::Enter => {
                if let WorkflowPage::Run(run) = &mut sheet.page {
                    run.output = !run.output;
                    run.activity = None;
                    run.scroll.top = None;
                    run.requested = None;
                }
            }
            KeyCode::Char('s') => {
                if let Some(id) = &snap.run_id {
                    self.sheet(
                        "stopWorkflowRun",
                        json!({"runId": id}),
                        Reply::Workflow(WorkflowReply::Run(id.clone())),
                    );
                }
            }
            KeyCode::Char('y') => {
                if let Some(id) = &snap.approval {
                    let run_id = snap.run_id.clone().unwrap_or_default();
                    self.sheet(
                        "decideWorkflowStep",
                        json!({"stepId": id, "approved": true}),
                        Reply::Workflow(WorkflowReply::Run(run_id)),
                    );
                }
            }
            KeyCode::Char('u') if !ctrl(k) => {
                if let Some(id) = snap.approval.clone() {
                    self.overlays.push(Overlay::Workflows(Box::new(sheet)));
                    self.overlays.push(Overlay::Confirm(Confirm {
                        title: tr("Reject this step?").into_owned(),
                        detail: snap.question,
                        note: String::new(),
                        button: "Reject",
                        act: ConfirmAct::RejectWorkflowStep(id),
                        scroll: Scroll::default(),
                    }));
                    return None;
                }
            }
            KeyCode::Char('r') => {
                if snap.can_retry
                    && let Some(id) = snap.step_id
                {
                    let run_id = snap.run_id.clone().unwrap_or_default();
                    self.sheet("retryWorkflowStep", json!({"stepId": id}), Reply::Workflow(WorkflowReply::Run(run_id)));
                }
            }
            _ => {
                if let WorkflowPage::Run(run) = &mut sheet.page {
                    run.scroll.rows_key(&mut run.cursor, snap.steps, k);
                }
            }
        }
        Some(Overlay::Workflows(Box::new(sheet)))
    }

    fn create_workflow(&mut self) {
        let Ok(graph) = serde_json::to_value(crate::workflows::default_graph()) else { return };
        self.sheet(
            "createWorkflow",
            json!({"title": "Workflow", "graph": graph}),
            Reply::Workflow(WorkflowReply::Open { id: String::new(), edit: true }),
        );
    }

    pub(in crate::tui) fn fetch_workflow(&mut self, id: &str, edit: bool) {
        self.sheet(
            "workflow",
            json!({"id": id, "reveal": false}),
            Reply::Workflow(WorkflowReply::Open { id: id.to_owned(), edit }),
        );
        if !edit {
            self.sheet(
                "workflowRuns",
                json!({"id": id, "limit": 20}),
                Reply::Workflow(WorkflowReply::Runs(id.to_owned())),
            );
        }
    }

    pub(in crate::tui) fn open_workflow_detail(&mut self, sheet: &WorkflowSheet) {
        if let WorkflowPage::Detail(d) = &sheet.page {
            self.fetch_workflow(&d.id, false);
        }
    }

    fn run_workflow(&mut self, sheet: &mut WorkflowSheet, id: &str) {
        let item = match &sheet.page {
            WorkflowPage::Detail(d) => d.body.as_ref(),
            WorkflowPage::List => selected(sheet),
            _ => None,
        };
        if let Some(item) = item.filter(|v| v["source"] == "script").cloned() {
            self.review_script(sheet, &item);
            return;
        }
        let running = match &sheet.page {
            WorkflowPage::Detail(d) => d.body.as_ref().is_some_and(|b| open_status(b["running"].as_str())),
            WorkflowPage::List => selected(sheet).is_some_and(|item| open_status(item["running"].as_str())),
            _ => false,
        };
        if running {
            self.flash("A run is already in progress");
            return;
        }
        self.sheet(
            "startWorkflowRun",
            json!({"id": id, "requestId": uuid::Uuid::new_v4().to_string()}),
            Reply::Workflow(WorkflowReply::Started),
        );
    }

    fn stop_open(&mut self, sheet: &WorkflowSheet) {
        let WorkflowPage::Detail(d) = &sheet.page else { return };
        let Some(run) = d.runs.iter().find(|r| open_status(r["status"].as_str())) else { return };
        let Some(id) = run["id"].as_str() else { return };
        self.sheet("stopWorkflowRun", json!({"runId": id}), Reply::Workflow(WorkflowReply::Runs(d.id.clone())));
    }
}

#[cfg(test)]
mod activity_tests {
    use super::*;

    #[test]
    fn only_the_expanded_agent_refreshes_on_movement_progress_and_completion() {
        let mut page = WorkflowRun {
            run: Some(json!({"steps":[
                {"id":"a","status":"failed","supportsActivity":true},
                {"id":"b","status":"running","supportsActivity":true},
                {"id":"old","kind":"agent","status":"running"}
            ]})),
            ..WorkflowRun::default()
        };
        let now = Instant::now();
        assert_eq!(page.activity_due(now), None);
        page.output = true;
        assert_eq!(page.activity_due(now), Some(("a".to_owned(), true)));
        assert_eq!(page.activity_due(now), None);
        page.cursor = 1;
        assert_eq!(page.activity_due(now), Some(("b".to_owned(), true)));
        assert_eq!(page.activity_due(now), None);
        let later = now + Duration::from_secs(3);
        assert_eq!(page.activity_due(later), None, "no overlapping reads");
        page.reading_activity = false;
        assert_eq!(page.activity_due(later), Some(("b".to_owned(), false)));
        page.run.as_mut().unwrap()["steps"][1]["status"] = json!("done");
        assert_eq!(page.activity_due(later), Some(("b".to_owned(), false)));
        assert_eq!(page.activity_due(later + Duration::from_secs(5)), None);
        page.cursor = 2;
        assert_eq!(page.activity_due(later), None);
    }
}
