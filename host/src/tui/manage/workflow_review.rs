//! Local run preview. Changes invalidate the previous response immediately.
use super::super::app::{App, Editor};
use super::super::l10n::fill;
use super::{Reply, WorkflowReply, WorkflowSheet};
use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

pub struct Review {
    pub bots: Vec<(String, String)>,
    pub selected: usize,
    pub args: Editor,
    pub editing: bool,
    pub setting: Option<(&'static str, Editor)>,
    pub script: bool,
    pub offset: usize,
    pub body: Value,
    pub reply: Option<Value>,
    pub token: String,
    pub sending: bool,
}

impl App {
    pub(super) fn review_script(&mut self, sheet: &mut WorkflowSheet, item: &Value) {
        let owner = item["starterOwner"].as_str();
        let mut bots: Vec<_> = self
            .bots
            .values()
            .filter(|b| !b.group && !b.plain && owner.map_or(!b.hidden, |id| id == b.id))
            .map(|b| (b.name.clone(), b.id.clone()))
            .collect();
        bots.sort();
        let Some((_, starter)) = bots.first() else {
            // The host still checks any required starter and existing grant.
            self.sheet(
                "startWorkflowRun",
                json!({"id": item["id"], "requestId": uuid::Uuid::new_v4().to_string()}),
                Reply::Workflow(WorkflowReply::Started),
            );
            return;
        };
        let body = json!({"id":item["id"],"baseRevision":item["revision"],"starter":starter,"overrides":{"steps":{}}});
        let mut review = Review {
            bots,
            selected: 0,
            args: Editor::with("{}"),
            editing: false,
            setting: None,
            script: false,
            offset: 0,
            body,
            reply: None,
            token: String::new(),
            sending: false,
        };
        self.preview_review(&mut review);
        sheet.review = Some(review);
    }

    pub(super) fn preview_review(&mut self, r: &mut Review) {
        r.token = uuid::Uuid::new_v4().to_string();
        r.reply = None;
        r.offset = 0;
        self.sheet("previewWorkflowRun", r.body.clone(), Reply::Workflow(WorkflowReply::Review(r.token.clone())));
    }

    pub(super) fn review_key(&mut self, sheet: &mut WorkflowSheet, k: KeyEvent) {
        let Some(r) = &mut sheet.review else { return };
        if r.sending {
            return;
        }
        if let Some((field, editor)) = &mut r.setting {
            match k.code {
                KeyCode::Esc => {
                    r.setting = None;
                    sheet.error = None;
                }
                KeyCode::Enter => {
                    let value = match serde_json::from_str::<Value>(&editor.text) {
                        Ok(value) => value,
                        Err(e) => {
                            sheet.error = Some(fill("That isn't valid JSON: {error}", &[("error", &e.to_string())]));
                            return;
                        }
                    };
                    if *field == "overrides" {
                        r.body["overrides"] = value;
                        r.setting = None;
                        self.preview_review(r);
                    } else {
                        let method =
                            if *field == "modelNames" { "setWorkflowModelNames" } else { "setWorkflowStepsAtOnce" };
                        r.sending = true;
                        self.sheet(
                            method,
                            json!({(*field):value}),
                            Reply::Workflow(WorkflowReply::ReviewSettings(r.token.clone())),
                        );
                    }
                }
                _ => {
                    editor.key(k);
                }
            }
            return;
        }
        if r.editing {
            match k.code {
                KeyCode::Esc | KeyCode::Enter => r.editing = false,
                _ => {
                    r.args.key(k);
                }
            }
            return;
        }
        match k.code {
            KeyCode::Esc => {
                sheet.review = None;
                sheet.error = None;
            }
            KeyCode::Char('i') => r.editing = true,
            KeyCode::Char('o') => r.setting = Some(("overrides", Editor::with(&r.body["overrides"].to_string()))),
            KeyCode::Char('m' | 'c') => {
                let method = if k.code == KeyCode::Char('m') { "workflowModelNames" } else { "workflowSettings" };
                r.sending = true;
                self.sheet(method, json!({}), Reply::Workflow(WorkflowReply::ReviewSettings(r.token.clone())));
            }
            KeyCode::Char('v') => {
                r.script = !r.script;
                r.offset = 0;
            }
            KeyCode::Up => r.offset = r.offset.saturating_sub(1),
            KeyCode::Down => r.offset = r.offset.saturating_add(1),
            KeyCode::Left | KeyCode::Right => {
                let delta = if k.code == KeyCode::Right { 1 } else { r.bots.len() - 1 };
                r.selected = (r.selected + delta) % r.bots.len();
                r.body["starter"] = json!(r.bots[r.selected].1);
                sheet.error = None;
                self.preview_review(r);
            }
            KeyCode::Char('1' | 'a') => {
                let Some(preview) = &r.reply else { return };
                let args = match serde_json::from_str::<Value>(&r.args.text) {
                    Ok(v) => v,
                    Err(error) => {
                        sheet.error = Some(fill("That isn't valid JSON: {error}", &[("error", &error.to_string())]));
                        return;
                    }
                };
                let mut body = r.body.clone();
                body["requestId"] = json!(uuid::Uuid::new_v4().to_string());
                body["args"] = args;
                body["digest"] = preview["digest"].clone();
                body["remember"] = json!(k.code == KeyCode::Char('a'));
                r.sending = true;
                self.sheet("startReviewedWorkflowRun", body, Reply::Workflow(WorkflowReply::Started));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::{Bot, test_app};

    #[tokio::test]
    async fn an_empty_roster_lets_the_host_check_a_script_without_a_starter() {
        use crate::tui::app::{next_request, recording_host};
        use crate::tui::net::Client;
        let (base, mut requests) = recording_host().await;
        let mut app = test_app();
        app.client = Client::new(&base, Some("token"));
        let mut sheet = WorkflowSheet::default();
        app.review_script(&mut sheet, &json!({"id":"w","revision":1}));
        let request = next_request(&mut requests).await;
        assert!(request.starts_with("POST /api/startWorkflowRun ") && request.contains(r#""id":"w""#));
        assert!(sheet.review.is_none());
    }

    #[tokio::test]
    async fn only_the_hidden_owner_can_start_its_workflow() {
        let mut app = test_app();
        for id in ["visible", "owner", "other"] {
            app.bots.insert(id.into(), Bot::parse(&json!({"id":id,"name":id,"hidden":id!="visible"})).unwrap());
        }
        let mut sheet = WorkflowSheet::default();
        app.review_script(&mut sheet, &json!({"id":"w","revision":1,"starterOwner":"owner"}));
        let review = sheet.review.unwrap();
        assert_eq!(review.bots.len(), 1);
        assert_eq!(review.body["starter"], "owner");
    }

    #[tokio::test]
    async fn switching_starters_discards_the_previous_preview_before_approval() {
        let mut app = test_app();
        for id in ["a", "b"] {
            app.bots.insert(id.into(), Bot::parse(&json!({"id":id,"name":id})).unwrap());
        }
        let mut sheet = WorkflowSheet::default();
        app.review_script(&mut sheet, &json!({"id":"w","revision":1}));
        let first = sheet.review.as_mut().unwrap();
        first.reply = Some(json!({"digest":"old"}));
        let old = first.token.clone();
        app.review_key(&mut sheet, KeyCode::Right.into());
        app.review_key(&mut sheet, KeyCode::Char('a').into());
        let current = sheet.review.unwrap();
        assert_ne!(current.token, old);
        assert_eq!(current.body["starter"], "b");
        assert!(current.reply.is_none());
        assert!(!current.sending);
    }
}
