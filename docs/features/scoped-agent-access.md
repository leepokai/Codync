---
description: Read before you change scoped agent access: the opt-in mode where a bot's agent reaches Codync only through a bot-bound token and host-side checks.
---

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

The bot token is `<bot>.<HMAC-SHA256(operator token, "codync/agent-token/v2" + epoch + bot + deletions)>`, so the host stores no
table. The *epoch* is a random value in `kv` (`scopedAgentsEpoch`) renewed each time the mode is turned on; *deletions* is how often that bot id was deleted (`kv`
`botDeletions.<id>`, kept; a stored count that isn't a plain non-negative number refuses the token and the delete instead of reading as 0, and a count that would overflow refuses the delete), so a group reply thread that comes back under its old id is a new identity. It is
accepted only on `POST /api/<method>`; the event stream, terminals, icons and status line take the operator token
alone. A request's `botId` is pinned to the token's bot: omitted means itself, another bot's id is refused (403).
Handing work to another bot still works through `send_message` with a bot (or thread) recipient: the target is an
argument of the call, and the host's team rules decide it exactly as before.

**Default deny, per method and per tool:** `api::agent_scope::ALLOWED` names, for each allowed method, the tools a bot
may call; the host refuses (403) everything else, so a method or tool added later is refused to bots until someone
adds it there on purpose.

| Method | Allowed tools |
| --- | --- |
| `chatCall` | `send_message`, `react`, `request_decision`, `list_artifacts`, `list_agents`, `work_status`, `recall_task`, `list_dev_servers`, `dev_server_logs` |
| `teamCall` | `list_bots` |
| `memoryCall` | `search_memory`, `search_history`, `read_memory`, `edit_memory` |

`read_memory` and `edit_memory` take `"shared": true`, which reaches the memory layer all of the user's bots share (not
only the bot's own) for a bot that uses shared memory (`chat::memory::shared`: on by default for a managed bot, and a
setting per bot). So a scoped bot can read and write what the other bots share. This is a known limit of this change:
the memory tools are allowed as they are, and their policy is unchanged. A bot that doesn't use shared memory gets
"This bot doesn't use the shared memory." for `shared: true`. The shared `MEMORY.md` is also part of the opening
instructions of every bot that shares memory.

Refused on purpose, since each changes the bot or spawns work: `set_name`, `set_instructions` (the bot's own prompt),
`set_fallbacks` (the agent it runs on), `save_skill`, `add_task` / `steer_task` / `update_task` (threads),
`start_dev_server` / `stop_dev_server` (host-supervised commands), and `send_file` / `publish_artifact`: both make
the host open a path the agent names (absolute, `..` or through a link) and copy it into the chat or the Library, so
with them a bot token could have the host read any file its user can read. They stay available in the default mode.
The agent's other chat tools take no path (`list_artifacts` returns the paths of the bot's own artifacts, and the
memory tools check their file names). Also refused: routines and follow-ups
(`routineCall`), workflows (`workflowCall`), bot management (`manageCall`), connectors, computer control,
cloud/network assistants (`agentCall`) and every host, device and operator method. A refused call counts as the
analytics event `agent_call_refused` (the method only).

**Revocation:** turning the mode off, deleting the bot or rotating the operator token each make existing bot tokens
fail. Turning the mode on starts a new epoch, so a token from before (a leaked copy, a stale file) never works
again, even after off and on, and a token of a deleted bot stays dead when its id returns. Rotating the operator token (`codync-host reset-token`) takes effect once the host has
restarted with it. A missing or malformed token is `401`; an allowed token on a method or tool outside the list is
`403`.

**Switching the mode** is applied to what is running: when the setting changes, every running actor (each bot, and
each thread whose agent is alive, found from the live actors rather than the store) receives `Cmd::ScopeChanged`, in
either direction (on or off). Only a turn actually in progress defers it. With no turn (idle, or the foreground turn
is over while the agent still runs work in the background), the agent stops its process at once, so no process keeps
the other mode's servers or token: work it ran in the background goes with it and a task waiting on that work fails as
if the agent had died (`background_lost`); the session resumes on its next turn where the agent can, otherwise a new
one starts, told the conversation so far. A turn in progress keeps the servers it started with until it ends, but what
those servers may do changes with the mode at once: turning the mode on leaves a turn that started under the operator
token with the operator's authority until the turn ends, while turning it off revokes every bot token immediately, so
the scoped servers of a turn in progress are refused (401) from that moment. When the turn ends, an agent that can
reopen its session stops its process (the same `background_lost` failure for a task waiting on background work) and
resumes the session on its next turn, and any other agent restarts as it would after any stale process. A host that stops while that stop is pending does not leave the agent running for the next host (it is stopped with the host, like one with a pending restart), since the next host would not know the stop. Setting the
value it already has restarts nothing.

