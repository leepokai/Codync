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

## Who is calling

Every call has a principal (`clients::Principal`):

| Principal | How | Default level | Reaches |
|---|---|---|---|
| An app the user added | its token `cdy_mcp_…` (shown once, kept only as its sha256) | the level it was given (new: Auto) | the bots and folders it was given, threads without a bot if allowed; scopes `threads`, `allThreads`, `routines`, `workflows` |
| A session on this computer | `codync-host mcp network` without a token | its `session:` row, Auto | the bots its rows open; threads, routines, workflows |
| A cloud assistant | the connector, after the account check; each assistant app (its OAuth client) is its own principal, `cloud:<sha256 of the client>`, so one never sees another's threads; the audit files them all under `cloud` | its `cloud:` row, Deny until cloud assistants are on, then Auto | the bots its rows open |

Each level is a row of the computer's [access rules](codync-network.md#access-rules) (an app's is `app:<id> → *`),
looked up per bot: the clients give an app one level on every bot, and a cloud assistant or a session a level per
bot. A call is let in at the most any of its rows allows, then held to the bot's own row (a thread without a bot,
or a workflow, to the rows naming any agent: `Caller::ceiling_in`), so Allow on one bot never runs another's
routine or a workflow. There is no computer-wide maximum.
Every default is Auto or below, never Allow: Allow is only ever given by hand. A token lasts 30 days by default and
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
| Auto | the same | in the agent's own auto mode; anything it asks for is a card (ceiling Auto) |
| Allow | the same, plus pick the agent's mode and model options, run routines and workflows | in its bot's mode, or the mode the call picks, with no ceiling |

The same rows govern the messaging tools (`list_bots`, `message_bot`, `check_inbox`): `read` lists and reads,
`message_bot` needs `ask` or more and runs the bot's turn under the row as a ceiling. With a token they are the app's:
its row and its bots, never the session's: an app given some bots lists and writes to no other computer, session
or cloud assistant, and writes to a cloud assistant or answers another computer only at `ask` or more for it.

A thread keeps the level it was started at (`Task::started_by`): `work::access_of` turns it into the thread's
per-turn ceiling, so a restart doesn't widen it. An app may act only on threads at or below its level. A thread the
user started in a mode picked for it counts as Allow, one in its bot's as Ask. **Approval cards are never answered through MCP**:
`thread_pending` lists them so the app can tell the user, but only choice cards (`decision`) can be answered.

## Tools

`worker_capabilities`, `thread_list`, `thread_launch`, `thread_send`, `thread_wait`, `thread_read`, `thread_steer`,
`thread_interrupt`, `thread_pending`, `routine_list`, `routine_run`, `workflow_list` and `workflow_run`. Schemas are
in `control/schema.rs`. The cloud's copy is in `cloud/src/routes/assistant-tools.ts`.

- **Access classes** (`access::class`, one table with a completeness test): reads, starts threads, writes threads,
  writes the owner's work (routines and workflows run with the bot's own setup, so they need Allow).
- **Order of checks** (`control::call`): the principal is live → rate limit (60 calls a minute per app, and per session
  for sessions on this computer without a token; first so a flood costs nothing) → level ceiling → read-only refusal → class and scope → bot, folder and no-bot
  allowances → the tool.
- **Refusals** carry a code: `capability_denied`, `mode_escalation_denied`, `not_found` (also for a thread the
  caller can't see, including one on a bot it may no longer use: hidden, or out of its bots or the cloud's reach), `invalid_request`, `rate_limited`, `revoked`, `expired`.
- **Idempotency**: `thread_launch`, `thread_send`, `routine_run` and `workflow_run` take `clientRequestId`. The same
  id from the same principal and tool returns the first result with `replayed: true` (kept 7 days: an older one counts as
  never made, even before a newer write sweeps it away).
- **The owner's work**: a routine's run or another bot's request can only be moved first (`thread_steer` `first`);
  `thread_steer` `stop`, `retry` and `drop` and `thread_interrupt` refuse it (`capability_denied`).
- **Limits**: 8 live threads per app, 32,000 characters a message, `thread_wait` up to 50 s locally and 8 s over the
  cloud (its 10 s call timeout).
- **Folders**: a folder must be under one the app was given, or one of the reachable bots' projects and folders. A
  folder is resolved through symlinks, must exist, and can't be in or contain Codync's data folder.
- **Framing**: the thread's context says it was started by an outside app and that its messages aren't the user's
  own words. Each message it sends, and each choice it answers with `thread_pending`, is marked with the app's name
  (`mcp`) and kept out of memory as user input (`pasted`); a message also reaches the agent prefixed with that name.
- **Reading**: `thread_read` `view: "steps"` gives each step's text, and a tool step's `status` and `output` (its result,
  a failed command's error say), each held to `maxCharsPerItem`.

## What the user sees

- Threads say **Started by <app> (MCP)** under their title (desktop, iPhone, Android) and in the terminal UI's
  thread details. The wire field is `startedBy: {label, client, level}`, absent on the
  user's own threads.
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
- `apps/desktop/e2e/mcp-access.spec.ts` (Playwright): Computers → MCP access creates an app, changes levels and the
  routines switch, and revokes it.
- `apps/maestro/mcp-access.yaml` (tag `mcp-access`, run alone with `--include-tags mcp-access`; how to run it is at
  the top of the file): iPhone Manage computers → MCP access lists an app and revokes it.

## Not built yet

- An HTTP `/mcp` endpoint on the host for apps that can't run a stdio server.
- A pairing-code flow to hand an app its token without copying it.
- `thread_steer` and `thread_interrupt` check the thread's level before taking the box's lock. `thread_send` checks
  it under the lock.
