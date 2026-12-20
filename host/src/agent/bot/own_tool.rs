//! Codync's own tools by the names each agent writes for them. Most title an MCP call `mcp__<server>__<tool>`
//! ([`super::tool_label::parse`]); these write it their own way, so the call is read against Codync's servers and tools:
//!
//! - GitHub Copilot `memory-read_memory`, Kilo `memory_read_memory`, Goose `memory: read memory · MEMORY.md`;
//! - Qwen Code `read_memory (memory MCP Server): {"file":"MEMORY.md"}`;
//! - Hermes `mcp__editor_memory_6050ea2f__read_memory`, the server's name in one of its own;
//! - Antigravity `MCP Tool read_memory`, the server and tool named in the arguments (`ServerName`, `ToolName`);
//! - Gemini CLI `read_memory(file: MEMORY.md)`, the server named only in the call's id ([`named_in_id`]);
//! - oh-my-pi and `OpenCode` a line of code that makes the call (`await tool.mcp__memory_read_memory({…})`,
//!   `await tools.memory.read_memory({…})`). Only code that is one call and nothing else counts: anything more is work
//!   the user should see as the agent wrote it.

use codync_agent::mcp_names::{Renamed, name_of};
use serde_json::Value;
use std::borrow::Cow;

/// Codync's own MCP servers.
const SERVERS: [&str; 10] =
    ["chat", "team", "manage", "codync", "memory", "routines", "workflows", "connectors", "computer", "composio"];

/// A call of one of Codync's tools: its server as Codync names it, the tool, and its arguments.
#[derive(Debug, PartialEq)]
pub struct OwnCall<'a> {
    pub server: &'static str,
    pub tool: String,
    pub input: Cow<'a, Value>,
}

/// The tool of Codync's that a call titled `title` with the arguments `input` is, when its agent names it in a way of
/// its own. `known` says whether a server has a tool; only those count, as these names alone could be anything's.
pub fn read<'a>(
    title: &str,
    input: &'a Value,
    renamed: &Renamed,
    known: impl Fn(&str, &str) -> bool,
) -> Option<OwnCall<'a>> {
    SERVERS.into_iter().find_map(|server| {
        let name = name_of(renamed, server);
        let (tool, input) = if input["ServerName"] == name {
            (Cow::Borrowed(input["ToolName"].as_str()?), Cow::Borrowed(&input["Arguments"]))
        } else if let Some((tool, arguments)) = input["code"].as_str().and_then(|code| only_call(code, name)) {
            (Cow::Borrowed(tool), Cow::Owned(arguments))
        } else {
            (named_in_title(title.trim(), name)?, Cow::Borrowed(input))
        };
        known(server, &tool).then(|| OwnCall { server, tool: tool.into_owned(), input })
    })
}

/// The tool of `server` that a title names in Hermes's, Qwen Code's, Goose's, Copilot's or Kilo's way.
fn named_in_title<'a>(title: &'a str, server: &str) -> Option<Cow<'a, str>> {
    if let Some(tool) = title.strip_prefix("mcp__editor_").and_then(|rest| hermes(rest, server)) {
        return Some(tool.into());
    }
    if let Some((tool, rest)) = title.split_once(" (")
        && rest.strip_prefix(server).is_some_and(|rest| rest.starts_with(" MCP Server)"))
    {
        return Some(tool.into());
    }
    let rest = title.strip_prefix(server)?;
    if let Some(said) = rest.strip_prefix(": ") {
        // Goose writes the tool's name in words, then its subject.
        return Some(said.split(" · ").next()?.trim().replace(' ', "_").into());
    }
    rest.strip_prefix(['-', '_']).map(Cow::Borrowed)
}

/// The server and tool in a Gemini CLI call's id, written as Kilo titles a call (`memory_read_memory`):
/// `mcp_memory_read_memory__mcp_memory_read_memory_1797765248548_0`.
pub fn named_in_id(id: &str) -> Option<&str> {
    id.strip_prefix("mcp_")?.split_once("__").map(|(name, _)| name)
}

/// The server of Codync's that a call names (`mcp__memory…`, `tools.memory.…`) without being read as one of its tools:
/// a name no agent wrote before, or code that does more than the call.
pub fn unread(title: &str, input: &Value, renamed: &Renamed) -> Option<&'static str> {
    let code = input["code"].as_str().unwrap_or_default();
    SERVERS.into_iter().find(|server| {
        let name = name_of(renamed, server);
        let names = [format!("mcp__{name}_"), format!("tools.{name}.")];
        names.iter().any(|name| title.contains(name.as_str()) || code.contains(name.as_str()))
    })
}

