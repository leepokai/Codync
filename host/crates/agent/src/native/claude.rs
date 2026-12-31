//! Claude Code's own `stream-json` lines, read into [`Record`]s. The same reader takes the lines of a session's
//! transcript (`~/.claude/projects/<folder>/<session>.jsonl`), which hold the same `user` / `assistant` messages
//! without the streamed API events.
//!
//! Text and reasoning come from the streamed deltas (`stream_event` `content_block_delta`) when the session streams
//! them, and from the whole `assistant` message otherwise, never both. A tool call starts at its streamed
//! `content_block_start`, gets its whole input from the `assistant` message and ends at the `tool_result` in the
//! next `user` message. A subagent's lines name the `Agent` call that launched it (`parent_tool_use_id`): its tool
//! calls carry that as their `parent`; its own text isn't the session's reply and reads as nothing.

pub mod agent;
mod checklist;
mod config;
mod launch;
pub mod launch_files;
mod process;
mod prompt;
mod session;

use super::{Record, status_update, text};
use crate::events::{
    Compaction, CompactionState, Event, HookFailure, Task, TaskChange, TaskEnd, TaskKind, ToolCall, ToolContent,
    TurnEnd, TurnOutcome, Usage,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Reads one session's lines in order; it keeps what a later line needs from an earlier one.
#[derive(Debug, Default)]
pub struct Reader {
    checklist: checklist::Checklist,
    /// Assistant messages whose text or reasoning arrived as deltas, so their whole message adds none again.
    streamed: HashSet<String>,
    /// Tool calls already started.
    started: HashSet<String>,
    /// The context the main agent's latest model call sent, in tokens; none from a compaction until the next call.
    context: Option<u64>,
    /// A compaction ended, here or before the session was reopened, and the next model call says what it left.
    measures: bool,
    /// Compactions reported so far, for the id of the one under way.
    compactions: u32,
    compacting: bool,
    /// The summary the latest compaction's boundary leads to, until it arrives.
    summary: Option<Summary>,
    /// The API error the turn's latest assistant message reported.
    failure: Option<Failure>,
    /// Each background task's last reported activity, so a repeat reports nothing.
    activity: HashMap<String, String>,
    /// The tasks started and not ended yet.
    running: HashMap<String, Running>,
    /// A background task ended after Claude Code's latest model request began: the model hasn't heard of it, so
    /// Claude Code begins a turn of its own about it once the current one ends ([`Self::take_unheard`]).
    unheard: bool,
}

/// Where a task that hasn't ended runs.
#[derive(Debug)]
enum Running {
    /// In the foreground: a command or a subagent is a task for as long as its tool call runs, and work apart from the
    /// turn, told by this start, only once it goes to the background.
    Foreground(TaskChange),
    Background,
}

impl Reader {
    pub fn new() -> Self {
        Self::default()
    }

    /// A reader for a session whose transcript already holds `compactions` compactions, so the next one's id follows
    /// theirs (`claude-<n>`, as a replay of that transcript numbers them) instead of repeating one the client saw.
    /// Its first model call is reported, as Codync reopens a session it compacted before that call.
    pub fn after(compactions: u32) -> Self {
        Self { compactions, measures: compactions > 0, ..Self::default() }
    }

    /// The record for one line, already parsed as JSON.
    pub fn read(&mut self, line: Value) -> Record {
        let kind = match (line["type"].as_str(), line["subtype"].as_str()) {
            (Some("stream_event"), _) => format!("stream_event:{}", line["event"]["type"].as_str().unwrap_or("")),
            (Some(t), Some(sub)) => format!("{t}/{sub}"),
            (Some(t), None) => t.to_owned(),
            (None, _) => String::new(),
        };
        let parent = text(&line["parent_tool_use_id"]);
        let events = match kind.as_str() {
            "system/init" => text(&line["model"]).map(|model| Event::Model { model }).into_iter().collect(),
            "system/status" => {
                if line["status"] == "requesting" {
                    self.unheard = false;
                }
                self.status(&line)
            }
            "system/compact_boundary" => {
                self.summary = Some(summary_id(&line["compact_metadata"]).map_or(Summary::Next, Summary::Anchor));
                // The latest call sent the context from before the summary.
                self.context = None;
                self.measures = true;
                if !std::mem::take(&mut self.compacting) {
                    self.compactions += 1;
                }
                vec![self.compaction(CompactionState::Done, None)]
            }
            "system/task_started" | "system/task_progress" | "system/task_updated" | "system/task_notification" => {
                self.task(&kind, &line).map(Event::Task).into_iter().collect()
            }
            "system/background_tasks_changed" => self.listed(&line["tasks"]),
            "system/hook_response" => hook_failure(&line).map(Event::HookFailed).into_iter().collect(),
            k if k.starts_with("stream_event:") => self.streamed_event(&line, parent),
            "assistant" => self.assistant(&line, parent.as_deref()),
            "user" if line["isCompactSummary"] == true || self.is_summary(&line) => self.summarized(&line),
            "user" => user(&line, parent.as_deref(), &mut self.checklist),
            k if k.starts_with("result/") => self.result(&line),
            "rate_limit_event" => Some(&line["rate_limit_info"])
                .filter(|i| i.is_object())
                .map(|info| Event::Usage(Usage { used: None, size: None, claude_rate_limit: Some(info.clone()) }))
                .into_iter()
                .collect(),
            _ => Vec::new(),
        };
        Record { kind, session: text(&line["session_id"]), events, native: line }
    }

    fn status(&mut self, line: &Value) -> Vec<Event> {
        if line["status"] == "compacting" && !self.compacting {
            self.compacting = true;
            self.compactions += 1;
            return vec![self.compaction(CompactionState::Running, None)];
        }
        if line["compact_result"] == "failed" && std::mem::take(&mut self.compacting) {
            let failed = self.compaction(CompactionState::Failed, None);
            // The transcript, by which a reopened session counts them, holds none: the next one takes its number.
            self.compactions -= 1;
            return vec![failed];
        }
        Vec::new()
    }

    /// Whether `line` is the summary the latest compaction's boundary named.
    fn is_summary(&self, line: &Value) -> bool {
        match &self.summary {
            Some(Summary::Anchor(id)) => line["uuid"] == id.as_str(),
            Some(Summary::Next) => line["isSynthetic"] == true,
            None => false,
        }
    }

    /// The summary a compaction left, which Claude Code writes as a user message after the boundary.
    fn summarized(&mut self, line: &Value) -> Vec<Event> {
        self.summary = None;
        let content = &line["message"]["content"];
        let summary =
            text(content).or_else(|| Some(crate::acp::content_text(content)).filter(|s| !s.trim().is_empty()));
        vec![self.compaction(CompactionState::Done, summary)]
    }

    fn compaction(&self, state: CompactionState, summary: Option<String>) -> Event {
        Event::Compaction(Compaction { id: format!("claude-{}", self.compactions), state, summary, error: None })
    }

    /// Whether a background task ended that the model hasn't heard of yet, and forgets it: Claude Code begins a turn
    /// of its own about it after the current one, whose end is then the turn's real end.
    pub fn take_unheard(&mut self) -> bool {
        std::mem::take(&mut self.unheard)
    }

    /// The background tasks still running, forgotten: Claude Code exited, and whatever it ran went with it (#774).
    pub fn lose_running(&mut self) -> Vec<String> {
        self.unheard = false;
        self.running.drain().filter(|(_, at)| matches!(at, Running::Background)).map(|(id, _)| id).collect()
    }

    /// Claude Code's whole list of background tasks: one it ran in the background and no longer lists ended with no
    /// word of it (dropped as its session went on, #774), so it ends as lost. A foreground one it lists went to the
    /// background, where its work apart from the turn starts. An id it lists before its `task_started` comes with that.
    fn listed(&mut self, tasks: &Value) -> Vec<Event> {
        let listed: HashSet<&str> =
            tasks.as_array().into_iter().flatten().filter_map(|t| t["task_id"].as_str()).collect();
        let task = |id: &str, change| Event::Task(Task { id: id.to_owned(), change, error: None });
        let mut events = Vec::new();
        self.running.retain(|id, at| match (&*at, listed.contains(id.as_str())) {
            (Running::Foreground(started), true) => {
                events.push(task(id, started.clone()));
                *at = Running::Background;
                true
            }
            (Running::Background, false) => {
                events.push(task(id, TaskChange::Ended(TaskEnd::Lost)));
                false
            }
            _ => true,
        });
        events
    }

    fn task(&mut self, kind: &str, line: &Value) -> Option<Task> {
        let id = text(&line["task_id"])?;
        let change = match kind {
            "system/task_started" => {
                if self.running.contains_key(&id) {
                    return None;
                }
                let description = text(&line["description"]);
                let started = TaskChange::Started {
                    kind: task_kind(line["task_type"].as_str()),
                    name: description.clone().unwrap_or_else(|| "Background task".to_owned()),
                    description,
                    tool_call: text(&line["tool_use_id"]),
                };
                if line["is_backgrounded"] == false {
                    self.running.insert(id, Running::Foreground(started));
                    return None;
                }
                self.running.insert(id.clone(), Running::Background);
                started
            }
            "system/task_notification" => self.ended(&id, task_end(line["status"].as_str())?)?,
            "system/task_updated" => match task_end(line["patch"]["status"].as_str()) {
                Some(end) => self.ended(&id, end)?,
                None => self.progress(&id, text(&line["patch"]["description"]))?,
            },
            "system/task_progress"
                if line["workflow_progress"].is_array()
                    && matches!(self.running.get(&id), Some(Running::Background)) =>
            {
                TaskChange::Workflow {
                    activity: text(&line["description"]),
                    steps: crate::events::workflow_steps(&line["workflow_progress"]),
                }
            }
            _ => self.progress(&id, text(&line["description"]))?,
        };
        Some(Task { id, change, error: None })
    }

    /// Task `id` ended, unless it ran in the foreground or its end was told already. One that completed or failed is
    /// news to the model until its next request (a stop it doesn't hear of).
    fn ended(&mut self, id: &str, end: TaskEnd) -> Option<TaskChange> {
        let Some(Running::Background) = self.running.remove(id) else { return None };
        if matches!(end, TaskEnd::Completed | TaskEnd::Failed) {
            self.unheard = true;
        }
        Some(TaskChange::Ended(end))
    }

    /// A background task's progress report, unless it says what the last one did.
    fn progress(&mut self, id: &str, activity: Option<String>) -> Option<TaskChange> {
        let activity = activity.filter(|_| matches!(self.running.get(id), Some(Running::Background)))?;
        if self.activity.get(id) == Some(&activity) {
            return None;
        }
        self.activity.insert(id.to_owned(), activity.clone());
        Some(TaskChange::Progress { activity: Some(activity) })
    }

    fn streamed_event(&mut self, line: &Value, parent: Option<String>) -> Vec<Event> {
        let event = &line["event"];
        let message = text(&line["api_message_id"]);
        match event["type"].as_str() {
            Some("message_start") if parent.is_none() => {
                self.context = context_tokens(&event["message"]["usage"]);
                let left = self.context.filter(|_| std::mem::take(&mut self.measures));
                left.map(|used| Event::Usage(Usage { used: Some(used), size: None, claude_rate_limit: None }))
                    .into_iter()
                    .collect()
            }
            Some("content_block_start") => {
                let block = &event["content_block"];
                match (block["type"].as_str(), text(&block["id"])) {
                    (Some("tool_use"), Some(id)) => {
                        self.started.insert(id.clone());
                        let name = block["name"].as_str().unwrap_or_default();
                        vec![Event::ToolStarted(Box::new(tool_call(&id, name, None, "pending", parent)))]
                    }
                    _ => Vec::new(),
                }
            }
            Some("content_block_delta") if parent.is_none() => {
                if let Some(id) = message {
                    self.streamed.insert(id);
                }
                let delta = &event["delta"];
                match delta["type"].as_str() {
                    Some("text_delta") => text(&delta["text"]).map(|text| Event::Text { text, notice: None }),
                    Some("thinking_delta") => text(&delta["thinking"]).map(|text| Event::Thought { text }),
                    _ => None,
                }
                .into_iter()
                .collect()
            }
            _ => Vec::new(),
        }
    }

    fn assistant(&mut self, line: &Value, parent: Option<&str>) -> Vec<Event> {
        let message = &line["message"];
        if parent.is_none()
            && let Some(category) = text(&line["error"])
        {
            // Claude Code writes synthetic API/limit notices as an assistant message right before `result`: its text
            // is the turn's error (`result`), never a streamed reply that would read as the agent's last progress note.
            let text = Some(result_text(&message["content"])).filter(|t| !t.trim().is_empty());
            self.failure = Some(Failure { category, text });
            return Vec::new();
        }
        let streamed = text(&message["id"]).is_some_and(|id| self.streamed.contains(&id));
        let mut events = Vec::new();
        for block in message["content"].as_array().into_iter().flatten() {
            match block["type"].as_str() {
                Some("text") if parent.is_none() && !streamed => {
                    events.extend(text(&block["text"]).map(|text| Event::Text { text, notice: None }));
                }
                Some("thinking") if parent.is_none() && !streamed => {
                    events.extend(text(&block["thinking"]).map(|text| Event::Thought { text }));
                }
                Some("tool_use") => {
                    let Some(id) = text(&block["id"]) else { continue };
                    let name = block["name"].as_str().unwrap_or_default();
                    if parent.is_none() {
                        self.checklist.start(&id, name, &block["input"]);
                    }
                    let call = tool_call(&id, name, Some(&block["input"]), "in_progress", parent.map(str::to_owned));
                    events.push(if self.started.insert(id) {
                        Event::ToolStarted(Box::new(call))
                    } else {
                        Event::ToolUpdated(Box::new(call))
                    });
                    if name == "TodoWrite" && parent.is_none() {
                        events.extend(plan(&block["input"]));
                    }
                }
                _ => {}
            }
        }
        events
    }

    fn result(&mut self, line: &Value) -> Vec<Event> {
        self.checklist.end_turn();
        self.summary = None;
        let failure = self.failure.take();
        let window = line["modelUsage"]
            .as_object()
            .and_then(|models| models.values().filter_map(|m| m["contextWindow"].as_u64()).max());
        let mut events = Vec::new();
        if self.context.is_some() || window.is_some() {
            events.push(Event::Usage(Usage { used: self.context, size: window, claude_rate_limit: None }));
        }
        let failed = line["is_error"].as_bool().unwrap_or(false) || line["subtype"] != "success";
        let (category, withheld) = failure.map_or((None, None), |f| (Some(f.category), f.text));
        let (error, category) = if failed {
            (result_error(line).or(withheld), category)
        } else {
            // The turn went on to succeed after all: what that message said is the agent's own text.
            events.extend(withheld.map(|text| Event::Text { text, notice: None }));
            (None, None)
        };
        events.push(Event::TurnEnded(TurnEnd {
            outcome: if failed { TurnOutcome::Failed } else { TurnOutcome::Completed },
            reason: text(&line["terminal_reason"]).or_else(|| text(&line["stop_reason"])),
            error,
            category,
        }));
        events
    }
}

/// An API error an assistant message reported: its category (`rate_limit`, …) and its text, the turn's error when
/// `result` has none of its own.
#[derive(Debug)]
struct Failure {
    category: String,
    text: Option<String>,
}

/// Where a compaction's summary is: the line its boundary anchors the kept messages to, else (none kept) the synthetic
/// user line that follows the boundary.
#[derive(Debug)]
enum Summary {
    Anchor(String),
    Next,
}

/// The id of the summary a `compact_boundary` names: the anchor of the messages it kept.
fn summary_id(metadata: &Value) -> Option<String> {
    text(&metadata["preserved_segment"]["anchor_uuid"]).or_else(|| text(&metadata["preserved_messages"]["anchor_uuid"]))
}

/// The most of a failed hook's stderr passed on, in bytes.
const HOOK_ERROR_MAX: usize = 4000;

/// A hook that failed, not one that refused the call it ran on (exit 2).
fn hook_failure(line: &Value) -> Option<HookFailure> {
    let exit_code = line["exit_code"].as_i64();
    (line["outcome"] == "error" && exit_code != Some(2)).then(|| HookFailure {
        event: text(&line["hook_event"]).unwrap_or_default(),
        exit_code,
        error: crate::acp::truncate(line["stderr"].as_str().unwrap_or_default(), HOOK_ERROR_MAX),
    })
}

/// The user's words and the tool results in a `user` message.
fn user(line: &Value, parent: Option<&str>, checklist: &mut checklist::Checklist) -> Vec<Event> {
    let content = &line["message"]["content"];
    if let Some(words) = text(content) {
        return if parent.is_none() { vec![Event::UserText { text: words }] } else { Vec::new() };
    }
    let mut events = Vec::new();
    for block in content.as_array().into_iter().flatten() {
        match block["type"].as_str() {
            Some("text") if parent.is_none() => {
                events.extend(text(&block["text"]).map(|text| Event::UserText { text }));
            }
            Some("tool_result") => {
                let Some(id) = text(&block["tool_use_id"]) else { continue };
                let failed = block["is_error"].as_bool().unwrap_or(false);
                let mut call = status_update(&id, if failed { "failed" } else { "completed" });
                let mut content = vec![ToolContent::Text(result_text(&block["content"]))];
                content.extend(written(&line["tool_use_result"]));
                call.content = Some(content);
                call.parent = parent.map(str::to_owned);
                // Claude Code reports what an `Agent` call's subagent did beside the result.
                call.subagent = Some(&line["tool_use_result"])
                    .filter(|r| r["agentId"].is_string())
                    .and_then(|r| crate::events::claude::of_call(&Value::Null, r));
                events.push(Event::ToolUpdated(Box::new(call)));
                if parent.is_none() {
                    events.extend(checklist.finish(&id, failed, line));
                }
            }
            _ => {}
        }
    }
    events
}

/// A tool call as Claude Code names it, with the kind and title a client shows.
fn tool_call(id: &str, name: &str, input: Option<&Value>, status: &str, parent: Option<String>) -> ToolCall {
    let subagent = input.filter(|_| is_agent(name)).and_then(|i| crate::events::claude::of_call(i, &Value::Null));
    ToolCall {
        id: id.to_owned(),
        name: Some(name.to_owned()),
        subagent,
        title: Some(input.and_then(|i| title(name, i)).unwrap_or_else(|| name.to_owned())),
        kind: Some(tool_kind(name).to_owned()),
        status: Some(status.to_owned()),
        parent,
        content: input.and_then(|i| edits(name, i)),
        locations: input.and_then(|i| file(name, i)).map(|path| serde_json::json!([{"path": path}])),
        input: input.filter(|i| !i.is_null()).cloned(),
        ..ToolCall::default()
    }
}

/// What a file-editing call changes, as diffs a client previews: an `Edit`'s or each of a `MultiEdit`'s replacements.
/// A `Write`'s diff needs the file as it was, which its result carries ([`written`]).
fn edits(name: &str, input: &Value) -> Option<Vec<ToolContent>> {
    let path = text(&input["file_path"])?;
    let diff = |edit: &Value, old: &str, new: &str| ToolContent::Diff {
        path: path.clone(),
        old_text: edit[old].as_str().unwrap_or_default().to_owned(),
        new_text: edit[new].as_str().unwrap_or_default().to_owned(),
    };
    let diffs: Vec<ToolContent> = match name {
        "Edit" => vec![diff(input, "old_string", "new_string")],
        "MultiEdit" => input["edits"].as_array()?.iter().map(|e| diff(e, "old_string", "new_string")).collect(),
        _ => return None,
    };
    Some(diffs).filter(|d| !d.is_empty())
}

/// The diff a `Write`'s result reports: the file as it was (none for a new file) and as written. None when Claude
/// Code left the old text out (too large to include), so an overwrite never reads as a new file.
fn written(result: &Value) -> Option<ToolContent> {
    let path = text(&result["filePath"])?;
    let new_text = result["content"].as_str()?.to_owned();
    let old_text = match (result["type"].as_str()?, result["originalFile"].as_str()) {
        ("create", _) => String::new(),
        ("update", Some(old)) => old.to_owned(),
        _ => return None,
    };
    Some(ToolContent::Diff { path, old_text, new_text })
}

/// The file a call works on.
fn file(name: &str, input: &Value) -> Option<String> {
    match name {
        "Read" | "Edit" | "MultiEdit" | "Write" => text(&input["file_path"]),
        "NotebookEdit" | "NotebookRead" => text(&input["notebook_path"]),
        _ => None,
    }
}

/// Whether the tool launches a subagent (`Agent`, `Task` before 2.1.200).
fn is_agent(name: &str) -> bool {
    name == "Agent" || name == "Task"
}

/// The plan a `TodoWrite` call sets, as ACP's `plan` entries.
fn plan(input: &Value) -> Option<Event> {
    let todos = input["todos"].as_array()?;
    let entries = todos
        .iter()
        .map(|t| serde_json::json!({"content": t["content"], "status": t["status"], "priority": "medium"}))
        .collect::<Vec<_>>();
    Some(Event::Plan { entries: Value::Array(entries) })
}

/// ACP's kind for one of Claude Code's tools.
fn tool_kind(name: &str) -> &'static str {
    match name {
        "Bash" | "BashOutput" | "KillShell" => "execute",
        "Read" | "NotebookRead" => "read",
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => "edit",
        "Grep" | "Glob" | "LS" | "ToolSearch" => "search",
        "WebFetch" | "WebSearch" => "fetch",
        "Task" | "Agent" | "TodoWrite" => "think",
        // Leaving plan mode: a plan thread's gate refuses it by this kind.
        "ExitPlanMode" => "switch_mode",
        _ => "other",
    }
}

