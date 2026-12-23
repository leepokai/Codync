---
description: Read before you install, run or test on a real coding agent, or to reproduce an agent's bug.
---
# Real agents

## Agents on this computer

Never install a coding agent that isn't already on the maintainer's computer without their explicit yes: no global install, no npm, uv or pip install into a scratch folder, no Codync agent install (the Install button on an agent), and no ACP registry download of an agent whose CLI isn't there. Tests use the scripted stand-ins ([stand-in agents](stand-ins.md), the [upstream agents](upstream-agents.md) check's aimock); when a task really needs a real agent that isn't installed, stop and ask, saying what you'd install, where, why and how it is removed afterwards. Agents already installed are used as usual (a registry adapter the host fetches for one of them included). CI runners (the [upstream agents](upstream-agents.md) job's install step), the cloud routine and throwaway VMs or cloud sandboxes install what they need: they aren't the maintainer's computer.

## Every gating run is in CI

Everyday tests use the fake agents, which only answer the way we expect. Every agent the [upstream agents](upstream-agents.md) check covers is tested through it (aimock in place of the model, no logins), and **every gating run of that check is in CI, never on a local computer**, whose missing CLIs would only skip agents:

- **Pull requests into `dev`** that change the check or the host's agent code: `agent-upstream.yml` runs every agent, on the pull request's [final run](../pr-loops.md#the-outer-loop-final-gate) (once its reviews are settled).
- **The daily run**: every adapter whose registry version moved, and every agent Codync runs from its own CLI.
- **The release gate**: each push to a `release/*` branch runs every agent (`--all`) and Cursor's real turn, and `tools/pr-gate.py` holds the release PR into `main` until both jobs (`agent-upstream / check` and `agent-upstream / cursor`, in `RELEASE_CHECKS`) passed on its head. The `release-pr` workflow never runs an agent locally.

## Reproducing an agent bug

**Reproducing or proving an agent bug** (an issue's reproduction, a fix's regression test, the proof a [Prove check](prove-check.md) can't give) is done in CI too, and first with the latest real agent against the mocked model API: no login, no cost, no account touched. Prefer it over the scripted fake agents ([stand-in agents](stand-ins.md), `host/tests/fixtures`) and over a real model account; fall back only with the reason stated, such as an agent aimock can't stand in for (Cursor) or a bug in the model's own behavior. Push the branch and dispatch the workflow on it, `gh workflow run agent-upstream.yml --ref <branch> -f only=<backend> -f scenario=<name>[,<name>…]`; the runner installs each agent's latest CLI, and that run is the evidence. A bug no scenario reaches gets a scenario of its own in `scenarios.mjs` first. Why not on this Mac: installing an agent's newest CLI runs a third-party release the day it ships, as you ([agent CLIs stay off this Mac](../security-check.md#agent-clis-stay-off-this-mac)).

`node check.mjs` on this computer is only for interactive debugging, with the agent CLIs already installed and in everyday use here ([agents on this computer](#agents-on-this-computer)): never install or update an agent CLI just to reproduce something, and a local run is never the evidence for a gate or a proof.

| When you | Read |
|---|---|
| Run Cursor in CI, or renew its key | [Cursor's real turn](real-agents/cursor.md) |
| Ask which tools and servers an agent on a test host has | [What it reaches](real-agents/test-host.md) |
| Are asked for a real login test | [Real login tests](real-agents/logins.md) |
