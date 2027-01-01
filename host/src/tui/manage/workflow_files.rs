//! Select a source first. Approving the exact preview never starts a run.
use super::super::app::{App, Overlay};
use super::{Reply, Scroll, WorkflowReply, WorkflowSheet};
use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

#[derive(Default)]
pub struct Files {
    pub items: Vec<Value>,
    pub cursor: usize,
    pub scroll: Scroll,
    pub preview: Option<Value>,
    pub pending: Option<String>,
}

impl App {
    pub(in crate::tui) fn has_workflow_files(&self) -> bool {
        crate::compat::at_least(&self.host_version, "2.67.1")
    }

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
            if result["files"].is_array() {
                let Some(list) = result["reviewFiles"].as_array() else {
                    sheet.error = Some("Update Codync on that computer.".into());
                    return;
                };
                files.items.clone_from(list);
                if let Some(roots) = result["unavailable"].as_array().filter(|xs| !xs.is_empty()) {
                    sheet.error = Some(roots.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" · "));
                }
            } else if result["script"].is_string() {
                files.preview = Some(result.clone());
                files.scroll = Scroll::default();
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

    pub(super) fn files_key(&mut self, sheet: &mut WorkflowSheet, event: KeyEvent) {
        let key = event.code;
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
            if files.scroll.key(event) {
                return;
            }
            match key {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::{next_request, recording_host, test_app};
    use crate::tui::net::Client;

    #[tokio::test]
    async fn a_review_scrolls_back_immediately_and_approves_only_the_previewed_revision() {
        let (base, mut requests) = recording_host().await;
        let mut app = test_app();
        app.client = Client::new(&base, Some("token"));
        let files = Files {
            items: vec![json!({"workflowId":"w"})],
            preview: Some(json!({"changed":true,"revision":3,"digest":"sample"})),
            ..Files::default()
        };
        files.scroll.max.set(1);
        let mut sheet = WorkflowSheet { files: Some(files), ..WorkflowSheet::default() };
        for key in [KeyCode::Down, KeyCode::Down, KeyCode::Up] {
            app.files_key(&mut sheet, key.into());
        }
        assert_eq!(sheet.files.as_ref().unwrap().scroll.at(), 0);
        app.files_key(&mut sheet, KeyCode::Char('a').into());
        let request = next_request(&mut requests).await;
        assert!(request.starts_with("POST /api/approveWorkflowFile "));
        assert!(request.contains(r#""baseRevision":3"#) && request.contains(r#""digest":"sample""#));
    }
}
