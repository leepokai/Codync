---
description: Read before you change what an edit to a bot does to its running session, or when a tool, setting or profile change comes too late, too early or costs a cache write.
---
# How a change reaches a session that already runs

A session opened with instructions and a tool list that the provider's prompt cache holds. A change to either costs a write of the whole conversation ([why](../../architecture/agent-prompt-and-cache.md#1-how-a-turn-reaches-the-model)), so each goes one of three ways (`host/src/agent/bot/tools_change.rs`, `Apply`):

- **Told**: a [warm patch](../../architecture/agent-prompt-and-cache.md#5-warm-patch) with the next message. The instructions stay as they are until a [rebase](../../architecture/agent-prompt-and-cache.md#6-the-rebase) folds it in.
- **Now**: the agent stops and reopens the same session before its next turn, with its launch settings and servers as they are then.
- **Later**: the session goes on as it opened, and the first turn after its cache has gone reopens it with the change ([when](#later)).

None of them has the chat summarized.

## Every change

*Tools* means MCP servers. Only Claude Code counts as loading them behind its tool search (`Adapter::defers_mcp_tools`); every other agent sends them upfront.

| What changes | Reaches the session |
|---|---|
| Memory files (the bot's, the shared ones, a dreaming run, an edit on the computer) | Told (`memory`) |
| A memory switch: shared memory, remembering the user, Codync's memory | Told (`memory_switch`) |
| Name, description, skills, projects, the lead role | Told (`profile`), only the parts that changed. The lead's `open_plan` tool comes or goes with the next opening |
| A paragraph of Codync's instructions that a host update added or changed | Told (`instructions`), once |
| The user's other computers and what the bot may do there | Told (`computers`) |
| A connector paused after it kept failing, or back | Told (`connectors`). Back, its tools come as those of one turned on |
| A tool **given**: a connector, computer use, the bot's own browser, team management, Codync's memory, the project's linked servers | [By the agent and its cache](#a-tool-given) |
| A tool **taken away**, any of the same | Now, on every agent: a safety boundary, even at the price of a cache write |
| A completed card of the bot's `request_connection`, `request_app` or `request_secret`; `request_app` when [Composio was connected since](../marketplace/apps.md#when-a-bot-asks-for-an-app); a Composio app | Now, on every agent |
| A setting the agent reads only as it starts: its own session messaging, the size it compacts at, its own memory where it can resume | [Later](#later) (`settings`, nothing told), where it may wait, else now |
| Another login of the same agent that shares its sessions, Turbo, *Keep the cache warm* | Now. Its tools and instructions stay as they were. Pings can't wait: they spend the user's usage, and a pinging agent's cache never shows cold |
| A sign-in replaced, a connector edited, a cloud computer's keeper restarted | Now (`restart_stale`, `keeper_restarted`). An agent that can't reopen its session starts a new one, told the conversation so far |
| An agent that dropped Codync's servers (OpenCode, `Retired::ServersLost`) | Before the turn, a repair |
| Fast mode, the permission mode | On the live session |
| Model, model settings, folder, agent, an own command; the agent's own memory where it can't resume | A new session, with a recap |
| The project's `.mcp.json`, edited on disk | Read at each start of the agent, under [warm reopen](#warm-reopen) |
| A host update that changes Codync's own tool descriptions | The next start of the agent loads them. A cache write on agents that send tools upfront, which can't be avoided: the old host's servers are gone |

A thread, a group chat and a workflow step have sessions of their own and no rebase.

## A tool given

| The agent | Its cache | The tool |
|---|---|---|
| Loads tools behind its search (Claude Code) | any | Now. The cached prefix stays, and the agent tells the model of the new tools itself, so Codync sends no patch |
| Sends tools upfront | gone | Now: nothing to keep |
| Sends tools upfront | may still be there | [Later](#later), where it may wait: a `connectors` patch says that it is on and its tools come then. Else now |

## Later

What waits comes once the cache that holds the session as it opened isn't surely there any more (`CacheTtl::lets_changes_in`), with the next turn in the chat: the agent stops and reopens the same session with its settings and servers as they are then (`Actor::brings_what_waited`), or opens with them where it had stopped already.

| What is known of the [cache](cache-lifetime.md) | It comes with the first turn after |
|---|---|
| It lasts an hour, or five minutes | An hour, or five minutes |
| At least 30 minutes and at most a day (Codex) | 30 minutes. A day is too long to wait for a tool the user turned on, so a cache that was still there is written once more |
| Longer than an hour | An hour |
| Nothing says when it goes | It doesn't wait: it comes now |

- **Where it may wait** (`Actor::changes_wait`): in a bot's own chat with *Compact while idle* on, on an agent that can reopen its session or has no compact command. In a thread or group chat only a tool waits, until the cache is certainly gone, an unknown time counting as still there (`Actor::tools_wait`). Anywhere else it comes now. Turning *Compact while idle* off brings what waited with the next turn (`apply_stranded`).
- **Not while the agent runs work of its own** in the background, or is about to begin a turn about some that just ended (`Actor::runs_detached`): the stop would end either. Then it comes the next time the cache has gone.
- **Sooner** with any rebase, and a setting with any start of the agent.
- **Two still come only by a rebase** (`Actor::only_rebased`), whatever the chat's size, shortly before the cache goes or after:
  - anything that waits on an agent that can't reopen its session and has no compact command, as a new session with a recap. No agent in the catalog is one;
  - instructions marked to be rendered anew (`Snapshot::stale`, once, for bots from before 2.18). Claude Code keeps the system prompt a session opened with until the session is compacted.

*Why no summary for a change* (up to 2.67.0 one came for it, however short the chat): reopening the session is all it takes, and with the cache gone the whole chat is read again anyway. The summary cost tokens and lost detail.

## Warm reopen

An agent stopped while its session's cache may still hold (its idle stop, a crash, a host restart) reopens the session with the servers it opened with, not with the set as it is now (`agent::bot::opened_servers`, `context.servers.<bot>.<session>`). So a connector added since, an `.mcp.json` edited on disk or a server renamed to avoid a clash doesn't land on that reopen and break the cache.

- Kept are each server's name and Codync's own arguments, never a port or token. A project server's own command is read from its `.mcp.json` as it is then, since recording it could keep its secrets.
- When a server it opened with is gone by then, its tools change whatever is sent. That reopen takes the current set, which becomes the record.
- One that takes changes by now ([later](#later)), or that a change is due for now, takes the current set too.
- A rebase forgets the record.

## Seeing it

PostHog: `warm_patch` for each patch that went out (`agent`, `kind`), `patches` on `turn_finished`, and the `reasons` of `rebase`. The upstream check's `warm-patch` scenario looks at the opening a real agent sends ([upstream agents](../../guides/test-stack/upstream-agents.md)).
