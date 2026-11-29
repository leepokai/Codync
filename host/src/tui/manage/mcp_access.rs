//! The MCP access sheet: the outside apps that may drive this computer's threads, and the computer's own levels
//! (`mcpClients`; docs/features/mcp-access.md). ←/→ changes the selected row's level, n gives a new app access (its
//! token shown once, y copies the command with it), s lets the selected app run routines and workflows (with Full
//! access) or stops it, r renews an app, x revokes it after a second x.

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

use super::super::app::{After, App, Editor, Overlay, copy};
use crate::chat::team::control::Level;

/// The computer's own levels, in the order the sheet lists them before the apps: the host's key, its name, what it is.
pub const OWN: [(&str, &str, &str); 3] = [
    ("max", "Most an app may do", "An app given more acts as if given this."),
    ("local", "Sessions on this computer", "Coding agents here without a token. Any program of yours can act as one."),
    (
        "cloud",
        "Cloud assistants",
        "ChatGPT or Claude through your Codync account. Codync's cloud can read these calls.",
    ),
];

#[derive(Default)]
pub enum McpStep {
    #[default]
    List,
    /// Naming a new app.
    Name(Editor),
    /// The command with a new app's token, shown this once.
    Token(String),
    /// Asked once to revoke this app.
    Revoke(String),
}

