#!/usr/bin/env python3
"""Run a command that may take longer than 4 minutes, without holding the agent that waits for it any longer than that.

python3 tools/run-long.py [--limit SECONDS] [--queue-limit SECONDS] [--alone] -- <command>
python3 tools/run-long.py --wait <folder>
python3 tools/run-long.py --stop <folder>

A workflow step's or a subagent's prompt cache lives 5 minutes, so one call that waits longer makes its next turn write
the whole context again (docs/guides/clean-code.md#waiting-for-anything-else). This starts the command in the
background, its output going to a log file, and waits at most WAIT seconds for it. It prints one line:

RUN passed took=6m12s log=…              and the log's last lines. Exit 0.
RUN failed exit=101 took=…  log=…        and more of them. Exit 1, whatever the command's own exit code.
RUN timed_out limit=1800s …              --limit (default an hour) ran out and the command was stopped. Exit 1.
RUN no_turn waited=2h0m0s …               its turn on this computer didn't come within --queue-limit (2 hours by default): it was
                                         stopped where it waited, and the log's last line names who runs. Exit 1.
RUN lost …                               the command's supervisor is gone (killed, or the computer restarted). Exit 1.
RUN running for=4m0s log=… rerun="…"     Exit 2: run the `rerun=` command again, at once and as it is.

Heavy work (HEAVY: a cargo, Xcode or Gradle build) first waits for its turn on this computer (tools/work-queue.mjs), as
does what takes a turn itself (a flow run, tools/host-tests.py); --limit doesn't count that wait, and meanwhile the
`running` line says what it waits for. --alone is for a measurement: nothing else heavy runs beside it. Inside a step
with a clock (tools/step-clock.py) every line also ends in `step="…"`: what it worked, and what waiting it isn't charged.

Only --limit, --queue-limit, --stop or the end of the agent that started it stops the command: a wait that ends never does. One
argument after `--` is shell text for bash (pipefail on); several are a program and its arguments. To wait for something
this didn't start (a lock, a server, another log): -- 'until <check>; do sleep 5; done'. macOS and Linux only.
"""

import argparse
import importlib.util
import json
import os
import pathlib
import re
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import time

# The longest one call waits: under the 5 minutes a prompt cache lives, with room for the turn around it.
WAIT = 240
LIMIT = 3600
QUEUE_LIMIT = 7200
POLL = 0.5
# Between asking a command to stop and killing it.
GRACE = 10
# Exit code of a wrong command line, as in tools/pr-gate.py: 2 means "still running, run it again".
USAGE = 64
PREFIX = "codync-run-"
QUEUE = pathlib.Path(__file__).resolve().with_name("work-queue.mjs")
# What keeps a computer busy. The phones' flows (maestro-run.mjs) wait for their turn themselves, by phone, and so does
# host-tests.py, which often has nothing to run.
HEAVY = re.compile(r"(?:^|[\s;&|(/'\"])(cargo\s+(?:\+\S+\s+)?(?:build|check|clippy|test|nextest|bench)|xcodebuild|gradlew|native-host\.mjs|install-dev(?:-hy2)?\.sh)(?=$|[\s;&|)'\".])")
# A loop that waits for such work isn't any.
WAITS = re.compile(r"\s*(until|while)\s")
# A folder this old is of no use to anyone: the next start deletes it.
KEEP_DAYS = 3
# The log lines printed with the verdict, and their most bytes.
TAIL = {"passed": (15, 2048), "failed": (60, 4096)}
# Between the agent and this script stands the shell of its tool call, or one of these.
WRAPPERS = {"sh", "bash", "zsh", "dash", "fish", "timeout", "nice", "env", "nohup", "caffeinate"}


