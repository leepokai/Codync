"""Self-check for run-long.py: python3 tools/run-long-test.py"""

import json
import os
import pathlib
import re
import runpy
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

# Each Dev install holds one turn across the phone and desktop builds.
heavy = runpy.run_path(SCRIPT)["heavy"]
for installer in ("install-dev.sh", "install-dev-direct.sh"):
    assert heavy([f"tools/{installer}"], False) == installer

# Heavy work waits for its turn on the computer (tools/work-queue.mjs), whose place is free again when it ends. The limit
# counts from its turn, and while it waits the line says what for. Anything else, a wait for a build too, starts at once.
ENV.update(HOME=str(pathlib.Path(TMP.name, "home")), CI="", CODYNC_HEAVY_JOBS="1", PATH=f"{TMP.name}/bin:{ENV['PATH']}")
cargo = pathlib.Path(TMP.name, "bin", "cargo")
cargo.parent.mkdir()
cargo.write_text("#!/bin/sh\necho $$ > \"$2\"; until [ -e \"$2.go\" ]; do sleep 0.1; done\n")
cargo.chmod(0o755)
first, second, third = (pathlib.Path(TMP.name, name) for name in ("first", "second", "third"))
code, holder, _ = call("--budget", "0", "--", f"cargo build {first}")
pid_in(first)
code, out, _ = call("--budget", "4", "--limit", "3", "--", f"cargo test {second}")
assert code == 2 and 'queued="Waiting for its turn, 0 ahead of it: cargo build' in out and not second.exists(), out
waits = folder(out)
# A turn that doesn't come within --queue-limit ends the run where it waits, and the log names who runs.
code, out, _ = call("--queue-limit", "2", "--", f"cargo test {third}")
assert code == 1 and out.startswith("RUN no_turn waited=2s ") and ": cargo build" in out and not third.exists(), out
# What takes its turn itself, as a flow run does, isn't charged for the wait either, and a step's clock leaves it out.
tree = pathlib.Path(TMP.name, "tree")
(tree / ".git").mkdir(parents=True)
CLOCK, QUEUE = (shlex.quote(str(pathlib.Path(SCRIPT).with_name(name))) for name in ("step-clock.py", "work-queue.mjs"))
subprocess.run(f"{sys.executable} {CLOCK} start e2e:1 1", shell=True, cwd=tree, check=True, capture_output=True)
own = pathlib.Path(TMP.name, "own.sh")
own.write_text(f"node {QUEUE} take --for $$ --label flows; echo in turn; until [ -e {TMP.name}/own.go ]; do sleep 0.1; done")
code, out, _ = call("--budget", "6", "--limit", "3", "--", f"bash {own}", cwd=tree)
assert code == 2 and 'queued="Waiting for its turn, ' in out and 'step="e2e:1 worked=0m left=' in out, out
flows = folder(out)
spans = [json.loads(line) for line in (tree / ".git" / "step-clock.jsonl").read_text().splitlines()[1:]]
assert 3 < sum(until - since for since, until in spans) < 8, spans
code, out, _ = call("--budget", "0", "--", f"cargo clippy {third}")
until(lambda: "2 ahead of it (cargo test" in pathlib.Path(folder(out), "log").read_text(), "the third says who is ahead")
assert call("--stop", folder(out))[1].startswith("RUN stopped ") and not third.exists()
assert call("--", "echo cargo")[0] == 0 and call("--", "while [ -z 'cargo build' ]; do :; done")[0] == 0
first.with_suffix(".go").touch()
assert call("--wait", folder(holder))[0] == 0
pid_in(second)
code, out, _ = call("--wait", waits)
assert code == 1 and out.startswith("RUN timed_out limit=3s "), out
# Once its turn has come, its limit counts.
code, out, _ = call("--wait", flows)
assert code == 1 and out.startswith("RUN timed_out limit=3s ") and "in turn" in out, out
# A run that needs the computer to itself, and what it starts itself.
assert call("--alone", "--", f"touch {third}.go; cargo build {third}")[0] == 0 and third.exists()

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
