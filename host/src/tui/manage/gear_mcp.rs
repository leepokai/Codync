//! The MCP part of an agent's sheet: the servers one login brings (`agentMcp`), read-only. ←/→ switches the login.

use serde_json::{Value, json};

use super::super::app::App;
use super::Reply;
use super::gear::Gear;
use crate::tui::l10n::tr;

/// One login choice in the gear sheet's picker.
#[derive(Clone, Debug)]
pub struct GearLogin {
    pub id: Option<String>,
    pub name: String,
    /// False only for a signed-out account login (API key profiles are never asked to sign in).
    pub signed_in: bool,
}

/// A server's connection state, as `agentMcp` words it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpState {
    Connected,
    NeedsAuth,
    Failed,
    Unchecked,
    Disabled,
}

impl McpState {
    fn of(word: &str) -> Self {
        match word {
            "connected" => Self::Connected,
            "needsAuth" => Self::NeedsAuth,
            "failed" => Self::Failed,
            "disabled" => Self::Disabled,
            _ => Self::Unchecked,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Connected => "Connected",
            Self::NeedsAuth => "Needs authentication",
            Self::Failed => "Failed to connect",
            Self::Unchecked => "Not checked",
            Self::Disabled => "Disabled",
        }
    }
}

#[derive(Clone, Debug)]
pub struct McpServer {
    pub name: String,
    pub account: bool,
    pub state: McpState,
    pub detail: String,
    pub reason: Option<String>,
}

/// Where the sheet's MCP part stands for the login picked.
#[derive(Clone, Debug, Default)]
pub enum Mcp {
    #[default]
    Loading,
    Failed,
    /// An agent without an MCP view: the sheet lists its static connectors instead.
    Unsupported,
    Loaded {
        checked_at: i64,
        servers: Vec<McpServer>,
    },
}

impl Mcp {
    pub fn parse(v: &Value) -> Self {
        if v["supported"] != true {
            return Self::Unsupported;
        }
        let servers = v["servers"].as_array().into_iter().flatten().filter_map(|s| {
            Some(McpServer {
                name: s["name"].as_str()?.to_owned(),
                account: s["group"] == "account",
                state: McpState::of(s["state"].as_str().unwrap_or_default()),
                detail: s["detail"].as_str().unwrap_or_default().to_owned(),
                reason: s["reason"].as_str().map(str::trim).filter(|r| !r.is_empty()).map(str::to_owned),
            })
        });
        Self::Loaded { checked_at: v["checkedAt"].as_i64().unwrap_or(0), servers: servers.collect() }
    }

    /// Whether the MCP card replaces the connectors row.
    pub fn replaces_connectors(&self) -> bool {
        !matches!(self, Self::Unsupported)
    }
}

impl Gear {
    /// The login whose MCP servers the sheet shows: `None` is the computer's default login.
    pub fn login(&self) -> Option<&str> {
        self.logins.get(self.login).and_then(|l| l.id.as_deref())
    }

    pub fn login_name(&self) -> &str {
        self.logins.get(self.login).map_or("", |l| l.name.as_str())
    }

    pub fn login_signed_in(&self) -> bool {
        self.logins.get(self.login).is_none_or(|l| l.signed_in)
    }
}

impl App {
    /// The picker's choices: the default login, then each of the agent's login profiles.
    pub(super) fn gear_logins(&self, backend: &str) -> Vec<GearLogin> {
        let default_signed_in =
            self.backends.iter().find(|b| b["id"] == backend).is_none_or(|b| b["signedIn"] != false);
        let default =
            GearLogin { id: None, name: self.default_login_profile_name(backend), signed_in: default_signed_in };
        let others = self.login_profiles(backend).unwrap_or_default().iter().filter_map(|p| {
            let id = p["id"].as_str()?.to_owned();
            let base = p["name"]
                .as_str()
                .or_else(|| p["label"].as_str())
                .or_else(|| p["email"].as_str())
                .map_or_else(|| tr("New login profile").into_owned(), str::to_owned);
            let is_api_key = p["kind"] == "apiKey";
            let name = if is_api_key { format!("{base} · {}", tr("Shared setup only")) } else { base };
            let signed_in = is_api_key || p["signedIn"] == true;
            Some(GearLogin { id: Some(id), name, signed_in })
        });
        std::iter::once(default).chain(others).collect()
    }

    /// Asks for the servers of `gear`'s picked login: `refresh` waits for a new read.
    pub(in crate::tui) fn ask_mcp(&self, gear: &mut Gear, refresh: bool) {
        gear.ask_id = gear.ask_id.wrapping_add(1);
        let body = json!({"backend": gear.backend, "loginProfile": gear.login(), "refresh": refresh});
        self.sheet("agentMcp", body, Reply::Mcp(gear.backend.clone(), gear.login().map(str::to_owned), gear.ask_id));
    }

