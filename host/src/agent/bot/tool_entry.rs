//! Tool-call entries: ACP content folded into output and diffs, the working line a call shows,
//! and which calls are the bot's own bookkeeping.

use super::own_tool::{self, Spelling};
use super::tool_input;
use super::tool_label::{self, Fallback, Names};
use crate::chat::memory::files;
use crate::hub::Hub;
use crate::store::BotConfig;
use codync_agent::events::{Subagent, ToolContent};
use codync_agent::mcp_names::Renamed;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The most of a step's output, and of each file's change on it, its entry keeps, in bytes. An approval card's is
/// [`tool_input::MAX_CARD`]: the user answers on what it shows.
pub(super) const STEP_TEXT: usize = 6000;

/// `text` up to the last line that ends within `max` bytes, then how many more lines it has (`… +12`). When a long line
/// would leave more than half of `max` empty, it is cut inside, with how many characters are missing. `None` when it all
/// fits.
fn cut_lines(text: &str, max: usize) -> Option<String> {
    if text.len() <= max {
        return None;
    }
    let start = &text[..text.floor_char_boundary(max)];
    Some(match start.rfind('\n') {
        Some(end) if end >= max / 2 => {
            format!("{}\n… +{}", &text[..end], text[end + 1..].lines().count())
        }
        _ => format!("{start}… +{}", text[start.len()..].chars().count()),
    })
}

/// All a call returned as text.
pub(super) fn output(content: &[ToolContent]) -> String {
    let texts = content.iter().filter_map(|item| match item {
        ToolContent::Text(text) if !text.is_empty() => Some(text.as_str()),
        _ => None,
    });
    texts.collect::<Vec<_>>().join("\n")
}

