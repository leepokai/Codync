---
description: Read before you change what an edit to a bot does to its running session, or when a tool, setting or profile change comes too late, too early or costs a cache write.
---
# How a change reaches a session that already runs

A session opened with instructions and a tool list that the provider's prompt cache holds. A change to either costs a write of the whole conversation ([why](../../architecture/agent-prompt-and-cache.md#1-how-a-turn-reaches-the-model)), so each goes one of three ways (`host/src/agent/bot/tools_change.rs`, `Apply`):

- **Told**: a [warm patch](../../architecture/agent-prompt-and-cache.md#5-warm-patch) with the next message. The instructions and tools stay as they are until the [rebase](../../architecture/agent-prompt-and-cache.md#6-the-rebase) folds it in.
- **Now**: the agent stops and reopens the same session before its next turn, with its launch settings and servers as they are then.
- **At the rebase**: the session goes on as it opened, and the change is one of the rebase's reasons.

## Every change

*Tools* means MCP servers. Only Claude Code counts as loading them behind its tool search (`Adapter::defers_mcp_tools`); every other agent sends them upfront.

| What changes | Reaches the session |
|---|---|
| Memory files (the bot's, the shared ones, a dreaming run, an edit on the computer) | Told (`memory`). It never brings a rebase by itself |
| A memory switch: shared memory, remembering the user, Codync's memory | Told (`memory_switch`) |
| Name, description, skills, projects, the lead role | Told (`profile`), only the parts that changed. The lead's `open_plan` tool comes or goes with the next opening |
| A paragraph of Codync's instructions that a host update added or changed | Told (`instructions`), once |
| The user's other computers and what the bot may do there | Told (`computers`) |
| A connector paused after it kept failing, or back | Told (`connectors`). Back, its tools come as those of one turned on |
| A tool **given**: a connector, computer use, the bot's own browser, team management, Codync's memory, the project's linked servers | [By the agent and its cache](#a-tool-given) |
| A tool **taken away**, any of the same | Now, on every agent: a safety boundary, even at the price of a cache write |
| A completed card of the bot's `request_connection`, `request_app` or `request_secret`; `request_app` when [Composio was connected since](../marketplace/apps.md#when-a-bot-asks-for-an-app); a Composio app | Now, on every agent |
| A setting the agent reads only as it starts: its own session messaging, the size it compacts at, its own memory where it can resume | At the rebase (`settings`, nothing told) where one can come, else now |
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
| Sends tools upfront | may still be there | Waits, where it can: a `connectors` patch says that it is on and its tools come later |

It waits in a bot's own chat only where a rebase can come within the hour (`Actor::can_rebase`: *Compact while idle* on, a [cache](cache-lifetime.md) whose end is known soon enough, an agent that can reopen its session or has no compact command). In a thread or group chat it waits until that session's cache is gone (`Actor::tools_wait`). Anywhere else it comes now. Turning *Compact while idle* off brings what waited with the next turn (`apply_stranded`).

An unknown cache time counts as still there.

## Warm reopen

An agent stopped while its session's cache may still hold (its idle stop, a crash, a host restart) reopens the session with the servers it opened with, not with the set as it is now (`agent::bot::opened_servers`, `context.servers.<bot>.<session>`). So a connector added since, an `.mcp.json` edited on disk or a server renamed to avoid a clash doesn't land on that reopen and break the cache.

- Kept are each server's name and Codync's own arguments, never a port or token. A project server's own command is read from its `.mcp.json` as it is then, since recording it could keep its secrets.
- When a server it opened with is gone by then, its tools change whatever is sent. That reopen takes the current set, which becomes the record.
- One whose cache is gone, or that a change is due for now, takes the current set too.
- A rebase forgets the record.

## Seeing it

PostHog: `warm_patch` for each patch that went out (`agent`, `kind`), `patches` on `turn_finished`, and the `reasons` of `rebase`. The upstream check's `warm-patch` scenario looks at the opening a real agent sends ([upstream agents](../../guides/test-stack/upstream-agents.md)).
