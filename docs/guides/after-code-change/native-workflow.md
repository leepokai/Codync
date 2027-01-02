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
   For a local walk, serialize an object like this, using the actual values.

   ```json
   {"dir":"<absolute worktree>","change":"<scope, acceptance checks, HEAD and evidence>","ship":false}
   ```

4. A local walk (omit `ship` or set it to `false`) can edit and commit files.
   Set `"ship": true` only when authorized to push the branch, open or update its
   PR, merge into `dev` and clean up the worktree. The script proceeds without
   separate push and merge prompts. Tests, reviews and CI still apply. Before
   merging, verify the PR targets `dev` and the local and remote heads match the
   SHA that passed the final gate. Leave the checkout alone while the run owns it.
5. Record the caller, workflow ID, revision and returned run ID. End the turn to wait
   for the result. Match its run ID, terminal status, step count and output to the
   request. Check the actual diff, HEAD, test evidence and any PR before continuing.
   When `truncated` is true, treat the output as a preview. Verify any missing
   evidence in the worktree before continuing.
   On refusal, interruption, missing evidence or a failed step, report the exact
   blocker. Never launch a second run to find out what happened to the first.
   Complete only the remaining authorized work in the original thread.
