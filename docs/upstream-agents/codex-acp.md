# Codex (codex-acp)

Upstream: [agentclientprotocol/codex-acp](https://github.com/agentclientprotocol/codex-acp). Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| Silently leaves out a requested MCP server whose name Codex's own config uses, even a disabled one, and says so only in a notice before the first turn | `host/crates/agent/src/mcp_names.rs` (`Agent::Codex`): reads the Codex config files and renames the clashing server `codync-<name>` (called from `host/src/agent/bot/session.rs`); `host/src/agent/bot/tool_entry.rs` tracks the new names | Codync #217 | Requested servers override the config, or codex-acp returns an error |
| `/compact` ignores its instructions | `host/src/agent/bot/session.rs`: `CODEX_CONFIG={"compact_prompt": KEEP}` | none | `/compact <text>` uses the text |
| Sets no tool timeout for Codync's servers, so Codex's 300 s default drops a call without telling the server | `host/src/chat/manage.rs`: `APPROVAL_TIMEOUT` is 270 s; `request_decision` returns unanswered at 270 s and keeps its card open (`chat::decision`) | none | A per-server timeout, or Codex sends `notifications/cancelled` |
| Sends 429s and overloads as reply text, not as errors | **Not patched**: only `usageLimitExceeded` moves a Codex bot to its fallback ([agent fallbacks](../features/agent-fallback.md)) | [#647](https://github.com/agentclientprotocol/codex-acp/issues/647) | When fixed, map the new categories in `host/src/agent/fallback/reason.rs` |
| Starts each MCP server in a process group of its own, so killing the agent's group left them running under PPID 1 | `host/crates/agent/src/process.rs`: the agent leads a session of its own (`own_tree`), and stopping it ends every group in that session (`end_groups` in `process_unix.rs`) | none: a program may lead a group of its own | Keep: it also covers any MCP server that does the same |
| Keeps a closed session's MCP servers until the agent stops | Nothing beyond the idle stop in `host/src/agent/bot/lifecycle.rs` ([conversation runtime](../architecture/conversation-runtime.md)) | none | Upstream fix: nothing to delete |
| Never closes the thread it titles each new session in, so that thread's MCP servers stay up until the agent stops | Nothing beyond the idle stop in `host/src/agent/bot/lifecycle.rs` ([conversation runtime](../architecture/conversation-runtime.md)) | [#628](https://github.com/agentclientprotocol/codex-acp/issues/628) | Upstream fix: nothing to delete |
| `session/new` can't start an ephemeral thread (codex-acp keeps those for its own titles), so a background job's session (dreaming, naming, call titles) is saved like a chat and lists in the user's Codex and ChatGPT history (Codync #346) | `host/src/chat/oneshot.rs`: `session/delete` when the job ends, which codex-acp turns into `thread/archive`: the thread leaves the history, its rollout file stays under `~/.codex/sessions` | none: ACP has no ephemeral option on `session/new` for codex-acp to take | `session/new` takes an ephemeral option: start the job's session with it and drop the delete |
| Drops a message it took into a running turn (`_session/steering` answered `injected`) when it then ends that turn on its own, as it does when the user refuses a card: the message reads as sent and is never answered (found 2026-11-21, codex-acp on 6.2 Sol) | `host/src/agent/bot/steer.rs`: `requeue_unheard` puts a message the agent wrote nothing after back first in line when its turn ends `cancelled` without a Stop. Still lost: one whose card came from the step already under way when it joined (text or a tool call after it counts as the agent's word on it; ACP doesn't say which step read it) | none | Codex keeps steered input across a turn it ends itself |
| The Codex CLI deletes the current credentials as soon as a new sign-in starts | `host/src/agent/term/mod.rs`: no Login step while signed in | none | The CLI keeps them until the new login succeeds |

## Fork

Checked 2026-11-15 for threads ([spikes](../archive/background-tasks-plan-2026-11-15.md#spikes)). codex-acp 2.6.0 on Codex CLI 0.167.0 (`npx -y @agentclientprotocol/codex-acp@2.6.0`, model `gpt-6.1-sol`) advertises `sessionCapabilities.fork: {}`, which the host reads (`host/crates/agent/src/acp/capabilities.rs`). `session/fork` from a second process, right after the first one's turn and while it still held the session, returned a new session that knew the chat; the original never saw what the fork was told after. No history is replayed. The fork's first turn read 7,168 of 25,728 input tokens from the cache (the chat's one turn before it had written none yet); its second read 25,600 of 25,751. Through the host (2026-11-16, an isolated host on the default login, two agents at once): a bot added two tasks, both threads began with `start: fork` with Codync's MCP servers and instructions, the chat answered in between, and both reports came back.

## Prompt cache across a reopen

Measured on Codync Dev's turns (2026-12-03, one small test bot, October, hosts 2.22–2.25): 6 of 6 first turns after
the agent restarted and reopened its session, 4–107 minutes after the previous turn, read the cache (48k–141k read,
380–1,231 uncached), and one 345 minutes later too; 768 and 1,501 minutes later were cold. Consistent with a resume
that keeps the prefix, but too few and too small to build on: `Adapter::resume_reads_cache` stays off for Codex
([idle stop and the prompt cache](../plans/idle-and-prompt-cache.md)).

## Read only (plan threads)

Checked 2026-12-05 (`hold: mode`): no logged-in Codex on the test computer, so no ACP turn ran. `codex sandbox` with
`-c sandbox_mode="read-only"` blocked writes at the OS level; a plan thread starts with that config and the `read-only`
mode. An approval it asks to run a command outside the sandbox goes through the host's gate (only read-only commands
pass).
