#!/usr/bin/env python3
"""pre-push (.githooks/pre-push): refuse a push to an open pull request's branch while its gate still waits for a
reviewer or a check on the head GitHub has (tools/pr-gate.py's busy()), so the fixes for a round go up in one push.

python3 tools/push-guard.py <remote> <url> < <git's pre-push lines>

On a Mac it also refuses a commit whose branch changes Rust only macOS runs, when the tests of that code haven't passed
here (tools/host-tests.py, which records a pass): no pull request into dev meets macOS in CI, which tests all the rest
(docs/guides/pr-loops.md#macos-own-rust-tests-before-a-push). CODYNC_PUSH_UNTESTED=<why> pushes anyway, printing the
reason.

Each push to a pull request's branch cancels its CI runs in progress (their `concurrency`) and starts every reviewer
again, so a fix pushed before the other checks are in throws their runs away (#1352: a fix pushed 21 minutes into
the runs, then a docs commit a minute later, cancelled three of them). The batch rule
(docs/guides/pr-loops.md#one-push-a-round): wait until every check and reviewer has reported on the head
(`pr-gate.py <n> --watch` settles), fix everything, push once. A branch with no open pull request, a push to another
repository or a deletion passes; so does a push the gate can't be read for (no `gh`, offline): the hook never stands
in for the gate. CODYNC_PUSH_UNSETTLED=<why> pushes anyway (a conflict with dev, a CI
fix the other checks don't depend on), printing the reason.
"""

import importlib.util
import json
import os
import pathlib
import re
import subprocess
import sys

sys.dont_write_bytecode = True

def load(name, file):
    spec = importlib.util.spec_from_file_location(name, pathlib.Path(__file__).with_name(file))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


gate = load("gate", "pr-gate.py")
host_tests = load("host_tests", "host-tests.py")
# git runs the hook from the top of the worktree being pushed: its branch is the one whose host tests count.
host_tests.ROOT = pathlib.Path.cwd()

ZERO = re.compile(r"^0+$")
OVERRIDE = "CODYNC_PUSH_UNSETTLED"
UNTESTED = "CODYNC_PUSH_UNTESTED"


def ours(url):
    """Whether the remote is this repository on GitHub (https or ssh, with or without .git)."""
    return re.search(r"github\.com[:/]" + re.escape(gate.REPO) + r"(\.git)?/?$", url, re.I) is not None


def branches(lines):
    """(branch, sha) of each branch a push updates or creates; deletions and tags don't count."""
    out = []
    for line in lines:
        parts = line.split()
        if len(parts) == 4 and not ZERO.match(parts[1]) and parts[2].startswith("refs/heads/"):
            out.append((parts[2].removeprefix("refs/heads/"), parts[1]))
    return out


def open_pr(branch):
    """The number of this repository's open pull request from `branch`, or None."""
    found = gate.gh("pr", "list", "--repo", gate.REPO, "--head", branch, "--state", "open", "--json", "number")
    return found[0]["number"] if found else None


def check(url, lines, env, find=open_pr, read=lambda pr: gate.state(pr, None), untested=lambda sha: host_tests.untested(sha, "origin/dev")):
    """(exit code, message): 1 refuses the push, 0 lets it through (with a note, or none)."""
    if not ours(url):
        return 0, ""
    notes = []
    for branch, sha in branches(lines):
        try:
            paths = untested(sha)
        except (subprocess.CalledProcessError, OSError) as e:
            notes.append(f"push-guard: could not tell whether {sha[:7]}'s tests for macOS ran ({e}); pushing without it.")
            paths = []
        if paths and env.get(UNTESTED):
            notes.append(f"push-guard: pushing {sha[:7]} without its tests for macOS: {env[UNTESTED]}")
        elif paths:
            return 1, (f"push-guard: {sha[:7]} changes code only macOS runs ({', '.join(paths)}), and its tests haven't "
                       "passed on this Mac; no pull request into dev runs them in CI. With everything committed, "
                       "`python3 tools/run-long.py --limit 3000 -- 'python3 tools/host-tests.py'` until it passes (it "
                       "records that), then push (docs/guides/pr-loops.md#macos-own-rust-tests-before-a-push).")
        try:
            pr = find(branch)
            s = read(pr) if pr else None
        except (subprocess.CalledProcessError, OSError, json.JSONDecodeError) as e:
            notes.append(f"push-guard: the gate of {branch} could not be read ({e}); pushing without it.")
            continue
        if not s or not gate.busy(s):
            continue
        waiting = gate.waiting_on(s)
        if env.get(OVERRIDE):
            notes.append(f"push-guard: pushing to #{pr} while it waits on {waiting}: {env[OVERRIDE]}")
            continue
        return 1, (f"push-guard: pull request #{pr} still waits on {waiting} for {s['head'][:7]}. A push now cancels "
                   f"its CI runs in progress and restarts every reviewer. Wait with `python3 tools/pr-gate.py {pr} "
                   "--watch --approve-ci <sha>` until it settles, fix everything it lists, then push once "
                   "(docs/guides/pr-loops.md#one-push-a-round). Only when a push can't wait (a conflict "
                   f"with dev): {OVERRIDE}='<why>' git push.")
    return 0, "\n".join(notes)


def main():
    if len(sys.argv) != 3:
        print(__doc__.splitlines()[2].strip(), file=sys.stderr)
        sys.exit(64)
    code, message = check(sys.argv[2], sys.stdin.read().splitlines(), os.environ)
    if message:
        print(message, file=sys.stderr)
    sys.exit(code)


if __name__ == "__main__":
    main()
