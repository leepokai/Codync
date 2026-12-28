---
description: Read when a step of after-code-change passed its limit or waited long for its turn on this computer, or before you change a limit.
---

# Time limits of after-code-change

Every step has one, in its prompt and in the script: the plan 3 minutes; `/simplify` 20; each e2e walk, its fixes included, 30 (light), 60 (standard) or 120 (full), and 60 more when it also waits for [Android's cloud runs](../test-stack/android-in-the-cloud.md#in-a-change); the local review 15, 30 or 45 (its subagents 10 each); the docs 20; each wait for the gate 60, the final run's included (a gate with nothing failing yet is waited on three times), each pass settling the reviews 40, the merge 20.

**Waiting for a turn isn't work.** A step's limit doesn't count the time [this computer's queue](../working-together.md#heavy-work-takes-turns) holds it up: on #1606 (2026-12-24) the pass settling the reviews stopped at its 40 minutes with two finished fixes unpushed, after about 21 of them in the queue, and the rest was done by hand. A script keeps the count, not the agent: a step starts its clock with `python3 tools/step-clock.py start <step> <minutes>`, `tools/run-long.py` writes down when it held the agent up for a turn, and each of its lines (and `python3 tools/step-clock.py`) says `worked=… left=… queued=…`, or `over`. Two hours of waiting at most are left out, and one command waits two hours at most (`--queue-limit`) before it ends as `RUN no_turn`, naming what runs ahead of it, so a queue that never moves still ends the step. Waiting for CI counts, as does a wait a step doesn't go through `run-long.py` for.

What the clock gets slightly wrong:

- It records a wait only while a `run-long.py` call is watching the command, so the seconds between a line that says `running` and its `rerun=` call count as work, even in the queue.
- It doesn't see what else the agent does: work done in another call while a `run-long.py` call waits for a turn isn't counted.
- There is one clock per worktree, so starting a step replaces the clock of the one before. It runs on macOS and Linux only, like `run-long.py`.

A step 5 minutes past its limit (the script asks its clock then, and gives it the minutes it was queued; with no answer within 2 minutes it gives none) is left behind (the review gets twice its limit, since an Opus run may follow a failed Fable one) and listed under `unfinished`: it may still be writing, so no pull request is opened or merged. A plan step that doesn't answer runs the full tier. Every shell command has a limit too: the Bash tool's timeout, 4 minutes at most, in the foreground, and `--limit` of `tools/run-long.py` for anything longer, which waits for it in pieces of 4 minutes and stops nothing before its limit ([waiting for anything else](../clean-code/waiting.md#waiting-for-anything-else)).
