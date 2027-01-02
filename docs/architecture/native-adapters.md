---
description: Read before you change how Codync drives Claude Code or Codex, or when one of the two starts, stops or answers wrongly.
---

# Native adapters: Claude Code and Codex

Codync drives every agent over ACP, but Claude Code and Codex no longer go through the registry adapters
(`claude-agent-acp`, `codex-acp`). The app's own binary is their adapter: the host starts
`codync-host agent-native claude <claude>` or `codync-host agent-native codex <codex>`, which speaks ACP to the host
on stdio and each CLI's own protocol behind it. The bot actor (`host/src/agent/bot/`) is unchanged: it sees one more
ACP agent, whose quirks Codync owns.

Why: the registry adapters are large (claude-agent-acp ~43k lines) and patched around in the host
([upstream agent bugs](../upstream-agents/README.md)); a defect there waited for upstream. Reading the CLIs directly,
as [OAR](https://github.com/botiverse/oar) does (Apache-2.0; its record stream and runtime notes are the design's
source, no code is copied), puts every field the CLIs send within reach, and a defect of the adapter is ours to fix.

## Contents

- [Layers](#layers)
- [What each ACP method does](#what-each-acp-method-does)
- [Launch files](#launch-files)
- [Commands Codex leaves running](#commands-codex-leaves-running)
- [Stopping](#stopping)
- [Analytics](#analytics)
- [Testing](#testing)

## Layers

All in the `codync-agent` crate, `host/crates/agent/src/native/`:

| Layer | Files | What it does |
|---|---|---|
| Readers | `native/claude.rs`, `native/codex.rs` | One line the CLI wrote → a `Record` (its kind, session, the line itself, and the crate's `Event`s). A line it can't read is a record with no events, never an error. Tested on real captures (`native/fixtures/`, Claude Code 2.1.337, Codex 0.174.0) |
| Events → ACP | `native/to_acp.rs` | An `Event` as the `session/update` the host already reads (`tool_call` with `_meta.claudeCode`, `usage_update`, `compaction_update`, `async_task_*`, …) |
| ACP server | `native/serve.rs` | JSON-RPC on stdio for the agent side: each request on a task of its own (a prompt runs while `session/cancel` arrives), requests to the client (permissions, forms) |
| Claude Code | `native/claude/` | `agent.rs` (ACP methods by session), `session.rs` (one session = one `claude -p --input-format stream-json --output-format stream-json --permission-prompt-tool stdio` process), `launch.rs` (its command line from the session's params and Codync's `_meta`; `claudeCode.options.env`, a one-off job's settings env with a gateway's token, goes to its environment instead, #772), `launch_files.rs` (the texts it reads [from files](#launch-files)), `config.rs` (modes, model, effort, Fast mode), `process.rs` (the child and its control requests), `prompt.rs` (ACP content → user message; the transcript a load replays) |
| Codex | `native/codex/` | `agent.rs`, `session.rs` (one session = one `codex app-server` process, protocol v2: `thread/start`/`resume`/`fork`, `turn/start`/`steer`/`interrupt`, `thread/compact/start`, `thread/archive`), `config.rs` (the approval presets, models, reasoning effort), `input.rs` (ACP content → `UserInput`, MCP servers → config), `approval.rs` (Codex's approval of an MCP call, on the call it is about), `commands.rs` ([the commands it leaves running](#commands-codex-leaves-running)), `citations.rs` (the models' web citation markers → links), `skills.rs` (`skills/list` → `/` commands, and the skill a prompt opens with), `summary.rs` ([the prompt it summarizes with](../features/context-and-memory/what-a-summary-keeps.md#codexs-prompt)) |

The host's side: `codync-host agent-native` (`host/src/main.rs`) runs `codync_agent::native::run`; the harness catalog
(`backends/catalog.rs`) starts both as `{codync} agent-native <harness> {bin}` and never falls back to a registry build
(`backends::launch_candidates`). Their registry ids (`claude-acp`, `codex-acp`) stay as names a bot may carry.

## What each ACP method does

| ACP | Claude Code | Codex |
|---|---|---|
| `initialize` | `agentInfo.name` `codync-claude`, `_meta.claudeCode` (so the host's `Adapter::Claude`), `_meta.steering`, fork, `_meta.jetbrains.air` `asyncTasks` only when the client's `initialize` asked for it; `_auth/status_update` from `claude auth status --json` | `codync-codex` (`Adapter::Codex`), `_meta.steering`, fork and delete, on Windows `asyncTasks` as Claude Code's does; `_auth/status_update` from `codex login status` |
| `session/new` | a process with `--session-id <uuid>` | `thread/start` (`CODEX_CONFIG`, the summary prompt and the MCP servers as `config`, the servers inside its `mcp_servers` table when it has one; no approval preset: the thread opens in the one Codex's own config gives it, read back from the answer's `approvalPolicy`, `approvalsReviewer` and `sandbox`, `custom` when none matches) |
| `session/load` | the process again with `--resume`, then the transcript (`~/.claude/projects/…/<id>.jsonl`) replayed as updates | `thread/resume` with its turns, replayed as updates |
| `session/resume`, `session/close` | the process again with `--resume`, no replay; close ends the process | the same over `thread/resume`; close ends the process |
| `session/fork`, `session/delete` | a process with `--resume <source> --fork-session --session-id <uuid>`; — | `thread/fork`; `thread/archive` |
| `session/prompt` | one user message on stdin under a uuid (`--replay-user-messages` echoes it once read), answered at the first `result` after every message sent for it was read, or, once cancelled, at the first `result` (`stopReason` from `stop_reason` / `subtype`; `usage` from the result's tokens; a failure's category as `data.errorKind`, `authentication_failed` as `-32000`) | `turn/start` (or `thread/compact/start` for `/compact`; a prompt that opens with `/<skill>` also carries that skill as a `skill` input item, as Codex's own picker sends it), answered at `turn/completed` (`usage`: what the thread's token totals grew by; `codexErrorInfo` in snake case as `errorKind`, `unauthorized` as `-32000`) |
| `_session/steering` | another user message while the turn runs | `turn/steer` |
| `session/cancel` | control request `interrupt` with `cancel_queued` (steering queued behind the running message is cancelled with it), written after the prompt's message; when its answer lists the prompt's message under `cancelled` (Claude Code still had it queued, so no turn and no `result` will come), the prompt answers `cancelled` at once; one that arrives up to a second before its prompt (each request runs on its own task) answers that prompt `cancelled` | `turn/interrupt`, sent once Codex says the turn started (`turn/started`: before it Codex answers "no active turn", though `turn/start` already gave the id); the same crossing rule. Once the stopped turn ends, the commands it started and left running are ended, not those of earlier turns ([codex.md](../upstream-agents/codex.md)) |
| `session/set_mode`, `set_model`, `set_config_option` | control requests `set_permission_mode`, `set_model`, `apply_flag_settings` (`effortLevel`, `fastMode`), which the running turn takes too | kept and sent with the next `turn/start` (`approvalPolicy`, `approvalsReviewer`, `sandboxPolicy`, `model`, `effort`), with `serviceTierForTurn` on each turn with a speed override, so a mode picked mid-turn [waits for the next one](../features/mode-switch.md), but for Default and Auto review: `turn/settings/update` changes the running turn's `approvalsReviewer` (`codex/session/mid_turn.rs`), and a mode the running turn doesn't have yet is refused with `errorKind` `mode_next_turn` ([Codex](../features/mode-switch.md#codex)) |
| `session/request_permission` (to the host) | from `can_use_tool`; leaving plan mode is kind `switch_mode`, "Approve Plan" | from `item/commandExecution/requestApproval`, `item/fileChange/requestApproval`, `item/permissions/requestApproval` |
| `elicitation/create` (to the host) | from an MCP server's `elicitation` | from `mcpServer/elicitation/request` (form mode; any other is declined; Codex's own approval of an MCP tool call, an empty form marked `codex_approval_kind: mcp_tool_call`, is a `session/request_permission` instead, on the running call it is about (`approval.rs`, [which the request doesn't name](../upstream-agents/codex.md)), answered `accept`, `accept` with `persist: session` where offered, `decline` or `cancel`), and each question of `item/tool/requestUserInput` as a one-field choice among its options, asked in turn (a secret one, or one left unanswered, ends the asking: Codex gets the answers it has and goes on without the rest) |

After the answer to `session/new`, `load`, `resume` or `fork` has gone out, the session's `/` commands follow
(`Agent::answered`), so the client files them under a session it knows. A `load` or `resume` of a session the CLI
doesn't have answers `-32002` (Claude Code's `startup_failure_reason: resume_target_not_found`). Claude Code's own
turns (with no prompt waiting, or a `/compact` it hasn't begun, to answer what background work reported) go out as a `turn` task, announced before
the prompt's answer when that work ended after the turn's last model request began (the turn of its own follows
for sure; [work](../features/work.md#background-work-its-agent-reports)). One that crossed a new prompt goes out at its
own `result`, before that prompt's answer. A client that asks for them apart
(`clientCapabilities._meta.codync.ownTurns`, a bot's own chat) gets each as it begins, once the prompt's answer has gone
out (`answered`, which `serve.rs` hands to every request and closes then), with
the background work as it starts and ends, subagents too; `session/cancel` interrupts one as it does a prompt's. A turn Codex starts with no prompt waiting
goes out as a `goal` task while the thread has an active goal, else as a `turn` one, to a client that asks for either;
`session/cancel` interrupts it too, and nothing else when it names it (`_meta.codync.ownTurn`)
(`codex/session/own_turn.rs`; [own turns](../features/chat-messages/own-turns.md)). A background task Claude Code stops
listing, or every one when it exits, ends `lost`; its compaction
summary as the compaction's `summary`: the user line the `compact_boundary` names as its kept messages' anchor
(`compact_metadata.preserved_segment.anchor_uuid`; Claude Code 2.1.345 streams it as a plain synthetic user line), else
(a compaction that kept no messages names no anchor) the synthetic user line right after the boundary,
or one marked `isCompactSummary` (older versions, and every transcript a replay reads). The assistant message Claude Code writes
for an API error or a usage limit just before `result` (one with an `error` category) isn't streamed as the agent's
text: its category, and its text when `result` has none, become the turn's error; only a turn that still succeeds
sends that text as the agent's. Codex's command output streams as
`tool_call_update` content, at most every 250 ms. Tested with Claude Code 2.1.337 and Codex 0.174.0; older CLIs
may lack `--replay-user-messages` or protocol v2 requests.

Config option ids are the ones the registry adapters used (`mode`, `model`, `effort`, `fast`; Codex `mode`, `model`,
`reasoning_effort`, `codex_service_tier`; Codex's modes `read-only`, `workspace` "Default", `agent` "Auto review", `agent-full-access`, and `custom`
on a thread Codex's config opened in a mode none of them is), so saved bots keep their choices. Switching to a preset
keeps the sandbox the thread opened with (its writable folders, network) where it is of the same kind; switching back
to `custom` sends the approval policy, reviewer and sandbox the thread opened with again, so Ask me and the turn after
a ceiling's return to it. Clients aren't offered `custom` (`Modes::catalog`): not every session has it, and Ask me
already means it. A question's options are titled "label: description" on its card and answered with the label. Why Fast mode is off travels after " — " in the option's description, where `config.rs` reads it.

## Launch files

Claude Code gets its short flags as arguments and its texts in files: `--append-system-prompt-file` (a bot's
instructions), `--system-prompt-file` (a one-off job's prompt), `--settings` and `--mcp-config`. As arguments they
failed on Windows: npm installs a `claude.cmd` there, and Rust refuses to hand a batch file an argument with a line
break ("batch file arguments are invalid"), so no Claude bot started; past that, `cmd` takes 8,191 characters and
`CreateProcess` 32,767. Every system uses the files, so one path is tested. `prompt-as-argument`
(`tools/repo-lint.mjs`) refuses the inline prompt flags.

- **Versions**: `--settings` and `--mcp-config` take a path since 1.0.61 and `--system-prompt-file` came with 1.0.55.
  `--append-system-prompt-file` is in 2.0.60, older than `--exclude-dynamic-system-prompt-sections` (2.1.98), which
  every bot's session already passes, so the files raise no minimum.
- **Where**: a folder per start in `launch/` of Codync's data folder, readable by the user alone (`0700`, files
  `0600`; on Windows by the user's own folders' permissions). The [sandbox](../features/codync-sandbox.md) hides the
  data folder, so the host gives a sandboxed Claude Code a folder of its own there (`CODYNC_LAUNCH_DIR`,
  `sandbox::prepare`), the only one it can see: the shared temporary folders would show each bot's files to the others.
  The adapter doesn't pass that variable on, so a Codync that Claude Code starts keeps its files in its own data folder.
  On macOS and Linux the folder is named after the session, so its next start has the same one (a random name only while
  an earlier start still runs): a settings path that changed could reach the model and cost the cached prefix.
- **How long**: until that Claude Code exited, or failed to start. The adapter holds a lock on a file in the folder
  meanwhile. What a crash left, folders over a minute old that nobody holds, goes as the host starts or at the next start
  of a Claude Code, which looks only where its own files go. A sandboxed bot's own folder goes with the bot.

Codex takes its instructions and MCP servers over its protocol, not as arguments; the usage check's `claude -p /usage`
passes one short line.

## Commands Codex leaves running

Codex's shell may answer while its command still runs and keep it for later turns (unified exec, on by default on
Windows in 0.150.0, not yet in 0.145.0). A client isn't told that one runs on: its `item/completed` just comes later.

- **macOS and Linux:** the host finds it by the session it runs in (`agent/bot/background_work.rs`).
- **Windows** has no sessions, and what Codex starts sits under the adapter, Codync's own program, as Codync's MCP
  servers do. Before 2.65.0 it was taken for one of those, and ended with the idle agent.

So on Windows the adapter reports it, as Claude Code's does (`async_task_*`), to a client whose `initialize` asked for
background tasks or own turns:

1. It opts in to Codex's experimental methods (`capabilities.experimentalApi`), without which Codex refuses the next.
   It does so on every system, as changing a running turn's reviewer needs it too.
2. As a turn ends it asks for `thread/backgroundTerminals/list` in each thread with an unfinished command, a subagent's
   too, and reports each command it hasn't yet as a `shell` task (`Session::report_left_running`, `commands.rs`). A
   thread Codex doesn't answer about within 5 s hides none of the others' and is asked about again at the next turn's end.
3. That command's `item/completed`, in a turn or between two, is the task's end. One that went from the list without it
   counts as completed; when Codex exits, all of them are lost.
4. Once a stopped turn ends, what it started ends too (`thread/backgroundTerminals/terminate`).

A Codex before 0.140.0 has no such list, and nothing is reported. Unlike Claude Code, Codex begins no turn of its own
when a command ends: the host asks a thread that waited on it for its report ([work](../features/work.md#background-work-its-agent-reports)).

## Stopping

The host stops an adapter by closing its stdin, and kills what is left of it 10 s later (`acp::EXIT_GRACE`). On Unix
the CLI behind it runs in a session of its own, which that kill doesn't reach, so the adapter has to be done first.
Both adapters stop their CLI with `Process::stop_nested` (`host/crates/agent/src/process.rs`): its stdin closes, it and
what it started in its session get 5 s (`NESTED_GRACE`) to end by themselves, then what is left is ended, and killed
outright if that isn't over 7 s after the start (`NESTED_DEADLINE`). Codex goes through `Acp::kill_nested`, its
sign-in check (`backends/codex_login.rs`) too. Code that runs inside an adapter never stops a CLI with `Acp::kill`,
which takes the host's 10 s.

Claude Code's top-level `TaskList` replaces the plan. Successful `TaskCreate`, `TaskGet` and `TaskUpdate`
results update individual items in the same reader. Failed calls and nested agents leave the plan alone.
On resume the reader rebuilds confirmed items from the transcript. An update to an unknown item pauses
plan changes until the next complete `TaskList`. The reader still accepts `TodoWrite` on models that use it.

## Analytics

`claude_checklist_unreadable` counts completed task results the reader could not apply, without task data.

`turn_finished` carries `adapter` (`codync-claude`, `codync-codex`), so these adapters' failures read apart
([analytics events](../reference/analytics-events.md)). A Claude Code the system refused to start for its command line
answers `errorKind: launch_arguments`, and one whose [files](#launch-files) couldn't be written `launch_files`: they are
the turn's `agent_reason`.

## Testing

- Unit tests: `cargo test -p codync-agent --lib native` (readers on real captures, launch arguments, config, the
  permission and decision mapping).
- Claude Code behind a launcher as npm makes one (`claude.cmd` on Windows), with instructions of many lines past every
  Windows limit: `host/tests/native_claude_launch_e2e.rs`, on every system. Its files' permissions and removal behind a
  bot, in the Codync sandbox too: `apps/desktop/e2e/claude-launch-files.spec.ts` (not on Windows) and
  `host/tests/bot_sandbox_e2e.rs`.
- The Codex adapter on a scripted `app-server` (`host/tests/fixtures/fake_codex.py`): `host/tests/native_codex_e2e.rs`
  (its skills, and an MCP approval on the call it is about), and behind a bot in the desktop app
  `apps/desktop/e2e/codex-skills.spec.ts` and `codex-mcp-approval.spec.ts`. None of these runs on Windows, which doesn't
  read the script's `#!` line, and the two specs skip themselves where a real Codex is installed: the host would file
  the scripted session in that Codex.
- What Codex leaves running, on an `app-server` with a shell (`host/crates/agent/tests/fixtures/codex_shell.py`, on
  Windows too: `shell::python_bin`): the adapter alone in `native/codex/agent.rs`, behind a bot in
  `host/tests/dev_server_e2e/detected.rs`.
- A mode picked while Codex's turn runs: the pairs Codex takes in `native/codex/session/mid_turn.rs`, the adapter alone in
  `native/codex/agent.rs`, behind a bot in `host/tests/mode_switch_e2e.rs` (both scripts, on Windows too), and in the
  desktop app `apps/desktop/e2e/codex-mode-mid-turn.spec.ts` (not on Windows).
- Real CLIs without a login: point Claude Code at a scripted Anthropic Messages server (`ANTHROPIC_BASE_URL`,
  `ANTHROPIC_API_KEY`) and Codex at a provider of its own in `config.toml` (`wire_api = "responses"`), then drive
  `codync-host agent-native <harness> <cli>` as an ACP client, or a whole `codync-host serve` with a bot on that
  harness. The daily [upstream check](../guides/test-stack/upstream-agents.md) does the same on aimock with the
  latest CLIs (`registry: false` rows `claude` and `codex`), and Claude Code's on Windows too, from npm and from its own
  installer.
