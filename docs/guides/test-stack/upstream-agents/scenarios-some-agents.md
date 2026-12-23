---
description: Read when cache-time, usage, project, providers, provider-auth, limit-fallback or real-turn fails.
---
# Scenarios only some agents run

| Scenario | Passes when |
| --- | --- |
| `cache-time` | only on the agents that tell how long the provider keeps what a turn wrote to its prompt cache (`reports` in [`prompt_caches.json`](../../../../host/crates/memory/src/prompt_caches.json): Claude Code and Copilot, which says it of Anthropic's answers only, so its bot runs on that wire here alone): the model's answer says it was an hour, and the chat's recommended time to compact names the agent for that hour ([prompt caches](../../../reference/prompt-caches.md)) |
| `usage` | only on Antigravity and Grok Build: the bot's usage reading, on the check's mock key (no plan login), ends with no `usage_read_failed` for the agent anywhere in the host's log (signed out or on an API key is a skipped reading; a cached earlier failure counts too); its detail keeps the reader's log lines. Not on Copilot, whose reader never reaches the quota request in the check: its unit tests cover the refusal |
| `project` | only on Claude Code, Antigravity and OpenCode, which take folders besides their own: a bot's project holds instructions and a skill, and neither is in any request to the model until the user has the project's [agent settings](../../../features/project-agent-settings.md) on; then both are. Its files are read without a card whatever the answer on Claude Code, and once they are on, on the others ([how each gets a project](../../../features/bot-workspaces.md#task-execution)) |
| `providers` | only on OpenCode, on the same two providers: the model list puts each provider's models under its name ([models of several providers](../../../features/marketplace.md#models-of-several-providers)) |
| `provider-auth` | only on OpenCode, whose config has a second provider the mock refuses with a 401: that bot's failure names the provider, with no sign-in card, the login doesn't rest, and a bot on the other provider answers |
| `limit-fallback` | only on Antigravity: its quota runs out, worded as Google does ("Individual quota reached … Resets in 3h50m12s"), and the bot's fallback (Gemini CLI on the same mock) answers instead; the chat's line says why, Antigravity rests until that reset and no reply holds the warning. Run on this computer, it needs Gemini CLI installed too: without it the host downloads its registry build |
| `real-turn` | only on a `real` agent of `accepted.json` (Cursor), which runs no other scenario: its pinned `model` is among the models the host lists for it, and one short message on it gets the reply `ok` and the turn completes |
