---
description: Read when running after-code-change from a Codync development thread or verifying the result.
---

# Running after-code-change in a Codync thread

For our own code, follow the repository rules and the Codex skill from the first edit.
Standalone Codex uses the skill directly. Claude Code, docs-only changes, outside reviews
and release work keep their existing paths. A workflow agent does just its assigned step.
It must never launch this flow, even if its instructions mention the skill.

1. From the development thread itself, call `list_workflows`. Match the configured
   **Codync · After code change** by its configured ID and expected revision. A
   `runOnly` entry is sufficient. Do not select by title alone.
   If missing or ambiguous, stop and explain the blocker. Never copy the script, ask
   the parent to run it, or silently switch to the skill alone. Linking a script pauses
   automatic triggers. Manual runs still use the caller’s usual approval mode.
2. Use a dedicated linked worktree for this change. Verify the repository, task,
   absolute path, branch, HEAD and changed files. Use `git worktree list --porcelain`
   and compare `git rev-parse --git-common-dir` in both checkouts. A managed task’s
   checkout can contain a nested linked worktree. The script can restrict paths further.
   Report an incompatible path without moving the change or rewriting the script.
3. Write the change and its regression test. Before the first local commit call
   `run_workflow` once with the listed ID. Pass `args.input` as a JSON **string**.
   Include the test command, output or report path and the exact revision and
   uncommitted changes tested. A pass count alone cannot identify the tested code.

   **Default for our own `feat/*` into `dev`** — verify the actual branch, task
   ownership and both origin URLs for `leepokai/Codync`. If a PR exists, verify
   its author, head repository, branch and base too. Stop on ambiguity. For an
   unrestricted change, request shipping explicitly so the default also works
   with revisions that treat an omitted flag as local.

   ```json
   {"dir":"<absolute worktree>","change":"<scope, acceptance checks, HEAD and evidence>","ship":true}
   ```

   Explicit `ship: false`, local verification, trials and outstanding manual
   holds (including a requested screenshot review) take precedence. Pass
   `"ship":false` for these even on feature branches. A local walk can edit and
   commit files. For other branches keep the existing authorization rules.

4. Check any approval card against the intended change. Leave the checkout
   alone while the run owns it. When the reviewed revision permits an early
   push for planned cloud tests, run the required pre-push checks first and
   push only the authorized feature branch. Verify results against its SHA.
   Merge through the PR without another confirmation only after the required
   workflow checks, CI, reviews and final gate pass for the same current HEAD.
   Recheck the target and use `--match-head-commit`. Never enable GitHub
   auto-merge, merge locally into dev or bypass a hold.
5. Record the caller, workflow ID, revision and returned run ID. End the turn to wait
   for the result. Match its run ID, terminal status, step count and output to the
   request. Check the actual diff, HEAD, test evidence and any PR before continuing.
   When `truncated` is true, treat the output as a preview. Verify any missing
   evidence in the worktree before continuing.
   On refusal, interruption, missing evidence or a failed step, report the exact
   blocker. Never launch a second run to find out what happened to the first.
   Complete only the remaining authorized work in the original thread.
