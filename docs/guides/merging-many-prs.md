---
description: Read when you ask how one maintainer with agents merges so many pull requests a day, what merges them by itself, what a person still decides, or what limits the number.
---

# How one maintainer merges up to 70 pull requests a day with agents

A person says what to build. Many agents then work at the same time, each on one change in a git worktree of its own, and each change takes itself to its merge into `dev`: the agent tries it on the real apps, other agents review its pull request, the slow tests run once at the end, and a script says whether it may merge, never an agent's opinion.

| Pull requests of our own merged into `dev` | |
|---|---|
| The most in a day | **70**, on 2026-12-23: 37 bug fixes, 10 features, 10 changes of tests, 6 of docs, 5 of CI, 2 others |
| A middling day | **36.5**, the median of the 20 days from 2026-12-11, the first whole day on which every change went through a pull request, to 12-30 (722 in all; the fewest was 13) |
| The longest stretch with no person in it | 10.8 hours on 2026-12-21, with 20 merged |

These numbers say how many, not how good or how fast. A pull request [takes longer than it did before](merging-many-prs/results.md#how-long-one-takes), and nobody has counted how many needed a second fix after their merge. Dependabot's and outside contributors' pull requests are not in them. Their method, and what else was measured: [results](merging-many-prs/results.md).

## Contents

- [What makes the number possible](#what-makes-the-number-possible)
- [One change, from start to merge](#one-change-from-start-to-merge)
- [Who decides each step](#who-decides-each-step)
- [A real one: #1682](#a-real-one-1682)
- [What limits the number now](#what-limits-the-number-now)
- [Pages](#pages)

## What makes the number possible

The most important first.

1. **Many changes are under way at once, each in a folder of its own.** Each long piece of work is a [thread](../features/work.md): an agent session of its own, in a worktree that starts from `origin/dev` and comes back [as a pull request only](working-together.md). Between 07:50 and 16:00, agents ran commands in 25 worktrees on 2026-12-29, in 10 on 12-30 and in 26 on 12-31. Nothing is locked: when two change the same lines, Codync [tells the later one](../features/work.md#overlap-notice), and the one that merges second resolves the conflict (23% of 693 pull requests had one, 12-11 to 12-30). A new worktree is warm from the start: a hook clones another one's build output, so the host's first build takes 1.4 s and not 133 ([build cache](build-cache.md)). Heavy builds and phone test runs [take turns by themselves](working-together.md#heavy-work-takes-turns), so nobody asks whose turn it is.
2. **Each pull request goes all the way by itself.** It opens only after the changed flows worked on the real apps, is reviewed until no real finding is left, and is tested in full once. What fails on the way goes back to the agent, not to a person. Of the 288 merged from 12-21 to 12-28, 45% changed no more code once they were open.
3. **Scripts hold the rules and do the waiting.** No agent has to remember that it may not push yet, or judges by itself that a change is ready. A mistake is refused at the moment it is made, by a message that names the fix: the hook on agents' commands did that 471 times from 12-03 to 12-28. And while CI runs, the model doesn't have to. One command waits and wakes the agent when there is something to decide: on 12-27 a thread spent 4.9 of its 6.2 hours waiting like that, without a single model call. That is what lets agents work through a night.
4. **Pull requests are small, and slow tests run once, in the cloud.** One holds [1,500 changed lines of code at most](after-code-change/splitting.md), and half of the 70 changed 145 or fewer. The suites that take 15 to 55 minutes run on the final commit only, so a round of review fixes doesn't wait for them. Since 2026-12-30 the host's whole suite runs on four machines per system: 15 minutes on Linux where it took 41.
5. **A person decides only what a script can't**: what to build, what the product should do, and when a release goes out. In the month to 12-28 a person answered 108 choices and 88 approvals for all the bots on that computer, which finished 473 tasks.

What went wrong before each of these rules existed: [why the rules are there](merging-many-prs/why.md).

## One change, from start to merge

```mermaid
flowchart TD
    idea(["A person says what to build"]) --> one
    subgraph one ["1. Before the pull request"]
        write["In a worktree of its own: write it with its tests, clean up what the diff adds"] --> walk{"Walk the changed flows on the real apps: do they work?"}
        walk -- "no: fix it" --> walk
    end
    walk -- yes --> two
    subgraph two ["2. Inner loop: review"]
        review["Pull request into dev: other agents review it, CI runs the fast checks"] --> found{"Every review and check is in: is a finding real, or a check red?"}
        found -- "yes: fix all of it, push once" --> review
    end
    found -- no --> three
    subgraph three ["3. Final gate"]
        slow["Walk what the fixes touched, update the docs, run the slow tests on that commit"] --> green{"All green?"}
        green -- "no, the first time: rerun what failed" --> slow
    end
    green -- "failed twice: fix it, push" --> two
    green -- yes --> merged(["Merged into dev, its worktree removed"])
    walk -- "still broken after three rounds of fixing" --> person(["Stops unmerged and reports to the person"])
    found -- "it needs a product choice, or can't be fixed" --> person
```

It also stops when a step [runs out of time](after-code-change/time-limits.md) or keeps failing on the same commit with nothing to push. A change of docs alone skips the walk and goes straight to its pull request.

The five steps an agent follows are in [after code change](after-code-change.md), the two loops and which job runs when in [pull request loops](pr-loops.md). What each computer tests, and what the cloud does: [who tests what](test-stack/who-tests-what.md).

## Who decides each step

| Step | Decided by | When the answer is no |
|---|---|---|
| What to build, and a product choice that comes up on the way | A person | The change waits, unmerged |
| Which flows and tests the change needs, and whether it is small enough | `tools/after-code-change/plan.mjs`, from the diff | Over 1,500 lines it stops there, to be [split](after-code-change/splitting.md) |
| The change works | The agent that walks it, with [evidence](after-code-change.md#evidence) for every claim | Three rounds of fixing at most, then it stops |
| A reviewer's finding is real | The agent that settles the reviews, [by a test or a reproduction](after-code-change/reviewers.md#the-reviewers) where one can run | It answers with the evidence and changes nothing |
| The fixes may be pushed | `tools/push-guard.py` | The push is refused until every check and reviewer has reported |
| The reviews are done and the slow tests may start | `tools/pr-gate.py` | Another round of fixes |
| A failed slow test is flaky or real | `tools/pr-gate.py`, by one rerun | Real: fixed and pushed, and back to the reviews |
| The merge into `dev` | `tools/pr-gate.py`, for that exact commit | It stays open, and the report says why |
| A release into `main` | A person, and [the same gate](development/releases.md#github-releases) | It waits |

GitHub itself requires no check before a merge: [the gate is our own script](pr-loops.md#who-decides-each-step).

## A real one: #1682

[Pull request #1682](https://github.com/leepokai/Codync/pull/1682) fixed a bug: a message waiting for a usage limit to reset went out as soon as the host restarted, and hit the limit again. 0:00 is when the pull request opened, on 2026-12-26 at 23:30 UTC.

| Time | Stage | What happened |
|---|---|---|
| −1:25 | 1 | The fix and its tests are committed |
| −1:11 | 1 | The clean-up is committed, behavior unchanged |
| −0:42 | 1 | The flow works in the real app; a desktop spec now walks it |
| 0:00 | 2 | The pull request opens |
| 0:03 | 2 | Claude finds a case the writer and the walk had missed: an agent that was signed in again could still show as signed out after a restart. Codex finds nothing |
| 0:08 | 2 | *Prove* passes: without the fix, its tests fail |
| 0:21 | 2 | One push: a test that fails on that case, the fix, and the answer in the reviewer's thread |
| 0:52 | 3 | The docs are updated and pushed; the fast checks run on that commit |
| 1:16 | 3 | The gate says the reviews are done; the four slow suites start together |
| 1:56 | 3 | The last one passes (they took 25, 27, 35 and 40 minutes) |
| 1:57 | 3 | Merged |

It went well: one round of fixes, and a final gate that passed at the first try. Half of ours merged that week took 2.0 hours or less, one in four over 5. The suites have changed since: the host's now takes 15 to 19 minutes, the agents' check 55.

## What limits the number now

| Limit | What it holds up | Measured |
|---|---|---|
| Five macOS machines at once, for the whole GitHub account | Releases. A pull request into `dev` [gets none](test-stack/ci-jobs.md#macos-only-on-release-pull-requests) | The iPhone suite ran eleven times for release 2.67.0 (12-29 to 12-31), 3 to 5.5 hours each time. In two of those runs the ten test jobs waited 106 minutes for a machine and ran 62 (medians) |
| 40 jobs at once on GitHub's machines ([its limits](https://docs.github.com/en/actions/reference/limits)) | Every pull request, at a busy hour | From 07:50 to 15:55 on 12-31, 35 were busy on average, and one Linux job in ten waited over 4 minutes |
| The memory of one computer | iPhone and macOS app tests, nearly all that is left on it. 90 of 253 changes to the apps or the host [hold code only a Mac builds](test-stack/who-tests-what.md#decisions) (ten days to 12-30) | On a 32 GB Mac, three open iPhone simulators brought macOS's memory warning (12-30, 12-31), so [two are open at once](dev-app/idle-simulators.md#how-many-are-open-at-once), and one shuts down after ten minutes without use. [Two heavy jobs run at once](working-together.md#heavy-work-takes-turns). The rest queue: on 12-29, 18 of 53 waited over 5 minutes, on 12-31, with the host's tests in the cloud, none of 79 |
| Another round of fixes | Each pull request that needs one | From open to merge: 1.1 hours with none, 2.6 with one, 5.0 with two, 8.4 with three or more (medians, 267 opened 12-21 to 12-28) |
| Conflicts with `dev` | Nearly one pull request in four | 85 of 362 met one after they opened (12-21 to 12-30). Half of those took over 5.8 hours from open to merge; [not all of it because of the conflict](merging-many-prs/results.md#how-long-one-takes) |
| The final gate | Every pull request | 37 minutes for a change of the host, 56 when it also needs the agents' check (medians of 11 and 14 gates, 12-30 and 12-31) |
| Reviewers' quota | How much of a change is read | Greptile, the one reviewer that reads each push, ran [out of credits](clean-code/pull-requests.md#when-greptile-is-out-of-credits) on 12-20 and still was on 12-31. Without it, most code pushed after the opening merges on its tests alone |

**Can it go higher?** Starting more agents alone would mostly lengthen the queues: GitHub's machines were nearly full on the day measured. What would help is fewer rounds for each change, shorter slow suites, or more machines. That is our reading of the numbers, not something we tried.

## Pages

| When you | Read |
|---|---|
| Ask why a rule exists, or want to drop one | [Why the rules are there](merging-many-prs/why.md) |
| Want the numbers, what they don't show, or to measure again | [Results](merging-many-prs/results.md) |
| Meet a script of the process, or look for the one that does a job | [The scripts](merging-many-prs/scripts.md) |
| Make a change yourself | [After code change](after-code-change.md) |
| Need the exact rules of the reviews and the final gate | [Pull request loops](pr-loops.md), [the merge gate](clean-code/pull-requests.md) |
| Work beside other agents | [Working together](working-together.md) |
| Ask which review or check was tried and dropped | [Cloud review and CI automation](../plans/review-and-ci-flow.md) |
