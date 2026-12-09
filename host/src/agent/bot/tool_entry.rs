//! Tool-call entries: ACP content folded into output and diffs, the working line a call shows,
//! and which calls are the bot's own bookkeeping.

use super::tool_input;
use super::tool_label::{self, Fallback, Names};
use crate::chat::memory::files;
use crate::hub::Hub;
use crate::store::BotConfig;
use codync_agent::acp;
use codync_agent::events::{Subagent, ToolContent};
use codync_agent::mcp_names::Renamed;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Folds a tool call's content, when the update carries it, into `{output, diffs}` on an entry's data.
pub(super) fn merge_tool_content(data: &mut Value, content: Option<&[ToolContent]>) {
    let Some(items) = content else { return };
    let mut out = String::new();
    let mut diffs = vec![];
    for item in items {
        match item {
            ToolContent::Diff { path, old_text, new_text } => diffs.push(diff_summary(path, old_text, new_text)),
            ToolContent::Text(t) if !t.is_empty() => {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(t);
            }
            _ => {}
        }
    }
    if !out.is_empty() {
        data["output"] = acp::truncate(&out, 6000).into();
    }
    if !diffs.is_empty() {
        data["diffs"] = diffs.into();
    }
}

/// Who made a call, and what a subagent's launch says about it: `parent`, the call that launched the subagent making
/// this one, and on the launch `subagent` (`kind`, `model`, `background`, `tokens`, `toolUses`, `durationMs`), each
/// field kept until an update sends it again. Nothing is written for other calls, so their data stays as it was.
pub(super) fn merge_subagent(data: &mut Value, parent: Option<String>, subagent: Option<Subagent>) {
    if let Some(parent) = parent {
        data["parent"] = parent.into();
    }
    let Some(s) = subagent else { return };
    let fields = [
        ("kind", s.kind.map(Value::from)),
        ("model", s.model.map(Value::from)),
        ("background", s.background.map(Value::from)),
        ("tokens", s.tokens.map(Value::from)),
        ("toolUses", s.tool_uses.map(Value::from)),
        ("durationMs", s.duration_ms.map(Value::from)),
    ];
    for (key, value) in fields {
        if let Some(value) = value {
            data["subagent"][key] = value;
        }
    }
}

/// Changed-region summary: trims the common prefix/suffix and reports the middle.
fn diff_summary(path: &str, old: &str, new: &str) -> Value {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..].iter().rev().zip(b[prefix..].iter().rev()).take_while(|(x, y)| x == y).count();
    let removed = &a[prefix..a.len() - suffix];
    let added = &b[prefix..b.len() - suffix];
    let mut unified = String::new();
    for (sign, lines) in [('-', removed), ('+', added)] {
        for l in lines {
            unified.push(sign);
            unified.push_str(l);
            unified.push('\n');
        }
    }
    json!({
        "path": path,
        "added": added.len(),
        "removed": removed.len(),
        "isNew": old.is_empty(),
        "startLine": prefix + 1,
        "patch": acp::truncate(&unified, 6000),
    })
}

/// A call of Codync's MCP server `server` (of `tool`, when given), read from its `tool` label, which names the server
/// as Codync requested it whatever the agent knows it by. An outside server of the same name is drawn `mcp`.
fn calls(data: &Value, server: &str, tool: Option<&str>) -> bool {
    let label = &data["tool"];
    label["server"] == server && label["icon"] != "mcp" && tool.is_none_or(|tool| label["name"] == tool)
}

/// Composing the bot's message: the `chat` MCP server's `send_message`.
fn sends_message(data: &Value) -> bool {
    calls(data, "chat", Some("send_message"))
}

