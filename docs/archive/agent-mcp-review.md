---
description: Read before changing how a bot shows the limits of its agent MCP switch, or reviewing the design for issue 638.
status: built
updated: 2026-12-30
---

# Review the agent MCP switch

**Now:** [Agent MCP settings](../features/marketplace/agent-mcp.md) explain the selected agent's limitations on all four clients.

## Goal

Someone setting up two bots can keep account tools on one, ask the other agent to skip them, and tell
whether a fallback might still load them. Each bot keeps its own selection of Codync connectors.

## Decided

- 2026-12-30: Give each bot its own preference and keep existing behavior by default. Why: one bot may need an account that another should leave alone.
- 2026-12-30: Apply only the agent's supported launch options. Why: editing shared files would change unrelated bots and sessions.
- 2026-12-30: Keep one switch next to Connectors and skills. Why: agents cannot consistently control individual sources.
- 2026-12-30: Show the selected agent's limits only when off and refresh the hint when the agent changes. Why: a fallback can load tools the previous agent skipped.

## Parts

| Part | State | Pull request |
|---|---|---|
| Save a preference, apply it on launch and show a switch on all four clients | built | #1835 |
| Show the agent’s limits when the switch is off | built | `77c0a9eb6` |

## Open decisions

None.

## Not doing

- Per-server selection needs stable server identities across accounts and sources. Review it separately.
- A live tool list needs evidence from the running session. The configuration inventory cannot supply that evidence.
- The preference cannot guarantee account isolation or predict a token saving.

## Try the explanation

The switch in [the current implementation](../features/marketplace/agent-mcp.md) has a general hint when on. The
interactive design adds an example of the next turn and a simulated fallback. Neither is a new product control.

1. Pick a coding bot with Claude Code and turn off **Use the agent's MCP servers**. The hint should say that
   account connectors are skipped. Keep its Codync connector selected. Check that a second bot remains on.
2. Change the example to Codex. Explain that disabling plugins also affects their other features. With
   Copilot, explain that plugins can still provide servers. With an agent that has no selective option,
   keep the preference and explain that the agent may load all its own servers.
3. Restore the preference. Show that the agent uses its normal settings, without claiming that a server
   started successfully.

## Implementation and acceptance

The host describes support for the selected agent using the [agent matrix](../features/codync-agent.md#the-agents-own-mcp-servers).
Clients render the explanation beside the same switch. An older host without support information keeps
the general hint. A host without the preference gets no switch. Preserve the current field on older client edits.

Check desktop, iOS, Android and terminal layouts in both themes. Exercise a normal turn, a thread, side
question, routine, group and fallback. A running turn finishes with its existing tools. The next launch
uses the saved value. A new managed bot inherits the starting value. Changing a workflow starter invalidates
old bindings and stops active private steps. Confirm the linked project tools and Codync connectors stay
independent. Collect no account names, server lists or credentials in analytics.
