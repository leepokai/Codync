# Scoped agent access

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

The bot token is `<bot>.<HMAC-SHA256(operator token, "codync/agent-token/v1" + bot)>`, so the host stores no table.
It is accepted only on `POST /api/<method>`; the event stream, terminals, icons and status line take the operator token
alone. A request's `botId` is pinned to the token's bot: omitted means itself, another bot's id is refused (403).
Handing work to another bot (`message_bot`) still works: the target is an argument of the call, and the host's team
rules decide it exactly as before.

**Default deny:** `permit` allows an `Agent` only what `ALLOWED` names, so a method added later is refused to bots
until someone adds it there on purpose. Routines and follow-ups (`routineCall`), workflows (`workflowCall`), bot
management (`manageCall`), connectors, computer control, cloud/network assistants (`agentCall`) and every host,
device and operator method are refused.

**Revocation:** turning the mode off, deleting the bot or rotating the operator token each make existing bot tokens
fail on the next call. A missing or malformed token is `401`; an allowed token on a method outside the list is `403`.

## Keeping operator credentials from the agent process

In scoped mode the host describes only the `chat`, `team` and `memory` servers to the agent, and sets their
`CODYNC_HOME` to `<data>/agents/<bot>/`, a folder holding one file, `token` (0600), with that bot's token. The servers
read `<CODYNC_HOME>/token` as they always did, so they need no change. The agent's MCP definition, environment and
that folder never contain the operator token. Connectors, routines, workflows, management and computer servers are
not offered, since the host would refuse them; a bot that needs them stays in the default mode.

## Limits and the process-isolation feature design

The host runs the agent as the same OS user as itself, so a hostile agent could still read `<data>/token` from disk.
Scoped mode narrows what the *host's own MCP path* grants and keeps the operator token out of the agent's
configuration; it does not sandbox the process. Closing that gap is a separate feature, not part of this change:

- run the agent as another OS user, or in a container or sandbox profile, with the data directory unreadable to it and
  only `agents/<bot>/` mounted;
- or keep the operator token in the keychain / a socket with peer-credential checks instead of a file;
- `chatCall` also carries a bot's own tools (artifacts, dev servers, profile and skills); they act on that bot only.