#[derive(Default)]
pub struct McpSheet {
    /// `mcpClients`' answer; none until it came, or from a host before MCP access.
    pub data: Option<Value>,
    pub cursor: usize,
    pub step: McpStep,
    pub error: Option<String>,
    /// Changes waiting for the one the host is taking now: sent one at a time, so they land in the order made.
    writes: std::collections::VecDeque<(&'static str, Value)>,
    /// A change is on its way to the host.
    writing: bool,
    /// A new app is being made: its reply carries the token, shown only once.
    creating: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum McpReply {
    View,
    Created,
    Changed,
}

impl McpSheet {
    /// The apps still let in, as the host lists them.
    pub fn apps(&self) -> Vec<&Value> {
        let all = self.data.as_ref().and_then(|d| d["clients"].as_array());
        all.into_iter().flatten().filter(|c| c["revokedAt"].is_null()).collect()
    }

    fn rows(&self) -> usize {
        OWN.len() + self.apps().len()
    }

    /// The selected app, as the sheet shows it.
    fn app_mut(&mut self) -> Option<&mut Value> {
        let i = self.cursor.checked_sub(OWN.len())?;
        let all = self.data.as_mut()?["clients"].as_array_mut()?;
        all.iter_mut().filter(|c| c["revokedAt"].is_null()).nth(i)
    }

    /// Moves the selected row's level one step (`by`) on screen, and the call that tells the host. Shown at once, so
    /// a key pressed before the host answers steps on from it, never from the host's last answer.
    pub fn step_selected(&mut self, by: i8) -> Option<(&'static str, Value)> {
        if let Some(app) = self.app_mut() {
            let level = step_level(app["access"].as_str().unwrap_or_default(), by);
            app["access"] = json!(level);
            return Some(("mcpClientUpdate", json!({"id": app["id"], "access": level})));
        }
        let own = OWN.get(self.cursor)?.0;
        let levels = &mut self.data.as_mut()?["levels"];
        let level = step_level(levels[own].as_str().unwrap_or_default(), by);
        levels[own] = json!(level);
        let mut body = serde_json::Map::new();
        body.insert(own.into(), json!(level));
        Some(("setMcpAccess", body.into()))
    }

    /// Queues a change; the one to send now, when none is on its way.
    pub fn write(&mut self, method: &'static str, body: Value) -> Option<(&'static str, Value)> {
        self.writes.push_back((method, body));
        if self.writing { None } else { self.next_write() }
    }

    /// A change is on its way to the host, or waits to go.
    pub fn saving(&self) -> bool {
        self.writing || self.creating
    }

    /// The change to send once the host answered the last one, if one waits.
    pub fn next_write(&mut self) -> Option<(&'static str, Value)> {
        let next = self.writes.pop_front();
        self.writing = next.is_some();
        next
    }

    /// Switches whether the selected app may run routines and workflows, on screen at once as [`Self::step_selected`].
    pub fn switch_runs(&mut self) -> Option<Value> {
        let app = self.app_mut()?;
        let runs = app["runs"] != true;
        app["runs"] = runs.into();
        Some(json!({"id": app["id"], "runs": runs}))
    }
}

/// The level after (`+1`) or before (`-1`) `now` (as the host spells it), staying within the ladder.
pub fn step_level(now: &str, by: i8) -> Level {
    let at = Level::parse(now).and_then(|l| Level::ALL.iter().position(|x| *x == l)).unwrap_or(0);
    let next = if by > 0 { (at + 1).min(Level::ALL.len() - 1) } else { at.saturating_sub(1) };
    Level::ALL[next]
}

/// Whole days an app's access has left, rounded up as the desktop app does; none once it expired.
pub fn days_left(expires_at: i64, now: i64) -> Option<i64> {
    let day = 86_400_000;
    let left = expires_at - now;
    (left > 0).then(|| (left + day - 1) / day)
}

impl App {
    pub fn open_mcp_access(&mut self) {
        self.call("mcpClients", json!({}), After::Mcp(McpReply::View));
        self.overlays.push(Overlay::Mcp(Box::default()));
    }

    pub(in crate::tui) fn mcp_reply(&mut self, r: McpReply, res: Result<Value, String>) {
        let Some(Overlay::Mcp(s)) = self.overlays.iter_mut().rev().find(|o| matches!(o, Overlay::Mcp(_))) else {
            return;
        };
        if let McpReply::Changed = r {
            // The next change goes once this one landed; the list is read again after the last.
            let next = s.next_write();
            if let Err(e) = res {
                s.error = Some(e);
            }
            return match next {
                Some((method, body)) => self.call(method, body, After::Mcp(McpReply::Changed)),
                None => self.call("mcpClients", json!({}), After::Mcp(McpReply::View)),
            };
        }
        if let McpReply::Created = r {
            s.creating = false;
        }
        match (r, res) {
            (_, Err(e)) => s.error = Some(e),
            (McpReply::View, Ok(v)) => {
                s.error = None;
                s.data = Some(v);
                s.cursor = s.cursor.min(s.rows().saturating_sub(1));
            }
            (McpReply::Created, Ok(v)) => {
                s.step = McpStep::Token(v["command"].as_str().unwrap_or_default().to_owned());
                self.call("mcpClients", json!({}), After::Mcp(McpReply::View));
            }
            (McpReply::Changed, Ok(_)) => {}
        }
    }

    pub(in crate::tui) fn mcp_key(&mut self, mut s: Box<McpSheet>, k: KeyEvent) -> Option<Overlay> {
        s.step = match std::mem::take(&mut s.step) {
            McpStep::List => return self.mcp_list_key(s, k),
            McpStep::Name(name) => self.mcp_name_key(&mut s, name, k),
            McpStep::Token(command) => self.mcp_token_key(command, k),
            McpStep::Revoke(id) => {
                if k.code == KeyCode::Char('x') {
                    self.mcp_write(&mut s, "mcpClientRevoke", json!({"id": id}));
                }
                McpStep::List
            }
        };
        Some(Overlay::Mcp(s))
    }

    fn mcp_name_key(&mut self, s: &mut McpSheet, mut name: Editor, k: KeyEvent) -> McpStep {
        match k.code {
            KeyCode::Esc => McpStep::List,
            KeyCode::Enter if !name.text.trim().is_empty() => {
                // What a new app may do is the host's default.
                self.call("mcpClientCreate", json!({"label": name.text.trim()}), After::Mcp(McpReply::Created));
                // Open until the token comes, or it would be lost with the sheet.
                s.creating = true;
                McpStep::List
            }
            _ => {
                name.key(k);
                McpStep::Name(name)
            }
        }
    }

    fn mcp_token_key(&mut self, command: String, k: KeyEvent) -> McpStep {
        match k.code {
            KeyCode::Char('y') => {
                copy(&command);
                self.flash("Copied: it isn't shown again");
                McpStep::Token(command)
            }
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => McpStep::List,
            _ => McpStep::Token(command),
        }
    }

    /// Sends a change to the host, after any still on its way.
    fn mcp_write(&self, s: &mut McpSheet, method: &'static str, body: Value) {
        if let Some((method, body)) = s.write(method, body) {
            self.call(method, body, After::Mcp(McpReply::Changed));
        }
    }

    fn mcp_list_key(&mut self, mut s: Box<McpSheet>, k: KeyEvent) -> Option<Overlay> {
        let app = s.cursor.checked_sub(OWN.len()).and_then(|i| s.apps().get(i).map(|a| (*a).clone()));
        match k.code {
            // It stays open until every change it sent has landed, so closing it never drops one.
            KeyCode::Esc | KeyCode::Char('q') if s.saving() => self.flash("Saving…"),
            KeyCode::Esc | KeyCode::Char('q') => return None,
            KeyCode::Up | KeyCode::Char('k') => s.cursor = s.cursor.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => s.cursor = (s.cursor + 1).min(s.rows().saturating_sub(1)),
            KeyCode::Char('n') => s.step = McpStep::Name(Editor::default()),
            KeyCode::Left | KeyCode::Right | KeyCode::Char('h' | 'l') => {
                let by = if matches!(k.code, KeyCode::Right | KeyCode::Char('l')) { 1 } else { -1 };
                if let Some((method, body)) = s.step_selected(by) {
                    self.mcp_write(&mut s, method, body);
                }
            }
            KeyCode::Char('s') => {
                if let Some(body) = s.switch_runs() {
                    self.mcp_write(&mut s, "mcpClientUpdate", body);
                }
            }
            KeyCode::Char('r') => {
                if let Some(app) = app {
                    self.mcp_write(&mut s, "mcpClientUpdate", json!({"id": app["id"], "renew": true}));
                }
            }
            KeyCode::Char('x') => {
                if let Some(id) = app.as_ref().and_then(|a| a["id"].as_str()) {
                    s.step = McpStep::Revoke(id.to_owned());
                }
            }
            _ => {}
        }
        Some(Overlay::Mcp(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_steps_along_the_ladder_and_stops_at_its_ends_and_days_round_up() {
        assert_eq!(step_level("ask", 1), Level::Auto);
        assert_eq!(step_level("full", 1), Level::Full);
        assert_eq!(step_level("readOnly", -1), Level::ReadOnly);
        assert_eq!(step_level("unknown", 1), Level::Ask, "an unknown level starts from the least");
        let day = 86_400_000;
        assert_eq!(
            (days_left(10 + day / 2, 10), days_left(10 + 3 * day, 10), days_left(10, 10)),
            (Some(1), Some(3), None)
        );
        let sheet = McpSheet {
            data: Some(json!({"clients": [{"id": "a", "revokedAt": null}, {"id": "b", "revokedAt": 5}]})),
            ..McpSheet::default()
        };
        assert_eq!(sheet.apps().len(), 1, "a revoked app is gone from the list");
        assert_eq!(sheet.rows(), 4);
    }

    #[test]
    fn keys_pressed_before_the_host_answers_step_on_from_what_the_sheet_shows() {
        let mut sheet = McpSheet {
            data: Some(json!({"levels": {"max": "auto"},
                "clients": [{"id": "gone", "revokedAt": 5}, {"id": "a", "access": "ask", "runs": false, "revokedAt": null}]})),
            cursor: OWN.len(),
            ..McpSheet::default()
        };
        let access = |s: &mut McpSheet, by| s.step_selected(by).map(|(_, body)| body["access"].clone());
        assert_eq!(access(&mut sheet, 1), Some(json!("auto")));
        assert_eq!(access(&mut sheet, 1), Some(json!("full")), "twice is two steps");
        assert_eq!(access(&mut sheet, -1), Some(json!("auto")), "and back is one step back");
        assert_eq!(sheet.switch_runs().map(|b| b["runs"].clone()), Some(json!(true)));
        assert_eq!(sheet.switch_runs().map(|b| b["runs"].clone()), Some(json!(false)), "a second s switches it back");
        sheet.cursor = 0;
        assert_eq!(sheet.step_selected(1), Some(("setMcpAccess", json!({"max": "full"}))));
        assert_eq!(sheet.step_selected(-1), Some(("setMcpAccess", json!({"max": "auto"}))));
    }

    #[test]
    fn changes_go_to_the_host_one_at_a_time_in_the_order_made() {
        let mut sheet = McpSheet::default();
        let up = json!({"max": "full"});
        let down = json!({"max": "auto"});
        assert_eq!(sheet.write("setMcpAccess", up.clone()), Some(("setMcpAccess", up)));
        assert_eq!(sheet.write("setMcpAccess", down.clone()), None, "the second waits for the first");
        assert!(sheet.saving(), "and the sheet stays open meanwhile");
        assert_eq!(sheet.next_write(), Some(("setMcpAccess", down)), "and goes once it landed");
        assert_eq!(sheet.next_write(), None);
        assert!(!sheet.saving());
        let making = McpSheet { creating: true, ..McpSheet::default() };
        assert!(making.saving(), "a new app's token is on its way: the sheet stays open for it");
        assert_eq!(sheet.write("mcpClientRevoke", json!({"id": "a"})).map(|(m, _)| m), Some("mcpClientRevoke"));
    }
}
