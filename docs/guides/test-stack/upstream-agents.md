---
description: Read when `agent-upstream` fails, before you run it or add an agent or a scenario, or when you ask what a scenario checks.
---

# Upstream agents

Every computer running Codync takes an adapter's new [ACP registry](https://agentclientprotocol.com/registry) version within a day (`registry.rs` refreshes it daily), so a daily CI job (`.github/workflows/agent-upstream.yml`) runs scripted scenarios on each agent in [`tools/agent-upstream/accepted.json`](../../../tools/agent-upstream/accepted.json): each registry adapter whose version moved, and every day each agent Codync runs from its own CLI (`registry: false`). Each runs in a real host built from the branch, with the agent's latest CLI, new bots on that agent in its asking mode, and `codync-host send --wait`.

The adapter is the real one the host installs (an archive, or an npm package installed once into its build folder; for Claude Code and Codex, Codync's own in the host binary, [native adapters](../../architecture/native-adapters.md)); only the model is a stand-in, an [aimock](https://www.npmjs.com/package/@copilotkit/aimock) server on the runner speaking the provider's own API (Anthropic Messages, OpenAI Responses and Chat Completions, Gemini), on an API key in a home of the check's own, so no login or token is used. The agents start as they do on a user's computer, with the MCP servers of their own config too (`CODYNC_USER_MCP_SERVERS=on`), which is the check's own there.

Each agent gets one host and each scenario (`scenarios.mjs`) a new bot in it, driven through `driver.mjs`; a first message to a bot of its own (15 minutes at most) has the host download the agent's build before any scenario, so a slow download doesn't count against a scenario's time limit; `model.mjs` is the scripted model, which answers by the mark a scenario's message starts with (`CODYNC-<NAME>`). `agents.mjs` points each agent at the mock and makes its shell tool ask first where it wouldn't by itself (a pi extension, an OpenCode `permission`, a Hermes hook).

Each check runs its host with `CODYNC_AGENT_SHIMS=off`, so its agents stay its children ([agent shim](../../architecture/agent-shim.md)), and ends by stopping the host: no agent process may outlive it, except a daemon an agent detaches on purpose and shares with its other clients, which its [upstream page](../../upstream-agents/README.md) lists (Hermes's `gateway run --idle-exit`, omp's `__omp_worker_daemon`, Cline's `--cline-hub-daemon`).

## Contents

- [Scenarios every agent runs](#scenarios-every-agent-runs)
- [Scenarios only some agents run](#scenarios-only-some-agents-run)
- [Scenarios of one agent](#scenarios-of-one-agent)
- [Accepted versions and known failures](#accepted-versions-and-known-failures)
- [Running the upstream check](#running-the-upstream-check)
- [A failing scheduled run](#a-failing-scheduled-run)
- [Registry builds on Linux and Windows](#registry-builds-on-linux-and-windows)

## Scenarios every agent runs

Every agent runs:

| Scenario | Passes when |
| --- | --- |
| `workflow` | Claude Code and the host return the same result for pipeline arguments, a failed parallel branch, JSON input and available JavaScript globals. The model is scripted. |
| `turn` | `printf beta > notes.txt` through the agent's own shell tool: the tool call is in the transcript, its permission card was answered, the file reads `beta`, and the reply came after the command's result reached the model |
| `call` | two replies on a voice call in Speech mode, streamed in pieces: both stay the call's, so neither shows in the chat |
| `deny` | the card refused: the file still reads `alpha` and the turn ends |
| `stop-tool` | Stop while the approved command (two minutes of `perl`) runs: the command ends with the turn |
| `stop-asking` | Stop while the command's permission card waits for the user |
| `stop-thinking` | Stop while the model's request is out and nothing has come back yet (25 s before its first chunk) |
| `stop-stream` | Stop while the model streams a long answer (aimock's per-chunk `latency`) |
| `stop-early` | Stop right after the message, before the agent may have read it |
| `mcp` | the model reads the bot's MEMORY.md with `read_memory` (Codync's own MCP server) and gets its content back, shown as Codync's own tool: by name where the agent lists it, else through the agent's own way to its MCP tools (OpenCode's Code Mode `execute`, Hermes's `tool_search` / `tool_call`, oh-my-pi's `xd://` devices or `eval` session tools; Grok's `use_tool` and Antigravity's `call_mcp_tool` aren't followed yet) |
| `resume` | after the host restarts, the agent's next request still holds the earlier turn: its session was loaded again, not started over |

A Stop passes when the turn ends `cancelled` within 8 s (past it, the host's 15 s `CANCEL_GRACE` kill ended it, not the agent), the bot is idle, and its next turn answers. Every check also fails when an agent process outlives the stopped host, at the end or at `resume`'s restart.

## Scenarios only some agents run

| Scenario | Passes when |
| --- | --- |
| `cache-time` | only on the agents that tell how long the provider keeps what a turn wrote to its prompt cache (`reports` in [`prompt_caches.json`](../../../host/crates/memory/src/prompt_caches.json): Claude Code and Copilot, which says it of Anthropic's answers only, so its bot runs on that wire here alone): the model's answer says it was an hour, and the chat's recommended time to compact names the agent for that hour ([prompt caches](../../reference/prompt-caches.md)) |
| `compact-command` | only on the agents that take the scripted model's summary of so short a chat (Claude Code, Codex, Copilot, Antigravity, oh-my-pi, Qwen Code, Kilo, goose, Kimi Code): the model takes five seconds over the summary their own compact command asks for, the message sent meanwhile is answered from it, and the chat says once that it was summarized. An agent whose command ended before that would be stopped and go on in its old conversation, as [Kimi Code](../../upstream-agents/kimi-code.md) did |
| `mode-switch` | on every agent whose modes differ on the scripted command (a file its own tool writes, on Antigravity, goose, Hermes, oh-my-pi and OpenCode): with another mode picked while a turn runs, the turn's next command does what the host says of it, the new mode's when it is in effect, the old one's when it waits (but for Codex's Auto review to Default, which waits at first: its next command, a step later, already asks); and *Stop and apply now* goes on in the one that waits ([which agents take one](../../features/mode-switch.md#agents)) |
| `goal` | Runs first because compaction on another bot can start a memory request to the same model. On the agents that go on towards a goal of the session's by themselves or in one long prompt (Codex, Copilot, DeepSeek Harness, Kilo, OpenCode, Qwen Code): the bot reads as working while it does, Stop leaves it idle, the model then gets no more requests, and the next message is answered. So does a Stop pressed between two rounds, as the first one's answer is in (on Qwen Code, which begins the next in that moment, as the model is asked for it), on all of them but Copilot, whose rounds are one turn ([own turns](../../features/chat-messages/own-turns.md)). A message sent while the goal goes on is answered between two rounds, on all but Copilot and OpenCode, where it waits for the goal's end |
| `usage` | only on Antigravity and Grok Build: the bot's usage reading, on the check's mock key (no plan login), ends with no `usage_read_failed` for the agent anywhere in the host's log (signed out or on an API key is a skipped reading; a cached earlier failure counts too); its detail keeps the reader's log lines. Not on Copilot, whose reader never reaches the quota request in the check: its unit tests cover the refusal |
| `project` | only on Claude Code, Antigravity and OpenCode, which take folders besides their own: a bot's project holds instructions and a skill, and neither is in any request to the model until the user has the project's [agent settings](../../features/project-agent-settings.md) on; then both are. Its files are read without a card whatever the answer on Claude Code, and once they are on, on the others ([how each gets a project](../../features/bot-workspaces.md#task-execution)) |
| `providers` | only on OpenCode, on the same providers: the model list puts each provider's models under its name ([models of several providers](../../features/marketplace.md#models-of-several-providers)) |
| `script-approval` | only on OpenCode: each call a Code Mode script makes has a card of its own, which says the call or that OpenCode doesn't, its answer counts for that call alone, and *Always allow* of an MCP tool still asks before a shell command; with `full_codemode` off and on ([what OpenCode sends](../../upstream-agents/opencode.md#code-mode-approvals)) |
| `provider-auth` | only on OpenCode, whose config has a second provider the mock refuses with a 401: that bot's failure names the provider, with no sign-in card, the login doesn't rest, and a bot on the other provider answers. It gets the key its config writes, so its failure doesn't name the variable on its `env` list. Three more have their key (as `{env:NAME}`, or on that list) or their address in a variable nobody sets: their failures name it |
| `provider-limit` | only on OpenCode, whose config has a third provider the mock answers with a used-up quota (429): the bot's fallback, the first provider's model on the same login, answers in the same session, the chat's line says `usageLimit`, and the used-up model rests, not its login ([OpenCode's providers](../../features/agent-fallback/opencode-limits.md)) |
| `project-provider` | only on OpenCode, with a provider that only a project's own `opencode.jsonc` sets up: the chat of a bot on its model says which project has it, and runs on it once the chat uses the project's [agent settings](../../features/project-agent-settings.md) |
| `limit-fallback` | only on Antigravity: its quota runs out, worded as Google does ("Individual quota reached … Resets in 3h50m12s"), and the bot's fallback (Gemini CLI on the same mock) answers instead; the chat's line says why, Antigravity rests until that reset and no reply holds the warning. Run on this computer, it needs Gemini CLI installed too: without it the host downloads its registry build |
| `real-turn` | only on a `real` agent of `accepted.json` (Cursor), which runs no other scenario: its pinned `model` is among the models the host lists for it, and one short message on it gets the reply `ok` and the turn completes |

## Scenarios of one agent

When a Stop passes, and what fails every check: [every agent's scenarios](#scenarios-every-agent-runs).

### Antigravity and Grok Build

Antigravity runs as two entries: `agy` (`registry: false`, `server: cli`: the installed `agy acp`) and `antigravity-acp` (`server: registry`: `agents.mjs` `withOldCli` puts an `agy` 1.0.0 stub first on the `PATH`, so the host runs the registry build). An entry with a `server` gets a `server` row, which fails when the other server ran (the host's data folder has a downloaded build or not), and the check prints which one ran. Antigravity also runs `model` (the bot's model changed: the next request names it). Grok Build and Antigravity also run `stop-subagent` (Stop while a subagent of the turn runs the long command: the command ends with the turn) and `stop-waiting` (Stop while the agent waits on the long command it sent to the background, which may outlive the turn).

### Claude Code

What only its adapter does, each tied to a row or section of [claude-code.md](../../upstream-agents/claude-code.md):

- `stop-hook` (Stop during a `UserPromptSubmit` hook, which the check's home has: the message must never reach the model)
- `instructions` (900 lines of instructions, longer than a Windows command line, reach the model whole: [launch files](../../architecture/native-adapters.md#launch-files))
- `stop-queued` (a second message handed into the running turn with `steer`, then Stop: it must never reach the model; other agents take a steered message differently, so only Claude Code runs it)
- `model` (the bot's model changed: the next request names it)
- `mode` (changed live to `bypassPermissions`: the next command asks nothing)
- `compaction` (`/compact`: a compaction notice and a next turn)
- `background` (a thread's command sent to the background is reported and then ends)
- `own-turn` (a command sent to the background in a bot's own chat ends: the turn Claude Code begins about it shows in the chat)
- `compact-beside` (a long chat left while such a command runs is compacted, the command goes on, and its end is answered from the summary)
- `peer` (a bot allowed the agent's own session messaging is woken by another bot's `SendMessage`: its turn shows in the chat)
- `commands` (a skill in the check's home is among the bot's commands)
- `mid-response` (the provider fails partway through a reply in a thread: the partial reply and the error stay, the message goes out again, and that turn's clock starts with it)
- last, because the agent rests after it, `limit` (a 429 usage limit, with `CLAUDE_CODE_MAX_RETRIES=0`: the turn fails and the chat names the usage limit).

### Claude Code and Codex

- `ask-bot` (a bot asks another with `send_message`: the answer is read by the bot's fork, whose conclusion wakes the chat, and the chat says it in its own words; [conversations](../../features/conversations.md))
- `hand-over` (the chat hands work to a thread with `add_task`: the thread's report comes home the same way)
- `summary-prompt` (the request for a summary asks for one, with all that [it keeps](../../features/context-and-memory/what-a-summary-keeps.md)).

### Codex

- `mcp-approval` (its own approval of a user's MCP tool waits on a card, allowed and refused)
- `skill` (a skill in the check's home is among the bot's commands, and a message that opens with it reaches the model with the skill's body)
- `citations` (web citation markers in a reply, streamed in pieces, and in a `send_message`: neither shows in the chat)
- `test-host` (the host restarted as [a test's](real-agents.md#what-a-real-agent-on-a-test-host-reaches): Codex starts, and the model is offered Codync's MCP tools and none of its config's servers').

## Accepted versions and known failures

An agent known not to pass a scenario lists it in `accepted.json` (`known`: scenario → the reason, naming its row on the agent's [upstream page](../../upstream-agents/README.md), and a `match` regex of the failure it expects): that failure reads `known` and doesn't fail the check (any other failure of the scenario still does), and once it passes it reads `fixed?`, so an upstream fix shows up and the entry is dropped. A new registry version is suggested for `accepted.json` only when every other scenario passed on it.

A passing run on a new registry version says so in its summary: raise that version in `accepted.json` (`registry: false` rows have none). A pull request that changes the check, or the host's agent code (`host/crates/agent`, `host/src/agent`), runs every agent, and so does each push to a `release/*` branch (the release gate's run).

### Agents

Covered: Claude Code, Codex, Copilot, pi, oh-my-pi, OpenCode, Grok Build, DeepSeek Harness, Hermes, Antigravity, Gemini CLI, Qwen Code, Kilo, goose, Kimi Code and Cline. Cursor runs too, on its real backend ([real agents](real-agents.md)): its CLI speaks Cursor's own protobuf RPC (`aiserver.v1`), which aimock doesn't. Not covered: WorkBuddy, which ships only inside the macOS and Windows desktop app, and Doubao, which isn't in this check yet (its npm install puts the runtime in the user's app-data folder, outside the npm prefix: [doubao.md](../../upstream-agents/doubao.md)).

Adding an agent: its setup in `agents.mjs`, its row in `accepted.json` (with the `mode` in which its shell tool asks) and its install line in the workflow (npm where the CLI ships there, else the install script in the host's catalog).

## Running the upstream check

**In CI.** A manual run (`workflow_dispatch`) takes `only` and `scenario` inputs, the same as `--only` and `--scenario`: one that names no backend of `accepted.json`, or scenarios none of the chosen agents runs, fails instead of passing on nothing, and a targeted run reports as `agent-upstream / check (targeted)` in a concurrency group of its own, so it neither cancels nor stands in for the release gate's full check.

**On this computer.** To run it on this computer for interactive debugging (never as evidence: [real agents](real-agents.md)), only on agents already installed there ([agents on this computer](real-agents.md#agents-on-this-computer): `--only <backend>` per installed agent, since `--all` also downloads registry agents the computer doesn't have; one agent at a time, each scenario a few seconds to a minute, and it prints the seconds each agent took and in all; it starts each agent in a home of its own, never on your logins, without your shell's provider keys; `--only <backend>` runs one agent and `--scenario <name>[,<name>…]` only those scenarios):

```sh
cd host && cargo build --bin codync-host
cd ../tools/agent-upstream && npm ci && node check.mjs ../../host/target/debug/codync-host --only <backend>  # once per installed agent
```

**On Windows.** `claude-windows` runs `turn`, `mcp`, `instructions` and `resume` on Claude Code as each installer leaves it, npm's `claude.cmd` and its own installer's `claude.exe`: with the full check, or alone with `only=claude`.

## A failing scheduled run

A failing scheduled run opens an issue labeled `agent-upstream` (later failures comment on the open one). Opening it starts the "Codync upstream agent fix" Claude routine (claude.ai, the maintainer's account, no connectors).

The routine builds `dev` and runs the check again on the failing agents (`--only <backend>`, with the workflow's CLIs installed), and stops there if `dev` already passes.

Otherwise it fixes the adapter, opens a PR into `dev` (its body fills the template's *Validation* section, as every PR must) and merges that PR itself when all three hold: the PR changes only agent code (`host/crates/agent`, `host/src/agent`, `host/tests`, `docs/upstream-agents`, `accepted.json`'s version), every check passes and its [gate](../clean-code/pull-requests.md#into-dev-through-a-pull-request) passes (Greptile 4/5 or more, or [skipped by the gate](../clean-code/pull-requests.md#when-greptile-is-out-of-credits); every Greptile, Codex and Claude finding answered and its thread resolved, a real P0 or P1 fixed).

The routine never touches the check or CI. After three PRs for one adapter version (for a `registry: false` agent, one issue) it leaves the issue to a person. These limits live in the routine's prompt, so the `main` release gate's agent check (every agent, in CI on the release branch: [real agents](real-agents.md)) is what catches a wrong fix.

## Registry builds on Linux and Windows

On Linux and Windows, `registry/real.rs` also checks Pi, fast-agent and [minion-code](../../upstream-agents/minion-code.md).
The CI runner installs each registry build, resolves its command again and times ACP initialization against a warm
`npx` or `uvx` launch. Both warm-ups are reported separately from the timed launches. A failed start reports a fixed
category from the ACP exit notification, keeping child stderr and command lines out of the report. On Windows,
fast-agent 0.10.66 has [failed to import a module on both installed starts](https://github.com/leepokai/Codync/actions/runs/50753144208/job/156614458527)
while both `uvx` starts answered. The [Windows entry-point comparison](../../upstream-agents/fast-agent.md) isolates the conflicting launchers.
The check installs real agents. Run it only in CI, with the full suite or by selecting
`only=pi` and `scenario=npm-build`.