/// Keeping the bot's memory: a call of the `memory` MCP server, or one that names a file in a memory folder the
/// bot sees (in its `locations` or diffs, as `chat::memory::turns::touched` reads them).
fn keeps_memory(cfg: &BotConfig, data: &Value) -> bool {
    if calls(data, "memory", None) {
        return true;
    }
    let folders: Vec<PathBuf> = files::layers(cfg).iter().map(|layer| files::folder(layer.as_deref())).collect();
    data["locations"]
        .as_array()
        .into_iter()
        .chain(data["diffs"].as_array())
        .flatten()
        .filter_map(|item| item["path"].as_str())
        .any(|path| folders.iter().any(|dir| Path::new(path).starts_with(dir)))
}

/// A Claude subagent handing its report back to the parent (`SubagentHandback`, made by the subagent itself): plumbing,
/// whose report the parent goes on with.
fn hands_back(data: &Value) -> bool {
    data["title"] == "SubagentHandback" && data["parent"].is_string()
}

/// Flags whether a call is the bot's own bookkeeping (composing its message, keeping its memory, a subagent handing
/// back), which the working steps a chat unfolds leave out. An update can change the label or paths, so the flag follows
/// them; it reads the label, so [`merge_label`] runs first. Always written, so clients tell an older host's unflagged
/// call from one that isn't bookkeeping.
pub(super) fn mark_bookkeeping(cfg: &BotConfig, data: &mut Value) {
    let flag = sends_message(data) || keeps_memory(cfg, data) || hands_back(data);
    data["bookkeeping"] = flag.into();
}

/// What a label reads from this computer: the bot's tasks, its fellow bots, the installed connectors.
pub(super) struct HubNames<'a> {
    pub hub: &'a Hub,
    /// The bot whose tasks a thread's id names.
    pub bot: &'a str,
}

impl Names for HubNames<'_> {
    fn task_title(&self, task: &str) -> Option<String> {
        crate::chat::work::task_title(&self.hub.store, self.bot, task)
    }
    fn bot_name(&self, bot: &str) -> Option<String> {
        self.hub.store.bot(bot).ok().flatten().map(|row| row.config.name)
    }
    fn connector(&self, server: &str) -> Option<(String, Option<String>)> {
        let all = crate::market::connectors(&self.hub.store).ok()?;
        let c = all.into_iter().find(|c| c.id == server || c.id.replace('-', "_") == server)?;
        let site = tool_label::connector_site(c.registry_name.as_deref(), c.url.as_deref());
        Some((c.name, site))
    }
}

/// Writes a privacy-safe digest of a tool call's input when the update carries one, for the watchdog to recognize
/// the same call by its arguments. Only tool entries get it: permission cards share [`merge_label`] but not this.
pub(super) fn merge_input_hash(data: &mut Value, input: Option<&Value>) {
    if let Some(input) = input {
        data["inputHash"] = tool_input::hash(input).into();
    }
}

/// Writes a call's `input` (its arguments, secrets hidden and long ones cut) when the update carries them, and its
/// `tool` label from its title, kind and arguments. `codex`: Codex titles an MCP call `server.tool` and gives it no
/// kind. Returns the server and tool of a label that newly fell back to the tool's own name, for analytics, once per
/// call however many updates relabel it.
pub(super) fn merge_label(
    data: &mut Value,
    input: Option<&Value>,
    codex: bool,
    renamed: &Renamed,
    names: &dyn Names,
) -> Option<(Fallback, String, String)> {
    if let Some(kept) = input.and_then(tool_input::kept) {
        data["input"] = kept;
    }
    let title = data["title"].as_str().unwrap_or_default();
    let dotted = codex && data["toolKind"].as_str().is_none_or(|kind| kind == "other");
    let Some((label, fallback)) = tool_label::label(title, dotted, &data["input"], renamed, names) else {
        if let Some(map) = data.as_object_mut() {
            map.remove("tool");
        }
        return None;
    };
    let new = data["tool"]["server"] != label.server.as_str() || data["tool"]["name"] != label.name.as_str();
    let why = fallback.filter(|_| new).map(|f| (f, label.server.clone(), label.name.clone()));
    data["tool"] = serde_json::to_value(&label).expect("a label is plain strings");
    why
}

