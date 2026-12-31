"""Self-check for push-guard.py: python3 tools/push-guard-test.py"""

import importlib.util
import pathlib
import subprocess
import sys

sys.dont_write_bytecode = True

spec = importlib.util.spec_from_file_location("guard", pathlib.Path(__file__).with_name("push-guard.py"))
guard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(guard)

URL = "git@github.com:leepokai/Codync.git"
sha = "c" * 40
push = [f"refs/heads/fix/x {sha} refs/heads/fix/x {'d' * 40}"]


def gate_state(code, **extra):
    """A gathered gate state that exits `code`: 2 waits on CI and Greptile, 0 is ready, 1 settled red."""
    base = {"head": sha, "head_moved": False, "mergeable": "MERGEABLE", "ci": "pass", "running": [], "approved": [],
            "awaiting_approval": [], "missing": [], "deferred": [], "labeled": False, "mac": [], "final": False, "proven": False,
            "require_proven": False, "greptile": {"score": 5, "commit": sha, "current": True, "out_of_credits": None, "skipped": False}, "min_score": 4,
            "unhandled": [], "codex_pending": False, "waited_out": False, "title_problems": [], "base_problem": None}
    if code == 2:
        base |= {"ci": "pending", "running": [1], "greptile": {"score": None, "commit": None, "current": False, "out_of_credits": None, "skipped": False}}
    if code == 1:
        base |= {"ci": "fail"}
    s = {**base, **extra}
    guard.gate.judge(s)
    assert guard.gate.exit_code(s) == code, s
    return s


def run(state, url=URL, lines=push, env=None, pr=7, untested=()):
    return guard.check(url, lines, env or {}, find=lambda branch: pr, read=lambda n: state,
                       untested=lambda pushed: list(untested) if pushed == sha else ["the commit asked about isn't the pushed one"])


# A push to a pull request whose CI and reviewers are still out is refused, naming what it waits on and the fix.
code, message = run(gate_state(2))
assert code == 1 and "#7" in message and "ci,greptile" in message and "pr-gate.py 7 --watch" in message, message
# Once the gate settled, red or green, the round's fixes go up; so does a final run's wait only when the override says why.
assert run(gate_state(1)) == (0, "")
assert run(gate_state(0)) == (0, "")
code, message = run(gate_state(2), env={"CODYNC_PUSH_UNSETTLED": "conflict with dev"})
assert code == 0 and "conflict with dev" in message, message
# The final run in progress is a wait like any other: a push would cancel it.
assert run(gate_state(2, ci="pass", running=[], deferred=["Android e2e"], labeled=True))[0] == 1
# Only GitHub's mergeability still being computed: nothing a push would cancel.
assert run(gate_state(2, ci="pass", running=[], greptile={"score": 5, "commit": sha, "current": True}, mergeable="UNKNOWN")) == (0, "")
# No pull request, another repository, a deletion or a tag: nothing to guard.
assert run(gate_state(2), pr=None) == (0, "")
assert run(gate_state(2), url="git@github.com:someone/Codync.git") == (0, "")
assert run(gate_state(2), lines=[f"(delete) {'0' * 40} refs/heads/fix/x {sha}"]) == (0, "")
assert run(gate_state(2), lines=[f"refs/tags/v1 {sha} refs/tags/v1 {'0' * 40}"]) == (0, "")
for url in ("https://github.com/leepokai/Codync", "https://github.com/leepokai/codync.git", "ssh://git@github.com/leepokai/Codync.git"):
    assert guard.ours(url), url
assert not guard.ours("https://github.com/leepokai/Codync-fork.git")


# A gate that can't be read never blocks: the push goes on with a note.
def broken(n):
    raise subprocess.CalledProcessError(1, ["gh"], stderr="offline")


code, message = guard.check(URL, push, {}, find=lambda branch: 7, read=broken, untested=lambda pushed: [])
assert code == 0 and "could not be read" in message, message
# Code only macOS runs whose tests haven't passed on this Mac is refused, even with no pull request yet: it says which.
unix = ["host/src/service/unix.rs"]
code, message = run(gate_state(0), pr=None, untested=unix)
assert code == 1 and "host/src/service/unix.rs" in message and "tools/host-tests.py" in message, message
code, message = run(gate_state(0), untested=unix, env={"CODYNC_PUSH_UNTESTED": "a docs fix"})
assert code == 0 and "a docs fix" in message, message
assert run(gate_state(0), url="git@github.com:someone/Codync.git", untested=unix) == (0, "")
# Nor does a question git can't answer block a push.
code, message = guard.check(URL, push, {}, find=lambda branch: None, read=broken, untested=broken)
assert code == 0 and "could not tell" in message, message
print("ok")
