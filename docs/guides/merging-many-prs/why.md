---
description: Read when you ask why a rule of the merge process exists (one push a round, one Claude review, no fixed waits, 1,500 lines, four-minute waits), or before you drop or loosen one.
---

# Why the merge process has these rules

Nearly every rule came after something went wrong or was measured. This page says what that was; the link on each rule leads to the page that holds it in full. The numbers are from the day they were taken, most in December 2026: [how they were measured](results.md).

**Where the time went at first**: 37 tasks from 11-28 to 12-02 took 110 hours, not counting what they waited for a person. 34 went to finishing the changes, most of it to end-to-end tests, 32 to waiting for CI and reviewers, and 12 to tasks that had broken off and waited for somebody to start them again. Many of the rules below go after one of these three.

## Contents

- [Waiting](#waiting)
- [Pushes, rounds and slow tests](#pushes-rounds-and-slow-tests)
- [Reviews](#reviews)
- [Tests that can be trusted](#tests-that-can-be-trusted)
- [One computer, many agents](#one-computer-many-agents)
- [Work that breaks off](#work-that-breaks-off)
- [Rules that refuse](#rules-that-refuse)

## Waiting

- **[A script waits for CI, not the model](../clean-code/waiting.md#waiting-for-ci)** (`tools/pr-gate.py --watch`, 12-15). On 12-13 one agent asked CI 83 times in 4 hours, 64% of all its model calls, and each call read its whole conversation again to learn "not yet". Now one command stays silent until there is something to decide.
- **[Four minutes at most in one call](../clean-code/waiting.md#waiting-for-anything-else)** (`tools/run-long.py`, #1499, 12-23). A step of a workflow keeps its prompt cache for five minutes. Steps used to wait 8 to 10 in one call, so the next call wrote the whole conversation again after 86% of the waits (1,361 of 1,578, 12-16 to 12-22). Looking once every four minutes brought that to 5% (153 of 3,328, 12-24 to 12-28). Waking often is cheap; waking late is not.
- **[A step's time limit counts work, not queueing](../after-code-change/time-limits.md)** (`tools/step-clock.py`, 12-25). On #1606 a step was stopped at its 40 minutes with two finished fixes not yet pushed. About 21 of the 40 had gone to waiting for its turn on the computer.

## Pushes, rounds and slow tests

- **[One push a round](../pr-loops.md#one-push-a-round)** (`tools/push-guard.py`, 12-20). A push cancels the CI runs in progress. #1352 got a fix 21 minutes into its runs and a docs commit a minute later: three runs of about 21 minutes were thrown away. Now a push is refused until every check and reviewer has reported, so a round's fixes go up together.
- **[Nobody edits the description once the checks are in](../clean-code/pull-requests.md#the-description-once-the-checks-are-in)** (12-31). Each edit starts the checks that read it once more, and the merge waits for them. On #1888 the workflow filled in the row about CI after everything had passed. That took 22 minutes more, most of them spent waiting for a machine, and the merge step has 20. *Prove* was one of those checks: in four days (12-28 to 12-31) it tested a commit again 88 times, 677 minutes in all, for an edited description alone. Now that row says only what stays true, and [most edits no longer run *Prove*](../test-stack/ci-jobs.md#the-prove-check).
- **[The slow suites run once, on the settled commit](../pr-loops.md#why)** (12-20). On #1352 they took 18 to 31 minutes, and ran again for every round of review fixes. The final gate runs them side by side, once.
- **[Linux reads Windows' code on each push](../test-stack/host-tests.md#windows-errors-on-every-push)** (12-31). With the slow suites, the check of what only Windows compiles had moved to the final gate too. Four changes came back from there with a mistake in it, and ran everything again.
- **[A slow test that fails is rerun once, by the script](../pr-loops.md#the-outer-loop-final-gate)**. Else each flaky test would send a finished change back to its reviews. Of 222 pull requests, 20 passed on that rerun and 34 really failed (12-21 to 12-28).
- **[A change runs the tests it touches](../after-code-change/tiers-and-tests.md#how-tests-are-picked)** (`tools/after-code-change/plan.mjs`, 12-03). The whole desktop suite used to run for every change, and again for each test that was known to fail. For a fix in one file of the host that took 716 seconds, the picked specs 93.
- **[Rounds have no cap](../pr-loops.md#the-inner-loop-review)** (12-20). There was one, of two. A real finding of the third round has to be fixed all the same, so the rounds end when none is left, or when they change nothing.
- **[1,500 changed lines of code at most](../after-code-change/splitting.md)** (12-26). 35 of 459 pull requests were over it, the largest with 14,000. The larger one was, the fewer findings the reviewers had for each 100 lines: 1.62 up to 50 lines, 0.24 over 600 (536 pull requests, 12-11 to 12-28). That large ones are read worse is one reading. The other is that much of their code is mechanical.

## Reviews

- **[The agent that writes a change doesn't judge it](../after-code-change/reviewers.md#the-reviewers)**. Claude, Codex and Greptile read the diff, not the writer's conversation. They raised a finding on 308 of 660 pull requests (12-01 to 12-28).
- **[A finding is a claim, checked before anything changes](../after-code-change/reviewers.md#the-reviewers)**. Reviewers are wrong too. On #1741 Codex said that a card already cancelled could turn back to done; a test showed that it did, so it was fixed. Claude said that some cards were cancelled without need; that was true, and what the change was for, so it stayed, with the reason in the thread.
- **[Claude reviews once, when the pull request opens](../pr-loops.md#claude-reviews-once-when-the-pull-request-opens)** (12-25). 266 opening reviews gave 39 findings that were then fixed, 430 later ones gave 10. The rule of the day before, a second review at the end, was replaced as soon as it was counted.
- **[Three reviewers, one `REVIEW.md`](../after-code-change/reviewers.md#the-reviewers)** (12-13), so that what counts as serious is changed in one place, and nits hold no merge.

## Tests that can be trusted

- **[A test never waits for time](../test-stack/flaky.md#wait-for-an-event-never-for-time)** (12-03 for the desktop, 12-13 for every e2e, #990). Three seconds are enough on the writer's computer and not on a busy runner, which was one of the causes found in 46 failed runs of the desktop suite (11-30 to 12-02). A test waits for what it wants to see, with a limit. Outside work agrees: 74 of 161 fixes of flaky tests in 51 open source projects were about not waiting properly for a result ([Luo and others, 2014](https://mir.cs.illinois.edu/marinov/publications/LuoETAL14FlakyTestsAnalysis.pdf)).
- **[A new test runs many times before it gets in](../test-stack/ci-jobs.md#burn-in)** (12-15). A flaky spec that came with #1030 showed only later, as a red check on other people's pull requests. A changed spec now runs ten times at five speeds: with the speeds in turn, all four jobs caught that spec; held at one slow speed, none of three did.
- **[A bug fix has to prove itself](../test-stack/ci-jobs.md#the-prove-check)** (12-12). A test written after its fix can pass without it, and proves nothing. *Prove* takes the fix out and the tests must fail. 52 of 260 fixes failed that at first (to 12-28): 28 then got a test that proves them or a repaired check, 24 a written reason why none can.
- **[Every claim carries evidence](../after-code-change.md#evidence)**. An agent says "verified" easily. A claim without a command's output, a run or a picture is marked unverified. No tool can tell whether the evidence is real, so this one rests on whoever reads it.

## One computer, many agents

- **[A worktree for each change](../working-together.md#starting-and-sharing), [with a warm build](../build-cache.md)** (12-03). Agents in one folder overwrite each other's work, and a new worktree used to compile the host from nothing: 133 s, now 1.4 s after a clone of 3.5.
- **[Two changes that would clash get a notice, not a lock](../../design/thread-communication.md)** (12-12). Locks had failed elsewhere: agents held them too long or forgot them. So Codync tries to merge every two threads in memory and tells the later one which files clash, and the one that merges second resolves it. 161 of 693 pull requests (23%) had a conflict with `dev` after they opened (12-11 to 12-30).
- **[The stores' release notes are written at the release](../development/phone-releases.md#store-notes)** (12-23), from the descriptions of the pull requests. Each used to add its line to the same list, so those files were in 26 of the 112 pull requests with a conflict until then (from 12-11), and in 3 of 49 after it (to 12-30).
- **[Heavy work queues by itself](../working-together.md#heavy-work-takes-turns)** (`tools/work-queue.mjs`, 12-24). Agents used to ask each other whose turn it was for every build.
- **[Android and the host's tests run in the cloud](../test-stack/who-tests-what.md#decisions)** (Android 12-28 from a Mac and 12-30 from every computer, the host's 12-30). The host's tests were 48% of the work queued on the Mac, and 2 of the 93 runs before a push that finished found a failing test.
- **[No macOS machine for a pull request into `dev`](../test-stack/ci-jobs.md#macos-only-on-release-pull-requests)** (12-11). The account has five, and they queue for an hour or more. A Mac walks the iPhone's and macOS' side instead. What needs no Mac is checked on Linux: since 12-31 also [the iPhone's UI rules](../clean-code/lint-rules.md#the-iphones-ui-rules), after four mistakes against them had reached the pull request of release 2.67.0, whose checks then ran again as a whole.
- **[Processes are stopped by port or PID](../after-code-change.md#stopping-processes)** (12-03). `pkill -f <pattern>` also matches the shell that runs it. One agent killed its own call that way and waited 7.7 hours for an answer.
- **[Merged worktrees remove themselves](../dev-app/cleaning-up.md)** (12-03). Sandboxes ran on for hours out of deleted folders, and one run of the desktop suite left about 10 GB of recordings.
- **[Two iPhone simulators are open at once, and one nobody uses is shut down](../dev-app/idle-simulators.md)** (`tools/open-simulators.mjs`, `tools/simulator-places.mjs`, 12-31). Three open ones make a Mac with 32 GB warn about its memory. One had been open for 7.5 hours, with 26 minutes of tests on it.

## Work that breaks off

An agent that works for hours meets a restart, a lost network or a used-up limit. These parts of Codync take the work up again without a person ([how often](results.md#waiting-and-working-alone)):

- **[A task stays open while its background work runs](../../features/work.md#background-work-left-running)** (11-27). An agent that said "waiting for CI" and ended its turn used to count as done, and what it had started was stopped with it. Now the end of that work wakes it.
- **[Agents outlive a restart of Codync](../../architecture/agent-shim.md)** (12-01). While agents work it restarts about three times a day here, for a new build of itself among other things.
- **[Without a network, a turn waits and goes out again](../../features/agent-fallback/network.md)** (12-03). One of those 37 tasks had stopped at a failed connection and stood still for 7.2 hours.
- **[At a usage limit, the next agent of the list goes on](../../features/agent-fallback.md)** (10-21), in the same chat and folder.
- **[Codync looks every five minutes](../../features/work.md#watchdog)** (11-21) for a thread that repeats itself, keeps failing or stands still, and has its bot look into it.

## Rules that refuse

- **[A mistake an agent makes twice becomes a check, not a sentence](../clean-code/lint-rules.md)** (12-05). Written rules were broken all the same. A check answers at the moment of the mistake and says what to do instead. Some of them, with what they came from:

  | Rule | What happened |
  |---|---|
  | `encoded-powershell` | Antivirus software took the Windows app for malware and deleted it (#264) |
  | `agent-outside-fallback` | Small jobs such as naming a chat failed when one agent was out of usage, with others in the list |
  | `maestro-transient-text` | Flows waited for "Copied", which shows for 1.5 s, less than one screen read on a busy runner |
  | `maestro-centered-row` | A flow scrolled a button behind the pinned tabs, and the nightly run failed twice on an app that was fine (#1748) |
  | `ci-polling`, `long-wait` | The skills and guides themselves had told agents to poll, or to wait too long in one call |

  The repository's own lint had 10 rules on 12-13, 39 on 12-28 and 41 on 12-31. How often a rule refuses something that was right has not been counted.
- **[Nothing is skipped to get past a hook](../clean-code/lint-rules.md)**. The hook on agents' commands refused 471 of them in 148 threads (12-03 to 12-28): 163 waits that were too long, 128 polls of CI, 74 `pkill -f`, 21 `--no-verify` and 85 others. So agents do go on making the same mistakes, and the refusal is what holds.
- **[A plan is built whole or only proposed](../../../AGENTS.md#every-change)** (12-18). An agent likes to finish the first part, call it done and leave the rest as a note nobody comes back to.

**What no tool holds**: the length of files and functions, which belongs in the host and which in an app, whether evidence is real, and whether a finding answered as a false alarm was one. Those are left to the reviewers. The command hook works in Claude Code only; Codex follows [its skill](../../../.agents/skills/after-code-change/SKILL.md), and the git hooks and CI hold for both.
