---
description: Read before you work around a bug of a coding agent, to find its page and how a row is written and removed.
---

# Upstream agent bugs

Codync drives every agent through its ACP adapter (`host/crates/agent/src/acp.rs`, `host/src/agent/bot/`); Claude Code
and Codex through Codync's own ([native adapters](../architecture/native-adapters.md)). Some adapters and
the agents behind them have bugs, ignore part of the protocol or behave in their own way. This folder records them, one
page per agent: what goes wrong, how the host patches around it (or that it doesn't), where upstream tracks it, and when
the patch can go. When enough of an agent's rows are gone, we can reconsider how Codync uses it, or replace it with
another implementation.

A daily check runs scripted scenarios (a shell command and its permission card, a refused card, Stops, Codync's MCP
tools, a resumed session; for Claude Code also hooks, model and mode changes, compaction, background commands, skills
and a usage limit) on each adapter's new registry version and on each agent Codync runs from its own CLI, against a
scripted model, and
[`tools/agent-upstream/accepted.json`](../../tools/agent-upstream/accepted.json) holds the agents it runs and the
versions it last passed ([upstream agents](../guides/test-stack/upstream-agents.md)). That check finds an adapter that no
longer does one of those or loses part of it; a failure it already knows is listed there as `known`, with its row on
the agent's page. The other rows here are what a person found by reading and testing.

Last checked: **2026-12-20**: every row marked **Not patched** that the check can reach, on the versions then in the
ACP registry: antigravity-acp 1.5.32, cline 3.0.77, gemini 0.74.1, github-copilot-cli 1.0.129, goose 1.64.0,
grok-build 1.0.117, kilo 7.8.32, opencode 2.6.5, pi-acp 0.0.36, qwen-code 0.30.8
([run 50610426648](https://github.com/leepokai/Codync/actions/runs/50610426648)). The other rows were last gone through on
2026-11-02.

## Pages

| Agent | Page |
|---|---|
| Claude Code (Codync's own adapter) | [claude-code.md](claude-code.md) |
| Codex (Codync's own adapter) | [codex.md](codex.md) |
| pi (pi-acp) | [pi-acp.md](pi-acp.md) |
| Cursor | [cursor.md](cursor.md) |
| Cline | [cline.md](cline.md) |
| Devin CLI | [devin.md](devin.md) |
| Amp | [amp.md](amp.md) |
| Junie | [junie.md](junie.md) |
| Cortex Code | [cortex-code.md](cortex-code.md) |
| CodeBuddy and WorkBuddy | [codebuddy-workbuddy.md](codebuddy-workbuddy.md) |
| Antigravity | [antigravity.md](antigravity.md) |
| DeepSeek Harness | [deepseek-harness.md](deepseek-harness.md) |
| Doubao | [doubao.md](doubao.md) |
| GitHub Copilot CLI | [copilot.md](copilot.md) |
| Gemini CLI | [gemini-cli.md](gemini-cli.md) |
| Grok Build | [grok-build.md](grok-build.md) |
| Hermes | [hermes.md](hermes.md) |
| Kilo | [kilo.md](kilo.md) |
| Kimi Code | [kimi-code.md](kimi-code.md) |
| fast-agent | [fast-agent.md](fast-agent.md) |
| Minion Code | [minion-code.md](minion-code.md) |
| Mistral Vibe | [mistral-vibe.md](mistral-vibe.md) |
| oh-my-pi | [oh-my-pi.md](oh-my-pi.md) |
| OpenCode | [opencode.md](opencode.md) |
| Qwen Code | [qwen-code.md](qwen-code.md) |
| siGit Code | [sigit.md](sigit.md) |
| Gaps in ACP itself, covered for every agent | [acp-protocol.md](acp-protocol.md) |

## Rules

- **A new patch gets a row in the same change.** Its code comment names the defect and the upstream issue, if
  there is one. If upstream has no issue, open one, or note in the row why we didn't.
- **A bug we don't patch gets a row too**, marked **Not patched**, with what users see. The next person to hit it
  then finds it here instead of investigating it again.
- **One page per agent.** An agent's first row starts its page; add the page to the table above.
- **Remove a patch with its row.** A defect of Codync's own adapters is fixed in them, never listed. Do it once the fixed version is the one Codync starts: the registry build
  (`~/.codync/registry.json` pins the version), or the oldest CLI we still support for harnesses that run locally. If
  a fix exists but users can still run an older version, keep the patch and write "fixed in X, keep until Y" in the
  row.
- **Check upstream when an agent's registry version moves**, and whenever a cited issue or PR closes:
  `gh issue view <n> -R <owner/repo>`, `gh pr view <n> -R <owner/repo>`. Then retest the defect with the new
  version before deleting anything, and update "Last checked" above.
- Workarounds that only parse agent-specific fields (error categories, auth `_meta`) are cheap. They are listed
  so they don't surprise anyone, but there is no hurry to remove them.
