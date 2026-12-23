"""Self-check for run-long.py: python3 tools/run-long-test.py"""

import os
import pathlib
import re
import shlex
import signal
import subprocess
import sys
import tempfile
import time

sys.dont_write_bytecode = True

if os.name != "posix":
    sys.exit("run-long.py runs on macOS and Linux only")

SCRIPT = str(pathlib.Path(__file__).with_name("run-long.py"))
# Every run's folder goes here, away from the real ones.
TMP = tempfile.TemporaryDirectory()
ENV = {**os.environ, "TMPDIR": TMP.name}


def call(*args, **kwargs):
    done = subprocess.run([sys.executable, SCRIPT, *args], capture_output=True, text=True, env=ENV, timeout=60, **kwargs)
    return done.returncode, done.stdout, done.stderr


def until(check, what, timeout=20):
    end = time.monotonic() + timeout
    while not (found := check()):
        assert time.monotonic() < end, what
        time.sleep(0.1)
    return found


def alive(pid):
    # A killed process whose parent hasn't asked about it yet shows as a zombie.
    state = subprocess.run(["ps", "-o", "stat=", "-p", str(pid)], capture_output=True, text=True).stdout.strip()
    return bool(state) and not state.startswith("Z")


def folder(line):
    return str(pathlib.Path(re.search(r"log=(\S+)", line)[1]).parent)


def pid_in(path):
    return int(until(lambda: pathlib.Path(path).exists() and pathlib.Path(path).read_text().strip(), "the command wrote its pid"))


# Finished within the wait: back at once, with the verdict, the command's own exit code and its last lines.
started = time.monotonic()
code, out, _ = call("--", "echo one; echo two")
assert code == 0 and out.startswith("RUN passed took=") and out.endswith("one\ntwo\n"), out
assert time.monotonic() - started < 30, "returns as soon as the command ends, not at the end of its wait"
code, out, _ = call("--", "echo broken >&2; exit 101")
assert code == 1 and out.startswith("RUN failed exit=101 ") and "broken" in out, out
# A pipe doesn't hide a failure (`cargo test | tail`).
assert call("--", "exit 3 | cat")[0] == 1
# Several arguments are a program and its arguments, untouched by a shell; a missing program is a failure.
code, out, _ = call("--", "printf", "%s|", "a b", "$HOME")
assert code == 0 and out.endswith("a b|$HOME|\n"), out
code, out, _ = call("--", "no-such-program", "x")
assert code == 1 and "exit=127" in out and "no-such-program" in out, out

# Not finished: one line that says so and how to go on. The wait's end stops nothing.
gate = pathlib.Path(TMP.name, "go")
code, out, _ = call("--budget", "1", "--", f"echo begun; until [ -e {shlex.quote(str(gate))} ]; do sleep 0.1; done; echo ended")
assert code == 2 and out.startswith("RUN running for=") and out.count("\n") == 1, out
again = shlex.split(re.search(r'rerun="([^"]+)"', out)[1])
assert again[0] == "python3" and again[2] == "--wait" and again[3] == folder(out), again
code, out, _ = call(*again[2:], "--budget", "1")
assert code == 2 and out.startswith("RUN running "), out
gate.touch()
code, out, _ = call(*again[2:])
assert code == 0 and out.startswith("RUN passed ") and out.endswith("begun\nended\n"), out
# Asked again after the end, it still knows.
assert call(*again[2:])[0] == 0

# --limit ends the command and what it started, and says so.
child = pathlib.Path(TMP.name, "child")
code, out, _ = call("--limit", "1", "--", f"sleep 300 & echo $! > {child}; wait")
assert code == 1 and out.startswith("RUN timed_out limit=1s "), out
until(lambda: not alive(pid_in(child)), "the limit ends the command's own children too")
# --stop does the same on request.
code, out, _ = call("--budget", "0", "--", "sleep 300")
assert code == 2, out
code, out, _ = call("--stop", folder(out))
assert code == 1 and out.startswith("RUN stopped "), out
# A child that ignores SIGTERM outlives the command's own end, not the stop.
stubborn = pathlib.Path(TMP.name, "stubborn")
child_code = f"trap '' TERM; echo $$ > {stubborn}; while :; do sleep 1; done"
code, out, _ = call("--budget", "0", "--", f"bash -c {shlex.quote(child_code)} & wait")
assert code == 2, out
pid = pid_in(stubborn)
code, out, _ = call("--stop", folder(out))
left = alive(pid)
if left:
    os.kill(pid, signal.SIGKILL)
assert code == 1 and out.startswith("RUN stopped ") and not left, f"still running after the stop: {out}"

# The agent that started it is gone: nobody will read the result, so the command ends as a foreground one would.
mine = pathlib.Path(TMP.name, "orphan")
agent = (f"import pathlib, subprocess, sys, time; subprocess.run([sys.executable, {SCRIPT!r}, '--budget', '0', '--', 'echo $$ > {mine}; sleep 300'])\n"
         f"while not (pathlib.Path({str(mine)!r}).exists() and pathlib.Path({str(mine)!r}).read_text()): time.sleep(0.1)")
subprocess.run([sys.executable, "-c", agent], capture_output=True, env=ENV, timeout=60)
until(lambda: not alive(pid_in(mine)), "the command ends with the agent that started it")

# A supervisor that was killed is reported, not waited for.
code, out, _ = call("--budget", "0", "--", "sleep 5")
os.kill(int(pathlib.Path(folder(out), "supervisor").read_text()), signal.SIGKILL)
code, out, _ = call("--wait", folder(out))
assert code == 1 and out.startswith("RUN lost "), out

# Old folders go at the next start; a wrong command line is never "still running".
old = pathlib.Path(TMP.name, "codync-run-old")
old.mkdir()
os.utime(old, (0, 0))
assert call("--", "true")[0] == 0 and not old.exists()
for wrong in ([], ["--limit", "x", "--", "true"], ["--wait", TMP.name], ["--wait", folder(out), "--", "true"], ["true"]):
    code, _, err = call(*wrong)
    assert code == 64 and "error:" in err, (wrong, code, err)

TMP.cleanup()
print("run-long: all checks passed")
