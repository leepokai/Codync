---
description: Read when Codync misses the start or the end of work Claude Code runs in the background, or before you change how its adapter reports that work.
---
# Claude Code's background work

What a thread or a bot's own chat reads while Claude runs work apart from its turn. Claude Code's stream reports it as
`system` lines `task_started` (`task_id`, `task_type`, `description`, `tool_use_id`), `task_progress` and
`task_notification` (`status`); the adapter sends them as `async_task_spawned`, `async_task_progress` and
`async_task_state_update`, the extension claude-agent-acp offered JetBrains AIR (`_meta.jetbrains.air` `asyncTasks` in
its `initialize` answer), so the host's reading (`host/crates/agent/src/events/task.rs`) stayed as it was. How the host
uses it: [background work its agent reports](../../features/work.md#background-work-its-agent-reports). The captures in
`host/crates/agent/tests/fixtures/claude-background/` are from claude-agent-acp 0.113.0 (2026-11-27); the native
reader's own test is `claude_background_tasks_start_report_progress_once_and_end`
(`host/crates/agent/src/native/tests.rs`).

Claude Code 2.1.337 also writes `system/background_tasks_changed` (the whole list, `tasks: [{task_id, task_type,
description}]`) as work goes to the background and ends, and reports a foreground command as a task too
(`is_backgrounded: false`, started and ended within its tool call). A background end that comes after the model's
last request of a turn began (`system/status` `requesting`) is queued: Claude Code answers it with a turn of its own
right after the `result` (a new `system/init`, then the turn); one that comes earlier reaches the model within the
turn (a `user` line with the `<task-notification>`). The captures `native/fixtures/claude-2.1.337-background-heard.jsonl`
and `-unheard.jsonl` show both; `host/tests/native_claude_e2e.rs` drives the adapter on them.

During `/compact` (2.1.354, 2026-12-23) that work goes on and keeps its ids. The model reads what ends meanwhile only
after the summary, in a turn Claude Code begins about 20 ms after the `result`. A prompt sent in between is read after
that turn, whose words come first: the adapter tells of such a turn at its `result`, which comes before the prompt's
echo. Claude Code tells the compacted session of the commands and workflows still running, not of a subagent: the
summary has to ([compacted beside its work](../../features/context-and-memory/compact-beside-work.md)). An `interrupt`
ends its background workflows and subagents besides what it stops; shell commands go on (2.1.354). With the Agent SDK's
`perTaskStopAffordance: true` in `initialize` (SDK 0.3.246) it ends the turn alone and they go on, tried 2026-12-24.
Codync doesn't send it: the option is for a client with a Stop for each piece of work, and it holds for every Stop of the
session. Ending the pieces with `stop_task` after an ordinary Stop isn't the same: Claude Code then begins a turn of its
own about them.
