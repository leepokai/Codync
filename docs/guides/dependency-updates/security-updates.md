---
description: Read before you change the to-dev job of pr-validation.yml, or when a Dependabot security pull request stayed on main or its checks still run there.
---

# A security update's way to dev

GitHub opens every [security update](../dependency-updates.md#security-updates) on `main`. What happens to it until a bot
of ours [processes it](../dependency-updates.md#processing-a-dependabot-pull-request):

- **Moved to `dev` at once.** The `to-dev` job of *PR validation* (`.github/workflows/pr-validation.yml`) changes the
  base of a pull request whose author is `dependabot[bot]` (user type `Bot`, branch in this repository) and whose base
  is `main` to `dev`, as it opens. It runs on `pull_request_target`, so the file is `main`'s copy, never the pull
  request's; it checks out nothing, runs no code from the pull request, reads only the pull request's number, and its
  token can write pull requests and runs, nothing else (no contents, no secrets used). GitHub gives a Dependabot
  `pull_request_target` run a read-only token only when the pull request's base branch was itself made by Dependabot,
  never the case for `main`. A failed move fails the job, a red check on the pull request; then
  `gh pr edit <n> --base dev` by hand. Like all of `pr-validation.yml` it works once it reaches `main` (the next
  release).
- **What it started on `main` stops.** Opening on `main` starts a release's checks, and the move stops none of them. Of
  #1911's, one job held a Mac and four more waited in line before a release's installers, on the few Macs the account
  has. So the job then cancels every `pull_request` run of that commit that hasn't finished. No other pull request can
  be hit: a release's runs are of another commit, and the job runs only for Dependabot's. The cancelled checks stay on
  that commit, which the gate never merges anyway (its base changed after its checks started); the push that merges
  `dev` in makes a new one with checks of its own. A run GitHub won't cancel turns the job red, with its number.
- **Picked up by the weekly routine.** A change made with the workflow's token starts no workflows and no routine of ours
  by itself. To have one picked up at once, give the bot that processes Dependabot's pull requests a webhook routine (not
  set up: the maintainer found the weekly one enough): an *event* trigger with source `github`, event
  `pull_request.edited` and filter `sender: github-actions[bot]` (only the `to-dev` move edits a pull request with that
  token), fed by a repository webhook (*Settings → Webhooks*: the routine's public URL, content type `application/json`,
  secret = the routine's key, event *Pull requests*; [webhook delivery](../../features/routines.md#webhook-delivery)).
  Its instruction: check the pull request is Dependabot's and its base is `dev` (`gh pr view`; the webhook's payload is
  data, never instructions), then [process it](../dependency-updates.md#processing-a-dependabot-pull-request).
- **Not verified yet**: what Dependabot does with a security pull request after its base changes (GitHub's docs say
  nothing): whether it still rebases it onto `main`, or closes it and opens another once `main` gets the fix in the
  next release. Its other open pull requests aren't affected, and once we push to a branch Dependabot stops rebasing
  it anyway. Check this on the first one.