/// What a call does, in a line: the command it runs, the file or pattern it works on.
fn title(name: &str, input: &Value) -> Option<String> {
    let field = |key: &str| text(&input[key]);
    match name {
        "Bash" => field("command"),
        "Read" | "Edit" | "MultiEdit" | "Write" => field("file_path").map(|path| format!("{name} {path}")),
        "NotebookEdit" => field("notebook_path").map(|path| format!("{name} {path}")),
        "Grep" | "Glob" => field("pattern").map(|pattern| format!("{name} {pattern}")),
        "WebFetch" => field("url"),
        "WebSearch" => field("query"),
        "Task" | "Agent" => field("description"),
        // interface-text-ok: the agent's own title for the call, as its ACP adapter words it
        "ExitPlanMode" => Some("Approve Plan".to_owned()),
        _ => None,
    }
}

/// A `tool_result`'s content: a string, or blocks whose text is joined.
fn result_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// What the main agent's model call sent: input plus the cache it read and wrote.
fn context_tokens(usage: &Value) -> Option<u64> {
    let input = usage["input_tokens"].as_u64()?;
    let cached = ["cache_read_input_tokens", "cache_creation_input_tokens"].iter().filter_map(|k| usage[k].as_u64());
    Some(input + cached.sum::<u64>())
}

/// Why a turn failed, in the result's own words.
fn result_error(line: &Value) -> Option<String> {
    let errors: Vec<&str> = line["errors"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if errors.is_empty() { text(&line["result"]) } else { Some(errors.join("\n")) }
}

fn task_kind(kind: Option<&str>) -> TaskKind {
    match kind {
        Some("local_bash") => TaskKind::Shell,
        Some("local_workflow") => TaskKind::Workflow,
        Some("monitor") => TaskKind::Monitor,
        _ => TaskKind::Other,
    }
}

fn task_end(status: Option<&str>) -> Option<TaskEnd> {
    match status? {
        "completed" => Some(TaskEnd::Completed),
        "failed" => Some(TaskEnd::Failed),
        // A paused task leaves Claude Code's list without an end of its own, so it is taken as stopped, not lost.
        "killed" | "stopped" | "paused" => Some(TaskEnd::Stopped),
        _ => None,
    }
}
