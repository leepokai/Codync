# Claude Code

Codync drives Claude Code through its own adapter (`codync-host agent-native claude`,
[native adapters](../architecture/native-adapters.md)): `claude -p` on stream-json, one process per session. Rows here
are Claude Code's own behavior; the adapter is ours, so a defect of the adapter is fixed in it, not listed. Rules:
[README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| A session's system prompt can't change: Claude Code records it on the session's first request and sends that one again on every later request, after `--resume` too; a new `--append-system-prompt` takes effect only after a compaction or in a new conversation ([prompt caching: resuming a session](https://code.claude.com/docs/en/prompt-caching), checked 2026-12-19) | `host/src/agent/bot/mod.rs`, `host/src/agent/bot/session.rs`: always `_meta.systemPrompt`; the instructions stay as they are for the whole session, compactions included, and later changes go in messages. By those docs a re-render passed on a reopen (`context::invalidate`) is ignored (unverified by a run: before 2.1.265 any system-prompt flag turned the recording off); the [rebase](../plans/cold-rebase.md#the-rebase) compacts first, after which Claude Code records the new prompt (its `rebase` scenario checks it) | none | Claude Code takes a new system prompt on a resumed session |
| Its idle compaction (`idleCompaction`, on by default) and its summary on resume run only in an attended session (interactive, or started by one of its own front ends), never under `-p` stream-json (`sdk-cli`), where its timer stops as unattended; read from the 2.1.337 binary, 2026-12-19 | `host/src/agent/bot/compaction.rs`, `host/src/agent/idle_compaction.rs`, `host/src/agent/bot/launch.rs`: Codync's idle compaction runs Claude Code's own `/compact` instead (the user's own `idleCompaction` is the bot's switch), and keeps Claude Code's self-triggered one off in the session settings in case a release runs it headless | none: by design for unattended runs | Keep: a self-triggered compaction can't take a new prompt, so it stays off even once it runs headless |
| A process that exits mid-session ends it ("The Claude Code session has ended") | `host/crates/agent/src/acp.rs`, `host/src/agent/bot/lifecycle.rs`: `session/close` so the next turn loads it again (any adapter's uncategorized -32603) | none | Keep: a crash can always happen |
| In a git repository, keeps `git fsmonitor--daemon run` (under a `sh` that ends it with Claude) in a session of its own for the process's whole life, shaped like a dev server from its shell tool; seen with 2.1.346 on macOS, 2026-12-13 | `host/src/agent/bot/background_work.rs` (`watches_git`): a detached session holding only git and shells isn't background work, so idle sessions close and an idle Claude bot stops again (`agent_idle_held` counts the holds that remain) | none: a file watcher is Claude's own choice | Claude Code stops running the watcher in a session of its own |
| Opens a session without checking the login | `host/src/agent/auth.rs`: the adapter reports `claude auth status --json` on `_auth/status_update` (`native/claude/agent.rs`), and only that counts | none | A session fails when signed out |
| `claude auth status` can take more than 8 s on Windows | `host/src/agent/auth.rs`, `host/crates/agent/src/backends/sign_in.rs`: waits 8 s for the adapter's report (which gives the CLI 20 s), then runs the check itself for 15 s | [investigation](../investigations/windows-claude-sign-in-2026-10-20.md) | The CLI answers fast everywhere |
| Defers MCP tools behind tool search: a bot called `message_bot` (now `send_message`) without its schema ("botId is required"), and `edit_memory` ("This tool's input schema was not in your prompt") | `host/src/chat/team.rs`: `list_bots`, `host/src/chat/outbox.rs`: `send_message`, and `host/src/chat/memory/tools.rs`: the four memory tools, carry `_meta {"anthropic/alwaysLoad": true}` | `memory_tool` (a call that never reaches the host isn't counted: watch `ok` calls of `edit_memory` per day) | Keep: small tools a bot needs in every turn |
| Run as root outside a sandbox (`IS_SANDBOX` not `1`), a `bypassPermissions` default in the user's settings makes it exit before `initialize` ("--dangerously-skip-permissions cannot be used with root/sudo privileges"), so no session starts ([#809](https://github.com/leepokai/Codync/issues/809)) | `host/crates/agent/src/native/claude/launch.rs`: there it gets `--settings` with `permissions.disableBypassPermissionsMode: "disable"` so a `bypassPermissions` default becomes `default`; `session.rs` (`bypass_allowed`) offers Bypass to root only when `IS_SANDBOX=1` in the child's effective env (the bot's env entry, else the host's), the same for the launch args and the mode list, as Claude Code does | none | Claude Code falls back to another mode instead of exiting |
| In `bypassPermissions` it still asks about a shell command its parser can't read the way the shell will, e.g. any zsh parameter-expansion flag (`files=(${(f)"$(grep -rl …)"}); echo ${#files}` asks; the same with `files=$(…)` doesn't): `can_use_tool` with `decision_reason_type: "safetyCheck"`, `classifier_approvable: false`, `suppress_always_allow_rule: true` and "Claude Code can't be sure it read this command the way the shell will, so it can't rule out a dangerous removal" (its `removalCheckedWhenRun` check, bypass-immune by design; 2.1.337, 2026-12-10). The card offers only Allow / Reject and doesn't say why | none: the adapter (`native/claude/session.rs`, `permission`) passes it on as a card and drops `decision_reason`. Auto-allowing it is not safe: it is Claude Code's last guard against an `rm` it couldn't read | none (deliberate) | Claude Code parses zsh expansion flags |
| Started on a model's full id (a settings file's `"model": "claude-fable-5-2"`; 2.1.354), or resumed on one (2.1.333 and 2.1.352, [#1302](https://github.com/leepokai/Codync/pull/1302)), its `initialize` lists that id where the alias was, so `fable` isn't in the list, yet `set_model` still takes the alias and answers with the id it runs ([#1407](https://github.com/leepokai/Codync/issues/1407)) | `host/crates/agent/src/native/claude/session.rs` (`set_model`): a model the list doesn't name is still sent, Claude Code takes or refuses it, and the session stands on the listed entry it answers with | none | The list keeps the alias |
| `claude auth status` still says signed in when the token was revoked | `host/crates/agent/src/backends/sign_in.rs`, `host/src/agent/bot/sign_in.rs`: a prompt refused for auth wins until a sign-in finishes | none | The status check notices |
| A process keeps the credentials it started with | `host/src/agent/bot/sign_in.rs`: restart after a turn that failed signing in | none | Claude Code reads them again |
| Killed during an OAuth refresh, it loses the new refresh token and with it the login | `host/crates/agent/src/process.rs` (`stop_nested`): the adapter closes its stdin first and gives it 5 s (`NESTED_GRACE`) to exit ([stopping](../architecture/native-adapters.md#stopping)) | none | Keep: a graceful stop costs nothing |
| An API it can't reach (the computer offline, a firewall) arrives as `server_error`, "API Error: Connection refused … (ECONNREFUSED)" (seen through claude-agent-acp 0.114.0), the same category as an overload | `host/src/agent/fallback/network.rs`, `host/src/agent/bot/fallback.rs` (`went_offline`): before moving on, the host checks the network itself; offline, the turn waits for it on the same chain | none | A distinct `errorKind` for a connection failure |
| A usage limit arrives as `rate_limit` / `billing_error` text | `host/src/agent/fallback/reason.rs`: matches the Agent SDK's usage-limit prefixes | none | A distinct `errorKind` |
| Behind a gateway, a stream's start (`message_start` / `response.created`) becomes a `usage_update` with `used: 0` before the model answers ([#496](https://github.com/leepokai/Codync/issues/496)) | `host/src/agent/bot/compaction.rs`: `record_usage` ignores a zero, so it is neither a fall read as a compaction nor the saved baseline | none | The adapter sends usage only once the model reports it |
| Background shells it reported (`task_started`) get no end when Claude Code drops them as its session goes on after the turn was cut off (2026-12-05: 7 shells of a thread, gone for hours, still listed), so the thread read as `background` with nothing running | `host/crates/agent/src/native/claude.rs`: the adapter ends as `lost` a task Claude Code no longer lists in `system/background_tasks_changed`, and every task when its process exits (`Reader::listed`, `lose_running`; [#774](https://github.com/leepokai/Codync/issues/774)) | [#774](https://github.com/leepokai/Codync/issues/774) | Every reported task gets its end |
| An `interrupt` while the `UserPromptSubmit` hooks run drops the message without its `--replay-user-messages` echo; messages queued behind the running one (`still_queued`) run after the interrupt; an `interrupt` written before the message it was meant for stops nothing (2.1.339); an `interrupt` that reaches the message still queued answers `cancelled: [<its uuid>]` and begins no turn, so no `result` comes. A stopped turn waited 15 s (`CANCEL_GRACE`) for the echo, then the host killed the agent | `host/crates/agent/src/native/claude/session.rs`: a cancelled turn ends at its `result` whatever is unread; the `interrupt` sets `cancel_queued` (`interrupt_cancel_queued_v1`), so queued messages are cancelled, not run (a Claude Code without it runs them as a turn of its own); a prompt holds the turn lock while its message is written, so a cancel's `interrupt` follows it; when the `interrupt`'s answer lists the prompt's message under `cancelled`, the prompt answers `cancelled` at once. `stop_forced` counts the kills that remain | none | Every message gets its echo or a `result` of its own, and an interrupt clears the queue |
| The compaction summary is streamed as a plain synthetic user line (`isSynthetic: true`); `isCompactSummary` goes only to the transcript, where the line is `isVisibleInTranscriptOnly` (2.1.345, 2026-12-11). Codync's notices had no summary from 2026-12-07 on and handoffs carried none, and the summary read as the user's words | `host/crates/agent/src/native/claude.rs`: the line whose `uuid` is the `compact_boundary`'s `compact_metadata.preserved_segment.anchor_uuid` is the summary (`Reader::is_summary`), else (a compaction that kept no messages names no anchor) the synthetic user line right after the boundary; `isCompactSummary` still counts | none | Keep: the boundary leads to the summary whatever its flags |
| A `/compact` that failed, or was interrupted, is answered like one that went through (`result` `success`, `is_error: false`); only its `system/status` line says `compact_result: "failed"`, with `compact_error` (2.1.354, 2026-12-23) | `host/crates/agent/src/native/claude.rs`: that line ends the compaction as failed (`compaction_update` `failed`), so the host counts none and stops no agent for it (`context_compaction_failed` `failed`) | none | Its `result` says it failed |
| `claude -p /usage` routed off the subscription (a gateway's `ANTHROPIC_BASE_URL` and key or token, or a `CLAUDE_CODE_USE_*` provider switch, in the environment or its settings' `env`) reports token costs with no plan limits, so the shown limits went stale (2.1.327) | `host/crates/agent/src/usage/claude.rs`: the check passes `--settings` with `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_BASE_URL`, `CLAUDE_CODE_USE_BEDROCK`, `CLAUDE_CODE_USE_VERTEX` and `CLAUDE_CODE_USE_FOUNDRY` blank | [#372](https://github.com/leepokai/Codync/issues/372) | `/usage` reports the subscription's limits whatever the model routing |

## What the upstream check runs

The daily [upstream check](../guides/test-stack/upstream-agents.md) runs Claude Code with aimock as its model, through
every scenario in `tools/agent-upstream/scenarios.mjs`, so a release that changes one of the rows above fails it:

- The interrupt row: `stop-hook` (a `UserPromptSubmit` hook in the check's home holds the message), `stop-early`
  (Stop right after sending) and `stop-queued` (a steered message behind the running one), next to `stop-tool` and
  `stop-stream`. Against the host from before the fix (`cbc05a25d`), `stop-hook` and `stop-early` took 15.1 s and the
  steered message ran after the Stop; after it, `stop-early` still took 15 s in 2 of 8 runs, when the `interrupt` found the
  message still queued.
- The system-prompt and compaction-summary rows: `compaction` (`/compact` after one turn and after six, its notice
  with a summary, then the next turn in the same session).
- The usage-limit row: `limit` (a 429 with the Agent SDK's wording; the check sets `CLAUDE_CODE_MAX_RETRIES=0`).
- The MCP tool-search row: `mcp` (`read_memory` must be in the first request's tools).
- The background row (#774): `background`, in a thread, whose session reports such work.
- [Background work during a compaction](#background-work): `compact-beside`.
- Not rows, but what the adapter relies on: `model` (`set_model`), `mode` (`set_permission_mode`), `commands`
  (`initialize`'s `commands`, a user skill among them), `resume` (`--resume` after the host restarts), `deny`.

Not run there: the sign-in and credential rows (they need a real login), the network row (an offline computer), the
OAuth refresh row, `/usage` (no plan behind an API key), the prompt cache across a reopen (aimock has no cache),
subagents and elicitation (not yet: each needs a second scripted conversation or an MCP server of the check's own) and shim adoption (the check runs with
`CODYNC_AGENT_SHIMS=off`). A picture the user sends reaches Claude Code as a file path, not an image block, so there
is no image scenario. Claude Code refuses a command that starts with a long `sleep`, so `stop-tool` waits in `perl`.

## Subagents

Not a defect: what Codync reads to show which subagent did each step and what it cost. Claude Code runs a subagent as
the parent's `Agent` tool call; the adapter sends it as a tool call with `_meta.claudeCode.toolName` `Agent`, kind
`think`, on the parent's session (first checked through claude-agent-acp 0.113.0 on 2026-11-27; the native adapter
sends the same fields, read from `parent_tool_use_id` and `tool_use_result`):

- Every tool call the subagent makes (its `SubagentHandback` too) carries `_meta.claudeCode.parentToolUseId`, the
  `Agent` call's `toolCallId`. The subagent's own text never arrives.
- The `Agent` call's updates stream `rawInput` (`subagent_type`, `run_in_background`). When a foreground subagent
  ends, one update's `_meta.claudeCode.toolResponse` holds `agentId`, `agentType`, `resolvedModel`, `totalTokens`,
  `totalDurationMs` and `totalToolUseCount`. A background one's `toolResponse` is `{isAsync: true, status:
  "async_launched", agentId, …}`, with no type and no totals ever; its later calls still name the `Agent` call.
  The native adapter ends the turn that launched it and lists it among the `async_task_*` work (`other`). In a thread
  its first step after that opens a turn of the agent's own, which ends with the one Claude Code begins about its end;
  in a bot's own chat its steps open none.
- `host/crates/agent/src/events/claude.rs` reads these into `ToolCall.parent` and `ToolCall.subagent`; the host keeps
  them on the tool entries (`agent/bot/tool_entry.rs`, `merge_subagent`).

Declaring `clientCapabilities.subagents` switches the adapter to ACP child sessions (`subagent_update`, the child's
calls under its own `sessionId`, no `Agent` call on the parent) and still reports no usage per child. Codync leaves it
off: the host holds one session per connection (permissions, replay and session-wide updates assume it), and it would
gain nothing. OpenCode 1.19.5 (one `task` tool call) and codex-acp 2.9.0 (`Start subagent` / `Complete subagent`
calls with none of the child's activity) send no such link, so their steps stay flat.

## Background work

What a thread reads while Claude runs work apart from its turn. Claude Code's stream reports it as `system` lines
`task_started` (`task_id`, `task_type`, `description`, `tool_use_id`), `task_progress` and `task_notification`
(`status`); the adapter sends them as `async_task_spawned`, `async_task_progress` and `async_task_state_update`, the
extension claude-agent-acp offered JetBrains AIR (`_meta.jetbrains.air` `asyncTasks` in its `initialize` answer), so the
host's reading (`host/crates/agent/src/events/task.rs`) stayed as it was. How the host uses it:
[background work its agent reports](../features/work.md#background-work-its-agent-reports). The captures in
`host/crates/agent/tests/fixtures/claude-background/` are from claude-agent-acp 0.113.0 (2026-11-27); the native reader's
own test is `claude_background_tasks_start_report_progress_once_and_end` (`host/crates/agent/src/native/tests.rs`).

Claude Code 2.1.337 also writes `system/background_tasks_changed` (the whole list, `tasks: [{task_id, task_type,
description}]`) as work goes to the background and ends, and reports a foreground command as a task too
(`is_backgrounded: false`, started and ended within its tool call). A background end that comes after the model's
last request of a turn began (`system/status` `requesting`) is queued: Claude Code answers it with a turn of its own
right after the `result` (a new `system/init`, then the turn); one that comes earlier reaches the model within the
turn (a `user` line with the `<task-notification>`). The captures `native/fixtures/claude-2.1.337-background-heard.jsonl`
and `-unheard.jsonl` show both; `host/tests/native_claude_e2e.rs` drives the adapter on them.

During `/compact` (2.1.354, 2026-12-23; `claude-2.1.354-compact-job-ends.jsonl`) that work goes on and keeps its ids.
What ends meanwhile is reported at once, but the model reads it only after the summary, in a turn Claude Code begins
about 20 ms after the `result`. It tells the compacted session of the commands and workflows still running, not of a
subagent, so Codync's keep-list asks the summary for each job
([compacted beside its work](../features/context-and-memory/compact-beside-work.md)).

## Prompt cache across a reopen

A session reopened in a new process (measured with `session/load`; Codync now reopens with `session/resume` first, unmeasured) sends the same prompt prefix, so its first turn reads the
provider's cache while that is warm: measured on Codync Dev's turns (2026-12-03), 12 of 12 first turns after an idle
stop, 31–60 minutes into a one-hour cache, wrote only the new message (0.8k–31k tokens against 256k–862k read). The
host relies on it: a Claude bot's own agent stops after 10 minutes unused (`Adapter::resume_reads_cache`,
[idle stop and the prompt cache](../plans/idle-and-prompt-cache.md)). Claude Code's changelog has broken this before
(2.1.90, 2.1.97, 2.1.248, …): when the first turn after a reopen inside the hour writes the whole context again
(`turn usage` in `host.log`), add a defect row above and turn `resume_reads_cache` off for Claude until it is fixed.

## Fork

Checked 2026-12-11 on Claude Code 2.1.340, [documented](https://code.claude.com/docs/en/agent-sdk/sessions) as "a new
session that starts with a copy of the original's history. The original stays unchanged." `--resume <source>
--fork-session --session-id <new>` takes the chosen id. Forked while the source ran a shell command in the foreground:
the fork knew everything said up to then, saw that call as interrupted (and said so when asked what was unfinished),
and the command and the source's turn finished as usual. The fork's first turn read 42,054 of 42,381 input tokens from
the cache through Codync's adapter. A source Claude Code doesn't have fails with `No conversation found`.
