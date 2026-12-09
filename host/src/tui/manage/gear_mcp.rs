//! The MCP part of an agent's sheet: the servers one login brings (`agentMcp`), read-only. ←/→ switches the login.

use serde_json::{Value, json};

use super::super::app::App;
use super::Reply;
use super::gear::Gear;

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
            "needsAuth" => Self::NeedsAuth,
            "failed" => Self::Failed,
            "unchecked" => Self::Unchecked,
            "disabled" => Self::Disabled,
            _ => Self::Connected,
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
            })
        });
        Self::Loaded { checked_at: v["checkedAt"].as_i64().unwrap_or(0), servers: servers.collect() }
    }

    /// Whether the MCP card replaces the connectors row.
    pub fn replaces_connectors(&self) -> bool {
        !matches!(self, Self::Unsupported)
    }
}

/// "2 min ago" for something read at `at`, as of `now` (both ms).
pub fn ago(at: i64, now: i64) -> String {
    let minutes = (now - at).max(0) / 60_000;
    match minutes {
        0 => "just now".to_owned(),
        1..=59 => format!("{minutes} min ago"),
        _ => format!("{} h ago", minutes / 60),
    }
}

impl Gear {
    /// The login whose MCP servers the sheet shows: `None` is the computer's default login.
    pub fn login(&self) -> Option<&str> {
        self.logins.get(self.login).and_then(|(id, _)| id.as_deref())
    }

    pub fn login_name(&self) -> &str {
        self.logins.get(self.login).map_or("", |(_, name)| name.as_str())
    }
}

impl App {
    /// The picker's choices: the default login, then each of the agent's login profiles.
    pub(super) fn gear_logins(&self, backend: &str) -> Vec<(Option<String>, String)> {
        let others = self.login_profiles(backend).unwrap_or_default().iter().filter_map(|p| {
            Some((Some(p["id"].as_str()?.to_owned()), p["name"].as_str().unwrap_or("Login profile").to_owned()))
        });
        std::iter::once((None, self.default_login_profile_name(backend))).chain(others).collect()
    }

    /// Asks for the servers of `gear`'s picked login: `refresh` waits for a new read.
    pub(in crate::tui) fn ask_mcp(&self, gear: &Gear, refresh: bool) {
        let body = json!({"backend": gear.backend, "loginProfile": gear.login(), "refresh": refresh});
        self.sheet("agentMcp", body, Reply::Mcp(gear.backend.clone(), gear.login().map(str::to_owned)));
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
                gear.mcp = Mcp::Loading;
                self.ask_mcp(gear, false);
            }
            Char('r') => {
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
    fn the_time_since_a_read_is_in_minutes_then_hours() {
        assert_eq!(ago(0, 30_000), "just now");
        assert_eq!(ago(0, 120_000), "2 min ago");
        assert_eq!(ago(0, 3 * 3_600_000), "3 h ago");
    }
}
