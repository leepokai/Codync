---
description: Read when changing which MCP servers an agent loads for a bot, including inheritance and fallback.
---

# A bot's agent MCP setting

**Use the agent's MCP servers** in bot settings controls what the agent loads itself. The inventory in Marketplace still
describes the login, not the tools a running session has. The bot field `harnessMcp` defaults to true when absent.
Older clients omit it on edits. New clients omit the switch when the host doesn't send it. A bot created by a
manager inherits the manager's value at creation. A change invalidates a pending creation based on the old value.

When the switch is off, the form shows the selected agent's limitation from `backends[].agentMcpOffHint`.
Changing the selection also changes the translated note. A host without that field keeps the general note.
This describes launch behavior, not the live server list. The existing `bot_updated` signal covers changes
to this preference. Rendering or translating a hint sends no event.

The host applies the [agent-specific switches](../codync-agent.md#the-agents-own-mcp-servers) at launch to the active
agent on each fallback attempt. Chat, threads, routines and group conversations use the actor. Side questions and
background jobs use the one-shot launcher. A running turn finishes, then the next turn reopens the process even
with a warm cache. Previously shared messages remain in context. Codync tools, selected connectors and servers
passed from a linked project are separate. Test hosts still suppress the user's servers by default.

A private workflow step inherits its starter's choice. Changing the choice invalidates that binding and ends
active private steps. Existing bindings keep their fingerprint while the default stays on. Named steps use
their own bot's settings.

The switch requests a smaller tool set. It cannot guarantee isolation or a token saving. A server outside the
files the host reads may remain. Codex turns off plugins as a whole. Agents without a supported override may
ignore the preference. Per-server selection would need stable identities by agent, login and source and a way
to distinguish a discovered server from one actually running. No such selection is sent today.
The `bot_updated` event records the changed boolean only, never the server list.