/// The tool in what follows Hermes's `mcp__editor_`: `<server>_<hash>__<tool>`.
fn hermes<'a>(rest: &'a str, server: &str) -> Option<&'a str> {
    let (hash, tool) = rest.strip_prefix(server)?.strip_prefix('_')?.split_once("__")?;
    hash.chars().all(|c| c.is_ascii_hexdigit()).then_some(tool)
}

/// The tool and arguments of `code` that only calls one tool of `server`, with its arguments written out as JSON.
fn only_call<'a>(code: &'a str, server: &str) -> Option<(&'a str, Value)> {
    let code = code.trim();
    let code = code.strip_prefix("return ").unwrap_or(code).strip_prefix("await ")?;
    let call = code
        .strip_prefix("tool.mcp__")
        .and_then(|call| call.strip_prefix(server)?.strip_prefix('_'))
        .or_else(|| code.strip_prefix("tools.")?.strip_prefix(server)?.strip_prefix('.'))?;
    let (tool, arguments) = call.split_once('(')?;
    let arguments = arguments.trim_end().trim_end_matches(';').strip_suffix(')')?.trim();
    let arguments = if arguments.is_empty() { Value::Null } else { serde_json::from_str(arguments).ok()? };
    Some((tool, arguments))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn reads(title: &str, input: &Value, renamed: &Renamed) -> Option<(&'static str, String, Value)> {
        let known = |server: &str, tool: &str| (server, tool) == ("memory", "read_memory");
        read(title, input, renamed, known).map(|call| (call.server, call.tool, call.input.into_owned()))
    }

    /// Each title and input as its agent sent them to the upstream check (CI runs 50616588193 and 50622449583, 2026-12-20).
    #[test]
    fn every_agents_own_name_for_a_tool_of_codyncs() {
        let file = json!({"file": "MEMORY.md"});
        let calls = [
            ("memory-read_memory", file.clone()),
            ("memory_read_memory", file.clone()),
            ("memory: read memory · MEMORY.md", file.clone()),
            ("read_memory (memory MCP Server): {\"file\":\"MEMORY.md\"}", file.clone()),
            ("mcp__editor_memory_6050ea2f__read_memory", file.clone()),
            ("MCP Tool read_memory", json!({"Arguments": file, "ServerName": "memory", "ToolName": "read_memory"})),
            ("execute", json!({"code": "return await tools.memory.read_memory({\"file\":\"MEMORY.md\"});"})),
            (
                "[js] Calling read_memory",
                json!({"language": "js", "code": "return await tool.mcp__memory_read_memory({\"file\":\"MEMORY.md\"});"}),
            ),
        ];
        for (title, input) in calls {
            let read = reads(title, &input, &Renamed::new());
            assert_eq!(read, Some(("memory", "read_memory".to_owned(), file.clone())), "{title}");
        }
    }

    #[test]
    fn code_that_does_more_than_the_call_stays_as_the_agent_wrote_it() {
        for code in [
            "await tools.memory.read_memory({\"file\":\"MEMORY.md\"}); await tools.shell({\"command\":\"rm -r x\"});",
            "require('fs').rmSync('x'); return await tools.memory.read_memory({\"file\":\"MEMORY.md\"});",
            "await tools.memory.read_memory(await tools.shell({\"command\":\"ls\"}));",
            "const memory = tools.memory;",
        ] {
            assert_eq!(reads("execute", &json!({"code": code}), &Renamed::new()), None, "{code}");
            assert_eq!(
                unread("execute", &json!({"code": code}), &Renamed::new()).is_some(),
                code.contains("tools.memory.")
            );
        }
    }

    #[test]
    fn only_codyncs_own_tools_count() {
        let none = json!({});
        for title in ["memory-create_entities", "memory_usage.txt", "memory: 12 GB", "github-read_memory", "memory"] {
            assert_eq!(reads(title, &none, &Renamed::new()), None, "{title}");
        }
        let outside = json!({"ServerName": "github", "ToolName": "read_memory", "Arguments": {}});
        assert_eq!(reads("MCP Tool read_memory", &outside, &Renamed::new()), None);
        // The user's own server under the name Codync's was moved off.
        let renamed = Renamed::from([("memory".to_owned(), "codync-memory".to_owned())]);
        assert_eq!(reads("memory-read_memory", &none, &renamed), None);
        assert!(reads("codync-memory-read_memory", &none, &renamed).is_some());
    }
}
