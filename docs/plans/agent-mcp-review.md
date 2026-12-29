---
description: Read before changing how a bot shows the limits of its agent MCP switch, or reviewing the design for issue 638.
status: building
updated: 2026-12-30
---

# Review the agent MCP switch

## Goal

Someone setting up two bots can keep account tools on one, ask the other agent to skip them, and tell
whether a fallback might still load them. Each bot keeps its own selection of Codync connectors.

## Decided

- 2026-12-30: Give each bot its own preference and keep existing behavior by default. Why: one bot may need an account that another should leave alone.
- 2026-12-30: Apply only the agent's supported launch options. Why: editing shared files would change unrelated bots and sessions.

## Parts

| Part | State | Pull request |
|---|---|---|
| Save a preference, apply it on launch and show a switch on all four clients | built | #1835 |
| Confirm the control and how to explain partial support on agent changes | open | |

## Open decisions

- Keep one switch beside Connectors and skills, or show separate controls? Recommended: keep one because most agents do not offer independent controls for every source.
- Should the form name the active agent's limits? Recommended: add one sentence under the switch when off because a fallback can restore tools the previous agent skipped.

## Not doing

- Per-server selection needs stable server identities across accounts and sources. Review it separately.
- A live tool list needs evidence from the running session. The configuration inventory cannot supply that evidence.
- The preference cannot guarantee account isolation or predict a token saving.

## Try the proposed explanation

The switch in [the current implementation](../features/marketplace/agent-mcp.md) has a general hint. The
interactive design adds an example of the next turn and a simulated fallback. Neither is a new product control.

1. Pick a coding bot with Claude Code and turn off **Use the agent's MCP servers**. The hint should say that
   account connectors are skipped. Keep its Codync connector selected. Check that a second bot remains on.
2. Change the example to Codex. Explain that disabling plugins also affects their other features. With
   Copilot, explain that plugins can still provide servers. With an agent that has no selective option,
   keep the preference and explain that the agent may load all its own servers.
3. Restore the preference. Show that the agent uses its normal settings, without claiming that a server
   started successfully.

## Implementation and acceptance if approved

Have the host describe support for the active agent using the [agent matrix](../features/codync-agent.md#the-agents-own-mcp-servers).
Clients render the explanation beside the same switch. An older host without support information keeps
the general hint. A host without the preference gets no switch. Preserve the current field on older client edits.

Check desktop, iOS, Android and terminal layouts in both themes. Exercise a normal turn, a thread, side
question, routine, group and fallback. A running turn finishes with its existing tools. The next launch
uses the saved value. A new managed bot inherits the starting value. Changing a workflow starter invalidates
old bindings and stops active private steps. Confirm the linked project tools and Codync connectors stay
independent. Collect no account names, server lists or credentials in analytics.
