---
description: Read when the protocol itself leaves something open, whatever the agent, and the host has to cover it.
---

# Gaps in ACP itself

Not one agent's bug: the protocol leaves these open, and the host covers them for every agent. Rules:
[README](README.md).

- No way to tell that work a turn started still runs once the turn ended (a background shell, a CI watch): a thread
  whose turn ends normally while something its agent runs detached (a session of its own, not listening) stays in
  the `background` phase, and the host looks every 15 s whether it still runs, then asks for the report
  ([work](../features/work.md#background-work-left-running), #634; `host/src/agent/bot/background_work.rs`). What runs in the agent's own session isn't seen. Claude's adapter
  reports its background work through its `asyncTasks` extension instead
  ([Claude Code](claude-code/background-work.md)), so a Claude thread isn't checked this way.
- No structured MCP server and tool name on a tool call: `host/src/agent/bot/tool_entry.rs` parses titles (`mcp__x__y`, `mcp.x.y`).
- Every adapter names its error category differently (`errorKind`, `category`, `codexErrorInfo`, `errorName`): `host/crates/agent/src/acp.rs`.
  Hermes, Cursor and others name none and pass on the provider's words alone, so a bot stayed on an agent whose provider
  was out of quota or down ([#1793](https://github.com/leepokai/Codync/issues/1793)):
  `host/crates/agent/src/acp/failure_words.rs` [reads them](../features/agent-fallback/error-words.md).
- Agents that ignore `session/cancel` are killed after 15 s; one that leaves a request of a turn's start unanswered (a
  session's opening, its model, options or mode) after 3 min; an old CLI that hangs on `initialize` gets 20 s when
  another way to start it is left (`host/src/agent/bot/mod.rs`, `host/src/agent/bot/opening.rs`).
- No sign of life while a prompt runs: an agent that hangs, or whose provider is down, looks like one that thinks.
  Once nothing has come for long, a card says so and offers ways out; silence alone never ends a turn
  ([silent turns](../features/chat-messages/silent-turns.md),
  [#1793](https://github.com/leepokai/Codync/issues/1793); `host/src/agent/bot/silence.rs`).
- An agent may ask the user something before it answers a request the host waits on, with no prompt running (Hermes
  before a switch of model): it is a card, and the start goes on with the answer
  ([a turn's start](../features/chat-messages/turn-start.md)).
- Agents that send no `compaction_update`: a drop in context use by more than half stands in for one, and a stream's
  provisional zero (reported before the model answers) is not a reading at all (`host/src/agent/bot/compaction.rs`).
- No request to compact a session (only the `usage_update` and `compaction_update` notifications): the host prompts
  the compaction command the agent lists (`compact`, `compress`, `summarize`) and rolls over into a fresh
  conversation for an agent that lists none (`host/crates/agent/src/compaction.rs`, `host/src/agent/bot/compaction.rs`;
  [compaction](../design/bot-memory.md#compaction)).
- Mode ids have no fixed meaning: Auto is found by id or name, and Goose's `auto` (approves everything) is hidden
  (`host/crates/agent/src/modes.rs`).
- No way in ACP v1 to hand a running turn another message: *Send now* uses the agents' own `_session/steering`
  (advertised in the top-level `_meta.steering.supported`; claude-acp, codex-acp, omp) with `idleBehavior:
  "promptRequired"`, and stops the turn for agents without it (`host/src/agent/bot/steer.rs`). Move to the standard
  once ACP v2's prompts during active work and the `delivery` RFD
  ([agent-client-protocol#1261](https://github.com/agentclientprotocol/agent-client-protocol/pull/1261)) are stable.

## Fork

`session/fork` is [unstable in ACP](https://agentclientprotocol.com/rfds/session-fork) (behind
`unstable_session_fork`); an agent may refuse it while the source is working. Codync forks only an agent that offers
`sessionCapabilities.fork`, and starts a new session when the request fails. Checked 2026-12-11 with each CLI's
`initialize`:

| Agent | Offers fork | Live fork, source mid-turn |
| --- | --- | --- |
| Claude Code 2.1.340 ([Codync's adapter](claude-code.md#fork)) | yes | works |
| Codex 0.167.0 ([Codync's adapter](codex.md#fork)) | yes | works |
| OpenCode 1.19.5 ([notes](opencode.md#fork)) | yes | works |
| Cursor CLI 2026.10.22 | no | — |
| GitHub Copilot CLI 1.0.116 | no | — |
| Gemini CLI 0.73.0 | no | — |
| Grok Build 1.0.77 | no | — |

The other agents weren't checked; the host reads the capability from whatever they report.
