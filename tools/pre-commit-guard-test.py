#!/usr/bin/env python3
"""python3 tools/pre-commit-guard-test.py: a pre-commit check is skipped when its staged inputs and command match the
last success, a failure is not stored, and a second pre-commit in the same repository waits for the lock."""

import fcntl
import os
import pathlib
import shutil
import signal
import subprocess
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
GUARD = ROOT / "tools" / "pre-commit-guard.sh"
HOOK = ROOT / ".githooks" / "pre-commit"

STUB = """\
import { appendFileSync } from 'node:fs'
const log = process.env.LINT_LOG
if (log) appendFileSync(log, 'x')
process.exit(Number(process.env.LINT_EXIT || '0'))
"""


def git(repo, *args, check=True):
    return subprocess.run(
        ["git", "-C", str(repo), "-c", "user.name=t", "-c", "user.email=t@t",
         "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", *args],
        text=True, capture_output=True, check=check)


def init_repo(path):
    path.mkdir(parents=True)
    git(path, "init", "-q", "-b", "main")
    return path


def sh(repo, body, env=None, check=True):
    merged = os.environ.copy()
    merged["GUARD"] = str(GUARD)
    if env:
        merged.update(env)
    result = subprocess.run(["sh", "-c", body], cwd=repo, env=merged, text=True, capture_output=True)
    if check and result.returncode != 0:
        raise AssertionError(f"exit {result.returncode}\n{result.stdout}\n{result.stderr}")
    return result


def wait_for(pred, what, seconds=10):
    """Poll until `pred` is true. The condition is the synchronization; the short sleep is only the poll."""
    deadline = time.monotonic() + seconds
    while True:
        if pred():
            return
        if time.monotonic() >= deadline:
            raise AssertionError(what)
        time.sleep(0.02)


def read_text(path):
    try:
        return path.read_text()
    except FileNotFoundError:
        return ""


