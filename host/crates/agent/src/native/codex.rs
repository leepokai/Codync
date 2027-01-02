//! Codex's own `app-server` lines (protocol v2), read into [`Record`]s: notifications, replies to the client's
//! requests, and the requests Codex sends the client (approvals, questions), which read as no event here: answering
//! them is the session's.
//!
//! A turn's work arrives as items (`item/started`, deltas, `item/completed`): an `agentMessage` is reply text, a
//! `reasoning` the model's reasoning, and a command, file change, MCP call or web search a tool call whose id is the
//! item's. Text comes from the deltas, or from the completed item when none came. A thread other than the session's
//! own is a subagent's: its tool calls are still read, its words aren't the session's reply.

pub mod agent;
mod approval;
pub mod citations;
mod commands;
pub(crate) mod config;
mod input;
mod question;
mod session;
mod skills;
pub mod summary;

use super::{Record, status_update, text};
use crate::events::{Compaction, CompactionState, Event, ToolCall, ToolContent, TurnEnd, TurnOutcome, Usage};
use citations::{Sources, Streamed};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// The environment variable Codync's Codex adapter reads its config from (a JSON object), as `config` overrides.
pub const CODEX_CONFIG: &str = "CODEX_CONFIG";

/// Reads one app-server connection's lines in order.
#[derive(Debug, Default)]
pub struct Reader {
    /// The session's own thread, from the first one Codex starts or opens without a parent.
    root: Option<String>,
    /// Items whose text arrived as deltas, so their completed item adds none again.
    streamed: HashSet<String>,
    /// The pages its searches found, which its text cites by id.
    sources: Sources,
    /// Reply text of running items, up to where a citation is still being written.
    replies: HashMap<String, Streamed>,
}

impl Reader {
    pub fn new() -> Self {
        Self::default()
    }

    /// The record for one line, already parsed as JSON.
    pub fn read(&mut self, line: Value) -> Record {
        let method = line["method"].as_str().map(str::to_owned);
        let params = &line["params"];
        let (kind, events) = match method {
            Some(m) if line.get("id").is_some() => (m, Vec::new()),
            Some(m) => {
                let events = self.notification(&m, params);
                (m, events)
            }
            None => ("reply".to_owned(), self.reply(&line["result"])),
        };
        let session = text(&params["threadId"])
            .or_else(|| text(&params["thread"]["id"]))
            .or_else(|| text(&line["result"]["thread"]["id"]));
        Record { kind, session, events, native: line }
    }

    /// A reply that opens a thread (`thread/start`, `thread/resume`) names it and its model.
    fn reply(&mut self, result: &Value) -> Vec<Event> {
        self.adopt(&result["thread"]);
        text(&result["model"]).map(|model| Event::Model { model }).into_iter().collect()
    }

    fn adopt(&mut self, thread: &Value) {
        if self.root.is_none() && thread["parentThreadId"].is_null() {
            self.root = text(&thread["id"]);
        }
    }

    fn is_root(&self, params: &Value) -> bool {
        match (&self.root, params["threadId"].as_str()) {
            (Some(root), Some(thread)) => root == thread,
            _ => true,
        }
    }

    fn notification(&mut self, method: &str, params: &Value) -> Vec<Event> {
        let root = self.is_root(params);
        let item = &params["item"];
        let event = match method {
            "thread/started" => {
                self.adopt(&params["thread"]);
                None
            }
            "thread/settings/updated" => text(&params["model"]).map(|model| Event::Model { model }),
            "item/agentMessage/delta" if root => self.reply_delta(params),
            "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" if root => {
                self.delta(params).map(|text| Event::Thought { text })
            }
            "item/commandExecution/outputDelta" => match (text(&params["itemId"]), text(&params["delta"])) {
                (Some(id), Some(delta)) => Some(Event::ToolOutput { id, delta }),
                _ => None,
            },
            "item/started" => started(item),
            "item/completed" => self.completed(item, root),
            "thread/tokenUsage/updated" => Some(usage(&params["tokenUsage"])),
            "turn/completed" if root => Some(Event::TurnEnded(turn_end(&params["turn"]))),
            _ => None,
        };
        event.into_iter().collect()
    }

    /// A delta's text, remembering that its item streamed.
    fn delta(&mut self, params: &Value) -> Option<String> {
        if let Some(id) = text(&params["itemId"]) {
            self.streamed.insert(id);
        }
        text(&params["delta"])
    }

    /// A piece of reply text, with the citations in it as links.
    fn reply_delta(&mut self, params: &Value) -> Option<Event> {
        let delta = self.delta(params)?;
        let item = text(&params["itemId"]).unwrap_or_default();
        let text = self.replies.entry(item).or_default().push(&delta, &self.sources)?;
        Some(Event::Text { text, notice: None })
    }

