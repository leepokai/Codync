//! The computer's installs (`agentSetups`, host/src/agent/term/setups.rs): an agent's install, or Codync's Node.js,
//! runs on the computer on its own. The agents list and an agent's sheet show where it stands; one that ends or asks
//! something while its terminal isn't on screen is a toast (and a desktop notification while the terminal app is in
//! the background), as the other apps' Marketplace notice.

use super::App;
use crate::tui::l10n::{fill, tr};
use serde_json::{Value, json};

impl App {
    /// The installs as the host has them now: `hello` (no news), or an `agentSetups` event.
    pub(super) fn setups_changed(&mut self, next: &Value, live: bool) {
        let next = next.as_array().cloned().unwrap_or_default();
        let noticed: Vec<Value> = if live {
            next.iter()
                .filter(|s| {
                    s["state"] != "running"
                        && self.agent_setups.iter().find(|p| p["term"] == s["term"]).map(|p| &p["state"])
                            != Some(&s["state"])
                })
                .cloned()
                .collect()
        } else {
            vec![]
        };
        self.agent_setups = next;
        let mut ended = false;
        for s in &noticed {
            ended |= s["state"] == "done" || s["state"] == "failed";
            // The terminal on screen shows it already.
            if self.shell.as_ref().is_some_and(|sh| sh.id == s["term"]) {
                continue;
            }
            let name = self.setup_name(s);
            let (phrase, need) = match s["state"].as_str() {
                Some("done") => ("{name} is installed", false),
                Some("failed") => ("Couldn't install {name}", true),
                _ => ("{name} needs your input", true),
            };
            self.toast(fill(&tr(phrase), &[("name", &name)]), need);
        }
        if ended {
            self.call("refreshBackends", json!({}), super::After::Backends);
        }
    }

    /// The latest run of `step` (`install` or `node`) for agent `backend`, if the computer has one.
    pub(in crate::tui) fn setup_of(&self, backend: &str, step: &str) -> Option<&Value> {
        let id = if step == "node" { "" } else { backend };
        self.agent_setups.iter().rev().find(|s| s["step"] == step && s["backend"] == id)
    }

    fn setup_name(&self, setup: &Value) -> String {
        if setup["step"] == "node" {
            return "Node.js".into();
        }
        let id = setup["backend"].as_str().unwrap_or_default();
        self.backends.iter().find(|b| b["id"] == id).and_then(|b| b["name"].as_str()).unwrap_or(id).to_owned()
    }
}

/// An install's state, as a row says it: `None` once it is neither going nor failed.
pub fn setup_status(setup: Option<&Value>) -> Option<&'static str> {
    match setup?["state"].as_str()? {
        "running" => Some("Installing…"),
        "needsInput" => Some("Needs your input"),
        "failed" => Some("Couldn't install"),
        _ => None,
    }
}

/// Still going: running, or stopped at a question.
pub fn setup_live(setup: Option<&Value>) -> bool {
    setup.is_some_and(|s| s["state"] == "running" || s["state"] == "needsInput")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::test_app;

    fn setup(term: &str, state: &str) -> Value {
        json!({"backend": "dsh", "step": "install", "term": term, "command": "npm install -g x", "state": state})
    }

    /// The hello's installs are no news; an install that ends or asks something while live is a toast, once, and the
    /// agents are read again when one ended.
    #[tokio::test]
    async fn an_install_that_ends_or_asks_is_told_once() {
        let mut app = test_app();
        app.backends = vec![json!({"id": "dsh", "name": "DeepSeek Harness"})];
        app.setups_changed(&json!([setup("t", "failed")]), false);
        assert!(app.toasts.is_empty(), "a run that ended while away is no news");
        app.setups_changed(&json!([setup("u", "running")]), true);
        assert!(app.toasts.is_empty());
        assert_eq!(setup_status(app.setup_of("dsh", "install")), Some("Installing…"));
        assert!(setup_live(app.setup_of("dsh", "install")));
        app.setups_changed(&json!([setup("u", "needsInput")]), true);
        assert_eq!(
            app.toasts.last().map(|t| (t.text.as_str(), t.need)),
            Some(("DeepSeek Harness needs your input", true))
        );
        app.setups_changed(&json!([setup("u", "done")]), true);
        assert_eq!(app.toasts.last().map(|t| t.text.as_str()), Some("DeepSeek Harness is installed"));
        app.setups_changed(&json!([setup("u", "done")]), true);
        assert_eq!(app.toasts.len(), 2, "the same state again says nothing");
        assert_eq!(setup_status(app.setup_of("dsh", "install")), None);
        assert_eq!(app.setup_of("other", "install"), None);
    }

    /// A failed run's row opens its log (and `t` tries again); one still going or finished starts `agentSetup`.
    #[tokio::test]
    async fn only_a_failed_run_opens_its_log() {
        use crate::tui::manage::SetupRow;
        let mut app = test_app();
        app.setups_changed(&json!([setup("t", "failed")]), false);
        assert_eq!(app.failed_setup("dsh", Some(&SetupRow::Install)), Some(("install", "t".to_owned())));
        assert_eq!(app.failed_setup("dsh", Some(&SetupRow::Node)), None);
        assert_eq!(app.failed_setup("dsh", Some(&SetupRow::Login)), None);
        app.setups_changed(&json!([setup("u", "done")]), false);
        assert_eq!(app.failed_setup("dsh", Some(&SetupRow::Install)), None);
    }
}
