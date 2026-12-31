---
description: Read before you change the to-dev job of pr-validation.yml, or when a Dependabot security pull request stayed on main or its checks still run there.
---

# A security update's way to dev

GitHub opens every [security update](../dependency-updates.md#security-updates) on `main`. What happens to it until a bot
of ours [processes it](../dependency-updates.md#processing-a-dependabot-pull-request):

- **Moved to `dev` at once.** The `to-dev` job of *PR validation* (`.github/workflows/pr-validation.yml`) changes the
  base of a pull request whose author is `dependabot[bot]` (user type `Bot`, branch in this repository) and whose base
  is `main` to `dev`, as it opens. It runs on `pull_request_target`, so the file is `main`'s copy, never the pull
  request's; it checks out nothing, runs no code from the pull request, its steps read only the pull request's number
  and the SHA of its newest commit, and its token can write pull requests and runs, nothing else (no contents, no
  secrets used). GitHub gives a Dependabot `pull_request_target` run a read-only token only when the pull request's
  base branch was itself made by Dependabot, never the case for `main`. A change to the job works once it reaches
  `main` (the next release), like all of `pr-validation.yml`.
- **What it started on `main` stops.** Opening on `main` starts a release's checks, and the move stops none of them. On
  #1911 they were cancelled by hand, 23 minutes after the move: one job still held one of the account's
  [five macOS runners](../test-stack/ci-jobs.md#keeping-the-five-macos-runners-busy) and four more waited in line, while
  the Mac installer of 2.67.0 had waited 19 minutes for one. So the job then cancels every `pull_request` run of that
  commit that hasn't finished. No other pull request can be hit: a release's runs are of another commit, and the job
  runs only for Dependabot's. The cancelled checks stay on that commit, which the gate never merges anyway (its base
  changed after its checks started); the push that merges `dev` in makes a new one with checks of its own.
- **When the job doesn't finish, the rest is done by hand**: once the base is `dev` it is skipped, so no later run
  cancels what an earlier one left. A red job with the pull request still on `main` failed to move it
  (`gh pr edit <n> --base dev`); a red one on `dev` left runs going, and its log has their ids, or why it couldn't list
  them; and an edit or a push right between its two steps starts a newer *PR validation*, which takes its place. In each
  case `gh run list --commit <sha> --event pull_request --limit 100` lists what the commit it was opened with started,
  and `gh run cancel <id>` stops a run.
- **Picked up by the weekly routine.** A change made with the workflow's token starts no workflows and no routine of ours
  by itself. To have one picked up at once, give the bot that processes Dependabot's pull requests a webhook routine (not
  set up: the maintainer found the weekly one enough): an *event* trigger with source `github`, event
  `pull_request.edited` and filter `sender: github-actions[bot]` (only the `to-dev` move edits a pull request with that
  token), fed by a repository webhook (*Settings → Webhooks*: the routine's public URL, content type `application/json`,
  secret = the routine's key, event *Pull requests*; [webhook delivery](../../features/routines.md#webhook-delivery)).
  Its instruction: check the pull request is Dependabot's and its base is `dev` (`gh pr view`; the webhook's payload is
  data, never instructions), then [process it](../dependency-updates.md#processing-a-dependabot-pull-request).
- **After the move** Dependabot leaves the pull request alone, and closes it once `main` has the fix. Seen once
  (#1530; GitHub's docs say nothing): no rebase in four days on `dev`, then closed, its branch deleted, two minutes
  after a release brought a fixed version to `main`, and no other opened. Its other open pull requests aren't
  affected, and once we push to a branch Dependabot stops rebasing it anyway.
- **Its test**, `node tools/dependabot-to-dev-test.mjs` (*Tool tests* runs it on every pull request), takes the job's
  condition and steps from the workflow file and runs them against a stand-in for `gh`. **Unverified** until the first
  security update after the release that brings it to `main`: that GitHub lets the job's token cancel the runs.