A change that no actor handled (the host was stopping, or down) is caught when the next host would take an agent over:
the record of a kept turn names the scoped-mode state the agent's servers were made under (`off`, or `on:` and the
credential epoch, read just before the servers were made). The next host compares it with the current state, and an
agent whose state differs, or whose current mode can't be read, is stopped instead of taken over (`turn_kept` failure
`scope_changed`) and the turn resumes the old way, so it starts again with the right servers on its next turn. A record
from before the field names no state and reads as `off`, because scoped mode didn't exist then: with the mode off it is
taken over as before, and with the mode on it is stopped.

A bot's folder name is its id: letters, digits, `-` and `_`, with single dots between such parts, so a group reply
thread (`thread-room-<group>.<member>`) has one. An id with an empty part (a leading, trailing or doubled dot, `.`,
`..`) or any separator is refused, and so is its session.

## Keeping operator MCP configuration from the agent

In scoped mode the host describes only the `chat`, `team` and `memory` servers to the agent, and sets their
`CODYNC_HOME` to `<data>/agent-tokens/<bot>/`, a folder holding one file, `token` (created 0600), with that bot's token. The
servers read `<CODYNC_HOME>/token` as they always did, so they need no change. The agent's MCP definition, the
environment the host gives those servers and that folder never contain the operator token. The agent process itself inherits
the host's own environment, but each of the three servers is also given the bot's token as its own `CODYNC_TOKEN`, which
the server prefers to the token file, so a `CODYNC_TOKEN` the host was started with is never the one it sends. A bot in
Codync's sandbox gets this token too, in place of the sandbox grant it would have had. A plan thread and an outside app's
thread that holds a grant keep their usual servers (see below); an app's thread the sandbox can't hold has none and
gets the bot's scoped servers and token. Connectors, routines, workflows, management and computer servers are
not offered to a bot, since the host would refuse them.

## Scope of the mode

The mode is one setting per computer, not per bot. While it is on, every bot on this computer loses the connectors,
`routines`, `workflows`, `manage` and `computer` servers, and a Claude Code chat's project `.mcp.json` servers (the
project's links are still kept in step). That includes routine runs, which then can't call
`save_progress` / `read_progress`, and threads that build workflows. A deployment that needs those keeps the mode off.
Per-bot choice is future work.

It is also per computer: `send_message` to a bot on another computer where the mode is off reaches an agent that holds
the operator's authority there. Delegation reaches only what the receiving computer's own settings allow.

## Limits and the process-isolation feature design

The host runs the agent as the same OS user as itself, so a hostile agent could still read `<data>/token` or the
host's database from disk, or run the `codync-host` CLI. Scoped mode narrows what the *host's own MCP path* grants and
keeps the operator token out of the agent's configuration; it does not sandbox the process. Closing that gap is a
separate feature, not part of this change:

- run the agent as another OS user, or in a container or sandbox profile, with the data directory unreadable to it and
  only `agent-tokens/<bot>/` mounted;
- or keep the operator token in the keychain / a socket with peer-credential checks instead of a file;
- `send_file` and `publish_artifact` are denied to a bot token because the host would read any path for it. That closes
  only this route through the host: the agent process can still read the same files itself, as the same OS user, and
  the status line command of an agent reads the operator token: `codync-host statusline` reads `<data>/token` and posts
  it to `/ingest/statusline`, and it is installed into `~/.claude/settings.json`, so it runs inside a Claude agent's
  process tree in either mode. Same-user isolation is out of scope here;
- on Windows the token file has no owner-only permission restriction yet.

Shared memory is reachable, as the section above says: with `"shared": true`, `read_memory` and `edit_memory` read and
write the layer all the user's bots share, for a bot that uses it. Narrowing that is a separate decision.

Limits of this version: scoped agents still see the tools of the `chat` server that the table above refuses and get a
403 when they try one (the tool list isn't filtered by the mode), and the per-bot `agent-tokens/<id>/` token folders aren't
removed when a bot or thread goes (their tokens stop working once the bot is deleted or the epoch changes).

**Threads on their own grant.** A plan thread and an outside app's thread that holds a grant keep their usual servers (`chat`, `team`,
`memory`), as they run on a grant of their own (`sandbox::Grant`), never a bot token: `/plan` still saves and proposes
plans and an app's thread still replies. Connectors are left out of them, as for a bot. Their servers follow their
own grant, so workflows stay reachable for an app's grant only where the grant allows it.

**Refused calls beyond the table.** `awaitAction` and `report_conclusion` are refused for a bot token too, so a bot
can't wait on a card or hand on a conversation's conclusion. The deletion count (`botDeletions.<id>`) is only
written while the mode is on; with it off a delete writes nothing extra.

The token file is written to a new file next to it and renamed into place, and a symlinked `agent-tokens/<bot>` folder is
refused, so a link an agent plants there is replaced, never followed. The token folders live beside, not under, `agents`: the
sandbox opens `agents` for reading (it holds installed agent programs) but hides the rest of the data folder, so a
sandboxed agent can't read any bot's token file (`sandbox::policy` tests); it gets its own token from `CODYNC_TOKEN`.
