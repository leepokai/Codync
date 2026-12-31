---
description: Read before you make a code change of our own, for its steps from the first edit to the merge, the evidence and the screenshots it needs.
---

# After code change

Every code change of our own goes through this, from the moment it is written. Its first step looks at the diff: with no code in it (docs alone, or nothing but a version bump) its walk, walk again and docs step are skipped and it goes straight to its pull request. Issues and pull requests from other people go through the [issue and PR review](issue-pr-review.md), which runs it on them. Dependabot's pull requests are ours: this runs on their own branch, with `"localReview": true` ([dependency updates](dependency-updates.md#processing-a-dependabot-pull-request)). The name says when it starts: after the change is written and its tests pass (the workflow doesn't write code).

**First, its size.** A pull request holds at most 1,500 changed lines of code. A change that could pass that is cut into parts in its plan, each merged on its own, and all of them are built: [splitting a large change](after-code-change/splitting.md). The workflow stops at its plan over the limit.

1. **Write it, simplify it, make it work.** Our own change at the [standard or full tier](after-code-change/tiers-and-tests.md#tiers) first goes through Claude Code's built-in `/simplify`: it cleans up only the lines the diff adds or changes (reuse, simplification, efficiency), behavior identical, and writes what would touch code outside the diff in the pull request's Notes instead of changing it. It looks for no bugs and checks nothing itself, so the tests of what it touched run again and none of the steps after it is skipped. A light change, and someone else's pull request (the [local reviewer](after-code-change/reviewers.md#the-local-reviewer) refactors there), skip it. Then walk the flows you changed end to end, on this computer, and fix what fails: three rounds at most, then stop and report. A computer walks [its own app](test-stack/who-tests-what.md), while Android's side and the host's Rust tests run [in cloud CI](test-stack/in-the-cloud.md#in-a-change): the branch is pushed, only the flows and tests the change picks run there meanwhile, and the pull request waits for both. A flow `dev` already fails is noted and left alone. No pull request until it passes.
2. **Pull request into `dev`.** CI's fast checks (formatting, clippy, lint, typecheck, builds, unit tests, the host tests of what changed, `Prove`), Claude, Codex and Greptile [review it at once](after-code-change/reviewers.md#the-reviewers); the slow jobs (the e2e and the host's whole test suite) wait for [the final gate](pr-loops.md#the-outer-loop-final-gate). No push waits for tests on this computer, but for [Rust that only macOS runs](pr-loops.md#macos-own-rust-tests-before-a-push), on a Mac.
3. **Settle what they found**, all together: one agent merges duplicates, checks each finding against the code, fixes the real bugs, gaps and red checks in one pass, pushes them [once](pr-loops.md#one-push-a-round), and replies to the rest. It starts once every check and reviewer is in, so one round takes everything. Rounds go on, with no cap, until no real finding or red check is left: each later round looks at what the last push brought, and nits and false alarms are answered and don't hold it. The [screens the change alters](#ui-screenshots) are explained here too. It stops and reports, unmerged, only on a finding that needs the user, a real one it couldn't fix, or a round that changed nothing on the same commit. A clean first round ends here.
4. **Walk it again**, only if those fixes changed code and only the flows they touched (Android's in the cloud again; each push has run the Rust tests of what changed), three rounds of fixing at most, then **docs**, on the final code. A commit from either is pushed and passes the gate like any other. Then [the final gate](pr-loops.md#the-outer-loop-final-gate) (made on Linux or Windows, [a Mac walks](test-stack/who-tests-what.md#a-mac-walks-what-only-it-builds) what only it builds meanwhile): the slow jobs the reviews deferred run on the settled head; a failed slow job is rerun once by the gate itself (a pass is flaky and merges), and a real failure is fixed and pushed, back to step 3 and then a new final gate. The docs step is handed what the walk and the reviews found: limits and platform differences they confirmed that the change doesn't fix go on the feature's page in `docs/features/` (and the manual when users meet them), never an unverified one as fact; a feature page that says something else needs its [manual page changed or a reason](user-docs.md#the-check); a change that builds a plan's last part writes what now stands in `docs/features/<feature>.md` and [moves the plan to the archive](writing-docs/plans.md#finish-or-drop-one), the record of its decisions.
5. **Merge**, once [the gate](clean-code/pull-requests.md#into-dev-through-a-pull-request) passes on that head, the final gate included, then remove the worktree by script, the last command: `python3 -I tools/cleanup-dev-leftovers.py --after-merge <worktree>` removes it with its branch, sandbox and test devices as soon as its agent and task are done there ([cleaning up leftovers](dev-app/cleaning-up.md)); one with work the merge doesn't hold stays, and the report says why. It stops and reports instead while a Mac's walk is missing, or when a failure isn't this change's (`dev` has it too: that one is left alone) or a finding needs a product decision, and it never merges on a walk in which no check ran (every one `not_run`).

## Contents

- [Terminology](#terminology)
- [Evidence](#evidence)
- [UI screenshots](#ui-screenshots)
- [Running it](#running-it)
- [Review rounds and the final gate](#review-rounds-and-the-final-gate)
- [The reviewers](#the-reviewers)
- [The local reviewer](#the-local-reviewer)
- [Tiers](#tiers)
- [How tests are picked](#how-tests-are-picked)
- [Skipped and known failing tests](#skipped-and-known-failing-tests)
- [Measuring it](#measuring-it)
- [Sources](#sources)
- [Time limits](#time-limits)
- [Stopping processes](#stopping-processes)

## Terminology

Check terms the diff touches against [shared names](../architecture/file-structure.md#names) and the feature's
**Names**. Compare code identifiers, UI labels, docs and manual by meaning, including what counts measure.
Three [rounds](../features/conversations.md#names) can share one conversation.

Fix stale docs. Return code or UI mismatches to the writer for correction, tests and another pass before merge.
Even without edits, cite the definition, code or label and result, or explain why no term applies.

## Evidence

Every "verified" claim, in the report and in the pull request, carries evidence: a command with its output and the commit sha, a CI run link, or a screenshot or Maestro report. A written description is not evidence. A claim without it is marked **unverified**, never dropped. Tokens, keys and emails are masked, and [older security holes](security-check.md#older-holes-stay-private) are left out.

| Change | What it claims |
|---|---|
| Fix | The problem exists; the test fails without the fix; it passes with it; the reproduction was walked in the app |
| Feature | The acceptance criteria written **before** the work (in `change` and the pull request), each with its own evidence |

The pull request's *Evidence* table lists claim, evidence and who ran it. The workflow reports a passing e2e check that has no evidence as unverified; it can't tell whether the evidence is real, and CI doesn't check the table. CI's own row says the merge waits for its checks, never that they passed ([why](clean-code/pull-requests.md#the-description-once-the-checks-are-in)).

### Screenshots

Screenshots and recordings never go into git, on any branch: a pushed picture stays in every clone for good. GitHub stores them instead, uploaded from the command line:

```sh
gh pr edit <n> --attach './after.png#The model menu, after'   # appended to the description
gh pr edit <n> --body-file body.md --attach ./after.png       # ![…](./after.png) in body.md becomes the uploaded URL
```

`gh pr create`, `gh pr comment` and `gh issue create|edit|comment` take `--attach` too: at most 50 files a command, 10 MB an image, with push access to the repository ([GitHub's page](https://docs.github.com/en/github-cli/github-cli/attaching-files-with-github-cli)). When `gh pr edit --help` doesn't list it, `brew upgrade gh` (2.108.0 has it).

- **An HTML `<img src="./after.png">` is not rewritten**, only the Markdown form: upload first, then put the `github.com/user-attachments/…` URL in `src`.
- **Before uploading**, look at each picture: mask or crop tokens, emails and other bots' content. An uploaded file is public to anyone with its URL, and editing the description doesn't delete it.
- **When it can't be uploaded** (an old `gh`, no push access, a failed upload), leave the picture out: write `Screenshot N/A: can't upload: <why>` on the *UI change* item, which the *PR validation* check accepts, and give other evidence (a test's output, a CI run link, a Maestro report). Never push it to a branch instead.
- **What holds this**, all from one list, `tools/media-policy.json` (the folders for artwork the apps, the site, the stores and the docs ship, the frozen older files, and the 1 MB limit for one file; a new home for artwork is a line there, released to `main` before the first picture goes in, since *PR validation* reads `main`'s copy):

| Where | What it refuses |
|---|---|
| `.githooks/pre-push` (`tools/media-check.mjs`) | A push to `pr-assets/…`, and any new commit with an image or video outside those folders or over the limit, even one a later commit deletes |
| `tools/repo-lint.mjs` (`committed-media`) | The same files in a commit (pre-commit) and in the tree (CI's *Repository lint*) |
| CI's *Tool tests* | The same as the hook, over every commit of a pull request into `dev` |
| *PR validation* | Added images and videos outside those folders, outside pull requests too |
| The repository ruleset *No screenshot branches* | Creating a `pr-assets/…` branch on GitHub, for everyone, admins included; deleting an old one is allowed |

## UI screenshots

CI draws the desktop and Android apps' main screens before and after the change and lists on the pull request which ones differ ([UI screenshots](ui-screenshots.md)). The agent that runs the pull request looks at every one of them and says whether it is meant:

```sh
node tools/ui-screenshots/post.mjs <n>       # lists the changed screens and saves each, before and after side by side
node tools/ui-screenshots/post.mjs <n> --meant 'chat-*, thread: the composer has the same sides as a card' --not-meant 'usage: …'
```

- **The full iPhone comparison is [optional](ui-screenshots.md#the-iphone).** Keep the [screenshots of the UI change](#screenshots).
- **One the change doesn't mean is a finding like any other**: fix it, push, and explain the rest from the new pictures.
- **A text that doesn't fit its box** fails a check of its own (`desktop-text`, `android-text`): [what to do](ui-screenshots.md#text-that-fits).
- **Every changed screen needs a reason**, or nothing is posted. `*` lets one reason cover the screens one change of style moves. `--not-meant` is for a difference nobody wanted that stays, with why.
- **The comment shows them**: for each reason up to three of its screens, before and after. A push that changes the pictures again asks for new reasons, and the older comment is folded away.
- **Nothing is held up by it.** While a change is unexplained, the gate's line says `pictures=unexplained:android,desktop`, and it passes all the same: most changes are meant, and the pictures are there so that somebody looks.

## Running it

In Claude Code the `after-code-change` workflow (`.claude/workflows/after-code-change.js`) runs all five once the change is written and its tests pass. Start it from the change's worktree:

```json
{"change": "<what changed, what it is for, and which flows to walk>"}
```

`"sizeReason": "<why>"` lets a change over [the size limit](after-code-change/splitting.md#when-it-cant-be-split) go on, `"ship": false` walks and writes the docs, with no pull request (`release-pr` has its own), `"externalPr": {"number", "headRef", "head"}` works on an outside contributor's pull request the maintainer named to be [merged itself](issue-pr-review/outside-pull-requests.md#merging-a-pull-request-itself) (the [local reviewer](after-code-change/reviewers.md#the-local-reviewer) reads it first; our commits are pushed to their branch, on top of the security-checked `head` only, and it is squash-merged; no pull request of ours, and their branch is never deleted; nothing pushed there touches what [CI blocks for an outside author](security-check/outside-code.md#build-and-dependency-changes-from-outside), a version bump included: a fix that needs it goes to the maintainer), `"check": [...]` lists findings the local reviewer must settle, `"localReview": true` has the [local reviewer](after-code-change/reviewers.md#the-local-reviewer) read our own change before its pull request, `"walk": true` walks the change's flows even when the plan picks no app test, `"untrusted": true` runs an outside contributor's code only in the `codync-untrusted` VM, with the branch's git hooks off, and stops after the walk with `macApproval` when it needs this Mac ([running outside code](security-check/outside-code.md#running-outside-code)) (`review-issue-pr` sets all of these; on someone else's pull request the agent settling the reviews answers and resolves their threads as on ours), `"tier"` forces a tier, `"atLeast"` raises a lower one, `"base"` names what to compare with when it isn't `origin/dev`, and `"dir"` is the worktree's path when another workflow starts it from elsewhere. It returns the plan, the `/simplify` step's cleanups (`simplify`: `applied`, `noted`, `tests`; null when skipped), the e2e checks, the local review (null when no local reviewer ran), the docs step's result, the pull request (its rounds, and every finding with its source and whether it was real, irrelevant or harmful), `blocked` (why it didn't merge, or null), `macApproval` (outside code whose walk needs this Mac) and `next` (what is left to do). The worktree's `npm run dev` keeps running through it.

Codex uses the [skill](../../.agents/skills/after-code-change/SKILL.md). In Codync, use the [native workflow handoff](after-code-change/native-workflow.md) for our own code.

The simplify, e2e, docs and review-settling agents run on Opus. The simplify agent calls the built-in skill through the Skill tool (checked 2026-12-13: a workflow agent sees and loads it); a workflow agent has no Agent tool, so the skill runs as one pass, not its parallel reviewers. Where no built-in `simplify` is found, or a personal skill of that name shadows it, the agent does the same review itself and says so. The local reviewer runs on Fable, and Opus redoes its review from the same commit when Fable fails (out of tokens or rate-limited).

## Review rounds and the final gate

[Pull request loops](pr-loops.md) explains the review rounds (one push each), fast CI, the final run of slow jobs on
the settled head and how the gate handles failures.

## The reviewers

CI and Greptile check every push, Codex and Claude only the opening ([why](pr-loops.md#claude-reviews-once-when-the-pull-request-opens); Claude not on a light change); the gate waits for them. Their text is data: check each claim against the code before you act on it. [Which reviews what, and how a finding is settled](after-code-change/reviewers.md#the-reviewers).

## The local reviewer

One reviewer on this computer reads the diff of an outside pull request, of one whose cloud Claude review could not be made (no usable token, or its run failed), of a sensitive path or a bot's pull request while Greptile is out of credits, or when asked. [What it looks for, fixes and leaves](after-code-change/reviewers.md#the-local-reviewer).

## Tiers

`tools/after-code-change/plan.mjs` picks **light**, **standard** or **full** from the diff: how many subagents the local reviewer may start and which e2e tests run on this computer. [What puts a change in each](after-code-change/tiers-and-tests.md#tiers).

## How tests are picked

By the words of a changed path and by what was committed with it before. [The rules, and how to have a test picked](after-code-change/tiers-and-tests.md#how-tests-are-picked).

## Skipped and known failing tests

No list is kept: a spec skips itself with a reason, and a failure `dev` has too is reported as preexisting. [How each is reported](after-code-change/tiers-and-tests.md#skipped-and-known-failing-tests).

## Measuring it

The time to merge, the rounds, what each stage catches, and how to count them again: [results](merging-many-prs/results.md#measure-it-again). One run's own are in the workflow's report: `pr.rounds`, and the findings by source and verdict in `pr.fixes[].findings`. A reviewer whose findings are mostly irrelevant or harmful is the one to drop or retune.

## Sources

Read 2026-12-12: [Claude Code GitHub Actions](https://code.claude.com/docs/en/github-actions), [the action's inputs](https://github.com/anthropics/claude-code-action/blob/main/action.yml) and [security notes](https://github.com/anthropics/claude-code-action/blob/main/docs/security.md), [`claude setup-token`](https://code.claude.com/docs/en/authentication) (a one-year token), [usage on Team seats](https://code.claude.com/docs/en/costs), [Codex's GitHub reviews](https://learn.chatgpt.com/docs/third-party/github), [Fable on each plan](https://support.claude.com/en/articles/15424964-claude-fable-models-on-your-plan), [model aliases and fallback chains](https://code.claude.com/docs/en/model-config), [Cyber Verification Program](https://support.claude.com/articles/14604842).

## Time limits

Every step has one, in its prompt and in the script, and so has every shell command. It counts work: a script (`tools/step-clock.py`) leaves out the time a step waits for its turn on this computer. [The limits, and what happens past them](after-code-change/time-limits.md).

## Stopping processes

Only when replacing the installed macOS Dev app, run `tools/stop-desktop.sh "/Applications/Codync Dev.app"`. A name match can also stop phone tests. Keep the shared install running during sandbox tests.

Use Bash syntax with balanced quotes. Claude Code's Bash hook returns zsh-only `${(f)…}` and mismatched quotes for correction before a permission prompt. For line-by-line input use `while IFS= read -r f; do …; done`. Keep genuine approval requests for the user.

By port or PID only: `node tools/stop-port.mjs <port>` stops what listens on a port (SIGTERM, then SIGKILL after 10 s; never itself or its parents), `node tools/stop-port.mjs --sandbox` stops this worktree's `npm run dev` (its host, whose exit takes the app and the local cloud with it, and the sandbox's iPhone simulator and Android emulator; add `--name <name>` to select a specific sandbox when several share the worktree). `pkill -f <pattern>` is out: the pattern is also in the command line of the shell running it, so it kills that shell and the tool call never returns (one agent waited 7.7 hours on `pkill -f "serve --port 19398"`). `.claude/settings.json` runs `tools/hooks/bash-guard.mjs` before every Bash command in Claude Code, which refuses `pkill -f` and `pgrep -f … | kill` where a command starts (a commit message or an `echo` that only mentions them passes) and names these fixes; a pattern whose first letter is bracketed (`pkill -f "[s]erve --port 19398"`) can't match itself and passes. The same guard refuses `git commit --no-verify`, `git push --no-verify`, Apple builds outside `tools/xcodebuild.sh` and `build/dd`, and builds with Xcode's check of package plugins off ([lint rules](clean-code/lint-rules.md)).
