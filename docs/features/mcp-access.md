---
description: Read before you change what an outside MCP client may do with threads, routines and workflows, or its access levels.
---

# MCP access: outside apps driving threads

Any MCP client (a coding agent in a terminal, an editor, a hosted assistant) can start and follow Codync threads,
run routines and workflows through two servers with the same tools:

- **On the computer**: `codync-host mcp network` (stdio, registered as `codync` by `codync-host network setup`),
  calling the local API `agentCall` (loopback only). With a token (`--token` or `CODYNC_MCP_TOKEN`) it acts as that
  app; without one it acts as "a session on this computer".
- **Through the cloud**: the connector at `mcp.codync.dev` ([cloud assistants](cloud-assistants.md)). The cloud
  reads these calls in plain text: they are not end-to-end encrypted.

A thread started this way is a plain [thread](work.md#other-sources) of a bot, or of the box of threads
without a bot, marked with who started it. Code: `host/src/chat/team/control/`.

## Contents

- [Who is calling](#who-is-calling)
- [Levels](#levels)
- [Tools](#tools)
- [Tasks](#tasks)
- [What the user sees](#what-the-user-sees)
- [Verification](#verification)
- [Not built yet](#not-built-yet)

## Who is calling

Every call has a principal (`clients::Principal`):

| Principal | How | Default level | Reaches |
|---|---|---|---|
| An app the user added | its token `cdy_mcp_…` (shown once, kept only as its sha256) | the level it was given (new: what any app gets, `app:* → *`, Auto unless the user changed it) | the bots and folders it was given, threads without a bot if allowed; scopes `threads`, `allThreads`, `routines`, `workflows` |
| A session on this computer | `codync-host mcp network` without a token | its `session:` row, Auto | the bots its rows open; threads, routines, workflows |
| A cloud assistant | the connector, after the account check; each assistant app (its OAuth client) is its own principal, `cloud:<sha256 of the client>`, so one never sees another's threads; the audit files them all under `cloud` | its `cloud:` row, Deny until cloud assistants are on, then Auto | the bots its rows open |

Each level is a row of the computer's [access rules](codync-network.md#access-rules) (an app's is `app:<id> → *`,
and without one it follows `app:* → *`, Any app),
looked up per bot: the clients give an app one level on every bot, and a cloud assistant or a session a level per
bot. A call is let in at the most any of its rows allows, then held to the bot's own row (a thread without a bot,
or a workflow, to the rows naming any agent: `Caller::ceiling_in`), so Allow on one bot never runs another's
routine or a workflow. There is no computer-wide maximum.
Every built-in default is Auto or below, never Allow: Allow is only ever given by hand. A token lasts 30 days by default and
at most 90, and can be renewed or revoked. Revoked or expired tokens are refused with their own code. At most 50 apps.
Any program the user runs can act as a session on this computer, which is why its level is a setting of its own.

Managing apps (`mcpClientCreate`, `mcpClientUpdate`, `setAccessRules`) is local only: the desktop app's Computers page
(**MCP access**) and the terminal UI (`MCP access` in the actions). Each app's row there also has a switch for its
`routines` and `workflows` scopes (`mcpClientUpdate` `runs`, keeping its other scopes; `s` in the terminal UI), so an app
at Allow can be let run them. Phones may only call `mcpClients` and `mcpClientRevoke`: the iPhone and Android apps show
the list (each app's level and expiry) under **MCP access** in the computer's card in Computer management, with Revoke,
when the host's `hello` says `mcpAccess`.

## Levels

`deny < read < ask < auto < allow`. A call acts at the lower of the principal's row for the bot it touches and the
call's `accessLimit` (which can narrow it but never widen it).

| Level | May | A thread it starts runs |
|---|---|---|
| Read only | list, read, wait | — |
| Ask | start threads, write to them, steer and stop them, answer choices | with every request an approval card (network ceiling Ask) |
| Auto | the same | in the agent's own auto mode inside the OS sandbox; anything it asks for is a card (ceiling Auto). Where the sandbox can't hold it, at Ask; outside the sandbox on a bot whose user turned isolation off |
| Allow | the same, plus pick the agent's mode and model options, run routines and workflows | in its bot's mode, or the mode the call picks, with no ceiling |

The same rows govern the messaging tools (`list_bots`, `send_message`, `check_inbox`): `read` lists and reads,
`send_message` needs `ask` or more and runs the bot's turn under the row as a ceiling. With a token they are the app's:
its row and its bots, never the session's: an app given some bots lists and writes to no other computer, session
or cloud assistant, and writes to a cloud assistant or answers another computer only at `ask` or more for it.

Between two apps, the user may hold or close one direction with a row `app:X → app:Y`
([access rules](codync-network.md#access-rules)): it applies to X's threads and to X's own calls on Y's threads.

A thread an app started may [ask another bot](work.md#asking-another-bot) too, with `list_bots` and `send_message` to `bot:<id>`. It asks
as the app: the app's row for the bot it asks decides, not the one for the bot its thread is on, only this computer's
bots are in reach, and the answer comes back to the thread, not to the app's inbox.

**The sandbox.** A thread an app starts below Allow runs in the OS sandbox ([Codync sandbox](codync-sandbox.md),
`sandbox::Profile::AppThread`): its folder (and its repository's `.git`, where its commits go) writable, what git,
editors and agents run later locked in it, Codync's data folder and the user's credentials hidden. It lists its chat's servers, as the fork of that chat it is
([append-only](../architecture/prompt-format.md#append-only)): a connector or a project's server there answers with the
listing the chat got and never runs in the sandbox. Its Codync servers call the host with a
token of their own (`CODYNC_TOKEN`, kind `app`), which the host takes only for those servers' methods and always as
that thread (`api::http`, `scoped`), so the thread's ceiling holds every call it makes. Where the sandbox can't hold
it (`sandbox::unavailable_in`: no sandbox on this computer, a folder it can't hold, an agent with a `sandbox_gap`; on
Landlock or Windows, locked folders too large to copy), an Auto thread's turns run at Ask (`work::ceiling_of`;
`app_thread_ask_without_sandbox`), where the user approves each request. The user can turn the isolation off for a bot,
after the risk is named, in its Sandbox settings ([Codync sandbox](codync-sandbox.md#a-bots-sandbox-setting)): its app
threads then run outside the sandbox at their level, with the same servers and token. No app can change it.

A thread keeps the level it was started at, which is also its own ceiling. Actions that steer, stop or answer cards on
a thread still require the thread's level to be at or below the caller's (`threads::resolve_to_act`). `send_message` to
`thread:<taskId>` reaches any visible thread under `min(caller level, recipient mode)`, framed as `<outside_app>` (refused
`cant_hold` when the recipient's agent cannot hold that ceiling): a side session of the thread answers,
held to that level ([who answers](conversations.md#an-outside-party-and-a-thread)). `thread_update` puts words into a
thread the caller started, stamped with `data.mcp` and `data.level`. How
each level is reached and what runs at which level, with examples: [permissions](../architecture/permissions.md). **Approval cards are never answered through MCP**:
`thread_pending` lists them so the app can tell the user, but only choice cards (`decision`) can be answered.

## Tools

`worker_capabilities`, `thread_list`, `thread_launch`, `thread_update`, `thread_wait`, `thread_read`, `thread_steer`,
`thread_interrupt`, `thread_pending`, `routine_list`, `routine_run`, `workflow_list` and `workflow_run`, and
`send_message` to `thread:<taskId>` (`thread_send` before 2.65.0:
[callers that still use it](../reference/compatibility.md#outside-agents-tools)). Schemas are in `control/schema.rs`, and
`send_message`'s in `assistant.rs`. The cloud's copy is in `cloud/src/routes/assistant-tools.ts`.

- **Access classes** (`access::class`, one table with a completeness test): reads, starts threads, writes threads,
  writes the owner's work (routines and workflows run with the bot's own setup, so they need Allow). `send_message` is
  classed by its recipient: a thread is a thread write and needs the `threads` scope, a bot goes by the messaging tools'
  rules, so an app let do one can't do the other through it.
- **Writing to a thread** (`control/threads/send.rs`): `send_message` asks its side session, which answers whoever
  started the thread [after it ended too](conversations.md#an-outside-party-and-a-thread), and `thread_update {thread,
  text, title?}` changes the work of one the caller started, as [the bot's `update_task`](work/updates.md) does: a working
  one reads it at its next step, an ended one takes its work up again. An option that does nothing for the recipient
  (`clientRequestId` for a bot, `replyTo` for a thread) is refused, never ignored. `thread_steer`'s `retry` refuses work
  the user stopped.
- **Order of checks** (`control::call`): the principal is live → rate limit (60 calls a minute per app, and per session
  for sessions on this computer without a token; first so a flood costs nothing) → level ceiling → read-only refusal → class and scope → bot, folder and no-bot
  allowances → the tool.
- **Refusals** carry a code: `capability_denied`, `mode_escalation_denied`, `cant_hold`, `not_found` (also for a thread the
  caller can't see, including one on a bot it may no longer use: hidden, or out of its bots or the cloud's reach; one
  text names every reason, a deleted or expired thread's too, so it tells nobody whether a thread exists), `invalid_request`, `rate_limited`, `revoked`, `expired`.
- **Idempotency**: `thread_launch`, `thread_update`, `send_message` to a thread, `routine_run` and `workflow_run` take `clientRequestId`. The same
  id from the same principal and tool returns the first result with `replayed: true` (kept 7 days: an older one counts as
  never made, even before a newer write sweeps it away).
- **The owner's work**: a routine's run can only be moved first (`thread_steer` `first`);
  `thread_steer` `stop`, `retry` and `drop` and `thread_interrupt` refuse it (`capability_denied`).
- **Limits**: 8 live threads per app, 16 requests waiting for a bot or a side session, 32,000 characters a message, `thread_wait` up to 50 s locally and 8 s over the
  cloud (its 10 s call timeout).
- **Folders**: a folder must be under one the app was given, or one of the reachable bots' projects and folders. A
  folder is resolved through symlinks, must exist, and can't be in or contain Codync's data folder.
- **Framing**: the thread's context says it was started by an outside app and that its messages aren't the user's
  own words. Each message it sends, and each choice it answers with `thread_pending`, is marked with the app's name
  (`mcp`) and kept out of memory as user input (`pasted`); a message also reaches the agent prefixed with that name, and
  `search_history` says an `app` wrote it, never the user.
- **Reading**: `thread_read` `view: "steps"` gives each step's text, and a tool step's `status` and `output` (its result,
  a failed command's error say), each held to `maxCharsPerItem`.

## Tasks

Both servers (`codync-host mcp network` and `mcp.codync.dev`) speak the MCP Tasks extension
(`io.modelcontextprotocol/tasks`, spec `ext-tasks` 2026-07-28) to clients that declare it. They declare it in
`server/discover` and `initialize`. Code: `control/tasks.rs` (+ `tasks/state.rs`, `tasks/listen.rs`), `host/src/mcp/tasks.rs`
(stdio), `cloud/src/routes/assistant-tasks.ts` (cloud).

- **Only on a request that declares it** (`_meta["io.modelcontextprotocol/clientCapabilities"].extensions`). Such a
  `thread_launch`, `thread_update` (its task ends with the thread), `routine_run`, `workflow_run`, or a `send_message` that
  was queued (to a bot or a thread: its task ends with the reply), answers a `CreateTaskResult` (`resultType: "task"`). Every other call, and every call from a client
  that doesn't declare it, answers exactly as before (`thread_wait` and `check_inbox` stay the way to follow work). The
  task methods and a listen without the declaration get `-32021`.
- **The task is the Codync thread, run or request.** Its record (`mcp.task.<id>` in kv: what it follows, the caller,
  when) is written before the answer. The id is a salted hash of caller, tool and work, so a retry (or a
  `clientRequestId` replay) gets the same task and nobody can guess another's. It's kept 7 days (`ttlMs`). Only the
  caller that made it (same app, session or cloud assistant) finds it; anyone else gets `-32602` like an unknown id.
  The cloud's id is `<computerId>.<hostId>`.
- **`tasks/get`** answers at once from the state `thread_wait` reads (`pollIntervalMs` 10 000). A thread maps `done` →
  `completed`, `failed` → `completed` with `isError`, `stopped` → `cancelled`. A routine run and a workflow run map the
  same way. A message's task completes with the reply letter, which also stays in `check_inbox`. `failed` is never
  used: none of these end with a JSON-RPC error.
- **Input**: an open choice card in the thread is an `inputRequests` entry (`elicitation/create`, form mode, an `option`
  enum of its choices, keyed by the card id), and the task reads `input_required`. `tasks/update` with
  `action: "accept"` answers it under `thread_pending`'s rules (the thread's level, marked with the app's name).
  Decline or cancel leaves the card for the user. **Approvals are never answered over MCP**: the task stays `working`
  and its `statusMessage` says what waits for the user in Codync.
- **`tasks/cancel`** stops the caller's own thread, like `thread_steer stop`. The owner's work (a routine's run),
  workflow runs and messages are refused.
- **Push**: `subscriptions/listen` with `notifications.taskIds` acknowledges the caller's tasks among them
  (`notifications/subscriptions/acknowledged`), sends each one's state and then every change as `notifications/tasks`,
  and ends with its result once they've all ended. Polling `tasks/get` stays the fallback. Locally the server follows
  them with `tasks_watch` (long waits on the host's events). On the cloud the listen is an SSE response. The Worker
  holds it open with a WebSocket to the account's relay Durable Object, which the host pushes `assistant.task` frames
  to as tasks change ([relay §7.9](../reference/remote-relay.md#79-cloud-assistantmcp-connector)), so nothing polls and
  the DO stays hibernatable.
- **Checks**: the task methods go through the same access checks and levels as the tools; answering or cancelling a
  thread's task needs the threads scope, as reading it does. Polls (`tasks_get`, `tasks_watch`, `tasks_listen`) count
  in a bucket of their own (60 a minute), so following a task never uses up the calls that do something; a poll
  that answered leaves no audit line and no `mcp_call` / `assistant_tool` event (refused ones do). A local listen
  over that bucket waits and asks again instead of ending.
- **Clients**: Claude Code (2.1.332+, interactive sessions; `-p` runs turn Tasks off) declares it on tool calls,
  polls `tasks/get` at our interval, and shows a choice card as its own input form. Verified end to end. It doesn't
  listen yet. The client matrix also lists Claude (web), Glean, MCPJam and agentgateway. ChatGPT, Cursor and VS Code
  don't support it and get plain results.

## What the user sees

- Threads say **Started by <app> (MCP)** after their status: under the title on the iPhone and Android, beside it on
  the desktop (a narrow window cuts it, then hides it; the title's tooltip has it), and in the terminal UI's
  thread details. The wire field is `startedBy: {label, client, level}`, absent on the
  user's own threads.
- What an app writes to a thread is a quote that names the app and, when its turn ran below the thread's own
  permissions, the level it was held to: [whose words a thread got](work.md#whose-words-a-thread-got).
- The MCP access section lists the apps, each with its level, days left, renew and revoke; sessions on this
  computer and cloud assistants are on the Network page's access rules. A host before MCP access answers `unknown method`, and the section hides itself.
- An audit log of the last 500 calls (`mcp.audit`: client, tool, outcome, code, time; never arguments) comes with
  `mcpClients`. A call whose token no app has, or whose app was revoked or expired, is kept too, with no client and
  never the token. Analytics: `mcp_client_created`, `mcp_client_revoked`, `mcp_call`, `mcp_thread_launched`, and
  `work_added.mcp` ([events](../reference/analytics-events.md)).

## Verification

- `control/access.rs`, `control/clients/tests.rs`, `control/threads/tests.rs`: every tool has a class, levels
  narrow, tokens, expiry and revocation, folders, replays, rate limits, visibility, what each level may act on.
- `host/tests/mcp_access_e2e.rs`: through `agentCall` with a token on a real host and scripted agents, an Ask app
  starts, replays, waits for, reads and writes to a thread that runs in a mode that asks; an Allow app waits on and
  stops one; a revoked token is refused.
- `control/tasks/tests.rs`: status mapping, who finds a task, choice cards as input requests, approvals only in the
  status message, cancel, watch cursors. `host/tests/mcp_tasks_e2e.rs`: through `codync-host mcp network` on a real
  host, a declaring client gets a task, listens, answers a choice with `tasks/update`, hears it end, follows a message
  and cancels a thread; a client that declares nothing gets plain results. `cloud/test/assistant.test.ts`: the cloud's
  task ids, methods, `-32021`, and a listen stream fed by an `assistant.task` frame.
- `apps/desktop/e2e/mcp-access.spec.ts` (Playwright): Computers → MCP access creates an app, changes levels and the
  routines switch, and revokes it.
- `apps/maestro/mcp-access.yaml` (tag `mcp-access`, run alone with `--include-tags mcp-access`; how to run it is at
  the top of the file): iPhone Manage computers → MCP access lists an app and revokes it.

## Not built yet

- An HTTP `/mcp` endpoint on the host for apps that can't run a stdio server.
- A pairing-code flow to hand an app its token without copying it.
- `thread_steer` and `thread_interrupt` check the thread's level before taking the box's lock. `send_message` checks
  it under the lock.
