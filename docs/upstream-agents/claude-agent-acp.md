# Claude Code (claude-agent-acp)

Upstream: [agentclientprotocol/claude-agent-acp](https://github.com/agentclientprotocol/claude-agent-acp). Rules:
[README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| The standard `systemPrompt` field drops the `_meta.claudeCode.options`; ACP can't change a session's system prompt | `host/src/agent/bot/mod.rs`, `host/src/agent/bot/session.rs`: always `_meta.systemPrompt`; after a compaction, `session/load` again to swap the prompt in | none | The adapter merges both, and ACP can update a system prompt |
| After an internal error with no category, the session stays dead ("The Claude Agent session has ended") | `host/crates/agent/src/acp.rs`, `host/src/agent/bot/lifecycle.rs`: `session/close` so the next turn loads it again (any adapter's uncategorized -32603) | none | The adapter restarts its query stream |
| Defers MCP tools behind tool search: a bot called `message_bot` without its schema ("botId is required") | `host/src/chat/team.rs`: `list_bots` and `message_bot` carry `_meta {"anthropic/alwaysLoad": true}` | none | Keep: two small tools a bot needs in every turn |
| Opens a session without checking the login | `host/src/agent/auth.rs`: for agents with `_meta.authStatus`, only `_auth/status_update` counts | none | A session fails when signed out |
| Gives its own `claude auth status` only 5 s, too few on many Windows computers | `host/src/agent/auth.rs`, `host/crates/agent/src/backends/sign_in.rs`: waits 8 s, then runs the check itself for 15 s | [investigation](../investigations/windows-claude-sign-in-2026-10-20.md) | A longer budget, or it always reports |
| `claude auth status` still says signed in when the token was revoked | `host/crates/agent/src/backends/sign_in.rs`, `host/src/agent/bot/sign_in.rs`: a prompt refused for auth wins until a sign-in finishes | none | The status check notices |
| The process keeps the credentials it started with | `host/src/agent/bot/sign_in.rs`: restart after a turn that failed signing in | none | The adapter reads them again |
| Killed during an OAuth refresh, it loses the new refresh token and with it the login | `host/crates/agent/src/acp.rs`: close stdin first, 10 s `EXIT_GRACE` | none | Keep: a graceful stop costs nothing |
| An API it can't reach (the computer offline, a firewall) arrives as `server_error`, "API Error: Connection refused … (ECONNREFUSED)" (0.114.0), the same category as an overload | `host/src/agent/fallback/network.rs`, `host/src/agent/bot/fallback.rs` (`went_offline`): before moving on, the host checks the network itself; offline, the turn waits for it on the same chain | none | A distinct `errorKind` for a connection failure |
| A usage limit arrives as `rate_limit` / `billing_error` text | `host/src/agent/fallback/reason.rs`: matches the Agent SDK's usage-limit prefixes | none | A distinct `errorKind` |
| Why Fast mode is refused is only in the option's description | `host/crates/agent/src/config.rs`, `host/src/agent/bot/fast_mode.rs`: split on `" — "` | none | A structured reason |
| The compaction summary rides on one of several `completed` `compaction_update`s | `host/crates/agent/src/events.rs` (reads `compactionId`), `host/src/agent/bot/updates.rs`, `host/src/agent/bot/compaction.rs`: dedupe by `compactionId`, attach a late summary | none | One update per compaction |
| Behind a gateway, a stream's start (`message_start` / `response.created`) becomes a `usage_update` with `used: 0` before the model answers ([#496](https://github.com/leepokai/Codync/issues/496)) | `host/src/agent/bot/compaction.rs`: `record_usage` ignores a zero, so it is neither a fall read as a compaction nor the saved baseline | none | The adapter sends usage only once the model reports it |
| Reports background work (`async_task_*`) only to a client that names itself JetBrains AIR (`_meta.jetbrains.air`, `asyncTasks`); no ACP capability for it | `host/src/agent/bot/launch.rs` (`Background::Reported`, a thread's session only), `host/crates/agent/src/acp/claude.rs` (`background_tasks_meta`), `host/crates/agent/src/events/task.rs` | none | ACP or the adapter offers background tasks to any client |
| Background shells it reported (`async_task_*` start) get no end when Claude Code drops them as its session goes on after the turn was cut off (2026-12-05: 7 shells of a thread, gone for hours, still listed): the host keeps them in `runtime.background`, so the thread reads as `background` with nothing running | **Not patched**: entries clear only on an end event or when the agent process stops (`background_lost`, `host/src/agent/bot/background_tasks.rs`); a cap for reported work is tracked in [#774](https://github.com/leepokai/Codync/issues/774) | none | Every reported task gets its end, or the adapter lists what still runs |
| In that mode it sends a tool call's `_meta.claudeCode` keys (`toolName`, `parentToolUseId`) only when they change, and a permission request's `toolCall` without its kind and diff | `host/crates/agent/src/acp/calls.rs`: remembers them per call (the last 256) and fills them back in | none | The adapter sends every update and permission request whole in that mode |
| `claude -p /usage` routed off the subscription (a gateway's `ANTHROPIC_BASE_URL` and key or token, or a `CLAUDE_CODE_USE_*` provider switch, in the environment or its settings' `env`) reports token costs with no plan limits, so the shown limits went stale (2.1.327) | `host/crates/agent/src/usage/claude.rs`: the check passes `--settings` with `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_BASE_URL`, `CLAUDE_CODE_USE_BEDROCK`, `CLAUDE_CODE_USE_VERTEX` and `CLAUDE_CODE_USE_FOUNDRY` blank | [#372](https://github.com/leepokai/Codync/issues/372) | `/usage` reports the subscription's limits whatever the model routing |
| Setting the `plan` mode switched the session's model by itself (haiku to sonnet, adapter 0.114.0, 2026-12-05): its plan mode carries its own model choice | none: a plan thread runs in Plan mode with whatever model that picks; the model panel shows the session's model | No issue opened yet: may be intended (`opusplan`-style) | Plan mode keeps the session's model |

## Subagents

Not a defect: what Codync reads to show which subagent did each step and what it cost (claude-agent-acp 0.113.0,
checked 2026-11-27). Codync doesn't declare the `subagents` client capability, so the adapter runs a subagent as the
parent's tool call titled `Task` (`_meta.claudeCode.toolName` `Agent`, kind `think`), on the parent's session:

- Every tool call the subagent makes (its `SubagentHandback` too) carries `_meta.claudeCode.parentToolUseId`, the
  `Agent` call's `toolCallId`. The subagent's own text never arrives.
- The `Agent` call's updates stream `rawInput` (`subagent_type`, `run_in_background`). When a foreground subagent
  ends, one update's `_meta.claudeCode.toolResponse` holds `agentId`, `agentType`, `resolvedModel`, `totalTokens`,
  `totalDurationMs` and `totalToolUseCount`. A background one's `toolResponse` is `{isAsync: true, status:
  "async_launched", agentId, …}`, with no type and no totals ever; its later calls still name the `Agent` call.
  The adapter holds the turn that launched it open until it finishes (in 0.113.0 nearly every `Agent` call is
  launched this way), so its steps nest in that turn's; it never shows among the `async_task_*` work.
- `host/crates/agent/src/events/claude.rs` reads these into `ToolCall.parent` and `ToolCall.subagent`; the host keeps
  them on the tool entries (`agent/bot/tool_entry.rs`, `merge_subagent`).

Declaring `clientCapabilities.subagents` switches the adapter to ACP child sessions (`subagent_update`, the child's
calls under its own `sessionId`, no `Agent` call on the parent) and still reports no usage per child. Codync leaves it
off: the host holds one session per connection (permissions, replay and session-wide updates assume it), and it would
gain nothing. OpenCode 1.19.5 (one `task` tool call) and codex-acp 2.9.0 (`Start subagent` / `Complete subagent`
calls with none of the child's activity) send no such link, so their steps stay flat.

## Background work

What a thread reads while Claude runs work apart from its turn (0.113.0, checked 2026-11-27 against aimock;
captures in `host/crates/agent/tests/fixtures/claude-background/`). `initialize` with
`_meta.jetbrains.air {version: 1, capabilities: ["asyncTasks"]}` is answered with the same in its result, and the
session then sends `async_task_spawned` (`asyncTaskId`, `taskType` `shell | workflow | monitor | turn`, `name`,
`description`, `toolCallId`), `async_task_progress` (a workflow's `description`, `Count: two`) and
`async_task_state_update` (`state` `running | completed | failed | stopped`; a completed one can come twice, the
second with its output file). When such work ends, Claude begins a turn by itself, reported as a `turn` task under the
same session, whose end is its own `async_task_state_update`. A stopped task starts no turn. How the host uses it:
[background work its agent reports](../features/work.md#background-work-its-agent-reports). The daily upstream check
(`tools/agent-upstream`) runs a chat's turn, which doesn't ask for `asyncTasks`, so a new adapter that changes these
updates or what its AIR form leaves out passes it: only the captures above test them, so check them again by hand
when the adapter's version moves.

## Prompt cache across a reopen

A session reopened in a new process (`session/load`) sends the same prompt prefix, so its first turn reads the
provider's cache while that is warm: measured on Codync Dev's turns (2026-12-03), 12 of 12 first turns after an idle
stop, 31–60 minutes into a one-hour cache, wrote only the new message (0.8k–31k tokens against 256k–862k read). The
host relies on it: a Claude bot's own agent stops after 10 minutes unused (`Adapter::resume_reads_cache`,
[idle stop and the prompt cache](../plans/idle-and-prompt-cache.md)). Claude Code's changelog has broken this before
(2.1.90, 2.1.97, 2.1.248, …): when the first turn after a reopen inside the hour writes the whole context again
(`turn usage` in `host.log`), add a defect row above and turn `resume_reads_cache` off for Claude until it is fixed.

## Read only (plan threads)

Checked 2026-12-05 with adapter 0.114.0 for [plan threads](../plans/plan-threads.md#what-each-agent-gets) (`hold: mode`).
Plan mode stops edits, but runs read-only commands (`ls`, `git status`) and any command an `allow` rule covers without
asking, in Plan and Manual alike. A session `_meta.settings` with `permissions.ask: ["Bash"]` makes every command ask
(an `ask` rule beats an `allow` from the same settings), and `permissions.deny` for `Edit`/`Write` removes those tools.
Leaving Plan (ExitPlanMode) asks as a permission request of kind `switch_mode`, titled "Approve Plan"; refusing it ends
the turn with `stopReason: cancelled`. A project's `.claude` settings are ignored in a folder Claude Code doesn't trust.
