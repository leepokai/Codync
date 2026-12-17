# Reviewing issues and pull requests

Every issue and pull request someone else opens is reviewed this way before anything else is done with it (a
pull request aimed at `main` is retargeted to `dev`). This review decides **whether to take it** and drafts the
reply; **getting it merged** is the [after-code-change](after-code-change.md) workflow's job, which our own changes go through
too. Release pull requests into `main` go through the `release-pr` workflow ([GitHub releases](development.md#github-releases)). In Claude Code, run the `review-issue-pr` workflow
(`.claude/workflows/review-issue-pr.js`) from the main checkout:

```
Workflow({ name: "review-issue-pr", args: { items: "pr 280, issue 283" } })
Workflow({ name: "review-issue-pr", args: { items: "pr 743, pr 745, issue 763", approveSmallFeatures: true } })
Workflow({ name: "review-issue-pr", args: { items: "pr 812", runOnMac: [{ number: 812, head: "<full sha the maintainer read>" }] } })   // after the maintainer approved it
```

**Outside code runs in a VM.** A PR whose author isn't the maintainer (`leepokai`; our own bots and agents open PRs as
the maintainer, so theirs run here as before) is an *outside* PR. Its code (build scripts, tests, its tools and git
hooks) never runs on this Mac until the maintainer has read its diff and approved that on a card: before that, every
build, test and walk of it runs in the `codync-untrusted` Lima VM, which holds none of this Mac's accounts
([running outside code](security-check.md#running-outside-code)). Steps only this Mac can do (the iPhone simulator,
the macOS app) end the item as `approve_mac`; on a yes, rerun it with `runOnMac: [{number, head: <full sha read>}]`, and its result says the
maintainer approved (`ranOn`).

Each item gets a [tier](#tiers) from its diff, so a batch spends the heavy steps only where they matter.

Codex (or a person) follows the same steps by hand. Each item ends in one outcome, listed below. The workflow
pushes to a PR's branch, approves its fork CI runs, asks Greptile for a review and merges, but it posts no comment:
it returns drafts, and the session shows them to the maintainer and posts them only once they agree.

Every PR into `dev` needs a Conventional Commit title (`type(scope): subject`, the [commit rules](../../AGENTS.md#issues-commits-and-pull-requests),
written once in `tools/commit-msg.mjs`; a revert's `Revert "…"` or `Reapply "…"` passes too, other subjects git writes (`Merge …`, `fixup! …`) don't, release PRs into `main` are not checked), since
the [Prove check](test-stack.md#the-prove-check) reads the type: *PR validation* fails otherwise, and so does
`tools/pr-gate.py` (`title_problems`); the author or the maintainer edits the title.

Every PR, the maintainer's own included, must fill in the template's *Validation* section: every checklist item of
the template kept and ticked (an item that doesn't apply is ticked with "N/A: <why>"; *Notes* below it is optional). The *PR validation*
check (`.github/workflows/pr-validation.yml` → `tools/pr-validation.py`, against the base branch's template) fails
until it is; only bots' PRs are skipped. The same check fails a PR that adds an image or video outside the folders
that hold them on purpose (`MEDIA_HOMES` in the script: screenshots go in the PR description, pasted or dragged, never
committed; README and doc figures go in `docs/images/`, as `docs/screenshots/` and `docs/reviews/` take no new ones), that changes a client's UI files (`UI_PATHS`: the iPhone app's views, widgets, share sheet and `CodyncUI`/`CodyncKit/Design`, Android's `app` and `design` modules, the desktop renderer but its host client, `host/src/tui/`, and the site's `web/app/components/`, `web/public/screens/` and `web/public/demo/`; test files never count) and ticks the *UI change* item with no image or video in the description (markdown or HTML image, a `github.com/user-attachments/` or `user-images.githubusercontent.com` link, or an image or video URL, outside comments and code; "N/A: <why>" on that item when nothing visible changes passes), or whose description or added lines carry a secret-shaped string (MCP tokens, API keys, GitHub, Slack and AWS
tokens, private keys; masked forms and lines marked `secret-scan: allow` pass, and the log names only the file, line and kind; test keys are generated at run time, never committed; a text file GitHub sends no diff for, such as a built bundle, gets a warning to check it by hand). Release PRs into `main` pass the same way (the `release-pr` workflow
ticks every item with "N/A: release PR"). Items are counted, not matched word for word, so
rewording one in the template doesn't fail open PRs; adding one does. `python3 tools/pr-validation-test.py` tests the
script (CI runs it on every PR). A ticked box is the author's claim, not proof: the review still
checks it against the diff and our own end-to-end run.

GitHub blocks `pull_request_target` on public repositories unless an Actions policy allows it; without one every run
ends in `startup_failure`, with the reason only on the run's web page. The repository's
[policy](https://github.com/leepokai/Codync/settings/actions/rules/29122) (*Settings → Actions → Policies*) allows
`pull_request_target`, `issues` and `workflow_dispatch` for the three workflows that never run a PR's code:
`pr-validation.yml`, `issue-triage.yml` and `contributor.yml`. A new or renamed workflow that needs the event has to be
added to the policy's paths, and a new trigger of those three to its events. That is why the outside-files check
below is a job of `pr-validation.yml`, not a workflow of its own.

An outside PR (its author isn't `leepokai`) also gets the *PR validation* `outside-files` job: it fails when the PR
changes dependencies, lockfiles, build scripts and settings, CI, hooks or agent instructions, and asks the author to
open an issue instead ([build and dependency changes from outside](security-check.md#build-and-dependency-changes-from-outside)).
The review doesn't argue it away or push such a file onto their branch: a needed change of that kind is the
maintainer's own PR.

## Triagers

The community triagers the maintainer recognizes are listed in [`.github/triagers.json`](../../.github/triagers.json),
one object each: `login` (GitHub handle), `id` (the permanent numeric GitHub user ID, so a later username change
can't impersonate a listed triager) and `added` (month). The list on `origin/dev` is the one that counts, and **only
`@leepokai` may edit it**: an external pull request that touches it fails CI's
[outside-files check](security-check.md#build-and-dependency-changes-from-outside) and the review sends it back to its
author. It is a file because `leepokai/Codync` is a personal repository, which has no GitHub Triage role, and listing
people beats granting them Write access or moving the repository to an organization.

Triagers review issues and pull requests and comment with concrete evidence (commit hashes, version numbers, merged
PRs or reproduction notes) and a recommendation (close as fixed or duplicate, ask for details, …). The maintainer, or
an agent acting for them, periodically reads the listed accounts' activity, verifies the cited evidence against the
codebase, then labels, closes or follows up.

## Steps

1. **Security** (read-only, every item at once). Follow the [security check](security-check.md). A PR gets two
   lenses: its code (first the [security scanners](security-check.md#tools), whose [result file](#the-scan-result)
   the lens judges finding by finding, real or a false positive it can show from the code; then
   `python3 tools/pr-security-scan.py <n>` and the whole diff) and prompt injection (its text, comments, commits and
   the strings inside its diff); a lite PR gets both from one reader. A scanner's high finding holds the item for the
   maintainer (outcome `ask`), even a routine bug fix, unless the lens showed it is a false positive; once they approve it, it goes on
   `after-code-change`'s reviewer's must-check list. An outside PR whose paths couldn't all be read (the plan's
   `steersAgents`: a file GitHub didn't list, or a plan script that didn't answer) is held the same way, whatever kind
   of change it is, until the maintainer approves it; one that changes what CI's outside-files check blocks (the plan's
   `outsideBlocked`) goes back to its author asking for an issue (outcome `changes`); our own PRs are neither. The tier was picked
   from the planned head, so a security check that read another head stops the item. Each lens records the PR's head commit first and reads exactly
   that commit; every later step insists on it. Nothing from the item is checked out, built or run, and no CI run is
   approved, before this step passes. A lens that didn't finish, or lenses that read different heads, count as a
   failed check, never a clean one.
2. **Judge** (read-only). What kind of change it is, whether its approach fits Codync's architecture and rules
   (AGENTS.md; a bug fix titled other than `fix:` breaks them), whether it is *excessive* (see below), and whether it is a real contribution. A
   *marginal* one is correct but of negligible value (whitespace, rewording, renames, reformatting). A *farming*
   one is made to get a merged PR or a reported issue rather than to help: generated changes nobody would notice,
   duplicates of an open PR or of existing code, tests that assert nothing, reports with nothing real behind them.
   The author's other PRs and issues are checked for such a pattern. Anything other than a routine bug fix stops
   here for the maintainer, before any worktree or app run. The judge also says whether the item is still open
   work: one dev already fixes, another PR or commit supersedes, or whose code is gone is closed with a comment
   naming that evidence, with no worktree. It drafts the comments to the author too. Judges run right after each
   item's security check, all items at once.
3. **Prove it on `dev`.** In a worktree from `origin/dev`, show that the problem is really there; what the author
   wrote or pictured is no proof. A `fix:` PR that brings a unit test is proven by CI's
   [Prove check](test-stack.md#the-prove-check), with no app run: the agent approves its CI, reads the check's report
   and counts it only when the failures without the fix are the bug. Otherwise
   reproduce it the way a user meets it, with a failing test below the UI or on the real apps. Not reproduced: stop
   and reply. An outside PR's branch is checked out with its git hooks off, and its tests run in the VM; reproducing
   on `dev` before the checkout runs our own code, so it may use this Mac. An issue's fix is written right here, keeping the reproduction as a regression test. A PR's branch
   (its head must be the security-checked commit) gets `origin/dev` merged into it, never rebased. Failures dev's
   CI already has, read once for the batch, count as preexisting without more proof.
4. **Merge.** A PR takes the **shortcut** when all of these hold, and is squash-merged as it is, with no reviewer
   and no app run:
   - it is a routine bug fix, and neither the security check nor the judge found anything to fix;
   - it is not in the [full tier](#tiers) (no permissions, keys, protocol, CI, agent instructions or other
     sensitive path, and not large);
   - its Prove check passed as proven (`pr-gate.py --require-proven`), and the failures it shows are the bug (step 3);
   - its **gate** passes on the checked commit (`python3 tools/pr-gate.py <n>`, the
     [same gate as ours](clean-code.md#into-dev-through-a-pull-request)): CI green, no conflict with `dev`, Greptile's
     confidence score **4/5 or more** (5/5 when it touches a path in `SENSITIVE`; the *Greptile Review* check passes
     whatever the score is), and every Greptile, Codex and Claude finding answered and its thread resolved (its author's reply
     counts, though their `False positive` is checked against the code like any claim).

   Everything else goes to [`after-code-change`](after-code-change.md) on the worktree (for an outside PR not yet approved for
   this Mac, with `untrusted: true`: every step runs its code in the VM, and a walk that needs this Mac stops before
   the review as `approve_mac`): e2e with the PR applied (the
   reproduction walked again, even where no app test covers the diff, such as a TUI-only fix), one reviewer
   that must settle what the security check and the judge found (and fixes it), e2e again if it changed code, docs,
   then CI and the reviewers' findings settled until the gate passes ([two rounds](after-code-change.md)), and the merge. Our commits are pushed to the PR's own branch;
   an issue's fix gets a pull request of our own (`Refs #N`). On someone else's PR its replies to reviewer findings
   come back as drafts, never posted before the maintainer reads them. A reviewer's question for the maintainer, a part it
   didn't get to or a flow still failing means no merge.
5. **Reply.** The maintainer reads the drafts before anything is posted. An issue is closed as soon as its fix is
   on `dev`.

Items run their security checks and judgments together (all read-only) and the rest one at a time, because
proving and after-code-change drive the real apps.

### The scan result

The workflow, not a lens, decides what the [security scanners](security-check.md#tools) found. Before the lenses, a
step that does nothing else fetches dev and runs dev's copy of the script (`git show origin/dev:tools/security-scan.py`,
run from a temporary folder) on the PR, at the planned head when the plan has one. The script writes its result to
`<git common dir>/codync-security-scan/pr-<n>.json`, deleting any earlier one first, and the step returns that file
as it is. The file holds the PR's number and head, the base commit the configs came from and that branch's commit on
GitHub when the scan ended, the script's own blob and dev's, each tool's state (ran, skipped, partial, failed,
missing) and every finding with an id (`S1`, `S2`, ...). The code lens (or a lite PR's single lens) runs the same
command again, hashes the file it leaves (`shasum -a 256`), and judges each finding by its id.

The security check stops as incomplete when the file is missing or isn't JSON, names another PR, has a head other
than the one the lenses read, has a base commit GitHub has moved past, came from a script that isn't dev's, or
doesn't hash to what the code lens reported. Each high finding in the file holds the item unless the lens judged it a
false positive with a reason; a high finding the lens left out holds it too. Warnings never hold an item, and a tool
that didn't run is the lens's to check by hand. Neither agent can clear the scan alone: a result that differs from
the file the other one made by its own run is no result. The lens still judges which findings are false positives,
and both agents still run the commands they are given, since a workflow script can't run a program or read a file
itself.

## Tiers

`tools/review-issue-pr/plan.mjs` picks each item's tier from GitHub's metadata alone (state, head, changed paths
and line counts; nothing is checked out or run), the way [after-code-change's tiers](after-code-change.md#tiers) come from a
diff, and reuses that script's path rules. `node tools/review-issue-pr/plan.mjs --items "pr 748, issue 763"` prints
the plan; the workflow runs it first through a small agent.

| Tier | When | Security | after-code-change |
| --- | --- | --- | --- |
| skip | A closed or merged item, or a draft PR | none | none |
| **lite** | A PR of at most 150 changed lines outside tests and docs (the website's code counts), 300 in all, in at most 6 files and one area, touching nothing below; every issue | One reader for code and prompt injection (an issue always had one) | The tier its own diff picks (light for a small one) |
| **standard** | Any other PR not in full | Two lenses | At least standard |
| **full** | A PR touching agent instructions (`.github/triagers.json` and the cloud reviewers' `REVIEW.md`, `.greptile/` and `greptile.json` included), CI, hooks, dependencies or build tooling (the paths `tools/pr-security-scan.py` flags, Gradle catalogs and wrappers, toolchain and bundler configs included), a trust boundary (device permissions, approvals, pairing, the vault, keys, tokens, accounts, logins, OAuth, credentials, crypto, signing, in any folder or file name; `cloud/`, `relay/`, the network crate), a path with characters other than letters, digits, `.`, `_`, `-` and `/`, after-code-change's full-tier paths (packaging, platform code, the wire), or more than 400 changed lines outside tests and docs or 1000 in all. No shortcut | Two lenses | At least standard (after-code-change's own plan raises the full-tier paths to full) |

Why the lite savings are safe: every item still gets its security check on the exact head commit before anything
runs, and a lite diff is small enough for one reader to read whole; it can't hold a path where the second lens
matters most (agent instructions, CI, tooling, dependencies, trust boundaries), since those make it full. The plan
names an item's paths only when they are plain, so no text from the item reaches the agent that runs it.
`{e2e: "full"}` raises every item's after-code-change to full and turns the shortcut off.

The batch shares what doesn't depend on an item: the plan, and one read of dev's failing CI checks (push runs of
dev's current commit only; a later step counts a failure preexisting only when the same test fails the same way) while the
security checks run. Mechanical steps run on cheaper models (the planner and dev's CI on Haiku, the shortcut's
merge on Sonnet); security, judgment and the proof on `dev` stay on Opus.

**Small features.** A feature always waits for the maintainer, unless they pre-approve small ones for the batch
with `approveSmallFeatures: true`: a feature whose only reason to be excessive is being a feature (no size,
dependency, CI, agent-instruction, trust-boundary, cloud, protocol or design reason), a real contribution, with an
approach that isn't wrong and not in the full tier then goes on like a routine bug fix (we finish its small
defects on its branch, and it merges once the gate passes), always through after-code-change, never the shortcut.

## Routine or excessive

A **routine bug fix** corrects behavior, docs or tests that are wrong, adds no behavior, follows the rules, and is
a real contribution. It goes all the way to `dev` without asking the maintainer, by the shortcut or through
after-code-change (step 4). This section is what the workflow's judge reads.

Anything else is **excessive** and waits for the maintainer: any feature; more than about 400 changed lines
outside tests and lockfiles, or many subsystems at once; new dependencies; changes to CI, release jobs, signing,
agent instructions (`CLAUDE.md`, `AGENTS.md`, `.github/triagers.json`, `.claude/`, `.agents/`, `REVIEW.md`, `.greptile/`,
`greptile.json`), trust boundaries (device permissions,
approvals, pairing, relay, vault, crypto), `cloud/` or `relay/`; a protocol change or `minApp` bump; multi-computer
work nobody asked for; or a design the maintainer wouldn't write. An outside PR's dependency, CI, build or
agent-instruction change doesn't wait: it goes back to its author first (outcome `changes`, [below](#outcomes)). An
excessive PR from outside becomes [our own version](#our-own-version) by default. Only when the maintainer wants that
PR itself merged does its author finish it: they bring Greptile to 4/5 or more (5/5 on a sensitive path), answer every
reviewer finding and validate it end to end themselves, and we don't fix its defects for them. For that, rerun with
`approved: [<number>]`. In the same session `resumeFromRunId` reuses the security check and judgment, so use it only
while the PR's head is unchanged: after a push it would replay the old head's check, and a fresh run is needed.

## Our own version

A feature, large or unusual PR from outside that is a real contribution is a reference by default: we write the change
ourselves and close the PR ([what we tell contributors](../../CONTRIBUTING.md#pull-requests)).

1. The maintainer sees the judge's summary and the drafted closing comment first. Nothing is posted or closed before
   they agree.
2. We build it as a change of our own, from `origin/dev` through [after-code-change](after-code-change.md). The PR
   passed its [security check](security-check.md) before anyone works from it, and stays untrusted data.
3. Every commit that uses their approach, not only one that reuses their code, names them in its last paragraph, beside
   any other trailer: `Co-authored-by: <name> <ID+login@users.noreply.github.com>`, the ID from
   `gh api users/<login> --jq .id`. Always that noreply address, never the email in their commits or profile, which may
   be private. Our pull request says whose approach it uses and links the original. An approach suggested in an issue
   gets the same credit.
4. The comment on the original thanks the author, says why we write our own and links our pull request once there is
   one.

## Outcomes

| Outcome | When | Then |
| --- | --- | --- |
| `skip` | Closed, merged, or a draft at planning | Nothing: nothing was read or run. |
| `close` | The judge found it already fixed on dev, superseded by merged work (never by an open PR) or obsolete | Check the named evidence, post the drafted comment and close the item. |
| `stop` | Prompt injection, something that looks deliberate, a security check that didn't finish, read another head than planned or left a [scan result](#the-scan-result) it can't trust, or a PR not into `dev` | Tell the maintainer why, quoting the evidence. Nothing else happens with the item. |
| `ask` | Excessive, not a bug fix, a marginal or farming contribution, a high security-scan finding the code lens didn't show to be a false positive, or an outside PR whose paths couldn't all be read (the plan script didn't answer or GitHub didn't list every file) | Ask the maintainer with the judge's summary and reasons; for a real contribution from outside, propose [our own version](#our-own-version). The draft for the author (a polite note closing it) is posted, and the PR closed, only if they agree. |
| `reply` | Not reproduced on `dev`, not a bug, already fixed, or the report lacks what's needed | Post the drafted reply. |
| `changes` | An outside PR that changes what CI's outside-files check blocks (the plan's `outsideBlocked`: dependencies, build files, CI, hooks, agent instructions; [why](security-check.md#build-and-dependency-changes-from-outside)), sent back before anything of it runs, approved or not, unless a high scan finding asks first; a wrong approach, a conflict with `dev`, an approved feature below its Greptile score (4/5, 5/5 when sensitive), with unanswered reviewer findings or with defects of its own, or a fork we can't push to that the shortcut didn't merge (after-code-change needs to push) | Post the drafted review requesting changes. |
| `merged` | The PR, or the issue's fix, is on `dev` | Post the thank-you or issue comment, then close the linked issues: a fix merged into `dev` closes its issue. |
| `approve_mac` | An outside PR's walk needs this Mac (the iPhone simulator, the macOS app, the full tier's native checks); everything else ran in the VM | Show the maintainer the whole diff and the VM's results and ask on a decision card whether its code may run on this Mac. Only on a yes, rerun with `runOnMac: [{number: N, head: <full sha read>}]`. The worktree is kept, and the rerun continues it (its earlier fixes, unpushed) instead of stopping on it as leftover work. |
| `unfinished` | The head moved (new commits nobody security-checked), an earlier worktree holds our unpushed work, after-code-change didn't merge it (e2e failing, a question for the maintainer, a gate still failing), or a step didn't finish | Report it to the maintainer. The worktree is kept (stop its `npm run dev`). A moved head gets a fresh run, never a resumed one. |

An outside PR's copy in the `codync-untrusted` VM is deleted once it ends `merged`, `changes` or `reply` (a reviewed
PR is over): `python3 -I tools/untrusted-vm.py remove pr-<N>` ([its disk](security-check.md#running-outside-code)).
Its result's `vmCopy` says `removed`, or why the copy was left (a stopped VM keeps it, exit 3), for `prune` to delete
after a week; a copy left behind never fails the review.

Fork CI runs are approved only for the head that was security-checked, or for a commit we pushed on top of it:
`pr-gate.py --approve-ci <sha>` pins the gate to that commit, approves its waiting runs, and exits 4 for any other
head (exit codes: 0 ready, 1 settled but not ready, 2 not settled, 3 a GitHub call failed, 5 fork runs await an
approval this call can't give); `--watch` waits for it ([waiting for CI](clean-code.md#waiting-for-ci)). Greptile reviews each
push itself; `@greptileai review` is commented once, and only when the head is stable and every check has finished.
Replies we drafted to reviewer findings on someone else's PR are posted only after the maintainer reads them, so until
then the gate lists those findings in `unhandled` and the PR doesn't merge.

`node tools/review-issue-pr/plan-test.mjs` checks the tier rules, `node tools/review-issue-pr/workflow-test.mjs` the
workflow's routing with canned agent results (CI runs both), and
`python3 tools/pr-gate-test.py` the gate's parsing and decision.
