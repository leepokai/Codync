//! Select a source first. Approving the exact preview never starts a run.
use super::super::app::{App, Overlay};
use super::{Reply, WorkflowReply, WorkflowSheet};
use crossterm::event::KeyCode;
use serde_json::{Value, json};

#[derive(Default)]
pub struct Files {
    pub items: Vec<Value>,
    pub cursor: usize,
    pub offset: usize,
    pub preview: Option<Value>,
    pub pending: Option<String>,
}

impl App {
    pub(super) fn list_sources(&self, sheet: &mut WorkflowSheet) {
        let mut files = Files::default();
        self.file_request(&mut files, "workflowProjectFiles", json!({}));
        sheet.files = Some(files);
    }

    fn file_request(&self, files: &mut Files, method: &'static str, body: Value) {
        let token = uuid::Uuid::new_v4().to_string();
        files.pending = Some(token.clone());
        self.sheet(method, body, Reply::Workflow(WorkflowReply::Files(token)));
    }

    pub(super) fn file_answer(&mut self, token: &str, result: &Value) {
        let mut open = None;
        for overlay in &mut self.overlays {
            let Overlay::Workflows(sheet) = overlay else { continue };
            let Some(files) = &mut sheet.files else { continue };
            if files.pending.as_deref() != Some(token) {
                continue;
            }
            files.pending = None;
            if let Some(list) = result["files"].as_array() {
                files.items = list.iter().filter(|x| x["workflowId"].is_null()).cloned().collect();
                for item in sheet.list.items.iter().flatten().filter(|row| row["location"]["file"].is_string()) {
                    files.items.push(json!({"file":item["location"]["file"],"workflowId":item["id"]}));
                }
                if let Some(roots) = result["unavailable"].as_array().filter(|xs| !xs.is_empty()) {
                    sheet.error = Some(roots.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" · "));
                }
            } else if result["script"].is_string() {
                files.preview = Some(result.clone());
                files.offset = 0;
            } else {
                open = result["id"]
                    .as_str()
                    .or_else(|| files.items.get(files.cursor)?["workflowId"].as_str())
                    .map(str::to_owned);
                sheet.files = None;
            }
            break;
        }
        if let Some(id) = open {
            self.fetch_workflow(&id, false);
        }
    }

    pub(super) fn files_key(&mut self, sheet: &mut WorkflowSheet, key: KeyCode) {
        let Some(files) = &mut sheet.files else { return };
        if key == KeyCode::Esc {
            sheet.error = None;
            if files.pending.is_some() || files.preview.take().is_none() {
                sheet.files = None;
            }
            return;
        }
        if files.pending.is_some() {
            return;
        }
        let Some(item) = files.items.get(files.cursor) else { return };
        let id = item["workflowId"].as_str();
        let mut body = if let Some(id) = id { json!({"id":id}) } else { item.clone() };
        if let Some(preview) = &files.preview {
            match key {
                KeyCode::Up => files.offset = files.offset.saturating_sub(1),
                KeyCode::Down => files.offset = files.offset.saturating_add(1),
                KeyCode::Char('a') if preview["changed"] != false => {
                    body["digest"] = preview["digest"].clone();
                    body["baseRevision"] = preview["revision"].clone();
                    self.file_request(
                        files,
                        if id.is_some() { "approveWorkflowFile" } else { "approveProjectWorkflow" },
                        body,
                    );
                }
                KeyCode::Enter if preview["changed"] == false => {
                    if let Some(id) = id {
                        self.fetch_workflow(id, false);
                    }
                    sheet.files = None;
                }
                _ => {}
            }
        } else {
            match key {
                KeyCode::Up => files.cursor = files.cursor.saturating_sub(1),
                KeyCode::Down => files.cursor = (files.cursor + 1).min(files.items.len() - 1),
                KeyCode::Enter => {
                    sheet.error = None;
                    self.file_request(
                        files,
                        if id.is_some() { "previewWorkflowFile" } else { "previewProjectWorkflow" },
                        body,
                    );
                }
                _ => {}
            }
        }
    }
}
