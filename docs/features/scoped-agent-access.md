# Scoped agent access

> **Authorization, not isolation.** These permissions are checked by the host's API. They do not replace
> operating-system isolation: the agent still runs as the same OS user as the host and could read the operator token
> or the host's data from disk. Real isolation is a separate feature and is not started here (see [Limits](#limits-and-the-process-isolation-feature-design)).

A feature request, not a vulnerability report: inside Codync's trust model the agents a bot runs are as trusted as the
computer's owner, and that stays the default. Some deployments want less: an agent that can read and answer, and hand
work to another bot, but cannot schedule work or manage the host. This is that opt-in.

## Default and opt-in

- **Off (default):** nothing changes. A bot's MCP servers read `~/.codync/token` and call the host as the operator
  (`Caller::Local`).
- **On:** `setScopedAgents {"enabled": true}` (loopback only, like other settings of the computer; analytics
  setting `scoped_agents`). Phones can't change it. It is stored in the host's `kv` (`scopedAgents`), so the mode is
  host state and never something an agent sends.

## Roles

Roles come from state the host holds, never from a request body:

| Caller | Derived from | May call |
| --- | --- | --- |
| Operator (`Caller::Local`) | the operator token, tried first | everything, as before |
| Device | an authorized device and its scopes | as before |
| Bot (`Caller::Agent { bot }`) | a bot token, mode on, bot exists, loopback | `chatCall`, `teamCall`, `memoryCall` (`api::agent_scope::ALLOWED`) |

The bot token is `<bot>.<HMAC-SHA256(operator token, "codync/agent-token/v2" + epoch + bot)>`, so the host stores no
table. The *epoch* is a random value in `kv` (`scopedAgentsEpoch`) renewed each time the mode is turned on. It is
accepted only on `POST /api/<method>`; the event stream, terminals, icons and status line take the operator token
alone. A request's `botId` is pinned to the token's bot: omitted means itself, another bot's id is refused (403).
Handing work to another bot (`message_bot`) still works: the target is an argument of the call, and the host's team
rules decide it exactly as before.

**Default deny, per method and per tool:** `api::agent_scope::ALLOWED` names, for each allowed method, the tools a bot
may call; the host refuses (403) everything else, so a method or tool added later is refused to bots until someone
adds it there on purpose.

| Method | Allowed tools |
| --- | --- |
| `chatCall` | `send_message`, `send_file`, `react`, `request_decision`, `publish_artifact`, `list_artifacts`, `list_agents`, `work_status`, `recall_task`, `list_dev_servers`, `dev_server_logs` |
| `teamCall` | `list_bots`, `message_bot` |
| `memoryCall` | `search_memory`, `search_history`, `read_memory`, `edit_memory` |

`read_memory` and `edit_memory` take `"shared": true`, which reaches the memory layer all of the user's bots share (not
only the bot's own) for a bot that uses shared memory (`chat::memory::shared`: on by default for a managed bot, and a
setting per bot). So a scoped bot can read and write what the other bots share. This is a known limit of this change:
the memory tools are allowed as they are, and their policy is unchanged. A bot that doesn't use shared memory gets
"This bot doesn't use the shared memory." for `shared: true`. The shared `MEMORY.md` is also part of the opening
instructions of every bot that shares memory.

Refused on purpose, since each changes the bot or spawns work: `set_name`, `set_instructions` (the bot's own prompt),
`set_fallbacks` (the agent it runs on), `save_skill`, `add_task` / `steer_task` / `tell_task` (threads),
`start_dev_server` / `stop_dev_server` (host-supervised commands). Also refused: routines and follow-ups
(`routineCall`), workflows (`workflowCall`), bot management (`manageCall`), connectors, computer control,
cloud/network assistants (`agentCall`) and every host, device and operator method. A refused call counts as the
analytics event `agent_call_refused` (the method only).

**Revocation:** turning the mode off, deleting the bot or rotating the operator token each make existing bot tokens
fail. Turning the mode on starts a new epoch, so a token from before (a leaked copy, a stale file) never works
again, even after off and on. Rotating the operator token (`codync-host reset-token`) takes effect once the host has
restarted with it. A missing or malformed token is `401`; an allowed token on a method or tool outside the list is
`403`.

**Switching the mode** is applied to what is running: when the setting changes, every running actor (each bot, and
each thread whose agent is alive, found from the live actors rather than the store) receives `Cmd::ScopeChanged`. An
agent at rest stops its process at once, so no idle process keeps the other mode's servers or token; it resumes its
session on its next turn where the agent can, otherwise it starts a new one told the conversation so far. A turn in
progress finishes under the old mode (its servers keep the token they started with); when it ends, an agent that can
reopen its session stops its process and resumes the session on its next turn, and any other agent restarts as it
would after any stale process. Setting the value it already has restarts nothing.

## Keeping operator credentials from the agent process

In scoped mode the host describes only the `chat`, `team` and `memory` servers to the agent, and sets their
`CODYNC_HOME` to `<data>/agents/<bot>/`, a folder holding one file, `token` (created 0600), with that bot's token. The
servers read `<CODYNC_HOME>/token` as they always did, so they need no change. The agent's MCP definition, the
environment the host gives those servers and that folder never contain the operator token. The agent process itself inherits
the host's own environment, and nothing strips variables the host was started with (for example `CODYNC_TOKEN`). Connectors, routines, workflows, management and computer servers are
not offered, since the host would refuse them.

## Scope of the mode

The mode is one setting per computer, not per bot. While it is on, every bot on this computer loses the connectors,
`routines`, `workflows`, `manage` and `computer` servers. That includes routine runs, which then can't call
`save_progress` / `read_progress`, and threads that build workflows. A deployment that needs those keeps the mode off.
Per-bot choice is future work.

It is also per computer: `message_bot` to a bot on another computer where the mode is off reaches an agent that holds
the operator's authority there. Delegation reaches only what the receiving computer's own settings allow.

## Limits and the process-isolation feature design

The host runs the agent as the same OS user as itself, so a hostile agent could still read `<data>/token` or the
host's database from disk, or run the `codync-host` CLI. Scoped mode narrows what the *host's own MCP path* grants and
keeps the operator token out of the agent's configuration; it does not sandbox the process. Closing that gap is a
separate feature, not part of this change:

- run the agent as another OS user, or in a container or sandbox profile, with the data directory unreadable to it and
  only `agents/<bot>/` mounted;
- or keep the operator token in the keychain / a socket with peer-credential checks instead of a file;
- some allowed tools act through the host's own authority and so need a sandbox or a deny of their own once agents are
  isolated: `send_file` and `publish_artifact` read any path the host can read, and the status line command of an
  agent reads the operator token: `codync-host statusline` reads `<data>/token` and posts it to `/ingest/statusline`, and
  it is installed into `~/.claude/settings.json`, so it runs inside a Claude agent's process tree in either mode;
- on Windows the token file has no owner-only permission restriction yet.

Shared memory is reachable, as the section above says: with `"shared": true`, `read_memory` and `edit_memory` read and
write the layer all the user's bots share, for a bot that uses it. Narrowing that is a separate decision.

Known follow-ups: scoped agents still see the tools of the `chat` server that the table above refuses and get a 403
when they try one (the tool list isn't filtered by the mode); and the per-bot `agents/<id>/` token folders aren't
removed when a bot or thread goes (their tokens stop working once the bot is deleted or the epoch changes).

The token file is written to a new file next to it and renamed into place, and a symlinked `agents/<bot>` folder is
refused, so a link an agent plants there is replaced, never followed. That matters once only that folder is mounted
for an isolated agent.
