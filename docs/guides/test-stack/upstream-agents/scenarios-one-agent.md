---
description: Read when a scenario of Claude Code, Codex, Antigravity or Grok Build alone fails in agent-upstream.
---
# Scenarios of one agent

When a Stop passes, and what fails every check: [every agent's scenarios](scenarios.md).

## Antigravity and Grok Build

Antigravity runs as two entries: `agy` (`registry: false`, `server: cli`: the installed `agy acp`) and `antigravity-acp` (`server: registry`: `agents.mjs` `withOldCli` puts an `agy` 1.0.0 stub first on the `PATH`, so the host runs the registry build). An entry with a `server` gets a `server` row, which fails when the other server ran (the host's data folder has a downloaded build or not), and the check prints which one ran. Antigravity also runs `model` (the bot's model changed: the next request names it). Grok Build and Antigravity also run `stop-subagent` (Stop while a subagent of the turn runs the long command: the command ends with the turn) and `stop-waiting` (Stop while the agent waits on the long command it sent to the background, which may outlive the turn).

## Claude Code

What only its adapter does, each tied to a row or section of [claude-code.md](../../../upstream-agents/claude-code.md):

- `stop-hook` (Stop during a `UserPromptSubmit` hook, which the check's home has: the message must never reach the model)
- `stop-queued` (a second message handed into the running turn with `steer`, then Stop: it must never reach the model; other agents take a steered message differently, so only Claude Code runs it)
- `model` (the bot's model changed: the next request names it)
- `mode` (changed live to `bypassPermissions`: the next command asks nothing)
- `compaction` (`/compact`: a compaction notice and a next turn)
- `background` (a thread's command sent to the background is reported and then ends)
- `own-turn` (a command sent to the background in a bot's own chat ends: the turn Claude Code begins about it shows in the chat)
- `compact-beside` (a long chat left while such a command runs is compacted, the command goes on, and its end is answered from the summary)
- `peer` (a bot allowed the agent's own session messaging is woken by another bot's `SendMessage`: its turn shows in the chat)
- `commands` (a skill in the check's home is among the bot's commands)
- last, because the agent rests after it, `limit` (a 429 usage limit, with `CLAUDE_CODE_MAX_RETRIES=0`: the turn fails and the chat names the usage limit).

## Codex

- `mcp-approval` (its own approval of a user's MCP tool waits on a card, allowed and refused)
- `skill` (a skill in the check's home is among the bot's commands, and a message that opens with it reaches the model with the skill's body)
- `citations` (web citation markers in a reply, streamed in pieces, and in a `send_message`: neither shows in the chat)
- `test-host` (the host restarted as [a test's](../real-agents/test-host.md): Codex starts, and the model is offered Codync's MCP tools and none of its config's servers').
