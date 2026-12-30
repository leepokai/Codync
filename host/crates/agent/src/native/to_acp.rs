//! [`Event`]s as the ACP `session/update`s a client reads ([`Event::parse`] reads them back as the same events), for
//! Codync's own adapters ([`super::serve`]). An event ACP carries in no update (a turn's end, the model in use) is
//! `None`: the adapter says it in its answers instead.

use crate::events::{Command, Compaction, Event, Task, TaskChange, TaskKind, ToolCall, ToolContent, Usage};
use serde_json::{Map, Value, json};

/// The `update` object of a `session/update` saying `event`.
pub fn update(event: &Event) -> Option<Value> {
    Some(match event {
        Event::Text { text, .. } => chunk("agent_message_chunk", text),
        Event::Thought { text } => chunk("agent_thought_chunk", text),
        Event::UserText { text } => chunk("user_message_chunk", text),
        Event::ToolStarted(call) => tool_call("tool_call", call),
        Event::ToolUpdated(call) => tool_call("tool_call_update", call),
        Event::Plan { entries } => json!({"sessionUpdate": "plan", "entries": entries}),
        Event::Usage(usage) => usage_update(usage),
        Event::Compaction(c) => compaction(c),
        Event::ModeChanged { mode } => json!({"sessionUpdate": "current_mode_update", "currentModeId": mode}),
        Event::Commands(commands) => commands_update(commands),
        Event::Task(task) => task_update(task),
        Event::HookFailed(hook) => json!({
            "sessionUpdate": "hook_failed", "event": hook.event, "exitCode": hook.exit_code, "error": hook.error,
        }),
        Event::ConfigOptions(update) | Event::Other(update) => update.clone(),
        _ => return None,
    })
}

fn chunk(kind: &str, text: &str) -> Value {
    json!({"sessionUpdate": kind, "content": {"type": "text", "text": text}})
}

fn tool_call(kind: &str, call: &ToolCall) -> Value {
    let mut u = Map::new();
    u.insert("sessionUpdate".into(), kind.into());
    u.insert("toolCallId".into(), call.id.clone().into());
    let mut put = |key: &str, value: Option<Value>| {
        if let Some(value) = value {
            u.insert(key.into(), value);
        }
    };
    put("title", call.title.clone().map(Value::from));
    put("kind", call.kind.clone().map(Value::from));
    put("status", call.status.clone().map(Value::from));
    put("content", call.content.as_ref().map(|items| items.iter().map(content).collect()));
    put("locations", call.locations.clone());
    put("rawInput", call.input.clone());
    let mut claude = Map::new();
    if let Some(name) = &call.name {
        claude.insert("toolName".into(), name.clone().into());
    }
    if let Some(parent) = &call.parent {
        claude.insert("parentToolUseId".into(), parent.clone().into());
    }
    if let Some(agent) = &call.subagent {
        let mut response = Map::new();
        let mut add = |key: &str, value: Option<Value>| {
            if let Some(value) = value {
                response.insert(key.into(), value);
            }
        };
        add("agentId", agent.id.clone().map(Value::from));
        add("agentType", agent.kind.clone().map(Value::from));
        add("resolvedModel", agent.model.clone().map(Value::from));
        add("isAsync", agent.background.map(Value::from));
        add("totalTokens", agent.tokens.map(Value::from));
        add("totalToolUseCount", agent.tool_uses.map(Value::from));
        add("totalDurationMs", agent.duration_ms.map(Value::from));
        if !response.is_empty() {
            claude.insert("toolResponse".into(), response.into());
        }
    }
    let mut meta = Map::new();
    if !claude.is_empty() {
        meta.insert("claudeCode".into(), claude.into());
    }
    if !call.sources.is_empty() {
        meta.insert("codync".into(), json!({"sources": call.sources.to_value()}));
    }
    if !meta.is_empty() {
        u.insert("_meta".into(), meta.into());
    }
    u.into()
}

fn content(item: &ToolContent) -> Value {
    match item {
        ToolContent::Text(text) => json!({"type": "content", "content": {"type": "text", "text": text}}),
        ToolContent::Diff { path, old_text, new_text } => {
            json!({"type": "diff", "path": path, "oldText": old_text, "newText": new_text})
        }
        ToolContent::Terminal { id } => json!({"type": "terminal", "terminalId": id}),
    }
}

fn usage_update(usage: &Usage) -> Value {
    let mut u = json!({"sessionUpdate": "usage_update", "used": usage.used, "size": usage.size});
    if let Some(limit) = &usage.claude_rate_limit {
        u["_meta"] = json!({"_claude/rateLimit": limit});
    }
    u
}

fn compaction(c: &Compaction) -> Value {
    let mut u = json!({"sessionUpdate": "compaction_update", "compactionId": c.id, "status": c.state.as_str()});
    if let Some(summary) = &c.summary {
        u["summary"] = json!({"type": "text", "text": summary});
    }
    if let Some(error) = &c.error {
        u["error"] = error.as_str().into();
    }
    u
}

fn commands_update(commands: &[Command]) -> Value {
    let listed: Vec<Value> = commands
        .iter()
        .map(|c| {
            let mut v = json!({"name": c.name, "description": c.description.clone().unwrap_or_default()});
            if let Some(hint) = &c.hint {
                v["input"] = json!({"hint": hint});
            }
            if let Some(file) = &c.skill_file {
                v["_meta"] = json!({"codync": {"skillFile": file}});
            }
            v
        })
        .collect();
    json!({"sessionUpdate": "available_commands_update", "availableCommands": listed})
}

fn task_update(task: &Task) -> Value {
    let mut update = match &task.change {
        TaskChange::Started { kind, name, description, tool_call } => json!({
            "sessionUpdate": "async_task_spawned", "asyncTaskId": task.id, "taskType": task_type(*kind),
            "name": name, "description": description, "toolCallId": tool_call,
        }),
        TaskChange::Workflow { activity, steps } => json!({"sessionUpdate":"async_task_progress","asyncTaskId":task.id,
            "description":activity,"workflowProgress":steps}),
        TaskChange::Progress { activity } => {
            json!({"sessionUpdate": "async_task_progress", "asyncTaskId": task.id, "description": activity})
        }
        TaskChange::Ended(end) => json!({
            "sessionUpdate": "async_task_state_update", "asyncTaskId": task.id, "state": end.as_str(),
        }),
    };
    if let Some(error) = &task.error {
        update["error"] = error.clone();
    }
    update
}

fn task_type(kind: TaskKind) -> &'static str {
    match kind {
        TaskKind::Shell => "shell",
        TaskKind::Workflow => "workflow",
        TaskKind::Monitor => "monitor",
        TaskKind::Turn => "turn",
        TaskKind::Goal => "goal",
        TaskKind::Other => "other",
    }
}
