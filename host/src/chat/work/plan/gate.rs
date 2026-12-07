//! Codync's gate on a plan thread's agent: every permission request it sends is answered here, by the host, with no
//! card. Reads, searches and web fetches go ahead; a command only when [`super::classify`] passes it; Codync's own
//! `chat` and `memory` tools (which refuse a plan thread what it may not do themselves) and the `computer` tools that
//! only look; everything else is denied.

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
    /// A browser script that may reach past the browser.
    Script,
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
            Refusal::Script => Self::Script,
        }
    }
}

/// What the gate answers a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Deny(Reason),
}

/// The gate's answer to `permission`.
pub fn judge(permission: &Permission) -> Verdict {
    let kind = permission.tool.kind.as_deref().unwrap_or("other");
    match kind {
        "read" | "search" | "think" | "fetch" if names_data_folder(permission) => Verdict::Deny(Reason::DataFolder),
        "read" | "search" | "think" | "fetch" => Verdict::Allow,
        "execute" => match permission.command.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
            None => Verdict::Deny(Reason::NoCommand),
            Some(command) => match classify::readonly_command(command) {
                Ok(()) => Verdict::Allow,
                Err(refusal) => Verdict::Deny(refusal.into()),
            },
        },
        "edit" | "delete" | "move" | "switch_mode" => Verdict::Deny(Reason::Kind),
        _ if own_tool(permission.tool.title.as_deref().unwrap_or_default()) => Verdict::Allow,
        _ => Verdict::Deny(Reason::Kind),
    }
}

/// Whether `command` runs a browser (`plan_request_gated`'s `browser`).
pub fn is_browser(command: &str) -> bool {
    super::browser::judge(command).is_some()
}

/// Whether a read's files (or its title) name Codync's own data folder.
fn names_data_folder(permission: &Permission) -> bool {
    let paths = permission.tool.locations.as_ref().and_then(|l| l.as_array()).into_iter().flatten();
    paths.filter_map(|l| l["path"].as_str()).chain(permission.tool.title.as_deref()).any(classify::may_name_data_folder)
}

/// Whether a request titled `title` calls one of Codync's own tools a plan thread may use: the `chat` server's
/// [`super::tools::IN_PLAN`] or a memory read. Agents title an MCP call `mcp__chat__save_plan`,
/// `chat.save_plan` or `save_plan (chat MCP Server)`, the server `codync-chat` / `codync_chat` when the user's
/// config has its own `chat`.
fn own_tool(title: &str) -> bool {
    let Some((server, tool)) = server_and_tool(&title.trim().to_ascii_lowercase()) else { return false };
    match server.strip_prefix("codync-").or_else(|| server.strip_prefix("codync_")).unwrap_or(&server) {
        "chat" => super::tools::IN_PLAN.contains(&tool.as_str()),
        "memory" => crate::chat::memory::MEMORY_READS.contains(&tool.as_str()),
        // Looking at the computer (the host refuses a plan thread the rest too).
        "computer" => crate::screen::computer_tool_reads(&tool),
        _ => false,
    }
}

/// The MCP server and tool a call's title names, in any of the forms [`own_tool`] lists.
fn server_and_tool(title: &str) -> Option<(String, String)> {
    if let Some((tool, server)) = title.strip_suffix(" mcp server)").and_then(|t| t.split_once(" (")) {
        return Some((server.to_owned(), tool.to_owned()));
    }
    let (server, tool) = match title.strip_prefix("mcp__") {
        Some(rest) => rest.split_once("__")?,
        None => title.split_once('.')?,
    };
    Some((server.to_owned(), tool.to_owned()))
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
        for kind in ["edit", "delete", "move", "switch_mode"] {
            let title = "Edit src/chat/search_memory.ts";
            assert_eq!(judge(&asked(kind, title, None)), Verdict::Deny(Reason::Kind), "{kind}");
        }
        assert_eq!(judge(&asked("read", "Read ~/.codync/token", None)), Verdict::Deny(Reason::DataFolder));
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
        assert_eq!(judge(&asked("other", "mcp__teamchat__save_plan", None)), Verdict::Deny(Reason::Kind));
        assert_eq!(judge(&asked("other", "mcp__codync_chat__save_plan", None)), Verdict::Allow);
        assert_eq!(judge(&asked("other", "chat.propose_start_work", None)), Verdict::Allow);
        if cfg!(not(target_os = "linux")) {
            assert_eq!(judge(&asked("other", "mcp__computer__list_windows", None)), Verdict::Allow);
            assert_eq!(judge(&asked("other", "mcp__codync-computer__get_window_state", None)), Verdict::Allow);
        }
        assert_eq!(judge(&asked("other", "mcp__computer__click", None)), Verdict::Deny(Reason::Kind));
        assert_eq!(judge(&asked("other", "mcp__computer__type_text", None)), Verdict::Deny(Reason::Kind));
        assert_eq!(judge(&asked("other", "mcp__computer__type_login", None)), Verdict::Deny(Reason::Kind));
        for tool in crate::chat::work::plan::tools::IN_PLAN {
            assert_eq!(judge(&asked("other", &format!("mcp__chat__{tool}"), None)), Verdict::Allow, "{tool}");
        }
    }

    #[test]
    fn a_denial_picks_the_agents_reject_option() {
        assert_eq!(reject(&asked("edit", "x", None)), Some("n"));
    }
}
