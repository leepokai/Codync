---
description: Read when the agent-upstream cursor job fails, or its CURSOR_API_KEY needs renewing.
---
# Cursor's real turn in CI

**Cursor** is the one agent that aimock, the [upstream check](../upstream-agents.md)'s stand-in model, can't stand in for (its CLI speaks Cursor's own RPC to its backend), so it runs as a real agent, in CI as well: `accepted.json` marks it `real`, and its one scenario, `real-turn`, sends one short message on a model the account's plan includes (pinned in its `model`: Cursor's own ones; another company's needs prepaid credit or a card) and checks the answer and that no process outlives the host.

It runs in the workflow's own `cursor` job, the only job with the `agent-upstream` GitHub environment, and only its last step gets `CURSOR_API_KEY`, so none of the other agents' CLIs runs beside the key. It runs wherever the other agents do (the daily run, agent-code pull requests, release branches) and alone with `-f only=cursor`; a fork's pull request gets no secrets, so there it is skipped with a notice.

**The key.** It is a Grok Build API key (Cursor's CLI docs moved to Grok Build) named `codync-ci-agent-upstream`, valid for about 180 days (until about June 2027): a missing or refused key fails the job with "renew CURSOR_API_KEY (Grok Build key, dashboard grok.com/dashboard)"; create a new key there and replace the secret in the `agent-upstream` environment (`gh secret set CURSOR_API_KEY --env agent-upstream`).

**Its cards.** Every folder of the check is new and Cursor refuses an untrusted one ([cursor.md](../../../upstream-agents/cursor.md)), so the scenario answers the bot's folder trust card with Trust, as a user would ([folder trust](../../../features/folder-trust.md)); Cursor also asks before the bot's `send_message`, so it allows that card too.
