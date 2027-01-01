---
description: Read when you meet a script of the merge process (pr-gate, run-long, work-queue, push-guard, plan, host-tests, pr-prove, bash-guard) and ask what it is for, or what starts it.
---

# The scripts of the merge process

Our own, in `tools/`. Each takes one decision away from the agent: whether to look again, whose turn it is, which tests to run, whether a change may go on. Most answer in a line that says what to do next. Hardly any has to be remembered, since a git hook, CI or another script starts it.

Each script's first lines say how to use it, and its test stands beside it (`<name>-test.py` or `.mjs`). What went wrong before it was there: [why the rules are there](why.md).

## Contents

- [What runs the whole process](#what-runs-the-whole-process)
- [Waiting and taking turns](#waiting-and-taking-turns)
- [Picking the tests](#picking-the-tests)
- [Judging a change](#judging-a-change)
- [Refusing a mistake](#refusing-a-mistake)
- [Worktrees](#worktrees)
- [What a gate says](#what-a-gate-says)

## What runs the whole process

| | What it does | Started by |
|---|---|---|
| `.claude/workflows/after-code-change.js` | Takes a written change to its merge. It is a program that starts a new agent for each step, so the order, the repeats and the time limits aren't left to a long conversation | An agent in Claude Code, from the change's worktree ([how](../after-code-change.md#running-it)) |
| `.agents/skills/after-code-change/SKILL.md` | The same steps as instructions, since Codex runs no such program | An agent in Codex |
| `.claude/workflows/release-pr.js` | Cuts a release and works its gate; it merges only when a person said so | An agent, [asked for a release](../development/releases.md#github-releases) |
| `.claude/workflows/review-issue-pr.js` | Checks and answers what other people opened | An agent, [before it acts on one](../issue-pr-review.md) |
| `.github/workflows/final-run.yml` | Holds the slow suites back until the label `ready-to-merge` | Each slow workflow, as its first job ([how](../pr-loops.md#which-jobs-run-when)) |

## Waiting and taking turns

| Script | The problem it solves | Started by |
|---|---|---|
| `pr-gate.py --watch` | An agent that asks CI again and again pays for its whole conversation each time | The steps that wait for a pull request; a thread, in the background ([waiting for CI](../clean-code/waiting.md#waiting-for-ci)) |
| `run-long.py` | A wait of over five minutes in one call outlives a step's prompt cache | An agent, for anything over four minutes; `bash-guard.mjs` refuses it otherwise ([how](../clean-code/waiting.md#waiting-for-anything-else)) |
| `work-queue.mjs` | Agents on one computer asked each other whose turn it was | The scripts that do heavy work: `run-long.py`, `xcodebuild.sh`, `host-tests.py`, `maestro-run.mjs` and the host build of `npm run dev` ([what waits](../working-together.md#heavy-work-takes-turns)) |
| `simulator-places.mjs` | A third open iPhone simulator took the memory of a 32 GB Mac. It says who may open one, and which one nobody uses is shut down for it | `work-queue.mjs`, for each run that opens one ([how](../dev-app/idle-simulators.md#how-many-are-open-at-once)) |
| `step-clock.py` | Time in that queue used up a step's limit | Each step as it starts; `run-long.py` tells it of a wait ([time limits](../after-code-change/time-limits.md)) |

## Picking the tests

| Script | The problem it solves | Started by |
|---|---|---|
| `after-code-change/plan.mjs` | Running everything for each change. It reads the diff, and gives the tier, the flows and specs, and the change's size | The first step of after-code-change; the Claude review, for the tier ([how tests are picked](../after-code-change/tiers-and-tests.md#how-tests-are-picked)) |
| `host-tests.py` | Running the host's whole suite on every push | CI on each push; a Mac before a push, for [Rust that only macOS runs](../pr-loops.md#macos-own-rust-tests-before-a-push) ([what runs when](../test-stack/host-tests.md#what-runs-and-when)) |
| `cloud-tests.mjs` | Emulators and Rust builds on a computer many worktrees share. It has GitHub's machines run chosen tests of a branch that has no pull request yet | The agent that walks the change, with the command `plan.mjs` gives ([how](../test-stack/in-the-cloud.md)) |
| `mac-walk.py` | Code that only a Mac builds, changed on Linux or Windows, reached `dev` untested | `pr-gate.py`, which holds the merge until it is done ([how](../test-stack/who-tests-what.md#a-mac-walks-what-only-it-builds)) |
| `maestro-times.mjs` | One phone shard ended long after the others | The phone suites in CI ([shards](../test-stack/ci-jobs.md#phone-shards-that-end-together)) |

## Judging a change

| Script | The problem it solves | Started by |
|---|---|---|
| `pr-gate.py` | "It should be fine to merge". It reads the checks, reviews, answers and conflicts of one exact commit, and says whether that commit may merge | The gate and merge steps of all three workflows ([what it asks for](../clean-code/pull-requests.md#into-dev-through-a-pull-request)) |
| `pr-prove.mjs` | A bug fix whose test proves nothing | CI, on each pull request titled `fix` ([Prove](../test-stack/ci-jobs.md#the-prove-check)) |
| `ci-burn-in.mjs` | A new flaky test shows up later, on somebody else's pull request | CI, when a pull request changes desktop specs or Android flows ([burn-in](../test-stack/ci-jobs.md#burn-in)) |
| `claude-review.py` | The model that reviews must not be able to post, or to run the code it reads. This checks its answer and posts it from a job of its own | CI, once for each pull request ([the reviewers](../after-code-change/reviewers.md#the-reviewers)) |
| `ui-screenshots/run.mjs` and `text-fit.mjs` | A change to a shared style moves screens nobody opened, or a longer word runs out of its box. The first shows which screens differ, the second which texts don't fit | Anyone, by hand ([UI screenshots](../ui-screenshots.md)) |
| `flaky-report.mjs` | Guessing which test is flaky. It ranks them from CI's logs | Anyone, by hand ([ranking](../test-stack/flaky.md#ranking-flaky-tests)) |

## Refusing a mistake

| Script | What it refuses | Started by |
|---|---|---|
| `hooks/bash-guard.mjs` | Commands agents keep getting wrong: polling CI, long waits, `pkill -f`, `--no-verify`, Android on this computer, an iPhone simulator opened past the queue | Claude Code, before each shell command ([the whole list](../clean-code/lint-rules.md)) |
| `push-guard.py` | A push while a check or reviewer is still at work, and Rust for macOS that no Mac has tested | git, before a push ([one push a round](../pr-loops.md#one-push-a-round)) |
| `repo-lint.mjs` | What no language's linter sees: a pull request over the size limit, a fixed wait in a test, an untranslated text, a docs page that is too long | git, before a commit, and CI ([lint rules](../clean-code/lint-rules.md)) |
| `swiftlint/run.mjs` | iPhone Swift that breaks the app's UI rules, such as a system menu where the app has its own | git, before a commit on a Mac, and CI on each pull request ([the iPhone's UI rules](../clean-code/lint-rules.md#the-iphones-ui-rules)) |
| `commit-msg.mjs` | A commit message or a pull request title out of its format | git, on each commit; CI and the gate, for the title |
| `media-check.mjs` | Pictures and videos in git's history | git, before a push, and CI ([screenshots](../after-code-change.md#screenshots)) |
| `security-scan.py` | Secrets, and risky code or dependencies that a pull request adds | CI ([security tools](../security-check.md#tools)) |

## Worktrees

| Script | The problem it solves | Started by |
|---|---|---|
| `seed-worktree.py` | A new worktree compiled everything from nothing | git, when a worktree is made ([build cache](../build-cache.md)) |
| `cleanup-dev-leftovers.py` | Merged worktrees, their sandboxes and test phones filled the disk | The last command after a merge; by hand, or daily as a routine ([cleaning up](../dev-app/cleaning-up.md)) |
| `open-simulators.mjs` | A worktree's iPhone simulator stayed open for hours after its last test and held 6 to 9 GB of memory. It shuts one down after ten minutes without use | Every script that opens or uses one, such as `ios-simulator.mjs` and `maestro-run.mjs` ([how](../dev-app/idle-simulators.md)) |
| `stop-port.mjs` | `pkill -f` stopped the wrong process, the agent's own shell among them | An agent, to stop a server by its port ([stopping processes](../after-code-change.md#stopping-processes)) |

## What a gate says

`pr-gate.py --watch` stays silent for as long as nothing can be decided, then prints one line. This one is made up, and broken into three to fit:

```text
GATE not_ready pr=1234 head=abc1234 ci=fail score=5/4 unhandled=2
  why=ci,unhandled failing="host / test -> …/gate-1234-job7.log"
  details=…/gate-1234.json
```

A check failed, and the end of its log is in the file named there. Greptile gave 5 where 4 is needed, and two findings have no answer yet. The agent opens that log and the two threads, and nothing else. The other words it can say, such as `ready` and `final_due`, stand with [their exit codes](../clean-code/waiting.md#waiting-for-ci).
