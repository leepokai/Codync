---
description: Read when a bot on Grok Build misbehaves, or before you change or drop what Codync works around in it.
---

# Grok Build

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| Not a defect: Codync's MCP tools sit behind Grok's own `search_tool` / `use_tool`, not in the model's tool list by name, so the upstream check's `mcp` and `plan` scenarios (which call `read_memory` and `save_plan` by name or through some agents' own ways to their MCP tools, not this one yet) don't check the MCP path on Grok Build (`plan` still checks that the sandbox refuses the write) | none | none: its design | The upstream check calls MCP tools through `use_tool` (drop the `known` entries in `tools/agent-upstream/accepted.json` then) |
| On some Windows computers a Stop goes unanswered until the host's 15 s `CANCEL_GRACE` kill: in production (30 days to 2026-12-08) 8 of 74 stopped turns, all on Windows and all from two computers (5 of 6, 3 of 4), none of 47 on macOS and Linux. Not reproduced: against a scripted model it answers `session/cancel` at once on macOS while it streams, thinks, waits on a card, runs a command, waits on a background command or runs a subagent (1.0.107) | none: the host kills the agent after 15 s and reopens its session on the next turn. `stop_forced` now says what the turn was doing (`tool`, `streaming`, `silent_secs`) | Not reported: no reproduction yet | `stop_forced` stays at zero for it |
| A turn may never begin: `grok agent stdio` 1.0.122 on Windows, its session open with Codync's nine MCP servers, sent nothing for 40 s after the prompt, where it answered in 2 to 9 s with six servers or fewer (a user's measurement, #1793, 2026-12-31; the cause isn't known, and it wasn't reproduced here) | None of its own: a turn whose agent says nothing gets [a card with the ways out](../features/chat-messages/silent-turns.md) after 15 minutes | Not reported: no reproduction yet | `turn_went_silent` stays at zero for it |
| Not every build answers ACP's extension name `_x.ai/billing`, and the 1.0.75 binary names `x.ai/billing`; 1.0.117 answers `x.ai/billing` with "Method not found" and only `_x.ai/billing`, which on an API key or signed out refuses with ACP's "Authentication required (Authentication required to fetch billing data)" (upstream check, 2026-12-18) | `host/crates/agent/src/usage/grok.rs`: asks `x.ai/billing`, then `_x.ai/billing`; a sign-in refusal of either is a skipped reading (`signed_out`), not a failed `prompt` | No issue opened: seen only in the binary's strings, with no login to run it | The oldest build we support answers one name |

## Fork

Checked 2026-11-15 for threads ([spikes](../archive/background-tasks-plan-2026-11-15.md#spikes)). `initialize` advertises no `sessionCapabilities.fork` (grok 1.0.77, `grok agent stdio`; it has `list`, `resume`, `close`). Nothing further was run: not signed in here (`session/new`: `Authentication required`), so a thread starts from a brief. Not a defect: the capability is optional.