    /// ←/→ steps the login; `r` reads again. True when the key was one of them.
    pub(super) fn gear_mcp_key(&self, gear: &mut Gear, code: crossterm::event::KeyCode) -> bool {
        use crossterm::event::KeyCode::{Char, Left, Right};
        if matches!(gear.mcp, Mcp::Unsupported) {
            return false;
        }
        match code {
            Left | Right if gear.logins.len() > 1 => {
                let n = gear.logins.len();
                gear.login = if code == Right { (gear.login + 1) % n } else { (gear.login + n - 1) % n };
                gear.opened = None;
                gear.mcp = Mcp::Loading;
                self.ask_mcp(gear, false);
            }
            Char('r') => {
                gear.opened = None;
                gear.mcp = Mcp::Loading;
                self.ask_mcp(gear, true);
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_reads_into_servers_and_an_unsupported_agent_keeps_its_connectors() {
        assert!(!Mcp::parse(&json!({"supported": false, "servers": []})).replaces_connectors());
        let Mcp::Loaded { checked_at, servers } = Mcp::parse(&json!({"supported": true, "checkedAt": 7, "servers": [
            {"name": "claude.ai Gmail", "group": "account", "state": "connected", "detail": "https://x"},
            {"name": "cloudflare", "group": "shared", "state": "needsAuth", "detail": ""},
        ]})) else {
            panic!("a supported reply loads")
        };
        assert_eq!((checked_at, servers.len()), (7, 2));
        assert!(servers[0].account && !servers[1].account);
        assert_eq!(servers[1].state, McpState::NeedsAuth);
    }

    #[test]
    fn unknown_state_defaults_to_unchecked_and_reason_is_kept() {
        let Mcp::Loaded { servers, .. } = Mcp::parse(&json!({"supported": true, "checkedAt": 9, "servers": [
            {"name": "future", "group": "shared", "state": "newState", "detail": ""},
            {"name": "broken", "group": "shared", "state": "failed", "detail": "", "reason": "  timed out  "},
        ]})) else {
            panic!("should load")
        };
        assert_eq!(servers[0].state, McpState::Unchecked);
        assert_eq!(servers[1].reason.as_deref(), Some("timed out"));
    }

    #[tokio::test]
    async fn the_picked_row_of_a_shorter_list_still_takes_keys() {
        use crossterm::event::KeyCode;

        use super::super::super::app::Overlay;
        use super::super::gear::GearLists;

        let mut app = super::super::super::app::test_app();
        let failed = |name: &str| McpServer {
            name: name.into(),
            account: false,
            state: McpState::Failed,
            detail: String::new(),
            reason: Some("timed out".into()),
        };
        // The login shown before had more servers.
        let gear = Gear {
            backend: "codex".into(),
            lists: Some(GearLists { skills: vec![], connectors: vec![], rules: vec![], plugins: vec![] }),
            failed: false,
            cursor: 40,
            scroll: super::super::Scroll::default(),
            mcp: Mcp::Loaded { checked_at: 0, servers: vec![failed("one"), failed("two")] },
            logins: vec![GearLogin { id: None, name: "Default".into(), signed_in: true }],
            login: 0,
            ask_id: 1,
            opened: None,
        };
        let last = gear.rows().len() - 1;
        assert_eq!(gear.failed_server(), Some(1), "the last row is the picked one");
        app.overlays.push(Overlay::Gear(gear));
        app.on_key(KeyCode::Enter.into());
        let Some(Overlay::Gear(gear)) = app.overlays.last() else { panic!("the sheet stays open") };
        assert_eq!((gear.opened, gear.cursor), (Some(1), last));
        app.on_key(KeyCode::Up.into());
        let Some(Overlay::Gear(gear)) = app.overlays.last() else { panic!("the sheet stays open") };
        assert_eq!(gear.cursor, last - 1, "one press moves it");
    }

    #[test]
    fn gear_rows_hide_connectors_when_mcp_replaces_them_and_show_signed_out_or_reason() {
        use super::super::Scroll;
        use super::super::gear::{GearItem, GearLists, GearRow};
        let lists = GearLists {
            skills: vec![],
            connectors: vec![GearItem { name: "local".into(), detail: String::new() }],
            rules: vec![],
            plugins: vec![],
        };
        let mut gear = Gear {
            backend: "codex".into(),
            lists: Some(lists),
            failed: false,
            cursor: 0,
            scroll: Scroll::default(),
            mcp: Mcp::Unsupported,
            logins: vec![GearLogin { id: None, name: "Default".into(), signed_in: false }],
            login: 0,
            ask_id: 1,
            opened: None,
        };
        assert!(gear.rows().iter().any(|r| matches!(r, GearRow::Heading("Connectors"))));

        gear.mcp = Mcp::Loaded {
            checked_at: 100,
            servers: vec![
                McpServer {
                    name: "GitHub".into(),
                    account: true,
                    state: McpState::Connected,
                    detail: String::new(),
                    reason: None,
                },
                McpServer {
                    name: "broken".into(),
                    account: false,
                    state: McpState::Failed,
                    detail: String::new(),
                    reason: Some("err".into()),
                },
            ],
        };
        gear.opened = Some(1);
        let rows = gear.rows();
        assert!(!rows.iter().any(|r| matches!(r, GearRow::Heading("Connectors"))));
        assert!(rows.iter().any(|r| matches!(r, GearRow::McpHeading("This login's account · ChatGPT apps"))));
        assert!(rows.iter().any(|r| matches!(r, GearRow::McpNote)), "signed-out login hides account rows behind note");
        assert!(rows.iter().any(|r| matches!(r, GearRow::McpReason(1))));
    }
}
