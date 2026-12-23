---
description: Read when Prove fails on a fix pull request, or a fix has no test that can show the bug.
---
# The Prove check

A test written after its fix can pass without it and prove nothing, ours and our agents' too. A pull request into
`dev` whose title is `fix:` (or `fix(scope):`, `fix!:`) therefore runs `.github/workflows/prove.yml` →
`tools/pr-prove.mjs` on GitHub's runners (`pull_request`, read-only token, no secrets, so forks too):

1. the changed tests run on the merge commit and must pass;
2. every other changed file goes back to the base's copy (files the PR adds are deleted; a Rust file's test module at
   its end stays), and they run again: at least one must fail.

The job's summary and log hold both runs' pass and fail lines and failure messages. The check can't tell why a test
failed, so the reviewer reads them: a failure that isn't the bug proves nothing. A bug in how an agent behaves usually
has no unit test that reaches it: its proof is an `agent-upstream` run dispatched on the branch, with a scenario for
the bug ([real agents](real-agents.md)), linked in the pull request.

| Result | When | Check |
| --- | --- | --- |
| Proven | A test fails without the fix | passes, and so does `Prove / proven` |
| Nothing to prove | Only tests and docs changed | passes |
| Not proven | The tests pass without the fix too | fails, whatever the description says |
| Cannot be proven | Only compile or load errors without the fix, or no test it can run (none that the runner's OS compiles) | fails, unless the description has a line `Prove: N/A: <why>` |

It runs Rust tests in `host/`, the desktop app's `node --test`, the tests of `cloud/`, `relay/`, `private-relay/` and
`discord/`, Android unit tests and `tools/*-test.{mjs,py}`; never iOS, Playwright or Maestro (no macOS runner, no app).
Other titles run nothing, so a reviewer treats a bug fix under another type as a finding.

The workflow runs the base branch's copy of the script, but GitHub takes the workflow file from the pull request, and
the PR's tests run in the same job. So a PR that edits `.github/workflows/`, the script or the helpers it runs is never counted
as proven (`PROVE_PATHS` in `tools/pr-gate.py`), and the check is a guard against tests that prove nothing, not against
a hostile author: that is the [security check](../security-check.md)'s job. `pr-gate.py` waits for the check on a `fix:`
PR, and `--require-proven` (the [review shortcut](../issue-pr-review/outside-pull-requests.md#merging-a-pull-request-itself)) accepts only a proven one.
`node tools/pr-prove-test.mjs` tests the script.

**A fix inside a pull request that isn't titled `fix:`** is one the check never sees: from 2026-12-16 to 12-23 at least 6 of 81 `feat`, `refactor` and `perf` pull requests carried a fix of a bug already on `dev`, and two of them had such a fix with no test of its own (#1382, #1497). Such a fix gets a `fix:` pull request of its own; when it can't stand alone, the pull request's Evidence has a row "Also fixes: <bug>" with the test that fails without it, or why no test can.