def alive(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        pass
    return True


def load_clock():
    """tools/step-clock.py, whose name has a dash."""
    spec = importlib.util.spec_from_file_location("step_clock", pathlib.Path(__file__).resolve().with_name("step-clock.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def waits_for(folder, job):
    """What the run waits for in the computer's queue, in words; None while it works. tools/work-queue.mjs leaves a file
    `queued-<pid>` here for as long as one of the run's processes waits."""
    for file in folder.glob("queued-*"):
        try:
            text = file.read_text().strip()
        except FileNotFoundError:
            continue  # its turn came just now
        if alive(int(file.name.removeprefix("queued-"))):
            return text or "Waiting for its turn."
    return "Waiting for its turn." if job["heavy"] else None


def owner():
    """The process this runs for (the agent), past the shells between them; 0 when there is none left."""
    pid = os.getppid()
    while pid > 1:
        found = subprocess.run(["ps", "-o", "ppid=,comm=", "-p", str(pid)], capture_output=True, text=True).stdout.split(None, 1)
        if len(found) < 2:
            return 0
        if pathlib.PurePath(found[1].strip()).name.lstrip("-") not in WRAPPERS:
            return pid
        pid = int(found[0])
    return 0


def write(path, data):
    """Whole or not at all: a wait never reads half a file."""
    part = path.with_suffix(".part")
    part.write_text(json.dumps(data))
    part.replace(path)


def running(process):
    """Whether the command or anything left in its process group still runs."""
    if process.poll() is None:
        return True
    try:
        os.killpg(process.pid, 0)
    except (ProcessLookupError, PermissionError):  # macOS answers PermissionError when only zombies are left
        return False
    return True


def stop(process):
    """Ends the command and everything in its process group: what is left GRACE seconds after being asked is killed."""
    for sig in (signal.SIGTERM, signal.SIGKILL):
        try:
            os.killpg(process.pid, sig)
        except (ProcessLookupError, PermissionError):
            pass
        deadline = time.monotonic() + GRACE
        while running(process) and time.monotonic() < deadline:
            time.sleep(0.1)
        if not running(process):
            break
    return process.wait()


def heavy(command, alone):
    """What to call the command in the computer's queue; None when it needs no turn."""
    text = " ".join(command)
    found = None if WAITS.match(text) else HEAVY.search(text)
    return found[1] if found else pathlib.PurePath(text.split()[0]).name if alone else None


def supervise(folder):
    """The background half: waits for the command's turn when it is heavy, runs it, holds it to its limit, and leaves its
    result in end.json. Its place in the queue is this process's, and free again when it ends."""
    job = json.loads((folder / "job.json").read_text())
    argv = job["command"]
    argv = ["bash", "-o", "pipefail", "-c", argv[0]] if len(argv) == 1 else argv
    asked = []
    signal.signal(signal.SIGTERM, lambda *_: asked.append(True))
    signal.pthread_sigmask(signal.SIG_UNBLOCK, {signal.SIGTERM})

    def run(argv, log, limit=None):
        """Runs argv to its end or until there is a reason to stop it: that reason, if any, and its exit code."""
        worked, queued, last = 0, 0, time.time()
        try:
            process = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=log, stderr=log, start_new_session=True,
                                       env={**os.environ, "CODYNC_RUN": str(folder)})
        except OSError as e:
            log.write(f"{e}\n".encode())
            return None, 127
        while process.poll() is None:
            if asked:
                return "stopped", stop(process)
            now = time.time()
            if waits_for(folder, job):
                queued += now - last
            else:
                worked, queued = worked + now - last, 0
            last = now
            if limit is not None and worked > limit:
                return "timed_out", stop(process)
            if queued > job["queue_limit"]:
                return "no_turn", stop(process)
            if job["owner"] and not alive(job["owner"]):
                return "orphaned", stop(process)
            time.sleep(POLL)
        return None, process.returncode

    with open(folder / "log", "ab") as log:
        state, code = None, 0
        if job["heavy"]:
            state, code = run(["node", "--disable-warning=ExperimentalWarning", str(QUEUE), "take", "--for", str(os.getpid()),
                               "--label", job["heavy"], *(["--alone"] if job["alone"] else [])], log)
            job.update(heavy=None, started=time.time())
            write(folder / "job.json", job)
        if not state and not code:
            state, code = run(argv, log, job["limit"])
    write(folder / "end.json", {"state": state or ("failed" if code else "passed"), "exit": code, "at": time.time()})


def clean():
    """Deletes this user's run folders nobody has touched for KEEP_DAYS."""
    for old in pathlib.Path(tempfile.gettempdir()).glob(PREFIX + "*"):
        try:
            info = old.lstat()
            if info.st_uid == os.getuid() and time.time() - info.st_mtime > KEEP_DAYS * 86400:
                shutil.rmtree(old)
        except OSError:
            continue  # someone else's, or deleted meanwhile: not needed for this run


def start(command, limit, queue_limit, alone):
    clean()
    folder = pathlib.Path(tempfile.mkdtemp(prefix=PREFIX))
    write(folder / "job.json", {"command": command, "limit": limit, "queue_limit": queue_limit, "started": time.time(), "owner": owner(),
                                 "heavy": heavy(command, alone), "alone": alone, "cwd": os.getcwd()})
    (folder / "log").touch()
    # A --stop that comes before the supervisor can note it waits until it can, instead of killing it.
    before = signal.pthread_sigmask(signal.SIG_BLOCK, {signal.SIGTERM})
    process = subprocess.Popen([sys.executable, "-I", str(pathlib.Path(__file__).resolve()), "--supervise", str(folder)],
                               stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    signal.pthread_sigmask(signal.SIG_SETMASK, before)
    (folder / "supervisor").write_text(str(process.pid))
    return folder, process


def span(seconds):
    minutes, rest = divmod(int(seconds), 60)
    return f"{minutes}m{rest}s" if minutes else f"{rest}s"


def tail(path, lines, limit):
    with open(path, "rb") as log:
        log.seek(0, os.SEEK_END)
        log.seek(max(0, log.tell() - limit))
        text = log.read().decode(errors="ignore")
    return "\n".join(text.splitlines()[-lines:])


def wait(folder, budget, process=None):
    """Waits until the command ended or `budget` seconds passed, prints the verdict and returns the exit code."""
    clock, cwd = load_clock(), pathlib.Path(json.loads((folder / "job.json").read_text())["cwd"])
    held = []
    try:
        line, text, code = watch(folder, budget, process, held)
    finally:
        for since, until in held:
            clock.held_up(cwd, since, until)
    now = clock.read(cwd)
    print(line + (f' step="{now}"' if now else ""))
    if text:
        print(text)
    return code


def watch(folder, budget, process, held):
    """The verdict's line, the log lines that go with it and the exit code. The spans the command waited for its turn go
    to `held`."""
    supervisor = int((folder / "supervisor").read_text())
    end, log = folder / "end.json", folder / "log"
    deadline = time.monotonic() + budget
    last, waited = time.time(), False
    while not end.exists():
        # Our own child stays a zombie, which counts as alive, until it is asked about.
        gone = process.poll() is not None if process else not alive(supervisor)
        if gone and not end.exists():
            return f"RUN lost log={log}", tail(log, *TAIL["failed"]), 1
        job, now = json.loads((folder / "job.json").read_text()), time.time()
        queued = waits_for(folder, job)
        if queued and waited:
            held[-1][1] = now
        elif queued:
            held.append([last, now])
        waited, last = bool(queued), now
        if time.monotonic() >= deadline:
            again = shlex.join(["python3", str(pathlib.Path(__file__).resolve()), "--wait", str(folder)])
            what = f' queued="{queued}"' if queued else ""
            return f'RUN running for={span(now - job["started"])}{what} log={log} rerun="{again}"', "", 2
        time.sleep(min(POLL, max(0.0, deadline - time.monotonic())))
    result, job = json.loads(end.read_text()), json.loads((folder / "job.json").read_text())
    detail = {"failed": f" exit={result['exit']}", "timed_out": f" limit={job['limit']}s",
              "no_turn": f" waited={span(job['queue_limit'])}"}.get(result["state"], "")
    passed = result["state"] == "passed"
    return (f"RUN {result['state']}{detail} took={span(result['at'] - job['started'])} log={log}",
            tail(log, *TAIL["passed" if passed else "failed"]), 0 if passed else 1)


class Parser(argparse.ArgumentParser):
    def error(self, message):
        self.print_usage(sys.stderr)
        print(f"run-long.py: error: {message}", file=sys.stderr)
        sys.exit(USAGE)


def run_folder(value):
    folder = pathlib.Path(value)
    if not folder.name.startswith(PREFIX) or not (folder / "supervisor").is_file():
        raise argparse.ArgumentTypeError(f"{value} is no run of this script's")
    return folder


def main():
    own, command = sys.argv[1:], []
    if "--" in own:
        at = own.index("--")
        own, command = own[:at], own[at + 1:]
    p = Parser(description=__doc__.splitlines()[0], usage="run-long.py [--limit SECONDS] [--queue-limit SECONDS] [--alone] -- <command> | --wait <folder> | --stop <folder>")
    p.add_argument("--limit", type=int, default=LIMIT)
    p.add_argument("--queue-limit", type=int, default=QUEUE_LIMIT)
    p.add_argument("--alone", action="store_true")
    p.add_argument("--budget", type=int, default=WAIT, help=argparse.SUPPRESS)
    p.add_argument("--wait", type=run_folder)
    p.add_argument("--stop", type=run_folder)
    p.add_argument("--supervise", type=pathlib.Path, help=argparse.SUPPRESS)
    a = p.parse_args(own)
    if os.name != "posix":
        p.error("macOS and Linux only: on Windows run the command itself")
    if a.supervise:
        return supervise(a.supervise)
    if bool(command) + bool(a.wait) + bool(a.stop) != 1:
        p.error("give a command after `--`, or --wait or --stop with a run's folder")
    if a.stop and alive(pid := int((a.stop / "supervisor").read_text())) and not (a.stop / "end.json").exists():
        os.kill(pid, signal.SIGTERM)
    folder, process = start(command, a.limit, a.queue_limit, a.alone) if command else (a.wait or a.stop, None)
    sys.exit(wait(folder, a.budget, process))


if __name__ == "__main__":
    main()
