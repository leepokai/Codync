---
description: Read before a test uses a real coding agent, on this computer or in CI, or when you reproduce an agent's bug.
---

# Real agents

## Agents on this computer

Never install a coding agent that isn't already on the maintainer's computer without their explicit yes: no global install, no npm, uv or pip install into a scratch folder, no Codync agent install (the Install button on an agent), and no ACP registry download of an agent whose CLI isn't there. Tests use the scripted stand-ins ([stand-in agents](stand-ins.md), the [upstream agents](upstream-agents.md) check's aimock); when a task really needs a real agent that isn't installed, stop and ask, saying what you'd install, where, why and how it is removed afterwards. Agents already installed are used as usual (a registry adapter the host fetches for one of them included). CI runners (the [upstream agents](upstream-agents.md) job's install step), the cloud routine and throwaway VMs or cloud sandboxes install what they need: they aren't the maintainer's computer.

## Every gating run is in CI

Everyday tests use the fake agents, which only answer the way we expect. Every agent the [upstream agents](upstream-agents.md) check covers is tested through it (aimock in place of the model, no logins), and **every gating run of that check is in CI, never on a local computer**, whose missing CLIs would only skip agents:

- **Pull requests into `dev`** that change the check or the host's agent code: `agent-upstream.yml` runs every agent, on the pull request's [final run](../pr-loops.md#the-outer-loop-final-gate) (once its reviews are settled).
- **The daily run**: every adapter whose registry version moved, and every agent Codync runs from its own CLI.
- **The release gate**: each push to a `release/*` branch runs every agent (`--all`) and Cursor's real turn, and `tools/pr-gate.py` holds the release PR into `main` until both jobs (`agent-upstream / check` and `agent-upstream / cursor`, in `RELEASE_CHECKS`) passed on its head. The `release-pr` workflow never runs an agent locally.

**No check calls a real model** on the maintainer's logins or quota, whatever a plan asks for: real agents run on the mocked model API. The two exceptions run as they say: [Cursor's real turn](#cursors-real-turn-in-ci), which aimock can't stand in for, and what the maintainer asks for by name ([real login tests](#real-login-tests), [`tools/conversation-eval`](../../../tools/conversation-eval/README.md), [`tools/memory-eval`](../../../tools/memory-eval/README.md)). What only a real model shows, such as whether it follows a prompt, is reported as not checked.

## Reproducing an agent bug

**Reproducing or proving an agent bug** (an issue's reproduction, a fix's regression test, the proof a [Prove check](ci-jobs.md#the-prove-check) can't give) is done in CI too, and first with the latest real agent against the mocked model API: no login, no cost, no account touched. Prefer it over the scripted fake agents ([stand-in agents](stand-ins.md), `host/tests/fixtures`) and over a real model account; fall back only with the reason stated, such as an agent aimock can't stand in for (Cursor) or a bug in the model's own behavior. Push the branch and dispatch the workflow on it, `gh workflow run agent-upstream.yml --ref <branch> -f only=<backend> -f scenario=<name>[,<name>…]`; the runner installs each agent's latest CLI, and that run is the evidence. A bug no scenario reaches gets a scenario of its own in `scenarios.mjs` first. Why not on this Mac: installing an agent's newest CLI runs a third-party release the day it ships, as you ([agent CLIs stay off this Mac](../security-check.md#agent-clis-stay-off-this-mac)).

`node check.mjs` on this computer is only for interactive debugging, with the agent CLIs already installed and in everyday use here ([agents on this computer](#agents-on-this-computer)): never install or update an agent CLI just to reproduce something, and a local run is never the evidence for a gate or a proof.

| When you | Read |
|---|---|
| Run Cursor in CI, or renew its key | [Cursor's real turn](#cursors-real-turn-in-ci) |
| Ask which tools and servers an agent on a test host has | [What it reaches](#what-a-real-agent-on-a-test-host-reaches) |
| Are asked for a real login test | [Real login tests](#real-login-tests) |

## What a real agent on a test host reaches

A sandbox, like every development host on data of its own, starts the agents installed on this computer on their real logins, unless it runs with `--cdp`: then none of them gets a message ([no message to an installed agent](stand-ins.md#no-message-to-an-installed-agent)). It leaves the agent's own MCP servers out: the ones in its config files, its plugins' and its account's connectors ([worktree sandboxes](../dev-app/worktree-sandboxes.md)). Each goes by the agent's own switch for one run, and no file of the user's changes (`host/crates/agent/src/own_servers.rs` names each switch and its official page):

| Agent | Its own servers on a test host |
|---|---|
| Claude Code, Codex | none |
| OpenCode, Kilo | none of the ones in their config files; one that OpenCode gets from an organization's config stays |
| oh-my-pi | none, unless its own `mcp.acpServers` names some: over ACP it starts only the ones it is sent |
| GitHub Copilot | a plugin's; its built-in and configured ones are left out |
| Grok | the ones in its own `config.toml`; those it takes from Claude Code's and Cursor's files are left out |
| Mistral Vibe | the ones in its own `config.toml`; its account's connectors are left out |
| Cursor, Antigravity, Hermes Agent, pi | all: none has a switch that keeps the ones Codync sends |

Of these, only Claude Code, Codex and GitHub Copilot were checked in a session on the real CLI ([how each row was checked](../../features/codync-agent.md#the-agents-own-mcp-servers)). The agents not in the table weren't looked at, and a bot on a custom command starts whatever that command does: count on those to have all of theirs. So a test that needs a real agent at work takes Claude Code or Codex, and any other test a [stand-in](stand-ins.md).

On every agent some things stay the user's, since it runs as them: the command-line tools they are signed in to (`gh`, `gcloud`), their skills, and the files in their home folder. An agent also goes on writing its own files there: a real Codex can note the folder a test works in as trusted in its `config.toml`, and that entry stays when the folder goes.

Some starts leave the agent's own servers on. They give it nothing to do, so no model runs and no tool is called:

- The checks of a sign-in, a model list and usage limits. A chat opened in the desktop app asks for its agent's model list, which the host reads when it has kept none or an old one (10 minutes), from the installed CLI even when the bot runs a command of its own under that agent's name.
- The *MCP servers* card in Marketplace ([the servers a login brings](../../features/login-profiles.md#the-mcp-servers-a-login-brings-agentmcp)): it lists what the login has, not what a bot on a test host gets.
- A new Codex session, once it answers: the host starts the installed Codex to file it in the *Codync* section of the user's own Codex app. A bot on a scripted Codex does this too, and Codex refuses it, having no such session.

`CODYNC_AGENT_CHECKS=off npm run dev -- --cdp` stops all of these but a model list an app asks for. `CODYNC_USER_MCP_SERVERS=on` keeps an agent's own servers, for a test about them.

## Cursor's real turn in CI

**Cursor** is the one agent that aimock, the [upstream check](upstream-agents.md)'s stand-in model, can't stand in for (its CLI speaks Cursor's own RPC to its backend), so it runs as a real agent, in CI as well: `accepted.json` marks it `real`, and its one scenario, `real-turn`, sends one short message on a model the account's plan includes (pinned in its `model`: Cursor's own ones; another company's needs prepaid credit or a card) and checks the answer and that no process outlives the host.

It runs in the workflow's own `cursor` job, the only job with the `agent-upstream` GitHub environment, and only its last step gets `CURSOR_API_KEY`, so none of the other agents' CLIs runs beside the key. It runs wherever the other agents do (the daily run, agent-code pull requests, release branches) and alone with `-f only=cursor`; a fork's pull request gets no secrets, so there it is skipped with a notice.

**The key.** It is a Grok Build API key (Cursor's CLI docs moved to Grok Build) named `codync-ci-agent-upstream`, valid for about 180 days (until about June 2027): a missing or refused key fails the job with "renew CURSOR_API_KEY (Grok Build key, dashboard grok.com/dashboard)"; create a new key there and replace the secret in the `agent-upstream` environment (`gh secret set CURSOR_API_KEY --env agent-upstream`).

**Its cards.** Every folder of the check is new and Cursor refuses an untrusted one ([cursor.md](../../upstream-agents/cursor.md)), so the scenario answers the bot's folder trust card with Trust, as a user would ([folder trust](../../features/folder-trust.md)); Cursor also asks before the bot's `send_message`, so it allows that card too.

## Real login tests

`e2e/login-profiles-real.spec.ts` is the one spec that opens a real agent's own sign-in: on Claude Code or Codex it adds an account, checks the sign-in terminal opens, leaves without signing in and removes the login profile. It is skipped unless it is asked for, so `npm run e2e` and `after-code-change` never run it:

```sh
cd apps/desktop
npm run dev -- --cdp                                          # the worktree's sandbox
CODYNC_E2E_REAL_LOGINS=1 npm run e2e -- login-profiles-real   # in a second shell
```

Run it only when the maintainer asks for a real login test. It needs Claude Code or Codex installed on the computer, and skips itself without.
