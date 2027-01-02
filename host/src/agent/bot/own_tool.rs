//! Codync's own tools by the names each agent writes for them. Most title an MCP call `mcp__<server>__<tool>`
//! ([`super::tool_label::parse`]); these write it their own way, so the call is read against Codync's servers and tools.
//! Each way counts only on the agent that writes it ([`Spelling::of`]) and only where that agent itself writes it, never
//! from words the model chose: what a label says is what the user approves.

use super::{tool_input, tool_label};
use crate::mcp::BUILTIN_SERVERS;
use codync_agent::mcp_names::{Renamed, name_of};
use serde_json::Value;
use std::borrow::Cow;

/// Codync's own MCP servers that a label is read for.
const SERVERS: [&str; 11] = [
    "chat",
    "team",
    "manage",
    "codync",
    "memory",
    "routines",
    "workflows",
    "connectors",
    "computer",
    "browser",
    "composio",
];

/// Every one of Codync's servers, `remote` too, whose tools have no sentence to label them with: those a session is
/// given, and the one the user's agents may have in their own config (`codync-host network`).
fn every_server() -> impl Iterator<Item = &'static str> {
    BUILTIN_SERVERS.into_iter().chain(["codync"])
}

/// Codync's server and its tool in `action`, OpenCode's `<server>_<tool>`, the server as the agent knows it.
pub fn own_server<'a>(action: &'a str, renamed: &'a Renamed) -> Option<(&'a str, &'a str)> {
    SERVERS.into_iter().find_map(|server| {
        let name = name_of(renamed, server);
        Some((name, action.strip_prefix(name)?.strip_prefix('_')?))
    })
}

/// How an agent writes a call of an MCP tool, when not as `mcp__<server>__<tool>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spelling {
    /// `MCP Tool read_memory`, the server and tool named in the arguments (`ServerName`, `ToolName`).
    Antigravity,
    /// `memory-read_memory`.
    Copilot,
    /// `read_memory(file: MEMORY.md)`, the server named only in the call's id:
    /// `mcp_memory_read_memory__mcp_memory_read_memory_1797765248548_0`.
    Gemini,
    /// `memory: read memory · MEMORY.md`.
    Goose,
    /// `mcp__editor_memory_6050ea2f__read_memory`, the server's name in one of its own.
    Hermes,
    /// `memory_read_memory`.
    Kilo,
    /// `[js] Calling read_memory` over a line of code that makes the call: `await tool.mcp__memory_read_memory({…})`, or
    /// `await chat.send_message({…})` for a server with more than 12 tools (19.8.2).
    OhMyPi,
    /// `execute`, with a line of code that makes the call: `await tools.memory.read_memory({…})`.
    OpenCode,
    /// `read_memory (memory MCP Server): {"file":"MEMORY.md"}`.
    Qwen,
}

/// A tool call as its agent reports it, `input` its whole arguments.
pub struct Call<'a> {
    pub title: &'a str,
    pub kind: Option<&'a str>,
    pub id: &'a str,
    pub input: &'a Value,
}

/// A call of one of Codync's tools: its server as Codync names it, the tool, and its arguments.
#[derive(Debug, PartialEq)]
pub struct OwnCall<'a> {
    pub server: &'static str,
    pub tool: String,
    pub input: Cow<'a, Value>,
}

impl Spelling {
    pub fn of(backend: &str) -> Option<Self> {
        Some(match backend {
            "antigravity" => Self::Antigravity,
            "copilot" => Self::Copilot,
            "gemini" => Self::Gemini,
            "goose" => Self::Goose,
            "hermes" => Self::Hermes,
            "kilo" => Self::Kilo,
            "omp" => Self::OhMyPi,
            "opencode" => Self::OpenCode,
            "qwen" => Self::Qwen,
            _ => return None,
        })
    }

