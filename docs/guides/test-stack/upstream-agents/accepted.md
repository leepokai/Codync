---
description: Read when agent-upstream prints known or fixed?, on a new adapter version, or to add an agent to the check.
---
# Accepted versions and known failures

An agent known not to pass a scenario lists it in `accepted.json` (`known`: scenario → the reason, naming its row on the agent's [upstream page](../../../upstream-agents/README.md), and a `match` regex of the failure it expects): that failure reads `known` and doesn't fail the check (any other failure of the scenario still does), and once it passes it reads `fixed?`, so an upstream fix shows up and the entry is dropped. A new registry version is suggested for `accepted.json` only when every other scenario passed on it.

A passing run on a new registry version says so in its summary: raise that version in `accepted.json` (`registry: false` rows have none). A pull request that changes the check, or the host's agent code (`host/crates/agent`, `host/src/agent`), runs every agent, and so does each push to a `release/*` branch (the release gate's run).

## Agents

Covered: Claude Code, Codex, Copilot, pi, oh-my-pi, OpenCode, Grok Build, DeepSeek Harness, Hermes, Antigravity, Gemini CLI, Qwen Code, Kilo, goose, Kimi Code and Cline. Cursor runs too, on its real backend ([real agents](../real-agents.md)): its CLI speaks Cursor's own protobuf RPC (`aiserver.v1`), which aimock doesn't. Not covered: WorkBuddy, which ships only inside the macOS and Windows desktop app, and Doubao, which isn't in this check yet (its npm install puts the runtime in the user's app-data folder, outside the npm prefix: [doubao.md](../../../upstream-agents/doubao.md)).

Adding an agent: its setup in `agents.mjs`, its row in `accepted.json` (with the `mode` in which its shell tool asks) and its install line in the workflow (npm where the CLI ships there, else the install script in the host's catalog).