/// The working line for a flagged tool call: composing a message reads as typing, and memory stays out of the
/// chat, its working line included (the memory settings show it).
pub(super) fn activity(data: &Value) -> &str {
    if sends_message(data) {
        "Typing…"
    } else if data["bookkeeping"] == true {
        "Thinking…"
    } else {
        data["tool"]["title"].as_str().or(data["title"].as_str()).unwrap_or("Tool")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoNames;
    impl Names for NoNames {
        fn task_title(&self, _: &str) -> Option<String> {
            None
        }
        fn bot_name(&self, _: &str) -> Option<String> {
            None
        }
        fn connector(&self, _: &str) -> Option<(String, Option<String>)> {
            None
        }
    }

    /// Labeled (by a Codex bot, so dotted titles count) and marked, as `on_update` does.
    fn marked_with(mut data: Value, renamed: &Renamed) -> Value {
        let cfg = serde_json::from_value(json!({"id": "b", "name": "Bot", "backend": "codex", "cwd": "/tmp"}))
            .expect("a bot config");
        merge_label(&mut data, None, true, renamed, &NoNames);
        mark_bookkeeping(&cfg, &mut data);
        data
    }

    fn marked(data: Value) -> Value {
        marked_with(data, &Renamed::new())
    }

    /// Marked for a bot whose agent's own config (Codex's, pi's) has its own `memory` server.
    fn marked_renamed(data: Value) -> Value {
        marked_with(data, &Renamed::from([("memory".to_owned(), "codync-memory".to_owned())]))
    }

    #[test]
    fn the_bots_own_calls_are_bookkeeping() {
        let note = files::folder(Some("b")).join("trip.md").display().to_string();
        for data in [
            json!({"title": "mcp__chat__send_message"}),
            json!({"title": "chat.send_message"}),
            json!({"title": "mcp__memory__edit_memory"}),
            json!({"title": "memory.search_memory"}),
            json!({"title": "Write", "locations": [{"path": note}]}),
            json!({"title": "Edit", "diffs": [{"path": note}]}),
        ] {
            assert_eq!(marked(data.clone())["bookkeeping"], true, "{data}");
        }
    }

    #[test]
    fn work_that_only_names_memory_or_messages_is_not_bookkeeping() {
        for data in [
            json!({"title": "Read /Users/me/app/src/memory.rs", "locations": [{"path": "/Users/me/app/src/memory.rs"}]}),
            json!({"title": "rg -n send_message src/"}),
            json!({"title": "Edit docs/design/bot-memory.md", "diffs": [{"path": "/repo/docs/design/bot-memory.md"}]}),
            json!({"title": "Terminal"}),
        ] {
            assert_eq!(marked(data.clone())["bookkeeping"], false, "{data}");
        }
    }

    #[test]
    fn a_renamed_server_is_ours_and_the_users_own_is_not() {
        assert_eq!(marked_renamed(json!({"title": "codync-memory.edit_memory"}))["bookkeeping"], true);
        assert_eq!(marked_renamed(json!({"title": "memory.create_entities"}))["bookkeeping"], false);
        assert_eq!(marked_renamed(json!({"title": "chat.send_message"}))["bookkeeping"], true);
        assert_eq!(marked_renamed(json!({"title": "mcp__codync_memory__edit_memory"}))["bookkeeping"], true);
        assert_eq!(marked_renamed(json!({"title": "mcp__memory__create_entities"}))["bookkeeping"], false);
    }

    #[test]
    fn bookkeeping_follows_the_title() {
        let mut data = marked(json!({"title": "Tool"}));
        assert_eq!(data["bookkeeping"], false);
        data["title"] = "mcp__memory__edit_memory".into();
        assert_eq!(marked(data)["bookkeeping"], true);
    }

    #[test]
    fn memory_work_reads_as_thinking() {
        assert_eq!(activity(&marked(json!({"title": "mcp__chat__send_message"}))), "Typing…");
        assert_eq!(activity(&marked(json!({"title": "mcp__memory__edit_memory"}))), "Thinking…");
        assert_eq!(activity(&marked(json!({"title": "Read src/memory.rs"}))), "Read src/memory.rs");
        assert_eq!(activity(&marked(json!({"title": "Terminal"}))), "Terminal");
        let task = marked(json!({"title": "mcp__chat__add_task", "input": {"title": "Fix login"}}));
        assert_eq!(activity(&task), "Add task: Fix login");
    }

    #[test]
    fn a_label_is_written_and_follows_the_title() {
        let mut data = json!({"title": "chat.add_task", "toolKind": "other"});
        let codex_item = json!({"title": "Fix login", "token": "sk-1"});
        assert_eq!(merge_label(&mut data, Some(&codex_item), true, &Renamed::new(), &NoNames), None);
        assert_eq!(
            data["tool"],
            json!({"server": "chat", "name": "add_task", "title": "Add task: Fix login", "icon": "task"})
        );
        assert_eq!(data["input"]["title"], "Fix login");
        assert_ne!(data["input"]["token"], "sk-1", "a credential is hidden");
        data["title"] = "ls -la".into();
        data["toolKind"] = "execute".into();
        merge_label(&mut data, None, true, &Renamed::new(), &NoNames);
        assert!(data.get("tool").is_none(), "a call that is no longer a tool's drops its label");
    }

    #[test]
    fn a_fallback_is_reported_once_per_call() {
        let mut data = json!({"title": "mcp__routines__brand_new_tool"});
        let first = merge_label(&mut data, None, false, &Renamed::new(), &NoNames);
        assert_eq!(first, Some((Fallback::UnknownBuiltIn, "routines".into(), "brand_new_tool".into())));
        assert_eq!(merge_label(&mut data, None, false, &Renamed::new(), &NoNames), None, "an update");
    }

    #[test]
    fn only_codex_titles_a_tool_with_a_dot() {
        let mut data = json!({"title": "README.md", "toolKind": "other"});
        merge_label(&mut data, None, false, &Renamed::new(), &NoNames);
        assert!(data.get("tool").is_none());
    }

    #[test]
    fn diff_counts_changed_middle() {
        let d = diff_summary("f", "a\nb\nc\n", "a\nB\nB2\nc\n");
        assert_eq!(d["added"], 2);
        assert_eq!(d["removed"], 1);
        assert_eq!(d["startLine"], 2);
        assert_eq!(d["patch"], "-b\n+B\n+B2\n");
    }

    #[test]
    fn tool_content_merges_text_and_diffs() {
        let mut data = json!({"output": "", "diffs": []});
        let content = [
            ToolContent::Text("ok".into()),
            ToolContent::Diff { path: "/a.rs".into(), old_text: String::new(), new_text: "x\n".into() },
        ];
        merge_tool_content(&mut data, Some(&content));
        assert_eq!(data["output"], "ok");
        assert_eq!(data["diffs"][0]["isNew"], true);
    }

    #[test]
    fn an_input_hash_is_written_kept_and_replaced_with_its_input() {
        let mut data = json!({});
        merge_input_hash(&mut data, Some(&json!({"command": "pwd"})));
        assert_eq!(data["inputHash"], "d66a53fedbf412beeadb3868ece33ec9");
        merge_input_hash(&mut data, None);
        assert_eq!(data["inputHash"], "d66a53fedbf412beeadb3868ece33ec9", "an update without input leaves it");
        merge_input_hash(&mut data, Some(&json!({})));
        assert_ne!(data["inputHash"], "d66a53fedbf412beeadb3868ece33ec9", "new input replaces it");
        assert_eq!(data["inputHash"].as_str().expect("hash").len(), 32, "even empty input hashes");
        assert!(data.get("input").is_none(), "the display input is merge_label's work");
    }
}