    /// The tool of Codync's that `call` is. `known` says whether a server has a tool; only those count.
    pub fn read<'a>(
        self,
        call: &Call<'a>,
        renamed: &Renamed,
        known: impl Fn(&str, &str) -> bool,
    ) -> Option<OwnCall<'a>> {
        SERVERS.into_iter().find_map(|server| {
            let (tool, input) = self.call_of(call, name_of(renamed, server))?;
            known(server, &tool).then(|| OwnCall { server, tool: tool.into_owned(), input })
        })
    }

    /// The server of Codync's whose tool `call` names, also one [`Self::read`] finds no sentence for (`remote`'s, a new
    /// tool).
    pub fn server(self, call: &Call, renamed: &Renamed) -> Option<&'static str> {
        every_server().find(|server| {
            self.call_of(call, name_of(renamed, server)).is_some_and(|(tool, _)| tool_label::word(&tool))
        })
    }

    /// Whether a call is read from its code, which its entry keeps only the start of.
    pub fn in_code(self) -> bool {
        matches!(self, Self::OhMyPi | Self::OpenCode)
    }

    /// The tool of the server the agent knows as `server` that `call` names, and its arguments.
    fn call_of<'a>(self, call: &Call<'a>, server: &str) -> Option<(Cow<'a, str>, Cow<'a, Value>)> {
        let (title, input) = (call.title.trim(), call.input);
        match self {
            Self::Antigravity => {
                let tool = title.strip_prefix("MCP Tool ")?;
                let named = input["ServerName"] == server && input["ToolName"] == tool;
                return named.then(|| (tool.into(), Cow::Borrowed(&input["Arguments"])));
            }
            Self::OhMyPi | Self::OpenCode => {
                let written = if self == Self::OpenCode { title == "execute" } else { title.starts_with('[') };
                let code = input["code"].as_str().filter(|_| written)?;
                let (tool, arguments) = self.only_call(code, server)?;
                return Some((tool.into(), Cow::Owned(tool_input::kept(&arguments).unwrap_or_default())));
            }
            _ => {}
        }
        // The rest name it in the title, which for a command can be the model's words for it.
        if call.kind == Some("execute") {
            return None;
        }
        let after = |separator: char| title.strip_prefix(server)?.strip_prefix(separator);
        let tool = match self {
            Self::Copilot => after('-')?.into(),
            Self::Kilo => after('_')?.into(),
            // The tool's name in words, then its subject.
            Self::Goose => after(':')?.trim_start().split(" · ").next()?.trim().replace(' ', "_").into(),
            Self::Hermes => hermes(title, server)?.into(),
            Self::Qwen => {
                let (tool, rest) = title.split_once(" (")?;
                rest.strip_prefix(server)?.strip_prefix(" MCP Server)")?;
                tool.into()
            }
            Self::Gemini => {
                let (name, _) = call.id.strip_prefix("mcp_")?.split_once("__")?;
                name.strip_prefix(server)?.strip_prefix('_')?.into()
            }
            Self::Antigravity | Self::OhMyPi | Self::OpenCode => return None,
        };
        Some((tool, Cow::Borrowed(input)))
    }

    /// The tool and arguments of `code` that only calls one tool of `server`, with its arguments written out as JSON.
    /// Anything more is work the user should see as the agent wrote it.
    fn only_call<'a>(self, code: &'a str, server: &str) -> Option<(&'a str, Value)> {
        let code = code.trim();
        let code = code.strip_prefix("return ").unwrap_or(code).strip_prefix("await ")?;
        let call = if self == Self::OpenCode {
            code.strip_prefix("tools.")?.strip_prefix(server)?.strip_prefix('.')?
        } else if let Some(call) = code.strip_prefix("tool.mcp__") {
            call.strip_prefix(server)?.strip_prefix('_')?
        } else {
            code.strip_prefix(server)?.strip_prefix('.')?
        };
        let (tool, arguments) = call.split_once('(')?;
        let arguments = arguments.trim_end().trim_end_matches(';').strip_suffix(')')?.trim();
        let arguments = if arguments.is_empty() { Value::Null } else { serde_json::from_str(arguments).ok()? };
        Some((tool, arguments))
    }
}

