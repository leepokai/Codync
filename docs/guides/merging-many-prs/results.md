---
description: Read when you want the merge process's numbers (merged a day, time to merge, gate and review outcomes, flaky tests, queues), what is not solved, or how to measure them again.
---

# Results of the merge process, and what is not solved

Each number holds for the days beside it, never for today: [measure again](#measure-it-again) before you rely on one. All are from December 2026, with days in UTC+8. "Ours" leaves out Dependabot's and outside contributors' pull requests. A person's and an agent's can't be told apart, since one account opens both.

## Contents

- [How many](#how-many)
- [How long one takes](#how-long-one-takes)
- [What each stage catches](#what-each-stage-catches)
- [Waiting, and working alone](#waiting-and-working-alone)
- [Since the tests moved to the cloud](#since-the-tests-moved-to-the-cloud)
- [What is not solved](#what-is-not-solved)
- [Measure it again](#measure-it-again)

## How many

| Merged into `dev`, ours | Pull requests | Median a day | Fewest and most in a day |
|---|---|---|---|
| 12-01 to 12-09: changes still went to `dev` without one | 12 | 1 | 0 and 5 |
| 12-11 to 12-30: through a pull request only | 722 | 36.5 | 13 (12-16) and 70 (12-23) |
| Of those, 12-17 to 12-30 | 548 | 40.5 | 16 (12-25) and 70 |

Over all of December up to 12-30 it was 744, a median of 27 a day.

- **What the 722 were**, by the type in their title: 292 fixes (40%), 177 features (25%), 78 of CI, 77 of docs, 64 of tests, 34 others.
- **The day with 70**: 50 of them were also opened that day, 20 before it. Half changed 145 lines of code or fewer, and 9 no code at all, only docs or tests.
- **How large**: half of 459 changed 121 lines of code or fewer, nine in ten 1,136 or fewer ([12-14 to 12-26](../after-code-change/splitting.md#the-limit)).
- **Beside them**, from 12-01 to 12-31: 55 of Dependabot's and 18 from outside contributors.

## How long one takes

**A pull request got slower, not faster.** The slow suites left the review rounds on 12-20, which was expected to bring one with a single round from 54 minutes to 45.

| Opened | Merged since | From open to merge, median | One in ten took over |
|---|---|---|---|
| 12-13 to 12-19 | 244 | 1.7 hours | 6.1 |
| 12-21 to 12-28 | 278 | 2.0 | 9.8 |
| 12-29 and 12-30 | 89 | 4.0 | 31 |
| The same without one [chain](../after-code-change/splitting.md#a-chain-of-pull-requests) of 20 parts, each of which waits for the one before | 69 | 2.5 | 8.3 |

More was opened each day, the machines were fuller, a reviewer ran out of credits and the suites grew, all at once, so the table can't say what caused it. It leaves out what is still open: five from the last two days, as of 12-31.

What goes with a longer way:

| Rounds of fixes after the opening | 0 | 1 | 2 | 3 or more |
|---|---|---|---|---|
| Opened 12-21 to 12-28 (267) | 1.1 hours | 2.6 | 5.0 | 8.4 |
| Opened 12-13 to 12-19 | 0.5 | 1.9 | 3.3 | 5.1 |

| Changed lines of code | 1 to 50 | 51 to 200 | 201 to 600 | Over 600 |
|---|---|---|---|---|
| Pull requests (12-11 to 12-28) | 119 | 160 | 135 | 122 |
| From open to merge, median | 0.8 hours | 1.8 | 2.9 | 4.9 |
| Findings for each 100 lines | 1.62 | 0.82 | 0.69 | 0.24 |

| After the opening (merged 12-21 to 12-30) | Never took `dev` in | Took it in without a conflict | Had a conflict with it |
|---|---|---|---|
| Pull requests | 215 | 62 | 85 (23%) |
| From open to merge, median | 1.2 hours | 6.2 | 5.8 |

None of these says what causes what. A hard change is large, needs more rounds and stays open while others merge, all at once: the pull requests that took `dev` in without a conflict were as slow as those with one.

## What each stage catches

- **The reviews**: of 288 merged from 12-21 to 12-28, 45% changed no more code once they were open, 28% took one round of fixes, 11% two and 16% three or more. The rounds are an estimate from the times of the commits.
- **The final gate**: of the 222 pull requests that reached it from 12-21 to 12-28, 66% passed at once and 9% on the script's one rerun. 15% (34) really failed, 9% were cancelled by a push and 1% left no record. A gate that was green at once took 36 minutes in the median, and one in ten over 48 (213 gates). A pull request that really failed there took 6.8 hours from open to merge, one that passed at once 1.6 (medians).
- **Prove**: 52 of 260 bug fixes [couldn't show at first](why.md#tests-that-can-be-trusted) that their tests fail without the fix (12-12 to 12-28).
- **The reviewers**, from 12-01 to 12-28, on 660 pull requests:

  | | Findings | Answered | Of those, fixed |
  |---|---|---|---|
  | Greptile, each push until its credits ran out on 12-20 | 565 | 484 | 94% |
  | Claude, each push until 12-24, then the opening only | 285 | 284 | 87% |
  | Codex, the opening only | 215 | 193 | 93% |

  "Fixed" is the word of the agent that fixed it. Nobody judged the findings again, so this is no measure of how often a reviewer is right. Nor do the rows compare them: they read different pull requests at different times.

## Waiting, and working alone

- **After a long wait, a step of the workflow had to write its whole conversation again** in 80% of 947 waits (12-01 to 12-14), 86% of 1,578 (12-16 to 12-22) and, since [no call waits over four minutes](why.md#waiting), 5% of 3,328 (12-24 to 12-28). Between the last two periods, what was written again for each merged pull request fell from 425,000 tokens to 199,000.
- **A thread's own looks at how its work is going did not get fewer**: 12.9 for each thread (12-01 to 12-14), then 14.0 (12-24 to 12-28).
- **The longest stretch with no person in it** was 10.8 hours (12-21): no message, choice or approval, and no pause of the agents over 19 minutes. 20 pull requests were merged in it, 4 of them opened in it. In the 12 nights from 12-17 to 12-28 the median was 14 merged, the most 26, and one night none.
- **How many worked at once**, from 12-17 to 12-28: 3 bots and threads in the median, 7 at busy times, 16 at most.
- **One task**: 2.9 hours in the median (173 tasks since 12-14), with about 28 minutes in which it was seen to do something. The rest is waiting, or a workflow at work in the background.
- **When work [broke off](why.md#work-that-breaks-off)**: Codync restarted 75 times while agents worked (12-03 to 12-28), and 66 times they went on without a break. An agent that couldn't go on gave way to the next one of its list 204 times (12-01 to 12-28), 81 times to another company's. Background work woke its thread after a wait of over ten minutes 176 times (12-24 to 12-28).

## Since the tests moved to the cloud

Android's tests left the Mac on 12-28 and the host's Rust tests on 12-30 ([who tests what](../test-stack/who-tests-what.md#decisions)). Measured in the same working hours, 07:50 to about 16:00:

| | Before | On 12-31 |
|---|---|---|
| iPhone and macOS jobs on the Mac that waited over 5 minutes for their turn | 18 of 53 (12-29) | 0 of 79 |
| The final gate of a host change that doesn't need the agents' check | 47 minutes (7 gates, 12-30) | 37 (11 gates since the move, 19 to 68) |
| The final gate of a change that needs it | 56 (9) | 56 (14): that check ends last |
| The host's whole suite, Linux and Windows | 41 and 43 (17 and 15 runs) | 15 and 19 (32 and 31 runs) |
| A Linux job's wait for a machine: median, and nine in ten within | 7 and 86 seconds (1,426 jobs, 12-30) | 12 and 250 seconds (1,893 jobs) |
| GitHub's machines busy, on average, of the 40 | 25.5 (12-30) | 34.8, about 3 of the 9 more for the host's tests |

The price is the queue for GitHub's machines. The process has not been walked on a Linux or Windows computer someone works on.

## What is not solved

- **Pull requests take longer**, [as above](#how-long-one-takes).
- **Tests are still flaky.** In 619 of 5,250 CI runs (12%, 12-15 to 12-28) a test failed and then passed on the same commit. For the desktop suite alone it was 37% of 144 runs (12-11 to 12-13), 16% of 605 (12-14 to 12-20), then 12% of 295 (12-21 to 12-28). Lint, burn-in and many repaired tests came in at the same time, so it isn't known which of them helped.
- **Two changes that pass alone can break `dev` together.** The gate asks that a pull request has no conflict with `dev`, not that its tests ran on the newest one. Of 233 Android runs started by a merge (12-23 to 12-31), 191 passed and one failed for that reason. Since 12-31 the next pull request's final run or the night has to show it ([the decision](../test-stack/phones-in-ci.md#decisions-about-the-phones-runs)).
- **The final gate fails one change in seven**, and each of those goes round again.
- **Code pushed after the opening is hardly read.** Claude and Codex read a pull request once, and Greptile was out of credits from 12-20 to the day this was written, 12-31, so most of it merges on its tests alone ([the trade-off](../pr-loops.md#claude-reviews-once-when-the-pull-request-opens)).
- **Quality isn't measured.** How many merged changes needed another fix can't be told from the records: pull requests don't name the one that brought a bug. Of the 70 merged on 12-23, one is known to have been taken back that day (#1537, for want of macOS machines).
- **How often a rule refuses something that was right** isn't counted.

What else the [review flow's retrospective](../../plans/review-and-ci-flow/retrospective.md) asks is still open.

## Measure it again

**Merged a day, and the time to merge**, with `gh` and `jq`. GitHub's search goes by UTC days, so ask for one more at each end:

```sh
gh pr list --repo leepokai/Codync --base dev --state merged --search "merged:2026-12-10..2026-12-31" --limit 1000 \
  --json number,title,author,isCrossRepository,createdAt,mergedAt > prs.json

# Merged a day, ours, days in UTC+8
jq -r '.[] | select((.author.is_bot or .isCrossRepository) | not) | .mergedAt | fromdate + 8*3600 | strftime("%m-%d")' prs.json | sort | uniq -c

# Hours from open to merge, of those opened in a period
jq -c '[.[] | select((.author.is_bot or .isCrossRepository) | not)
  | select(.createdAt >= "2026-12-20T16:00:00Z" and .createdAt < "2026-12-28T16:00:00Z")
  | ((.mergedAt | fromdate) - (.createdAt | fromdate)) / 3600] | sort
  | {n: length, median: .[length / 2 | floor], one_in_ten_over: .[length * 0.9 | floor]}' prs.json
```

A search returns 1,000 pull requests at most: split a longer period.

| What | How |
|---|---|
| Rounds of fixes | `gh pr view <n> --json createdAt,commits`: the commits after the opening that change more than docs. Those within 20 minutes of each other are one round |
| How a final gate went | The runs of `Desktop e2e`, `Android e2e`, `agent-upstream` and `codync-host` that the label `ready-to-merge` started on the pull request's head. A second attempt is the script's rerun |
| Conflicts with `dev` | Each merge of `dev` into the pull request's branch after it opened, tried again: `git merge-tree --write-tree <its first parent> <its second>` exits 1 when the two clash |
| Flaky tests | `node tools/flaky-report.mjs --days 14` ([what it counts](../test-stack/flaky.md#ranking-flaky-tests)) |
| Findings and answers | The query in the [retrospective](../../plans/review-and-ci-flow/retrospective.md#checklist-for-2026-12-27), its first row |
| Waits for GitHub's machines | `gh api repos/{owner}/{repo}/actions/runs/<run>/jobs`: `started_at` minus `created_at` of each job |
| Waits for a turn on this computer | `tools/run-long.py` keeps a folder for each command in the temporary folder for three days: made when it was asked for, `started` in its `job.json`, the end in `end.json` |
| Conversations written again after a wait | The agents' own session records. Two model calls over 200 seconds apart are a wait, and it counts as written again when more than half of the next call's input is written to the cache |
| Commands the hook refused | The same records: the tool errors that come from `bash-guard` |

The last three need the computer the agents ran on.