/// Folds a tool call's content, when the update carries it, into `{output, diffs}` on an entry's data, each text up to
/// `max` bytes. Whether one didn't fit.
pub(super) fn merge_tool_content(data: &mut Value, content: Option<&[ToolContent]>, max: usize) -> bool {
    let Some(items) = content else { return false };
    let out = output(items);
    let mut diffs = vec![];
    let mut cut = false;
    for item in items {
        if let ToolContent::Diff { path, old_text, new_text } = item {
            let (diff, diff_cut) = diff_summary(path, old_text, new_text, max);
            cut |= diff_cut;
            diffs.push(diff);
        }
    }
    if !out.is_empty() {
        let short = cut_lines(&out, max);
        cut |= short.is_some();
        data["output"] = short.unwrap_or(out).into();
    }
    if !diffs.is_empty() {
        data["diffs"] = diffs.into();
    }
    cut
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

/// Changed-region summary: trims the common prefix/suffix and reports the middle, up to `max` bytes of it, and whether
/// it didn't fit.
fn diff_summary(path: &str, old: &str, new: &str, max: usize) -> (Value, bool) {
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
    let short = cut_lines(&unified, max);
    let cut = short.is_some();
    let diff = json!({
        "path": path,
        "added": added.len(),
        "removed": removed.len(),
        "isNew": old.is_empty(),
        "startLine": prefix + 1,
        "patch": short.unwrap_or(unified),
    });
    (diff, cut)
}

/// A call of Codync's MCP server `server` (of `tool`, when given), read from its `tool` label, which names the server
/// as Codync requested it whatever the agent knows it by. An outside server of the same name is drawn `mcp`.
pub(super) fn calls(data: &Value, server: &str, tool: Option<&str>) -> bool {
    let label = &data["tool"];
    label["server"] == server && label["icon"] != "mcp" && tool.is_none_or(|tool| label["name"] == tool)
}

/// Composing the bot's message: the `chat` MCP server's `send_message`.
fn sends_message(data: &Value) -> bool {
    calls(data, "chat", Some("send_message")) && data["tool"]["icon"] == "message"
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
    let flag = calls(data, "chat", Some("report_conclusion"))
        || sends_message(data)
        || calls(data, "chat", Some(crate::chat::plan::TOOL))
        || keeps_memory(cfg, data)
        || hands_back(data);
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

/// The agent a call comes from, as far as its titles go.
#[derive(Clone, Copy)]
pub(super) struct Titles {
    /// Codex titles an MCP call `server.tool` and gives it no kind.
    pub dotted: bool,
    /// Its own way to write an MCP call.
    pub spelling: Option<Spelling>,
}

/// Writes a call's `input` (its arguments, secrets hidden and long ones cut) when the update carries them, and its
/// `tool` label from its title, kind and arguments, as its agent writes `titles`. Returns the server and tool of a label
/// that newly fell back to the tool's own name, for analytics, once per call however many updates relabel it; or the
/// server of a call of Codync's it couldn't read, with no tool.
pub(super) fn merge_label(
    data: &mut Value,
    input: Option<&Value>,
    titles: Titles,
    renamed: &Renamed,
    names: &dyn Names,
) -> Option<(Fallback, String, String)> {
    if calls(data, "chat", Some("report_conclusion")) {
        redact_submission(data);
        return None;
    }
    if let Some(kept) = input.and_then(tool_input::kept) {
        data["input"] = kept;
    }
    // Code is read whole, which only the update that carries it has: its label stays for those after.
    if input.is_none() && titles.spelling.is_some_and(Spelling::in_code) && data["tool"].is_object() {
        return None;
    }
    let title = title_of(data);
    let kind = data["toolKind"].as_str();
    let call = own_tool::Call {
        title,
        kind,
        id: data["toolCallId"].as_str().unwrap_or_default(),
        input: input.unwrap_or(&data["input"]),
    };
    let own = titles
        .spelling
        .and_then(|spelling| spelling.read(&call, renamed, |server, tool| tool_label::has(server, tool, names)));
    let label = own.map(|own| tool_label::own_label(&own, names)).or_else(|| {
        // A command keeps its own title, whatever it says.
        if kind == Some("execute") && data["input"]["command"].is_string() {
            return None;
        }
        let dotted = titles.dotted && kind.is_none_or(|kind| kind == "other");
        tool_label::label(title, dotted, &data["input"], renamed, names)
    });
    let Some((label, fallback)) = label else {
        if let Some(map) = data.as_object_mut() {
            map.remove("tool");
        }
        // Asked only when the update carries the arguments, not again for each one after it.
        let server = own_tool::unread(title_of(data), input?, renamed)?;
        return Some((Fallback::Unread, server.to_owned(), String::new()));
    };
    if label.server == "chat" && label.name == "report_conclusion" {
        redact_submission(data);
    }
    let new = data["tool"]["server"] != label.server.as_str() || data["tool"]["name"] != label.name.as_str();
    let why = fallback.filter(|_| new).map(|f| (f, label.server.clone(), label.name.clone()));
    data["tool"] = serde_json::to_value(&label).expect("a label is plain strings");
    why
}

fn redact_submission(data: &mut Value) {
    if let Some(map) = data.as_object_mut() {
        map.retain(|k, _| matches!(k.as_str(), "status" | "toolCallId" | "toolKind" | "author" | "level" | "tool"));
    }
    data["title"] = "Report conclusion".into();
}

fn title_of(data: &Value) -> &str {
    data["title"].as_str().unwrap_or_default()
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

    const CODEX: Titles = Titles { dotted: true, spelling: None };
    const PLAIN: Titles = Titles { dotted: false, spelling: None };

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
        merge_label(&mut data, None, CODEX, renamed, &NoNames);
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
    fn geminis_call_is_read_from_its_id() {
        let gemini = Titles { dotted: false, spelling: Some(Spelling::Gemini) };
        let id = "mcp_memory_read_memory__mcp_memory_read_memory_1797765248548_0";
        let mut read = json!({"toolCallId": id, "title": "read_memory(file: MEMORY.md)"});
        merge_label(&mut read, None, gemini, &Renamed::new(), &NoNames);
        assert_eq!(read["tool"]["server"], "memory");
        let mut outside = json!({"toolCallId": "mcp_github_read_memory__1", "title": "read_memory()"});
        merge_label(&mut outside, None, gemini, &Renamed::new(), &NoNames);
        assert_eq!(outside.get("tool"), None);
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
        assert_eq!(merge_label(&mut data, Some(&codex_item), CODEX, &Renamed::new(), &NoNames), None);
        assert_eq!(
            data["tool"],
            json!({"server": "chat", "name": "add_task", "title": "Add task: Fix login", "icon": "task"})
        );
        assert_eq!(data["input"]["title"], "Fix login");
        assert_ne!(data["input"]["token"], "sk-1", "a credential is hidden");
        data["title"] = "ls -la".into();
        data["toolKind"] = "execute".into();
        merge_label(&mut data, None, CODEX, &Renamed::new(), &NoNames);
        assert!(data.get("tool").is_none(), "a call that is no longer a tool's drops its label");
    }

    /// The entry keeps only the start of long code, but its call is read from all of it, and the updates after it (the
    /// output, the end) carry none.
    #[test]
    fn a_long_call_in_code_is_read_and_stays_read() {
        let titles = Titles { dotted: false, spelling: Some(Spelling::OpenCode) };
        let mut data = json!({"title": "execute", "toolKind": "other", "toolCallId": "c"});
        let arguments = json!({"title": "Fix login", "brief": "x".repeat(900), "token": "sk-1"});
        let input = json!({"code": format!("return await tools.chat.add_task({arguments});")});
        merge_label(&mut data, Some(&input), titles, &Renamed::new(), &NoNames);
        assert_eq!(data["tool"]["title"], "Add task: Fix login");
        assert!(data["input"]["code"].as_str().expect("code").chars().count() < 500, "cut in the transcript");
        data["status"] = "completed".into();
        merge_label(&mut data, None, titles, &Renamed::new(), &NoNames);
        assert_eq!(data["tool"]["title"], "Add task: Fix login");
    }

    #[test]
    fn a_command_keeps_its_own_title() {
        let mut data = json!({"title": "mcp__memory__read_memory", "toolKind": "execute"});
        merge_label(&mut data, Some(&json!({"command": "ls"})), PLAIN, &Renamed::new(), &NoNames);
        assert!(data.get("tool").is_none());
    }

    #[test]
    fn a_fallback_is_reported_once_per_call() {
        let mut data = json!({"title": "mcp__routines__brand_new_tool"});
        let first = merge_label(&mut data, None, PLAIN, &Renamed::new(), &NoNames);
        assert_eq!(first, Some((Fallback::UnknownBuiltIn, "routines".into(), "brand_new_tool".into())));
        assert_eq!(merge_label(&mut data, None, PLAIN, &Renamed::new(), &NoNames), None, "an update");
    }

    #[test]
    fn only_codex_titles_a_tool_with_a_dot() {
        let mut data = json!({"title": "README.md", "toolKind": "other"});
        merge_label(&mut data, None, PLAIN, &Renamed::new(), &NoNames);
        assert!(data.get("tool").is_none());
    }

    #[test]
    fn diff_counts_changed_middle() {
        let (d, _) = diff_summary("f", "a\nb\nc\n", "a\nB\nB2\nc\n", STEP_TEXT);
        assert_eq!(d["added"], 2);
        assert_eq!(d["removed"], 1);
        assert_eq!(d["startLine"], 2);
        assert_eq!(d["patch"], "-b\n+B\n+B2\n");
    }

    #[test]
    fn a_long_line_after_a_short_one_shows_its_start() {
        let long = "x".repeat(10_000);
        let mut data = json!({});
        assert!(merge_tool_content(&mut data, Some(&[ToolContent::Text(format!("ok\n{long}"))]), STEP_TEXT));
        let (shown, left) = data["output"].as_str().expect("text").split_once('…').expect("a cut");
        assert_eq!(shown.len(), STEP_TEXT);
        assert_eq!(left, format!(" +{}", 10_003 - STEP_TEXT));
        let (diff, cut) = diff_summary("f", "old\n", &long, STEP_TEXT);
        assert!(cut);
        assert!(diff["patch"].as_str().expect("a patch").starts_with("-old\n+xxxx"));
    }

    #[test]
    fn tool_content_merges_text_and_diffs() {
        let mut data = json!({"output": "", "diffs": []});
        let content = [
            ToolContent::Text("ok".into()),
            ToolContent::Diff { path: "/a.rs".into(), old_text: String::new(), new_text: "x\n".into() },
        ];
        merge_tool_content(&mut data, Some(&content), STEP_TEXT);
        assert_eq!(data["output"], "ok");
        assert_eq!(data["diffs"][0]["isNew"], true);
    }
}
