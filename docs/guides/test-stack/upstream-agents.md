---
description: Read when the agent-upstream workflow fails, or before you change it or the host's agent code.
---
# Upstream agents

Every computer running Codync takes an adapter's new [ACP registry](https://agentclientprotocol.com/registry) version within a day (`registry.rs` refreshes it daily), so a daily CI job (`.github/workflows/agent-upstream.yml`) runs scripted scenarios on each agent in [`tools/agent-upstream/accepted.json`](../../../tools/agent-upstream/accepted.json): each registry adapter whose version moved, and every day each agent Codync runs from its own CLI (`registry: false`). Each runs in a real host built from the branch, with the agent's latest CLI, new bots on that agent in its asking mode, and `codync-host send --wait`.

The adapter is the real one the host installs (an archive, or an npm package installed once into its build folder; for Claude Code and Codex, Codync's own in the host binary, [native adapters](../../architecture/native-adapters.md)); only the model is a stand-in, an [aimock](https://www.npmjs.com/package/@copilotkit/aimock) server on the runner speaking the provider's own API (Anthropic Messages, OpenAI Responses and Chat Completions, Gemini), on an API key in a home of the check's own, so no login or token is used. The agents start as they do on a user's computer, with the MCP servers of their own config too (`CODYNC_USER_MCP_SERVERS=on`), which is the check's own there.

Each agent gets one host and each scenario (`scenarios.mjs`) a new bot in it, driven through `driver.mjs`; a first message to a bot of its own (15 minutes at most) has the host download the agent's build before any scenario, so a slow download doesn't count against a scenario's time limit; `model.mjs` is the scripted model, which answers by the mark a scenario's message starts with (`CODYNC-<NAME>`). `agents.mjs` points each agent at the mock and makes its shell tool ask first where it wouldn't by itself (a pi extension, an OpenCode `permission`, a Hermes hook).

Each check runs its host with `CODYNC_AGENT_SHIMS=off`, so its agents stay its children ([agent shim](../../architecture/agent-shim.md)), and ends by stopping the host: no agent process may outlive it, except a daemon an agent detaches on purpose and shares with its other clients, which its [upstream page](../../upstream-agents/README.md) lists (Hermes's `gateway run --idle-exit`, omp's `__omp_worker_daemon`, Cline's `--cline-hub-daemon`).

| When you | Read |
|---|---|
| Need what a scenario checks | [Every agent's](upstream-agents/scenarios.md), [some agents'](upstream-agents/scenarios-some-agents.md), [Claude Code, Codex, Antigravity, Grok Build](upstream-agents/scenarios-one-agent.md) |
| See `known` or `fixed?`, or add an agent | [Accepted versions](upstream-agents/accepted.md) |
| Run it by hand, in CI or here | [Running it](upstream-agents/running.md) |
| See a scheduled run fail | [A failing run](upstream-agents/failing-run.md) |
| Look at npm or uvx builds on Linux and Windows | [Registry builds](upstream-agents/registry-builds.md) |
