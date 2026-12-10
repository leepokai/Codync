# Grok Build

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| Ordinary turns do not emit standard `usage_update`; a turn's model call is reported in the vendor `_x.ai/session_notification` `response_completed`, and the window in model metadata `_meta.totalContextTokens` | `host/crates/agent/src/events/grok.rs` reads response completion as `Event::Usage` (never aggregate `turn_completed`); `host/crates/agent/src/acp/models.rs::session_context_window` reads only the current model's window | Not reported: no upstream issue opened; verified on 1.0.107 | Grok's ordinary turns emit standard end-of-turn `usage_update` with the window |
| Not a defect: Codync's MCP tools sit behind Grok's own `search_tool` / `use_tool`, not in the model's tool list by name, so the upstream check's `mcp` scenario (which calls `read_memory` by name or through some agents' own ways to their MCP tools, not this one yet) doesn't check the MCP path on Grok Build | none | none: its design | The upstream check calls MCP tools through `use_tool` (drop the `known` entry in `tools/agent-upstream/accepted.json` then) |
| On some Windows computers a Stop goes unanswered until the host's 15 s `CANCEL_GRACE` kill: in production (30 days to 2026-12-08) 8 of 74 stopped turns, all on Windows and all from two computers (5 of 6, 3 of 4), none of 47 on macOS and Linux. Not reproduced: against a scripted model it answers `session/cancel` at once on macOS while it streams, thinks, waits on a card, runs a command, waits on a background command or runs a subagent (1.0.107) | none: the host kills the agent after 15 s and reopens its session on the next turn. `stop_forced` now says what the turn was doing (`tool`, `streaming`, `silent_secs`) | Not reported: no reproduction yet | `stop_forced` stays at zero for it |
| Not every build answers ACP's extension name `_x.ai/billing`, and the 1.0.75 binary names `x.ai/billing` | `host/crates/agent/src/usage/grok.rs`: asks `x.ai/billing`, then `_x.ai/billing` | No issue opened: seen only in the binary's strings, with no login to run it | The oldest build we support answers one name |

## Fork

Checked 2026-11-15 for threads ([spikes](../archive/background-tasks-plan-2026-11-15.md#spikes)). `initialize` advertises no `sessionCapabilities.fork` (grok 1.0.77, `grok agent stdio`; it has `list`, `resume`, `close`). Nothing further was run: not signed in here (`session/new`: `Authentication required`), so a thread starts from a brief. Not a defect: the capability is optional.