    fn completed(&mut self, item: &Value, root: bool) -> Option<Event> {
        let id = text(&item["id"])?;
        let streamed = self.streamed.remove(&id);
        // A citation the message ended in the middle of goes with it.
        self.replies.remove(&id);
        match item["type"].as_str()? {
            "agentMessage" if root && !streamed => {
                text(&item["text"]).map(|text| Event::Text { text: self.sources.cite(&text).text, notice: None })
            }
            "reasoning" if root && !streamed => reasoning_text(item).map(|text| Event::Thought { text }),
            "userMessage" if root => user_text(item).map(|text| Event::UserText { text }),
            "contextCompaction" => {
                Some(Event::Compaction(Compaction { id, state: CompactionState::Done, ..Compaction::default() }))
            }
            kind if tool_kind(kind).is_some() => {
                let call = ended(&id, item);
                self.sources.extend(call.sources.clone());
                Some(Event::ToolUpdated(Box::new(call)))
            }
            _ => None,
        }
    }
}

/// The start of an item that is a tool call or a compaction.
fn started(item: &Value) -> Option<Event> {
    let id = text(&item["id"])?;
    let kind = item["type"].as_str()?;
    if kind == "contextCompaction" {
        return Some(Event::Compaction(Compaction { id, state: CompactionState::Running, ..Compaction::default() }));
    }
    Some(Event::ToolStarted(Box::new(ToolCall {
        id,
        title: Some(title(item).unwrap_or_else(|| kind.to_owned())),
        kind: Some(tool_kind(kind)?.to_owned()),
        status: Some("in_progress".to_owned()),
        content: file_diffs(item),
        locations: file_locations(item),
        input: arguments(item),
        ..ToolCall::default()
    })))
}

/// A tool call's arguments: an MCP or dynamic tool's own; other items carry none (their title says what they do).
fn arguments(item: &Value) -> Option<Value> {
    matches!(item["type"].as_str(), Some("mcpToolCall" | "dynamicToolCall"))
        .then(|| item["arguments"].clone())
        .filter(|a| !a.is_null())
}

/// A tool item's end: its status and what it produced.
fn ended(id: &str, item: &Value) -> ToolCall {
    let status = match item["status"].as_str() {
        Some("failed" | "declined") => "failed",
        _ => "completed",
    };
    let mut call = status_update(id, status);
    if item["type"] == "fileChange" {
        call.content = file_diffs(item);
        call.locations = file_locations(item);
        return call;
    }
    call.sources = Sources::of_item(item);
    let output = match item["type"].as_str() {
        Some("commandExecution") => text(&item["aggregatedOutput"]),
        _ => text(&item["result"]["content"][0]["text"]).or_else(|| text(&item["error"]["message"])),
    };
    call.content = output.map(|text| vec![ToolContent::Text(text)]);
    call
}

/// A `fileChange`'s changes as diffs a client previews: each change's unified diff read back into the lines it
/// removed and the lines it added (with the context around them).
fn file_diffs(item: &Value) -> Option<Vec<ToolContent>> {
    let changes = item["changes"].as_array().filter(|_| item["type"] == "fileChange")?;
    let diffs: Vec<ToolContent> = changes
        .iter()
        .filter_map(|change| {
            let path = text(&change["path"])?;
            let (old_text, new_text) = sides(change["diff"].as_str().unwrap_or_default());
            Some(ToolContent::Diff { path, old_text, new_text })
        })
        .collect();
    Some(diffs).filter(|d| !d.is_empty())
}

/// The files a `fileChange` touches, as ACP `locations`.
fn file_locations(item: &Value) -> Option<Value> {
    let changes = item["changes"].as_array().filter(|_| item["type"] == "fileChange")?;
    let paths: Vec<Value> =
        changes.iter().filter_map(|c| c["path"].as_str()).map(|path| serde_json::json!({"path": path})).collect();
    Some(Value::Array(paths)).filter(|p| p.as_array().is_some_and(|p| !p.is_empty()))
}

/// The text before and after a unified diff: context lines on both sides, `-` lines before, `+` lines after. A new
/// file's diff is all `+`; Codex may also send a new file's whole text with no diff markers, read as all after.
fn sides(diff: &str) -> (String, String) {
    let (mut old, mut new) = (Vec::new(), Vec::new());
    let marked = diff.lines().any(|l| l.starts_with("@@"));
    if !marked {
        return (String::new(), diff.to_owned());
    }
    // File headers (`diff`, `---`, `+++`) come before a file's first hunk; inside one, `+---` is an added line.
    let mut in_hunk = false;
    for line in diff.lines() {
        if line.starts_with("@@") {
            in_hunk = true;
            continue;
        }
        if line.starts_with("diff ") {
            in_hunk = false;
        }
        if !in_hunk {
            continue;
        }
        match line.split_at_checked(1) {
            Some(("-", rest)) => old.push(rest),
            Some(("+", rest)) => new.push(rest),
            Some((" ", rest)) => {
                old.push(rest);
                new.push(rest);
            }
            _ => {}
        }
    }
    (old.join("\n"), new.join("\n"))
}

/// ACP's kind for an item that is a tool call; None for any other item.
fn tool_kind(item_type: &str) -> Option<&'static str> {
    match item_type {
        "commandExecution" => Some("execute"),
        "fileChange" => Some("edit"),
        "webSearch" => Some("fetch"),
        "imageView" => Some("read"),
        "mcpToolCall" | "dynamicToolCall" => Some("other"),
        "collabAgentToolCall" => Some("think"),
        _ => None,
    }
}

