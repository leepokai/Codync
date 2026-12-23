---
description: Read when a scheduled agent-upstream run failed, or its fix routine opened a pull request.
---
# A failing scheduled run

A failing scheduled run opens an issue labeled `agent-upstream` (later failures comment on the open one). Opening it starts the "Codync upstream agent fix" Claude routine (claude.ai, the maintainer's account, no connectors).

The routine builds `dev` and runs the check again on the failing agents (`--only <backend>`, with the workflow's CLIs installed), and stops there if `dev` already passes.

Otherwise it fixes the adapter, opens a PR into `dev` (its body fills the template's *Validation* section, as every PR must) and merges that PR itself when all three hold: the PR changes only agent code (`host/crates/agent`, `host/src/agent`, `host/tests`, `docs/upstream-agents`, `accepted.json`'s version), every check passes and its [gate](../../clean-code.md#into-dev-through-a-pull-request) passes (Greptile 4/5 or more, or [skipped by the gate](../../clean-code.md#when-greptile-is-out-of-credits); every Greptile, Codex and Claude finding answered and its thread resolved, a real P0 or P1 fixed).

The routine never touches the check or CI. After three PRs for one adapter version (for a `registry: false` agent, one issue) it leaves the issue to a person. These limits live in the routine's prompt, so the `main` release gate's agent check (every agent, in CI on the release branch: [real agents](../real-agents.md)) is what catches a wrong fix.
