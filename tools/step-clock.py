#!/usr/bin/env python3
"""How long a workflow step has worked, the time it was held up in this computer's queue left out
(docs/guides/after-code-change/time-limits.md).

python3 tools/step-clock.py start <step> <minutes>   its limit starts now
python3 tools/step-clock.py                          STEP <step> worked=14m left=26m queued=31m
                                                     exit 1 once the limit has passed: STEP <step> over worked=41m …
python3 tools/step-clock.py queued <step>            the minutes that don't count so far, a bare number

tools/run-long.py, which every wait for a turn goes through, writes down when it held the agent up for one, and shows
this clock in each of its lines. At most MAX_QUEUED minutes are left out, so a queue that never moves ends the step too.
There is one clock per worktree, in its git folder: one step works there at a time. macOS and Linux only.
"""

import json
import os
import pathlib
import sys
import time

# The most minutes of waiting a step isn't charged for.
MAX_QUEUED = 120
USAGE = 64


def clock_file(folder):
    """The clock of the worktree `folder` is in; None outside one."""
    for at in [folder, *folder.parents]:
        git = at / ".git"
        if git.is_dir():
            return git / "step-clock.jsonl"
        if git.is_file():  # a linked worktree's: "gitdir: <path>"
            return (at / git.read_text().split(":", 1)[1].strip()) / "step-clock.jsonl"
    return None


def start(file, step, minutes):
    part = file.with_suffix(".part")
    part.write_text(json.dumps({"step": step, "minutes": minutes, "started": time.time()}) + "\n")
    part.replace(file)


def held_up(folder, since, until):
    """Notes that the agent was waiting for a turn between the two times."""
    file = clock_file(folder)
    if file and file.exists():
        with open(file, "a") as clock:
            clock.write(json.dumps([since, until]) + "\n")


def union(spans, start):
    """The seconds the spans cover from `start` on, where they overlap counted once."""
    total, end = 0, start
    for since, until in sorted(spans):
        total += max(0, until - max(since, end))
        end = max(end, until)
    return total


def read(folder):
    """(step, limit, seconds worked, seconds not counted) of the step at work in this worktree; None without one, or
    once so long has passed that no step can still be at it."""
    file = clock_file(folder)
    if not file or not file.exists():
        return None
    head, *spans = map(json.loads, file.read_text().splitlines())
    limit, passed = head["minutes"] * 60, time.time() - head["started"]
    if passed > 2 * limit + MAX_QUEUED * 60:
        return None
    queued = min(union(spans, head["started"]), MAX_QUEUED * 60)
    return head["step"], limit, passed - queued, queued


def words(step, limit, worked, queued):
    over = worked >= limit
    left = "limit=%dm" % (limit // 60) if over else "left=%dm" % ((limit - worked) // 60)
    return f"{step}{' over' if over else ''} worked={worked // 60:.0f}m {left} queued={queued // 60:.0f}m"


def main(args):
    folder = pathlib.Path.cwd()
    if len(args) == 3 and args[0] == "start" and args[2].isdigit():
        file = clock_file(folder)
        if not file:
            sys.exit("step-clock.py: not in a git worktree")
        start(file, args[1], int(args[2]))
    elif len(args) == 2 and args[0] == "queued":
        now = read(folder)
        print(int(now[3] // 60) if now and now[0] == args[1] else 0)
        return 0
    elif args:
        print(__doc__, file=sys.stderr)
        return USAGE
    now = read(folder)
    if not now:
        print("STEP none")
        return 0
    print(f"STEP {words(*now)}")
    return int(now[2] >= now[1])


if __name__ == "__main__":
    if os.name != "posix":
        sys.exit("step-clock.py: macOS and Linux only")
    sys.exit(main(sys.argv[1:]))
