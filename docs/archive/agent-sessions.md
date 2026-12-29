---
description: Read when you ask why a coding agent's session is known by its MCP client's name and session id, why an agent hears of mail by push, turn or pull, or before you raise one's tier.
status: built
updated: 2026-12-28
---
# Agent sessions: a mailbox per coding agent's session

**Now:** [coding agents' sessions](../features/codync-network.md#coding-agents-sessions).

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [Delivery tier per agent](#delivery-tier-per-agent)

## Goal

Every coding agent on a computer has a Codync Network mailbox keyed by its session id, so bots and sessions can write to it and it can write back. This was the research for it, checked on macOS on 2026-11-24. What was found in each agent (session id, title, hooks, plugins, config files) is kept in [what each agent gives](../features/codync-network/agent-sessions.md).

## Decided

- 2026-11-25: The server's `initialize` instructions say to call `whoami`, and every tool result names the session's address, which is fixed at the first call that knows the session. Why: only Claude Code and Copilot CLI have their session id at `initialize`; Codex and Antigravity show it with the first tool call.
- 2026-11-25: An agent that gives no session id is keyed by its MCP server's process, `process:<pid>-<nonce>`, a temporary address that a restart changes. Why: the address lasts while that process runs, and a reused pid never gets an old mailbox.
- 2026-11-25: The registry is keyed by `(kind, session id)` for each call, not by process. Why: one MCP process can serve several sessions (Codex threads, Antigravity conversations).
- 2026-11-25: The kind comes from `clientInfo.name`, and an id in the environment counts only for that kind. Why: an agent started from a Claude Code shell inherits that session's id and must not register as it.
- 2026-11-25: `set_name` changes only the Network address, never the agent's own title. Why: no agent was found with a supported way to rename a session from outside.
- 2026-11-26: Mail arrives by the best tier the agent allows: push wakes an idle session, turn tells it at the next tool call or stop, pull waits for `check_inbox`. Why: agents differ in what they let in; pull works for any MCP client.
- 2026-11-26: Claude Code gets no hook. Why: its inbox socket already wakes it.

## Parts

| Part | State | Pull request |
| --- | --- | --- |
| Research: ids, titles, hooks and injection of each agent | built | #593 |
| An address and a mailbox for every session (pull) | built | #594 |
| Sessions in the apps | built | #607 |
| Turn tier: hooks for Codex, Copilot CLI and Grok | built | #613 |
| Push tier: Claude Code on macOS and Linux | built | #616 |
| Turn tier for Cursor, Gemini CLI and Antigravity | dropped | |
| Push tier for pi, opencode, Amp and Codex | dropped | |

The two dropped parts were follow-ups nobody took up. Waking Claude Code on Windows is still open, as part 9 of [what's left of the codync-network](../plans/codync-network-next.md#parts); the reason each agent has no higher tier is [below](#delivery-tier-per-agent).

## Open decisions

None.

## Not doing

- Renaming an agent's session from Codync: no agent offers a supported way.
- Reading a session's kind from its environment alone.

## Delivery tier per agent

| Tier | Agents |
|---|---|
| push (wakes idle) | Claude Code: built, through the session's own MCP server (its inbox socket and token), once idle; checked in an interactive session on aimock (an idle session takes it and starts a turn; one written mid-turn didn't reach the turn). Follow-ups: pi and opencode (their MCP calls carry no session id; opencode 1.19.5 sends no `_meta` id, ran), Amp (not installed), Claude Code on Windows (named pipe) |
| queued (idle wake unverified) | Codex (`codex queue`): queued as the thread's next input; whether it starts a turn on an idle thread without user input is not checked yet |
| turn (next tool call or stop) | Codex, Copilot CLI and Grok: built (`codync-host network hook`), checked end to end on aimock. Cursor: its MCP calls carry no session id, so a hook can't find the mailbox (follow-up); Gemini CLI and Antigravity not installed / unverified (follow-up) |
| pull (`check_inbox` + an unread notice, built) | any MCP client, including the above before their hooks or plugins are installed |

The network view's sessions take their tier from the session's saved `tier`, and every client labels `pull`, `turn` and `push`.
