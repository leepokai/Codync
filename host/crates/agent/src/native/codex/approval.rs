//! Codex's approval of an MCP tool call: an MCP elicitation with an empty form, marked
//! `codex_approval_kind: mcp_tool_call`. The session asks it as a permission card on the call it is about, and sends
//! the answer back as Codex's elicitation reply.

use crate::events::Event;
use serde_json::{Map, Value, json};

/// The MCP calls of the running turn, from `item/started` until they end, oldest first. Codex's approval names its
/// server, tool and arguments but not its call (`mcpServer/elicitation/request` has no item id), so its card is put on
/// the running call it matches.
#[derive(Debug, Default)]
pub struct McpCalls(Vec<McpCall>);

#[derive(Debug)]
struct McpCall {
    id: String,
    /// `server.tool`, as the reader titles an MCP call.
    title: String,
    arguments: Option<Value>,
    /// Whether an approval's card is already on it.
    carded: bool,
}

impl McpCalls {
    /// Follows the turn: a call that starts joins, one that ends leaves, and the turn's end clears the rest.
    pub fn saw(&mut self, event: &Event) {
        match event {
            Event::ToolStarted(call) if call.kind.as_deref() == Some("other") => {
                if let Some(title) = &call.title {
                    let (id, arguments) = (call.id.clone(), call.input.clone());
                    self.0.push(McpCall { id, title: title.clone(), arguments, carded: false });
                }
            }
            Event::ToolUpdated(call) if call.status.as_deref().is_some_and(|s| s != "in_progress") => {
                self.0.retain(|c| c.id != call.id);
            }
            Event::TurnEnded(_) => self.0.clear(),
            _ => {}
        }
    }

    /// The call an approval of `server`'s `tool` with `arguments` is about: the oldest running one with no card yet and
    /// the same arguments, else the oldest with no card yet to that tool. `None` when no such call runs.
    pub fn claim(&mut self, server: &str, tool: &str, arguments: &Value) -> Option<String> {
        let title = format!("{server}.{tool}");
        let open = |c: &McpCall| !c.carded && c.title == title;
        let same = self.0.iter().position(|c| open(c) && c.arguments.as_ref() == Some(arguments));
        let at = same.or_else(|| self.0.iter().position(open))?;
        let call = &mut self.0[at];
        call.carded = true;
        Some(call.id.clone())
    }
}

/// Whether an MCP elicitation is Codex's own approval of a tool call: marked so, with nothing to fill in.
pub fn is_tool_approval(params: &Value) -> bool {
    params["_meta"]["codex_approval_kind"] == "mcp_tool_call"
        && params["requestedSchema"]["properties"].as_object().is_none_or(Map::is_empty)
}

/// Whether Codex's MCP tool approval offers to remember the answer for the session (its `persist`).
pub fn offers_session(meta: &Value) -> bool {
    let persist = &meta["persist"];
    persist == "session" || persist.as_array().is_some_and(|p| p.iter().any(|m| m == "session"))
}

/// Codex's reply to its MCP tool approval for the option picked: "for this session" only where its `persist` offers
/// it (else once); a refusal declines, a cancelled card cancels.
pub fn reply(picked: Option<&str>, meta: &Value) -> Value {
    match picked {
        Some("allow-always") if offers_session(meta) => {
            json!({"action": "accept", "content": null, "_meta": {"persist": "session"}})
        }
        Some("allow-once" | "allow-always") => json!({"action": "accept", "content": null, "_meta": null}),
        Some(_) => json!({"action": "decline", "content": null, "_meta": null}),
        None => json!({"action": "cancel", "content": null, "_meta": null}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{ToolCall, TurnEnd, TurnOutcome};

    fn started(id: &str, title: &str, arguments: Value) -> Event {
        let call = ToolCall {
            id: id.to_owned(),
            title: Some(title.to_owned()),
            kind: Some("other".to_owned()),
            input: Some(arguments),
            ..ToolCall::default()
        };
        Event::ToolStarted(Box::new(call))
    }

    fn ended(id: &str) -> Event {
        let call = ToolCall { id: id.to_owned(), status: Some("completed".to_owned()), ..ToolCall::default() };
        Event::ToolUpdated(Box::new(call))
    }

    #[test]
    fn an_approval_goes_on_the_running_call_it_matches_and_each_call_takes_one() {
        let mut calls = McpCalls::default();
        calls.saw(&started("c0", "demo.echo", json!({"text": "one"})));
        calls.saw(&started("c1", "demo.echo", json!({"text": "two"})));
        calls.saw(&started("c2", "demo.echo", json!({"text": "two"})));
        calls.saw(&started("c3", "other.echo", json!({"text": "two"})));
        let two = json!({"text": "two"});
        assert_eq!(calls.claim("demo", "echo", &two).as_deref(), Some("c1"), "the oldest with the same arguments");
        assert_eq!(calls.claim("demo", "echo", &two).as_deref(), Some("c2"), "an identical call gets its own");
        assert_eq!(calls.claim("demo", "echo", &two).as_deref(), Some("c0"), "else the oldest call to that tool");
        assert_eq!(calls.claim("demo", "echo", &two), None, "every call has its card");
        assert_eq!(calls.claim("other", "echo", &Value::Null).as_deref(), Some("c3"), "params Codex rendered");
    }

    #[test]
    fn a_call_that_ended_or_an_earlier_turns_call_takes_no_card() {
        let mut calls = McpCalls::default();
        calls.saw(&started("c0", "demo.echo", json!({})));
        calls.saw(&ended("c0"));
        assert_eq!(calls.claim("demo", "echo", &json!({})), None);
        calls.saw(&started("c1", "demo.echo", json!({})));
        let end = TurnEnd { outcome: TurnOutcome::Interrupted, reason: None, error: None, category: None };
        calls.saw(&Event::TurnEnded(end));
        assert_eq!(calls.claim("demo", "echo", &json!({})), None);
    }

    #[test]
    fn codexs_mcp_tool_approval_is_a_permission_card_and_only_its_offered_session_grant_is_kept() {
        let approval = json!({"mode": "form", "serverName": "chat", "message": "Allow save_plan?",
            "requestedSchema": {"type": "object", "properties": {}},
            "_meta": {"codex_approval_kind": "mcp_tool_call", "tool_name": "save_plan", "persist": ["session", "always"]}});
        assert!(is_tool_approval(&approval));
        let mut form = approval.clone();
        form["requestedSchema"]["properties"] = json!({"name": {"type": "string"}});
        assert!(!is_tool_approval(&form), "a form with a field is the server's own question");
        assert!(!is_tool_approval(&json!({"mode": "form", "requestedSchema": {"properties": {}}})));

        let meta = &approval["_meta"];
        assert_eq!(reply(Some("allow-once"), meta)["action"], "accept");
        assert_eq!(reply(Some("allow-always"), meta)["_meta"], json!({"persist": "session"}));
        assert_eq!(reply(Some("allow-always"), &json!({}))["_meta"], Value::Null, "not offered: once");
        assert!(offers_session(meta) && offers_session(&json!({"persist": "session"})));
        assert!(!offers_session(&json!({"persist": "always"})), "no card option it would quietly drop");
        assert_eq!(reply(Some("reject"), meta)["action"], "decline");
        assert_eq!(reply(None, meta)["action"], "cancel");
    }
}
