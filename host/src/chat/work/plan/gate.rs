//! Codync's gate on a plan thread's agent: every permission request it sends is answered here, by the host, with no
//! card. Reads, searches and web fetches go ahead; a command only when [`super::classify`] passes it; Codync's own
//! `chat` and `memory` tools (which refuse a plan thread what it may not do themselves); everything else is denied.

use super::classify::{self, Refusal};
use codync_agent::acp::Permission;
use serde::Serialize;

/// Why the gate denied a request (`plan_request_gated`'s `reason`).
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Its kind changes something (an edit, a delete, a move, leaving the read-only mode) or can't be told.
    Kind,
    /// A command with no command text to check.
    NoCommand,
    NotListed,
    Operator,
    Flag,
    DataFolder,
    /// Asked outside a turn (a background subagent).
    Background,
}

impl From<Refusal> for Reason {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::NotListed => Self::NotListed,
            Refusal::Operator => Self::Operator,
            Refusal::Flag => Self::Flag,
            Refusal::DataFolder => Self::DataFolder,
        }
    }
}

/// What the gate answers a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Deny(Reason),
}

/// Codync's own tools a plan thread's agent may ask to call: the host refuses whatever else of the `chat` and `memory`
/// servers a plan thread may not use.
const OWN_TOOLS: [&str; 8] = [
    super::tools::SAVE,
    super::tools::PROPOSE,
    crate::chat::decision::TOOL,
    "list_artifacts",
    "read_memory",
    "search_memory",
    "search_history",
    "dev_server_logs",
];

/// The gate's answer to `permission`.
pub fn judge(permission: &Permission) -> Verdict {
    let kind = permission.tool.kind.as_deref().unwrap_or("other");
    match kind {
        "read" | "search" | "think" | "fetch" => Verdict::Allow,
        "execute" => match permission.command.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
            None => Verdict::Deny(Reason::NoCommand),
            Some(command) => match classify::readonly_command(command) {
                Ok(()) => Verdict::Allow,
                Err(refusal) => Verdict::Deny(refusal.into()),
            },
        },
        _ if own_tool(permission.tool.title.as_deref().unwrap_or_default()) => Verdict::Allow,
        _ => Verdict::Deny(Reason::Kind),
    }
}

/// Whether a request titled `title` calls one of Codync's own tools a plan thread may use: its name, with the server
/// it is on (agents title an MCP call `mcp__chat__save_plan`, `chat.save_plan`, `save_plan (chat MCP Server)`…).
fn own_tool(title: &str) -> bool {
    let title = title.to_ascii_lowercase();
    let server = title.contains("chat") || title.contains("memory");
    server && OWN_TOOLS.iter().any(|tool| title.contains(tool))
}

/// The option that refuses the call once (`reject_once`, else `reject_always`); none: answer `cancelled`.
pub fn reject(permission: &Permission) -> Option<&str> {
    ["reject_once", "reject_always"]
        .iter()
        .find_map(|kind| permission.options.iter().find(|o| o.kind.as_deref() == Some(kind)))?
        .id
        .as_deref()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn asked(kind: &str, title: &str, command: Option<&str>) -> Permission {
        Permission::parse(&json!({
            "sessionId": "s",
            "toolCall": {"toolCallId": "t", "kind": kind, "title": title, "rawInput": {"command": command}},
            "options": [
                {"optionId": "y", "name": "Allow", "kind": "allow_once"},
                {"optionId": "n", "name": "Reject", "kind": "reject_once"},
            ],
        }))
    }

    #[test]
    fn reads_go_ahead_and_changes_are_denied() {
        for kind in ["read", "search", "think", "fetch"] {
            assert_eq!(judge(&asked(kind, "x", None)), Verdict::Allow, "{kind}");
        }
        for kind in ["edit", "delete", "move", "switch_mode", "other"] {
            assert_eq!(judge(&asked(kind, "Write x", None)), Verdict::Deny(Reason::Kind), "{kind}");
        }
    }

    #[test]
    fn a_command_runs_only_when_it_only_reads() {
        assert_eq!(judge(&asked("execute", "ls", Some("ls -la"))), Verdict::Allow);
        assert_eq!(judge(&asked("execute", "rm", Some("rm -rf x"))), Verdict::Deny(Reason::NotListed));
        assert_eq!(judge(&asked("execute", "bash", None)), Verdict::Deny(Reason::NoCommand));
        assert_eq!(judge(&asked("execute", "x", Some("ls > x"))), Verdict::Deny(Reason::Operator));
    }

    #[test]
    fn codyncs_own_tools_go_ahead_and_the_users_are_denied() {
        assert_eq!(judge(&asked("other", "mcp__chat__save_plan", None)), Verdict::Allow);
        assert_eq!(judge(&asked("other", "save_plan (chat MCP Server)", None)), Verdict::Allow);
        assert_eq!(judge(&asked("other", "mcp__memory__read_memory", None)), Verdict::Allow);
        assert_eq!(judge(&asked("other", "mcp__memory__edit_memory", None)), Verdict::Deny(Reason::Kind));
        assert_eq!(judge(&asked("other", "mcp__notion__create_page", None)), Verdict::Deny(Reason::Kind));
    }

    #[test]
    fn a_denial_picks_the_agents_reject_option() {
        assert_eq!(reject(&asked("edit", "x", None)), Some("n"));
    }
}
