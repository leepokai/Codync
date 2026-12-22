# Codex

Codync drives Codex through its own adapter (`codync-host agent-native codex`,
[native adapters](../architecture/native-adapters.md)): `codex app-server` (protocol v2), one process per session. Rows
here are Codex's own behavior; the adapter is ours, so a defect of the adapter is fixed in it, not listed. Rules:
[README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| A Stop while a shell command runs ends the turn at once (`turn/completed` `interrupted`), but not the command: Codex starts each command in a session of its own and leaves it running, with no `item/completed` for it, until Codex exits (codex-cli 0.167.0 and 0.174.0, the upstream check's `stop-tool`, 2026-12-08). The app-server protocol has no way to end it (`command/exec/terminate` only ends the client's own `command/exec`) | `host/crates/agent/src/native/codex/session.rs` (`end_stopped_commands`): once a stopped turn ends, the adapter ends every session of its own that Codex started during that turn, each group in it (`end_sessions_under` in `process_unix.rs`, anywhere under Codex, a launcher in between too); commands an earlier turn left running are kept, and so are its MCP servers, which stay in Codex's session. Unix only: on Windows Codex's commands are untested | [openai/codex#42717](https://github.com/openai/codex/issues/42717), [#64751](https://github.com/openai/codex/issues/64751) | Codex ends the command on `turn/interrupt` (the check's `stop-tool` passes without the patch) |
| Silently left out a requested MCP server whose name Codex's own config uses, even a disabled one, and says so only in a notice before the first turn | `host/crates/agent/src/mcp_names.rs` (`Agent::Codex`): reads the Codex config files and renames the clashing server `codync-<name>` (called from `host/src/agent/bot/session.rs`); `host/src/agent/bot/tool_entry.rs` tracks the new names | Codync #217 | Seen with codex-acp. Codync's adapter passes each server as a `mcp_servers.<name>` config override, which replaces the config's own: once a test confirms it, drop the rename |
| Not a defect: it applies a thread's `config` overrides in no set order, so an `mcp_servers` table among them can replace the `mcp_servers.<name>` ones beside it | `host/crates/agent/src/native/codex/session.rs` (`add_servers`): where `CODEX_CONFIG` has an `mcp_servers` table, as on [a test's host](../guides/test-stack.md#what-a-real-agent-on-a-test-host-reaches), Codync's servers go in that table | none: a JSON object has no order | Keep |
| Its models cite web pages with markers of their own (U+E200 `cite` U+E202 `turn0search0` U+E201), in the reply and in an MCP tool's arguments, which `app-server` passes on as they are, in `agentMessage` text with no link or annotation beside them (read in `rust-v0.179.0`) | `host/crates/agent/src/native/codex/citations.rs`: a marker becomes links to the pages the session's searches named, or goes ([web citations](../features/chat-messages.md#web-citations-from-codex)) | Codync #782 | `app-server` resolves them, or sends them as annotations |
| `/compact` takes no instructions (`thread/compact/start` has only the thread) | `host/src/agent/bot/launch.rs` (`codex_config`): `CODEX_CONFIG={"compact_prompt": keep_list()}` (`chat::context::keep_list`, the same keep-list as Claude's `/compact` and the opening), which the adapter passes as config | none | Compaction takes instructions |
| Sets no tool timeout for Codync's servers, so Codex's 300 s default drops a call without telling the server | `host/src/chat/manage.rs`: `APPROVAL_TIMEOUT` is 270 s (approval cards); `request_decision` and `ask_chat` return at once and never wait | none | A per-server timeout, or Codex sends `notifications/cancelled` |
| Sent 429s and overloads as reply text, not as errors (codex-acp; not re-checked since the adapter reads `turn/completed`'s `codexErrorInfo`) | **Not patched**: only `usageLimitExceeded` moves a Codex bot to its fallback ([agent fallbacks](../features/agent-fallback.md)) | [#647](https://github.com/agentclientprotocol/codex-acp/issues/647) | When fixed, map the new categories in `host/src/agent/fallback/reason.rs` |
| Starts each MCP server in a process group of its own, so killing the agent's group left them running under PPID 1 | `host/crates/agent/src/process.rs`: the agent leads a session of its own (`own_tree`), and stopping it ends every group in that session (`end_groups` in `process_unix.rs`) | none: a program may lead a group of its own | Keep: it also covers any MCP server that does the same |
| Exits without ending what it started itself: a `git ls-remote` whose server didn't answer outlived `app-server` (the upstream check's `resume`, 2026-12) | `host/crates/agent/src/process.rs` (`stop_nested`): the adapter ends what is left in Codex's session before the host would kill the adapter ([stopping](../architecture/native-adapters.md#stopping)) | none: a program may leave a child running | Keep: it also covers anything else Codex leaves in its session |
| `session/new` can't start an ephemeral thread (ACP has no ephemeral option), so a background job's session (dreaming, naming, call titles) is saved like a chat and lists in the user's Codex and ChatGPT history (Codync #346) | `host/src/chat/oneshot.rs`: `session/delete` when the job ends, which the adapter turns into `thread/archive`: the thread leaves the history, its rollout file stays under `~/.codex/sessions` | none: ACP has no ephemeral option on `session/new` | `session/new` takes an ephemeral option: start the job's session with it and drop the delete |
| Drops a message it took into a running turn (`_session/steering` answered `injected`) when it then ends that turn on its own, as it does when the user refuses a card: the message reads as sent and is never answered (found 2026-11-21 with codex-acp on 6.2 Sol; the adapter now steers with `turn/steer` and hasn't been re-checked) | `host/src/agent/bot/steer.rs`: `requeue_unheard` puts a message the agent wrote nothing after back first in line when its turn ends `cancelled` without a Stop. Still lost: one whose card came from the step already under way when it joined (text or a tool call after it counts as the agent's word on it; ACP doesn't say which step read it) | none | Codex keeps steered input across a turn it ends itself |
| The Codex CLI deletes the current credentials as soon as a new sign-in starts | `host/src/agent/term/mod.rs`: no Login step while signed in | none | The CLI keeps them until the new login succeeds |
| `codex login status` says "Not logged in" (exit 1) when Codex runs on a `model_provider` that needs no OpenAI login (a local model like `ollama`, a gateway keyed by its `env_key`), so a login check built on it stopped those users before their first message (2.58.1 release check). An `OPENAI_API_KEY` / `CODEX_API_KEY` in the environment doesn't sign Codex in: `app-server` sends no key with it (codex-cli 0.167.0) | `host/crates/agent/src/backends/codex_login.rs`: the adapter and the host's Codex `SignInCheck` ask `app-server` `account/read` (an account, or `requiresOpenaiAuth: false`, counts as signed in) and fall back to `login status` only when it doesn't answer | none | `login status` counts providers that need no login: check it with `account/read` instead and drop the app-server start |

## Fork

Checked 2026-11-15 for threads ([spikes](../archive/background-tasks-plan-2026-11-15.md#spikes)). Through codex-acp 2.6.0 on Codex CLI 0.167.0 (model `gpt-6.1-sol`); Codync's adapter advertises `sessionCapabilities.fork: {}` too and forks with `thread/fork`, which the host reads (`host/crates/agent/src/acp/capabilities.rs`). `session/fork` from a second process, right after the first one's turn and while it still held the session, returned a new session that knew the chat; the original never saw what the fork was told after. No history is replayed. The fork's first turn read 7,168 of 25,728 input tokens from the cache (the chat's one turn before it had written none yet); its second read 25,600 of 25,751. Through the host (2026-11-16, an isolated host on the default login, two agents at once): a bot added two tasks, both threads began with `start: fork` with Codync's MCP servers and instructions, the chat answered in between, and both reports came back.

Checked again 2026-12-11 for [two bots' conversations](../features/bot-collaboration.md#how-a-conversations-session-begins)
(codex-cli 0.167.0, Codync's adapter): `session/fork` while the source ran a shell command returned a session that
knew what had been said, the source's turn finished as usual and never saw what the fork was told. No history is
replayed.

## Prompt cache across a reopen

Measured on Codync Dev's turns (2026-12-03, one small test bot, October, hosts 2.22–2.25): 6 of 6 first turns after
the agent restarted and reopened its session, 4–107 minutes after the previous turn, read the cache (48k–141k read,
380–1,231 uncached), and one 345 minutes later too; 768 and 1,501 minutes later were cold. Consistent with a resume
that keeps the prefix, but too few and too small to build on: `Adapter::resume_reads_cache` stays off for Codex
([idle stop and the prompt cache](../plans/idle-and-prompt-cache.md)).

## Opening mode and questions

Checked 2026-12-13 on codex-cli 0.177.4 (`app-server`, a fresh `CODEX_HOME`): `thread/start` without
`approvalPolicy`, `approvalsReviewer` or `sandbox` answers with the mode Codex's own config gives the thread:
`on-request`, reviewer `user`, `readOnly` in a folder the config doesn't trust and `workspaceWrite` in one it does
(Codex's Default); with `approvalsReviewer: "auto_review"` it is Auto review. The adapter sends none of the three, so a
session opens in Codex's own mode and the host switches it to the bot's (`session/set_config_option`, sent with the
next `turn/start`). `item/tool/requestUserInput` (where Codex offers the tool; outside Plan mode only with
the `default_mode_request_user_input` feature) has 1 to 3 questions, each with options; the tool tells the model to go on with its best judgment when the
answers come back empty, which is what Codex gets for the questions the user left unanswered.
The upstream check's `question` scenario (codex only) asks one through a real Codex and checks the option pressed on the card reaches the model.
Its `opening-mode` scenario checks from what Codex tells the model that a bot on Ask me works in Read-only in an
untrusted folder and in Codex's Default in a trusted one, and a bot on Auto in Auto review.
