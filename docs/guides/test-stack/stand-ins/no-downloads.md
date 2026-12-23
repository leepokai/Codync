---
description: Read when a run fails with a refused real agent, or a spec's bot needs an agent's name without its CLI.
---
# No real agent downloads

**No real agent downloads.** A `--cdp` sandbox's host refuses every real agent's registry build (Download, npm or uvx) and install script (`CODYNC_REFUSE_REAL_AGENTS`, set by `dev.mjs` to `refused-real-agents.log` in the sandbox folder; `host/crates/agent/src/real_agents.rs`): a build counts as not on the computer, and starting one fails with an error naming the agent and is noted in that file. The host waits for the append to finish before returning the refusal so the reporter can read it immediately. A log error warns and still blocks the install.

The run's reporter (`e2e/real-agent-guard.ts`) then fails the whole run, naming each spec and agent (`e2e/thread-settings.spec.ts:8 › …: kimi-code registry build`), even when the spec itself passed.

A spec that needs an agent Codync knows by name (Kimi Code's sign-in card, a Factory Droid fallback) gives its bot a scripted agent's command (`fixtureCommand`) or a stand-in: a bot with its own command runs that, and a new bot's sign-in check never starts the agent's CLI or downloads its build ([agent sign-in](../../../features/connector-credentials.md)).

CI's sandboxes refuse too; the [upstream agents](../upstream-agents.md) check starts its own hosts, without the variable, and installs what it runs.

Agents already installed on the computer (found on its `PATH`) are not refused: a bot on a catalog agent with no command of its own runs on the computer's Claude Code or Gemini CLI, so give it a command unless the spec means to. Its chat still has the installed CLI read the model list ([what a real agent on a test host reaches](../real-agents/test-host.md)).