def alive(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    return True


def lock_file(repo):
    common = git(repo, "rev-parse", "--path-format=absolute", "--git-common-dir").stdout.strip()
    return pathlib.Path(common) / "precommit-queue.lock"


def lock_busy(path):
    fd = os.open(path, os.O_RDWR | os.O_CREAT, 0o644)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        return True
    else:
        fcntl.flock(fd, fcntl.LOCK_UN)
        return False
    finally:
        os.close(fd)


def stop(proc):
    if proc is None or proc.poll() is not None:
        if proc is not None:
            proc.wait(timeout=5)
        return
    try:
        os.killpg(proc.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    proc.wait(timeout=5)


def start_hold(repo, status, wait=None):
    status.unlink(missing_ok=True)
    env = os.environ.copy()
    env["PRECOMMIT_LOCK_STATUS"] = str(status)
    if wait is not None:
        env["PRECOMMIT_QUEUE_WAIT"] = str(wait)
    return subprocess.Popen(
        ["sh", str(GUARD), "hold"], cwd=repo, env=env,
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        start_new_session=True)


def acquired_pid(status):
    text = read_text(status).strip()
    assert text.startswith("acquired "), text
    return int(text.split()[1])


RUN = r'''
. "$GUARD"
set -eu
key=$(precommit_check_key "$CMD")
if precommit_cache_hit "$ID" "$key"; then
    echo "SKIP $key"
else
    set +e
    "$RUN"
    status=$?
    set -e
    if [ "$status" -eq 0 ]; then
        precommit_cache_store "$ID" "$key"
        echo "RAN $key"
    else
        precommit_cache_drop "$ID" "$key"
        echo "FAIL $key"
        exit "$status"
    fi
fi
'''


def run_check(repo, check_id, command, runner, check=True):
    return sh(repo, RUN, {"ID": check_id, "CMD": command, "RUN": str(runner)}, check=check)


def result_file(repo, check_id):
    common = pathlib.Path(git(repo, "rev-parse", "--path-format=absolute", "--git-common-dir").stdout.strip())
    return common / "precommit-results" / check_id


def cache_cases(base):
    repo = init_repo(base / "cache")
    (repo / "readme.txt").write_text("one\n")
    git(repo, "add", "readme.txt")
    count = base / "count"
    ok = base / "ok.sh"
    bad = base / "bad.sh"
    ok.write_text(f"#!/bin/sh\nprintf x >> {count}\n")
    bad.write_text(f"#!/bin/sh\nprintf x >> {count}\nexit 1\n")
    ok.chmod(0o755)
    bad.chmod(0o755)

    def runs():
        return len(count.read_text()) if count.exists() else 0

    first = run_check(repo, "alpha", "marker", ok)
    assert first.stdout.startswith("RAN "), first.stdout
    assert runs() == 1
    cached = result_file(repo, "alpha")
    assert cached.is_file(), "a success is stored under the common git directory"
    assert "precommit-results" not in git(repo, "ls-files").stdout
    key = first.stdout.split()[1]

    second = run_check(repo, "alpha", "marker", ok)
    assert second.stdout.startswith("SKIP "), second.stdout
    assert runs() == 1, "unchanged staged files and the same command skip the check"

    (repo / "readme.txt").write_text("two\n")
    git(repo, "add", "readme.txt")
    changed = run_check(repo, "alpha", "marker", ok)
    assert changed.stdout.startswith("RAN "), changed.stdout
    assert runs() == 2, "a staged change runs the check again"
    assert changed.stdout.split()[1] != key

    other_cmd = run_check(repo, "alpha", "marker-changed", ok)
    assert other_cmd.stdout.startswith("RAN "), other_cmd.stdout
    assert runs() == 3, "a different command runs the check again"

    count.write_text("")
    failed = run_check(repo, "beta", "marker", bad, check=False)
    assert failed.returncode != 0
    assert failed.stdout.startswith("FAIL "), failed.stdout
    assert not result_file(repo, "beta").exists(), "a failure does not store a success"
    again = run_check(repo, "beta", "marker", bad, check=False)
    assert again.returncode != 0
    assert again.stdout.startswith("FAIL "), again.stdout
    assert runs() == 2, "the failed check runs again instead of being skipped"
    assert result_file(repo, "alpha").is_file(), "another check's success stays in place"


def hook_fixture(path):
    init_repo(path)
    (path / ".githooks").mkdir()
    (path / "tools").mkdir()
    shutil.copy(HOOK, path / ".githooks" / "pre-commit")
    (path / ".githooks" / "pre-commit").chmod(0o755)
    shutil.copy(GUARD, path / "tools" / "pre-commit-guard.sh")
    (path / "tools" / "repo-lint.mjs").write_text(STUB)
    (path / "README").write_text("one\n")
    git(path, "add", ".")
    git(path, "commit", "-q", "-m", "first")
    return path


def start_hook(repo, log, status, exit_code="0", wait=None):
    status.unlink(missing_ok=True)
    env = os.environ.copy()
    env["LINT_LOG"] = str(log)
    env["LINT_EXIT"] = exit_code
    env["PRECOMMIT_LOCK_STATUS"] = str(status)
    if wait is not None:
        env["PRECOMMIT_QUEUE_WAIT"] = str(wait)
    return subprocess.Popen(
        ["sh", str(repo / ".githooks" / "pre-commit")], cwd=repo, env=env,
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, start_new_session=True)


def hook_cache(base):
    repo = hook_fixture(base / "hook")
    log = base / "lint"
    status = base / "hook-status"

    def invoke(exit_code="0"):
        proc = start_hook(repo, log, status, exit_code)
        out, err = proc.communicate(timeout=20)
        return proc.returncode, out, err

    code, out, err = invoke()
    assert code == 0, err
    assert log.read_text() == "x", out
    assert "Checking the repository rules" in out
    cached = result_file(repo, "repo-lint")
    assert cached.is_file()

    code, out, err = invoke()
    assert code == 0, err
    assert log.read_text() == "x", "the hook skips a check whose staged inputs and command are unchanged"
    assert "Skipping the repository rules" in out

    (repo / "README").write_text("two\n")
    git(repo, "add", "README")
    code, out, err = invoke()
    assert code == 0, err
    assert log.read_text() == "xx", "the hook runs the check again when a staged file changes"
    assert "Checking the repository rules" in out

    log.write_text("")
    cached.unlink()
    code, out, err = invoke("1")
    assert code != 0
    assert log.read_text() == "x"
    assert not cached.exists(), "the hook does not store a failed check"
    code, out, err = invoke("1")
    assert code != 0
    assert log.read_text() == "xx", "the failed check is not skipped on the next run"
    assert not cached.exists()


def queue_cases(base):
    repo = hook_fixture(base / "queue")
    other = base / "other"
    git(repo, "worktree", "add", "-q", "--detach", str(other))
    assert (other / ".git").is_file()
    common = pathlib.Path(git(repo, "rev-parse", "--path-format=absolute", "--git-common-dir").stdout.strip())
    assert git(other, "rev-parse", "--path-format=absolute", "--git-common-dir").stdout.strip() == str(common)

    holder_status = base / "holder"
    holder = start_hold(repo, holder_status)
    try:
        wait_for(lambda: read_text(holder_status).startswith("acquired "), f"holder did not lock: {read_text(holder_status)}")
        pid = acquired_pid(holder_status)
        lock = common / "precommit-queue.lock"
        assert lock_busy(lock)
        assert not (other / ".git" / "precommit-queue.lock").exists()

        # The shell dying closes the fifo. The child holding the flock then exits and the kernel drops the lock.
        os.kill(holder.pid, signal.SIGKILL)
        wait_for(lambda: not alive(pid), "the lock holder was still alive after the commit process was killed")
        holder.wait(timeout=5)
        holder = None
        assert not lock_busy(lock), "the lock was still held after the process that owned it was killed"
    finally:
        stop(holder)

    holder = start_hold(repo, holder_status)
    waiter = None
    try:
        wait_for(lambda: read_text(holder_status).startswith("acquired "), "holder did not lock for the waiter")
        log = base / "wait-lint"
        waiter_status = base / "waiter"
        waiter = start_hook(other, log, waiter_status)
        wait_for(lambda: read_text(waiter_status) == "attempting\n",
                 f"the second pre-commit did not wait: {read_text(waiter_status)!r}")
        assert not log.exists(), "the second pre-commit ran its check while the first still held the lock"
        assert lock_busy(lock)
        holder.stdin.close()
        assert holder.wait(timeout=10) == 0, holder.stderr.read()
        holder = None
        out, err = waiter.communicate(timeout=10)
        assert waiter.returncode == 0, err
        waiter = None
        assert log.read_text() == "x", out
        assert "Checking the repository rules" in out
    finally:
        stop(holder)
        stop(waiter)

    holder = start_hold(repo, holder_status)
    waiter = None
    try:
        wait_for(lambda: read_text(holder_status).startswith("acquired "), "holder did not lock for the kill test")
        pid = acquired_pid(holder_status)
        log = base / "kill-lint"
        waiter_status = base / "kill-waiter"
        waiter = start_hook(other, log, waiter_status)
        wait_for(lambda: read_text(waiter_status) == "attempting\n", "waiter did not reach the lock")
        assert not log.exists()
        os.kill(pid, signal.SIGKILL)
        out, err = waiter.communicate(timeout=10)
        assert waiter.returncode == 0, err
        waiter = None
        # The check may be a cache hit. Reaching it means the waiter took the lock after the holder was killed.
        assert "repository rules" in out, out
    finally:
        stop(holder)
        stop(waiter)

    holder = start_hold(repo, holder_status)
    waiter = None
    try:
        wait_for(lambda: read_text(holder_status).startswith("acquired "), "holder did not lock for the timeout")
        log = base / "timeout-lint"
        waiter_status = base / "timeout-waiter"
        waiter = start_hook(other, log, waiter_status, wait=1)
        out, err = waiter.communicate(timeout=15)
        assert waiter.returncode != 0, out
        waiter = None
        assert "stopped waiting" in err, err
        assert str(other) in err, err
        assert not log.exists(), "a timed-out pre-commit must not start its checks"
        assert lock_busy(common / "precommit-queue.lock")
    finally:
        stop(holder)
        stop(waiter)


def main():
    base = pathlib.Path(tempfile.mkdtemp(prefix="precommit-guard-"))
    try:
        cache_cases(base)
        hook_cache(base)
        queue_cases(base)
    finally:
        shutil.rmtree(base, ignore_errors=True)
    print("pre-commit-guard: ok")


if __name__ == "__main__":
    main()