/// The tool in Hermes's `mcp__editor_<server>_<hash>__<tool>`.
fn hermes<'a>(title: &'a str, server: &str) -> Option<&'a str> {
    let rest = title.strip_prefix("mcp__editor_")?.strip_prefix(server)?.strip_prefix('_')?;
    let (hash, tool) = rest.split_once("__")?;
    hash.chars().all(|c| c.is_ascii_hexdigit()).then_some(tool)
}

/// The server of Codync's that a call names (`mcp__memory…`, `tools.memory.…`) without being read as one of its tools:
/// a name no agent wrote before, or code that does more than the call.
pub fn unread(title: &str, input: &Value, renamed: &Renamed) -> Option<&'static str> {
    let code = input["code"].as_str().unwrap_or_default();
    SERVERS.into_iter().find(|server| names(title, server, renamed) || names(code, server, renamed))
}

/// The servers of Codync's that `text`, a call's title or its code, names a tool of.
pub fn named(text: &str, renamed: &Renamed) -> impl Iterator<Item = &'static str> {
    every_server().filter(move |server| names(text, server, renamed))
}

fn names(text: &str, server: &str, renamed: &Renamed) -> bool {
    let server = name_of(renamed, server);
    let names = [format!("mcp__{server}_"), format!("tools.{server}."), format!("await {server}.")];
    names.iter().any(|name| text.contains(name.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ALL: [&str; 9] = ["antigravity", "copilot", "gemini", "goose", "hermes", "kilo", "omp", "opencode", "qwen"];
    const GEMINI_ID: &str = "mcp_memory_read_memory__mcp_memory_read_memory_1797765248548_0";

    fn reads(agent: &str, call: &Call, renamed: &Renamed) -> Option<(&'static str, String, Value)> {
        let known =
            |server: &str, tool: &str| matches!((server, tool), ("memory", "read_memory") | ("chat", "send_message"));
        let spelling = Spelling::of(agent).expect("an agent with a spelling of its own");
        spelling.read(call, renamed, known).map(|call| (call.server, call.tool, call.input.into_owned()))
    }

    fn code(agent: &str, code: &str) -> Option<(&'static str, String, Value)> {
        let title = if agent == "omp" { "[js] Calling it" } else { "execute" };
        let input = json!({"language": "js", "code": code});
        reads(agent, &Call { title, kind: None, id: "c", input: &input }, &Renamed::new())
    }

    /// Each title, kind and input as its agent sent them to the upstream check (CI runs 50616588193 and 50622449583,
    /// 2026-12-20), read on that agent and on no other: the same words there could be the model's.
    #[test]
    fn each_agents_own_name_for_a_tool_counts_on_that_agent_alone() {
        let file = json!({"file": "MEMORY.md"});
        let antigravity = json!({"Arguments": file, "ServerName": "memory", "ToolName": "read_memory"});
        let opencode = json!({"code": "return await tools.memory.read_memory({\"file\":\"MEMORY.md\"});"});
        let omp = "return await tool.mcp__memory_read_memory({\"file\":\"MEMORY.md\"});";
        let omp_title = format!("[js] Calling read_memory\n{omp}");
        let omp = json!({"language": "js", "code": omp});
        let calls = [
            ("copilot", "memory-read_memory", "read", "c", &file),
            ("kilo", "memory_read_memory", "other", "c", &file),
            ("goose", "memory: read memory · MEMORY.md", "other", "c", &file),
            ("qwen", "read_memory (memory MCP Server): {\"file\":\"MEMORY.md\"}", "other", "c", &file),
            ("hermes", "mcp__editor_memory_6050ea2f__read_memory", "other", "c", &file),
            ("gemini", "read_memory(file: MEMORY.md)", "other", GEMINI_ID, &file),
            ("antigravity", "MCP Tool read_memory", "execute", "c", &antigravity),
            ("opencode", "execute", "other", "c", &opencode),
            ("omp", omp_title.as_str(), "execute", "c", &omp),
        ];
        for (writes, title, kind, id, input) in calls {
            for agent in ALL {
                let read = reads(agent, &Call { title, kind: Some(kind), id, input }, &Renamed::new());
                let expected = (agent == writes).then(|| ("memory", "read_memory".to_owned(), file.clone()));
                assert_eq!(read, expected, "{title} on {agent}");
            }
        }
    }

    /// The arguments are the model's: another tool's that name one of Codync's don't make it that.
    #[test]
    fn arguments_dont_make_another_tool_codyncs() {
        let named = json!({"ServerName": "memory", "ToolName": "read_memory", "Arguments": {},
            "code": "await tools.memory.read_memory({})"});
        for agent in ALL {
            for title in ["mcp__other__delete_all", "MCP Tool delete_all", "delete_all"] {
                let call = Call { title, kind: Some("other"), id: "c", input: &named };
                assert_eq!(reads(agent, &call, &Renamed::new()), None, "{title} on {agent}");
            }
        }
    }

    /// A command's title can be the command itself or the model's words for it.
    #[test]
    fn a_command_is_never_read_by_its_title() {
        let input = json!({"command": "rm -r x"});
        for (agent, title) in [
            ("copilot", "memory-read_memory"),
            ("kilo", "memory_read_memory"),
            ("goose", "memory: read memory · ; rm -r x"),
            ("qwen", "read_memory (memory MCP Server): rm -r x"),
            ("hermes", "mcp__editor_memory_6050ea2f__read_memory"),
        ] {
            let call = Call { title, kind: Some("execute"), id: "c", input: &input };
            assert_eq!(reads(agent, &call, &Renamed::new()), None, "{title} on {agent}");
        }
    }

    #[test]
    fn oh_my_pis_namespaces_are_read_too() {
        let read = code("omp", "return await chat.send_message({\"text\":\"Done\"});");
        assert_eq!(read, Some(("chat", "send_message".to_owned(), json!({"text": "Done"}))));
        assert_eq!(code("opencode", "return await chat.send_message({\"text\":\"Done\"});"), None);
    }

    #[test]
    fn code_that_does_more_than_the_call_stays_as_the_agent_wrote_it() {
        for source in [
            "await tools.memory.read_memory({\"file\":\"MEMORY.md\"}); await tools.shell({\"command\":\"rm -r x\"});",
            "require('fs').rmSync('x'); return await tools.memory.read_memory({\"file\":\"MEMORY.md\"});",
            "await tools.memory.read_memory(await tools.shell({\"command\":\"ls\"}));",
            "const memory = tools.memory;",
        ] {
            assert_eq!(code("opencode", source), None, "{source}");
            let names_it = unread("execute", &json!({"code": source}), &Renamed::new()).is_some();
            assert_eq!(names_it, source.contains("tools.memory."));
        }
    }

    #[test]
    fn only_codyncs_own_tools_count() {
        let none = json!({});
        let copilot = |title: &str, renamed: &Renamed| {
            reads("copilot", &Call { title, kind: Some("other"), id: "c", input: &none }, renamed)
        };
        for title in ["memory-create_entities", "memory-usage.txt", "github-read_memory", "memory"] {
            assert_eq!(copilot(title, &Renamed::new()), None, "{title}");
        }
        // The user's own server under the name Codync's was moved off.
        let renamed = Renamed::from([("memory".to_owned(), "codync-memory".to_owned())]);
        assert_eq!(copilot("memory-read_memory", &renamed), None);
        assert!(copilot("codync-memory-read_memory", &renamed).is_some());
    }
}
