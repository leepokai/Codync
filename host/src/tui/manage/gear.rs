//! A read-only sheet of what one agent already brings: skills, connectors, rules and plugins.

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

use super::super::app::{App, Overlay};
use super::gear_mcp::{GearLogin, Mcp, McpServer};
use super::{Reply, Scroll};

/// One skill, connector, rule or plugin the agent keeps for itself.
#[derive(Clone, Debug)]
pub struct GearItem {
    pub name: String,
    pub detail: String,
}

/// The four lists, once `agentGear` has answered.
#[derive(Clone, Debug)]
pub struct GearLists {
    pub skills: Vec<GearItem>,
    pub connectors: Vec<GearItem>,
    pub rules: Vec<GearItem>,
    pub plugins: Vec<GearItem>,
}

/// What one agent brings, opened from its sign-in sheet.
pub struct Gear {
    pub backend: String,
    /// `None` until `agentGear` answers.
    pub lists: Option<GearLists>,
    pub failed: bool,
    pub cursor: usize,
    pub scroll: Scroll,
    /// The servers the picked login brings (`agentMcp`).
    pub mcp: Mcp,
    /// The logins ←/→ steps through (`None`: the computer's default), and the one picked.
    pub logins: Vec<GearLogin>,
    pub login: usize,
    /// Monotonic id of the latest in-flight `agentMcp` request, so stale replies are ignored.
    pub ask_id: u64,
    /// Server index whose failure/status reason is expanded inline.
    pub opened: Option<usize>,
}

pub enum GearRow {
    Heading(&'static str),
    Note,
    Item(usize, usize),
    McpHeading(&'static str),
    McpNote,
    McpServer(usize),
    McpReason(usize),
}

impl Gear {
    fn sections(&self) -> [(&'static str, &[GearItem]); 4] {
        let empty: &[GearItem] = &[];
        let lists = self.lists.as_ref();
        let connectors =
            if self.mcp.replaces_connectors() { empty } else { lists.map_or(empty, |l| l.connectors.as_slice()) };
        [
            ("Skills", lists.map_or(empty, |l| l.skills.as_slice())),
            ("Connectors", connectors),
            ("Rules", lists.map_or(empty, |l| l.rules.as_slice())),
            ("Plugins", lists.map_or(empty, |l| l.plugins.as_slice())),
        ]
    }

    pub fn rows(&self) -> Vec<GearRow> {
        if self.lists.is_none() || self.failed {
            return vec![GearRow::Note];
        }
        let mut rows = Vec::new();
        for (section, (label, items)) in self.sections().into_iter().enumerate() {
            if items.is_empty() {
                continue;
            }
            rows.push(GearRow::Heading(label));
            rows.extend((0..items.len()).map(|index| GearRow::Item(section, index)));
        }
        rows.extend(self.mcp_rows());
        if rows.is_empty() { vec![GearRow::Note] } else { rows }
    }

    fn mcp_rows(&self) -> Vec<GearRow> {
        let Mcp::Loaded { servers, .. } = &self.mcp else {
            return if matches!(self.mcp, Mcp::Unsupported) { Vec::new() } else { vec![GearRow::McpNote] };
        };
        let account_heading =
            if self.backend == "codex" { "This login's account · ChatGPT apps" } else { "This login's account" };
        let mut rows = Vec::new();
        for (account, heading) in [(true, account_heading), (false, "From shared setup")] {
            let of_group: Vec<usize> = if account && !self.login_signed_in() {
                Vec::new()
            } else {
                (0..servers.len()).filter(|&i| servers[i].account == account).collect()
            };
            if of_group.is_empty() && !account {
                continue;
            }
            rows.push(GearRow::McpHeading(heading));
            if of_group.is_empty() {
                rows.push(GearRow::McpNote);
            }
            for index in of_group {
                rows.push(GearRow::McpServer(index));
                if self.opened == Some(index) && servers[index].reason.is_some() {
                    rows.push(GearRow::McpReason(index));
                }
            }
        }
        rows
    }

    pub fn server(&self, index: usize) -> Option<&McpServer> {
        match &self.mcp {
            Mcp::Loaded { servers, .. } => servers.get(index),
            _ => None,
        }
    }

    /// The picked server that failed and says why: what ↵ opens.
    pub fn failed_server(&self) -> Option<usize> {
        let rows = self.rows();
        let Some(GearRow::McpServer(index)) = rows.get(self.cursor.min(rows.len().saturating_sub(1))) else {
            return None;
        };
        self.server(*index).is_some_and(|s| s.reason.is_some()).then_some(*index)
    }

    pub fn count_of(&self, label: &str) -> usize {
        let Some(lists) = &self.lists else { return 0 };
        match label {
            "Skills" => lists.skills.len(),
            "Connectors" => lists.connectors.len(),
            "Rules" => lists.rules.len(),
            "Plugins" => lists.plugins.len(),
            _ => 0,
        }
    }

    pub fn item(&self, section: usize, index: usize) -> Option<&GearItem> {
        self.sections().get(section).and_then(|(_, items)| items.get(index))
    }
}

pub(super) fn items(value: &Value) -> Vec<GearItem> {
    value.as_array().map_or(Vec::new(), |rows| {
        rows.iter()
            .filter_map(|row| {
                let name = row["name"].as_str()?.trim();
                if name.is_empty() {
                    return None;
                }
                let detail = row["description"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .or_else(|| row["detail"].as_str())
                    .unwrap_or("")
                    .to_owned();
                Some(GearItem { name: name.to_owned(), detail })
            })
            .collect()
    })
}

impl App {
    pub(in crate::tui) fn open_agent_gear(&mut self, backend: &str) {
        let logins = self.gear_logins(backend);
        let supported = self.backends.iter().any(|b| b["id"] == backend && b["agentMcp"] == true);
        let mut gear = Gear {
            backend: backend.to_owned(),
            lists: None,
            failed: false,
            cursor: 0,
            scroll: Scroll::default(),
            mcp: if supported { Mcp::Loading } else { Mcp::Unsupported },
            logins,
            login: 0,
            ask_id: 0,
            opened: None,
        };
        if supported {
            self.ask_mcp(&mut gear, false);
        }
        self.overlays.push(Overlay::Gear(gear));
        self.sheet("agentGear", json!({"backend": backend}), Reply::Gear(backend.to_owned()));
    }

    pub(in crate::tui) fn gear_key(&self, mut gear: Gear, k: KeyEvent) -> Option<Overlay> {
        let rows = gear.rows();
        // Another login's list can be shorter: the last row is the picked one then, as it is drawn.
        gear.cursor = gear.cursor.min(rows.len().saturating_sub(1));
        if gear.scroll.rows_key(&mut gear.cursor, rows.len(), k) {
            return Some(Overlay::Gear(gear));
        }
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => return None,
            KeyCode::Enter | KeyCode::Char(' ') => {
                if let Some(index) = gear.failed_server() {
                    gear.opened = if gear.opened == Some(index) { None } else { Some(index) };
                }
            }
            code => {
                self.gear_mcp_key(&mut gear, code);
            }
        }
        Some(Overlay::Gear(gear))
    }
}
