## Summary

<!-- What changes for the user, and why. On a release PR into main, this section becomes the GitHub release description. -->

## Validation

<!--
Required, and checked by CI (the "PR validation" check fails until this is filled in).
Keep every item and tick its box. When one doesn't apply, tick it anyway and add "N/A: <why>" after it.
Screenshots and logs: mask every token, key, recovery code, OAuth code and email (at most a prefix like cdy_mcp_••••).
Upload them with `gh pr edit <n> --attach <file>` or paste them here; never push them to any branch.
CI fails a PR that commits images or videos outside the asset folders, or carries a secret here or in its added lines.
It also fails a PR that changes a client's UI files and ticks the UI change item with no image or video in this
description: add one, write "N/A: <why>" on that item when nothing visible changes, or "Screenshot N/A: can't upload:
<why>" when it can't be uploaded, with other evidence (docs/guides/after-code-change.md#screenshots).
A PR that is merged itself needs CI to pass, a Greptile confidence score of 4/5 or more on its latest commit (5/5 when
it touches a sensitive path listed in tools/pr-gate.py; none while the gate finds Greptile out of credits), and every Greptile, Codex and Claude comment answered: `Fixed in <sha>: …`, or `False positive: …` with evidence (a P2 may stay, with why), its thread then resolved.
A PR from outside, a small fix included, will very likely be closed and its approach used in a version of
our own that credits it (CONTRIBUTING.md#pull-requests).

A PR from outside the project fails CI when it changes dependencies or lockfiles, build scripts or settings, CI,
git hooks or agent instructions (a version bump included): take those out and open an issue saying what you need
(CONTRIBUTING.md#build-and-dependency-changes).

Adding your own service as a Codync Cloud provider? Email kevin@codync.dev about a test key, never paste one here
(CONTRIBUTING.md#cloud-computer-providers).

CI fails a PR into dev whose title isn't a Conventional Commit subject (`fix(host): keep the queue`, 72 characters
at most).

A `fix:` PR also runs the Prove check: its tests must fail without its fix (docs/guides/test-stack/ci-jobs.md#the-prove-check).
When no test can show that, write a line `Prove: N/A: <why>` under Notes.

That check reads the title only. A bug already on dev that you fix inside a feat, refactor or perf PR gets a `fix:` PR of
its own; when it can't stand alone, add an Evidence row "Also fixes: <bug>" with the test that fails without the fix,
or why no test can.

A PR into dev that changes what a page of docs/features/ says also changes a page of the user manual that tells users the
same (web/content/docs/); the Repository lint check names the pages to read. When nothing there has to change (it says so
already, an internal detail, a typo), write a line `Manual: N/A: <what changed, and why users needn't read about it>`
under Notes (docs/guides/user-docs.md#the-check).

A PR into dev holds at most 1,500 changed lines of code (tests, docs and generated files don't count); a bigger change is
several PRs, one after the other (docs/guides/after-code-change/splitting.md). When no part of it could merge alone, write
a line `Size: N/A: <why>` under Notes.
-->

- [ ] Ran the change end to end on a real host plus every client it touches (not only builds and unit tests), headless where the tool allows
- [ ] Ran the tests of what changed, on this computer or in the cloud; the full checks pass in this PR's CI
- [ ] UI change: the same change lands in iOS, Android, desktop and the terminal UI (or says which client is unaffected and why), with screenshots, before and after, uploaded to this description (`gh pr edit --attach`, or paste), never committed to the repo
- [ ] iPhone or Android change: lands in both apps and was checked on the iOS Simulator and, for Android, in the cloud (the link of the `tools/cloud-tests.mjs` run)
- [ ] Platform code, packaging or the desktop main process: tested on macOS, Linux and Windows (say which ran)
- [ ] New feature: PostHog events added, docs (`docs/`, `web/content/docs/`) updated
- [ ] Made with Claude Code: ran the `after-code-change` workflow (`.claude/workflows/after-code-change.js`) from the change's worktree and pasted its final report below
- [ ] Targets `dev`, not `main`

### Notes

<!-- Optional: the after-code-change report, or anything else the reviewer should know. -->

## Evidence

<!--
One row per claim this PR makes. Evidence is something a tool printed or recorded: the command, its output and the
commit sha; a CI run link; a screenshot or Maestro report. A sentence saying you checked is not evidence. A claim
without evidence stays in the table marked "unverified". Mask tokens, keys and emails.
A fix claims: the problem exists, the test fails without the fix, passes with it, the reproduction was walked in the
app. A feature: the acceptance criteria written before the work, one row each. CI's row links the branch's runs
(https://github.com/leepokai/Codync/actions?query=branch:<branch>) and says the merge waits for all of them, not that
they passed: every edit of this description starts the checks that read it again.
-->

| Claim | Evidence | Who ran it |
|---|---|---|
|  |  |  |

## What's New: iPhone

<!--
Store notes, one section per phone app: iPhone goes to the App Store when this PR ships in an
iOS release, Android to Google Play when it ships in an Android release. One bullet per change
that app's users can see, in both languages. Leave a section's bullets empty when its users
can't see the change (host, desktop, CI, docs, or only the other phone app). The release branch
writes apps/ios/WhatsNew.md and apps/android/WhatsNew.md from these bullets, so never add yours
there (a pull request into dev that does fails). Keep a bullet to one short sentence: a whole
release has 4000 characters per language on the App Store and 500 on Google Play.
-->

### zh-Hant

-

### en-US

-

## What's New: Android

### zh-Hant

-

### en-US

-
