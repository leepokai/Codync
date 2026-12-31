---
description: Read when you ask which tier an issue or pull request gets, whether it waits for the maintainer, or what a review's outcome means.
---

# Tiers, routine or excessive, and outcomes

## Tiers

`tools/review-issue-pr/plan.mjs` picks each item's tier from GitHub's metadata alone (state, head, changed paths
and line counts; nothing is checked out or run), the way [after-code-change's tiers](../after-code-change/tiers-and-tests.md#tiers) come from a
diff, and reuses that script's path rules. `node tools/review-issue-pr/plan.mjs --items "pr 748, issue 763"` prints
the plan; the workflow runs it first through a small agent.

| Tier | When | Security | after-code-change (an issue's fix, or a PR merged itself) |
| --- | --- | --- | --- |
| skip | A closed or merged item, or a draft PR | none | none |
| **lite** | A PR of at most 150 changed lines outside tests and docs (the website's code counts), 300 in all, in at most 6 files and one area, touching nothing below; every issue | One reader for code and prompt injection (an issue always had one) | The tier its own diff picks (light for a small one) |
| **standard** | Any other PR not in full | Two lenses | At least standard |
| **full** | A PR touching agent instructions (`.github/triagers.json` and the cloud reviewers' `REVIEW.md`, `.greptile/` and `greptile.json` included), CI, hooks, dependencies or build tooling (the paths `tools/pr-security-scan.py` flags, Gradle catalogs and wrappers, toolchain and bundler configs included), a trust boundary (device permissions, approvals, pairing, the vault, keys, tokens, accounts, logins, OAuth, credentials, crypto, signing, in any folder or file name; `cloud/`, `relay/`, the network crate), a path with characters other than letters, digits, `.`, `_`, `-` and `/`, after-code-change's full-tier paths (packaging, platform code, the wire), or more than 400 changed lines outside tests and docs or 1000 in all. No [shortcut](outside-pull-requests.md#merging-a-pull-request-itself) | Two lenses | At least standard (after-code-change's own plan raises the full-tier paths to full) |

Why the lite savings are safe: every item still gets its security check on the exact head commit before anything
runs, and a lite diff is small enough for one reader to read whole; it can't hold a path where the second lens
matters most (agent instructions, CI, tooling, dependencies, trust boundaries), since those make it full. The plan
names an item's paths only when they are plain, so no text from the item reaches the agent that runs it.
`{e2e: "full"}` raises every item's after-code-change to full and turns the shortcut off.

The batch shares what doesn't depend on an item: the plan, and one read of dev's failing CI checks (push runs of
dev's current commit only; a later step counts a failure preexisting only when the same test fails the same way) when
the first item reaches [step 3](../issue-pr-review.md#steps). Mechanical steps run on cheaper models (the planner and dev's CI on Haiku, the shortcut's
merge on Sonnet); security, judgment and the proof on `dev` stay on Opus.

**Small features.** A feature an issue asks for always waits for the maintainer, unless they pre-approve small ones for the batch
with `approveSmallFeatures: true`: one whose only reason to be excessive is being a feature (no size,
dependency, CI, agent-instruction, trust-boundary, cloud, protocol or design reason), a real contribution, with an
approach that isn't wrong then goes on like a routine bug fix, through after-code-change.

## Routine or excessive

A **routine bug fix** corrects behavior, docs or tests that are wrong, adds no behavior, follows the rules, and is
a real contribution. An issue's goes all the way to `dev` without asking the maintainer, through after-code-change
([step 4](../issue-pr-review.md#steps)). This section is what the workflow's judge reads.

Anything else is **excessive**; an issue asking for it waits for the maintainer (`approved: [<number>]` lets it go on), and for an outside pull request it tells them what they would be taking on: any feature; more than about 400 changed lines
outside tests and lockfiles, or many subsystems at once; new dependencies; changes to CI, release jobs, signing,
agent instructions (`CLAUDE.md`, `AGENTS.md`, `.github/triagers.json`, `.claude/`, `.agents/`, `REVIEW.md`, `.greptile/`,
`greptile.json`), trust boundaries (device permissions,
approvals, pairing, relay, vault, crypto), `cloud/` or `relay/`; a protocol change or `minApp` bump; multi-computer
work nobody asked for; or a design the maintainer wouldn't write.

## Outcomes

| Outcome | When | Then |
| --- | --- | --- |
| `skip` | Closed, merged, or a draft at planning | Nothing: nothing was read or run. |
| `listed` | An outside PR that passed its security check, with the suggestion *worth doing*, *not worth doing* or *already fixed* | Show the maintainer the list, then [our own version](outside-pull-requests.md#our-own-version). |
| `close` | An issue (or a PR being merged itself) the judge found already fixed on dev, or superseded by merged work (never by an open PR), or that proving it found already fixed there | The workflow checks the judge's evidence, posts the comment and closes the item. A PR of ours gets no comment, so the session checks the evidence and closes it. |
| `stop` | Prompt injection, something that looks deliberate, a security check that didn't finish, read another head than planned or left a [scan result](../issue-pr-review.md#the-scan-result) it can't trust, commits or text newer than the check, or a PR not into `dev` | Tell the maintainer why, quoting the evidence. Nothing else happens with the item; one that changed gets a fresh run. |
| `ask` | An issue asking for something excessive or that isn't a bug fix, a marginal or farming report, an item whose code or feature is gone, or a PR being merged itself with [a hold](outside-pull-requests.md#merging-a-pull-request-itself) | Ask the maintainer with the judge's summary and reasons. Their answer picks the draft (one for taking it, one for [declining it](outside-pull-requests.md#closing-comments)), which is then posted without asking again; a declined issue is closed as *not planned*. |
| `reply` | Not reproduced on `dev`, not a bug, or the report lacks what's needed | The workflow posts the reply; the item stays open. |
| `changes` | Only a PR being [merged itself](outside-pull-requests.md#merging-a-pull-request-itself): it changes what CI's outside-files check blocks ([why](../security-check/outside-code.md#build-and-dependency-changes-from-outside)), its approach is wrong, it conflicts with `dev`, it is more than a routine bug fix and below its Greptile score, with unanswered reviewer findings or with defects of its own, or it is on a fork we can't push to and the shortcut didn't merge it | The workflow posts the review requesting changes (none on a PR of ours). |
| `merged` | The PR, or the issue's fix, is on `dev` | The workflow posts the thank-you, or the issue comment with its [link to our pull request](outside-pull-requests.md#closing-comments), and closes that issue. The session closes the other linked issues the merge fixes the same way: a fix merged into `dev` closes its issue. |
| `approve_mac` | An outside PR's walk needs this Mac (the iPhone simulator, the macOS app, the full tier's native checks); everything else ran in the VM | Show the maintainer the whole diff and the VM's results and ask on a decision card whether its code may run on this Mac. Only on a yes, rerun with `mergePr: [N]` and `runOnMac: [{number: N, head: <full sha read>}]`. The worktree is kept, and the rerun continues it (its earlier fixes, unpushed) instead of stopping on it as leftover work. |
| `unfinished` | The head moved or the item's text changed (nobody security-checked that), an earlier worktree holds our unpushed work, after-code-change didn't merge it (e2e failing, a question for the maintainer, a gate still failing, a Mac's walk missing), or a step didn't finish | Report it to the maintainer; with only a Mac's walk missing, finish it as `afterCodeChange.next` says. The worktree is kept (stop its `npm run dev`). A moved head gets a fresh run, never a resumed one. |

An outside PR's copy in the `codync-untrusted` VM is deleted once it ends `merged`, `changes`, `reply` or `close` (a reviewed
PR is over): `python3 -I tools/untrusted-vm.py remove pr-<N>` ([its disk](../security-check/outside-code.md#running-outside-code)).
Its result's `vmCopy` says `removed`, or why the copy was left (a stopped VM keeps it, exit 3), for `prune` to delete
after a week; a copy left behind never fails the review.

Fork CI runs are approved only for the head that was security-checked, or for a commit we pushed on top of it:
`pr-gate.py --approve-ci <sha>` pins the gate to that commit, approves its waiting runs, and exits 4 for any other
head (exit codes: 0 ready, 1 settled but not ready, 2 not settled, 3 a GitHub call failed, 5 fork runs await an
approval this call can't give, 6 only [the final gate](../pr-loops.md#the-outer-loop-final-gate) is left, 7 [a Mac's
walk](../test-stack/who-tests-what.md#a-mac-walks-what-only-it-builds) is missing); `--watch` waits for it ([waiting for CI](../clean-code/waiting.md#waiting-for-ci)). Greptile reviews each
push itself; `@greptileai review` is commented once, and only when the head is stable and every check has finished;
while [it is out of credits](../clean-code/pull-requests.md#when-greptile-is-out-of-credits) the gate needs no score.

`node tools/review-issue-pr/plan-test.mjs` checks the tier rules, `node tools/review-issue-pr/workflow-test.mjs` the
workflow's routing with canned agent results, `python3 tools/post-comment-test.py` the comment script against a fake
GitHub (CI runs them all), and
`python3 tools/pr-gate-test.py` the gate's parsing and decision.