/// What a tool item does, in a line.
fn title(item: &Value) -> Option<String> {
    match item["type"].as_str()? {
        "commandExecution" => item["commandActions"][0]["command"].as_str().or(item["command"].as_str()),
        "fileChange" => item["changes"][0]["path"].as_str(),
        "webSearch" => item["query"].as_str(),
        "mcpToolCall" => {
            return item["tool"].as_str().map(|tool| match item["server"].as_str() {
                Some(server) => format!("{server}.{tool}"),
                None => tool.to_owned(),
            });
        }
        "imageView" => item["path"].as_str(),
        _ => None,
    }
    .filter(|s| !s.is_empty())
    .map(str::to_owned)
}

fn user_text(item: &Value) -> Option<String> {
    let parts: Vec<&str> =
        item["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect();
    Some(parts.join("\n")).filter(|t| !t.is_empty())
}

fn reasoning_text(item: &Value) -> Option<String> {
    let summary = item["summary"].as_array().into_iter().flatten();
    let parts: Vec<&str> = summary.filter_map(|s| s.as_str().or(s["text"].as_str())).collect();
    Some(parts.join("\n")).filter(|t| !t.is_empty())
}

/// The context the latest model call sent, of the model's window.
fn usage(tokens: &Value) -> Event {
    Event::Usage(Usage {
        used: tokens["last"]["inputTokens"].as_u64(),
        size: tokens["modelContextWindow"].as_u64(),
        claude_rate_limit: None,
    })
}

fn turn_end(turn: &Value) -> TurnEnd {
    let status = turn["status"].as_str();
    TurnEnd {
        outcome: match status {
            Some("completed") => TurnOutcome::Completed,
            Some("interrupted") => TurnOutcome::Interrupted,
            _ => TurnOutcome::Failed,
        },
        reason: status.map(str::to_owned),
        error: text(&turn["error"]["message"]),
        category: codex_kind(&turn["error"]["codexErrorInfo"]),
    }
}

/// Codex's category for a failed turn (`codexErrorInfo`: `"usageLimitExceeded"`, or `{"httpConnectionFailed": …}`)
/// in the form an ACP client reads as `errorKind`: `usage_limit_exceeded`.
fn codex_kind(info: &Value) -> Option<String> {
    let name = info.as_str().or_else(|| info.as_object().and_then(|o| o.keys().next()).map(String::as_str))?;
    let mut kind = String::with_capacity(name.len() + 4);
    for c in name.chars() {
        if c.is_ascii_uppercase() {
            kind.push('_');
        }
        kind.push(c.to_ascii_lowercase());
    }
    Some(kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn started_call(item: &Value) -> ToolCall {
        match started(item) {
            Some(Event::ToolStarted(call)) => *call,
            other => panic!("not a tool call: {other:?}"),
        }
    }

    #[test]
    fn a_reply_cites_the_pages_its_search_found_streamed_or_whole() {
        const CITED: &str = "One.\u{e200}cite\u{e202}turn0search0\u{e202}turn8view0\u{e201}";
        let mut reader = Reader::new();
        let mut read = |method: &str, params: Value| reader.read(json!({"method": method, "params": params})).events;
        let found = read(
            "item/completed",
            json!({"item": {"id": "s", "type": "webSearch", "query": "q", "action": null,
                "results": [{"type": "text_result", "ref_id": "turn0search0", "url": "https://example.com/a"}]}}),
        );
        assert!(matches!(&found[..], [Event::ToolUpdated(call)] if !call.sources.is_empty()), "{found:?}");
        let shown = |events: Vec<Event>| -> String {
            events.into_iter().map(|e| if let Event::Text { text, .. } = e { text } else { panic!("{e:?}") }).collect()
        };
        let mut streamed = String::new();
        for piece in [&CITED[..9], &CITED[9..]] {
            streamed += &shown(read("item/agentMessage/delta", json!({"itemId": "m", "delta": piece})));
        }
        let message = |id: &str| json!({"item": {"id": id, "type": "agentMessage", "text": CITED}});
        assert_eq!(read("item/completed", message("m")), [] as [Event; 0]);
        assert_eq!(streamed, "One. ([example.com](https://example.com/a))");
        assert_eq!(shown(read("item/completed", message("whole"))), streamed);
    }

    #[test]
    fn an_mcp_call_carries_its_arguments_and_a_command_none() {
        let mcp = json!({"id": "1", "type": "mcpToolCall", "server": "chat", "tool": "add_task",
            "status": "inProgress", "arguments": {"title": "Fix login"}});
        let call = started_call(&mcp);
        assert_eq!(call.title.as_deref(), Some("chat.add_task"));
        assert_eq!(call.input, Some(json!({"title": "Fix login"})));
        let command = json!({"id": "2", "type": "commandExecution", "command": "ls", "cwd": "/nowhere"});
        assert_eq!(started_call(&command).input, None);
    }
}
