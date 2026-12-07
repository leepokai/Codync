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
import threading
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
GUARD = ROOT / "tools" / "pre-commit-guard.sh"
HOOK = ROOT / ".githooks" / "pre-commit"


def without_git_env(base=None):
    """A hook runs these tests with GIT_DIR pointing at the real repository. git -C does not override it."""
    env = dict(base if base is not None else os.environ)
    for name in list(env):
        if name.startswith("GIT_"):
            del env[name]
    return env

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
        text=True, capture_output=True, check=check, env=without_git_env())


def init_repo(path):
    path.mkdir(parents=True)
    git(path, "init", "-q", "-b", "main")
    return path


def sh(repo, body, env=None, check=True, timeout=30):
    merged = without_git_env()
    merged["GUARD"] = str(GUARD)
    if env:
        merged.update(env)
    result = subprocess.run(
        ["sh", "-c", body], cwd=repo, env=merged, text=True, capture_output=True, timeout=timeout)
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
    env = without_git_env()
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
    env = without_git_env()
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


def scratch_ignores_inherited_git_dir(base):
    saved = {name: os.environ.pop(name) for name in list(os.environ) if name.startswith("GIT_")}
    fake = base / "not-a-repo"
    os.environ["GIT_DIR"] = str(fake)
    os.environ["GIT_INDEX_FILE"] = str(base / "not-an-index")
    try:
        repo = init_repo(base / "isolated")
        (repo / "f").write_text("a\n")
        git(repo, "add", "f")
        git(repo, "commit", "-q", "-m", "c")
        assert (repo / ".git" / "HEAD").is_file()
        assert not fake.exists(), "scratch git commands wrote to the inherited GIT_DIR"
    finally:
        for name in list(os.environ):
            if name.startswith("GIT_"):
                os.environ.pop(name)
        os.environ.update(saved)


def diff_and_worktree_keys(base):
    repo = init_repo(base / "keys")
    (repo / ".githooks").mkdir()
    (repo / "tools").mkdir()
    shutil.copy(HOOK, repo / ".githooks" / "pre-commit")
    shutil.copy(GUARD, repo / "tools" / "pre-commit-guard.sh")
    (repo / "readme.txt").write_text("one\n")
    git(repo, "add", ".")
    git(repo, "commit", "-q", "-m", "base")
    narrow = sh(repo, 'staged_files=readme.txt\n. "$GUARD"\nprecommit_check_key marker').stdout.strip()
    wide = sh(
        repo,
        "staged_files='readme.txt\nhost/src/network/a.rs'\n. \"$GUARD\"\nprecommit_check_key marker",
    ).stdout.strip()
    assert narrow != wide, "the files this commit checks are part of the key"
    assert narrow == sh(repo, 'staged_files=readme.txt\n. "$GUARD"\nprecommit_check_key marker').stdout.strip()

    other = base / "keys-other"
    git(repo, "worktree", "add", "-q", "--detach", str(other))
    (repo / "readme.txt").write_text("two\n")
    (other / "readme.txt").write_text("two\n")
    git(repo, "add", "readme.txt")
    git(other, "add", "readme.txt")
    here = sh(repo, '. "$GUARD"\nprecommit_check_key marker readme.txt').stdout.strip()
    there = sh(other, '. "$GUARD"\nprecommit_check_key marker readme.txt').stdout.strip()
    assert here == there, "two worktrees with the same inputs share a key"


def wider_diff_reruns(base):
    repo = hook_fixture(base / "wider")
    log = base / "wider-lint"
    status = base / "wider-status"

    def run():
        proc = start_hook(repo, log, status)
        out, err = proc.communicate(timeout=20)
        assert proc.returncode == 0, err
        return out

    (repo / "a.txt").write_text("a\n")
    git(repo, "add", "a.txt")
    run()
    git(repo, "commit", "-q", "-m", "a")
    (repo / "b.txt").write_text("b\n")
    git(repo, "add", "b.txt")
    log.write_text("")
    run()
    git(repo, "commit", "-q", "-m", "b")
    git(repo, "reset", "-q", "--soft", "HEAD~2")
    log.write_text("")
    out = run()
    assert log.read_text() == "x", out
    assert "Checking the repository rules" in out, "a wider diff reused a success stored for the same tree"


def run_acquire(repo, path, timeout):
    env = without_git_env()
    env["GUARD"] = str(GUARD)
    env["PATH"] = path
    return subprocess.run(
        ["/bin/sh", "-c", '. "$GUARD"\nprecommit_queue_acquire'],
        cwd=repo, env=env, text=True, capture_output=True, timeout=timeout)


def host_key_command():
    """The host cache key, taken from the hook so this test fails if that call drops a path."""
    text = HOOK.read_text()
    marker = "host_key=$(precommit_check_key"
    start = text.index(marker)
    open_at = text.index("$(", start)
    depth = 0
    for index, char in enumerate(text[open_at:], open_at):
        if char == "(":
            depth += 1
        elif char == ")":
            depth -= 1
            if depth == 0:
                return text[open_at + 2:index]
    raise AssertionError("the host cache key command is not closed")


def cloud_tools_file_busts_the_host_cache(base):
    repo = init_repo(base / "cloud-tools")
    host_file = repo / "host" / "src" / "a.rs"
    cloud_file = repo / "cloud" / "src" / "routes" / "assistant-tools.ts"
    host_file.parent.mkdir(parents=True)
    cloud_file.parent.mkdir(parents=True)
    host_file.write_text("fn a() {}\n")
    cloud_file.write_text("export const tools = ['read']\n")
    git(repo, "add", ".")
    git(repo, "commit", "-q", "-m", "base")
    command = host_key_command()
    assert "cloud/src/routes/assistant-tools.ts" in command
    names = "host/src/a.rs\ncloud/src/routes/assistant-tools.ts"

    def key():
        return sh(
            repo,
            f'staged_files="$NAMES"\n. "$GUARD"\nprecommit_check_key {command}',
            {"NAMES": names},
        ).stdout.strip()

    first = key()
    stored = sh(
        repo,
        '. "$GUARD"\nprecommit_cache_store host "$KEY"\nif precommit_cache_hit host "$KEY"; then echo HIT; else echo MISS; fi',
        {"KEY": first},
    ).stdout.strip()
    assert stored == "HIT", stored

    cloud_file.write_text("export const tools = ['read', 'write']\n")
    git(repo, "add", "cloud/src/routes/assistant-tools.ts")
    second = key()
    assert first != second, "the host key ignored a change to cloud/src/routes/assistant-tools.ts"
    reused = sh(
        repo,
        '. "$GUARD"\nif precommit_cache_hit host "$KEY"; then echo HIT; else echo MISS; fi',
        {"KEY": second},
    ).stdout.strip()
    assert reused == "MISS", "a changed cloud tool list reused the host check's last success"


def check_does_not_keep_the_queue_lock(base):
    repo = init_repo(base / "orphan-check")
    child_pid = base / "child.pid"
    script = base / "run-check.sh"
    script.write_text(
        "#!/bin/sh\n"
        "set -eu\n"
        '. "$GUARD"\n'
        "precommit_queue_acquire\n"
        "precommit_finish kept deadbeef sh -c 'trap \"\" HUP; echo $$ > \"$CHILD\"; exec sleep 60'\n"
    )
    script.chmod(0o755)
    env = without_git_env()
    env["GUARD"] = str(GUARD)
    env["CHILD"] = str(child_pid)
    proc = subprocess.Popen(
        ["sh", str(script)], cwd=repo, env=env, start_new_session=True,
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    try:
        wait_for(lambda: child_pid.is_file(), "the check did not start")
        child = int(child_pid.read_text().strip())
        lock = lock_file(repo)
        wait_for(lambda: lock_busy(lock), "the hook did not take the queue lock")
        os.kill(proc.pid, signal.SIGKILL)
        proc.wait(timeout=5)
        proc = None
        assert alive(child), "the check died with the hook"
        wait_for(lambda: not lock_busy(lock), "the surviving check kept the queue lock", seconds=5)
    finally:
        if proc is not None and proc.poll() is None:
            os.kill(proc.pid, signal.SIGKILL)
            proc.wait(timeout=5)
        if child_pid.is_file():
            try:
                os.kill(int(child_pid.read_text().strip()), signal.SIGKILL)
            except ProcessLookupError:
                pass


def surviving_check_keeps_the_snapshot_lock(base):
    """Killing the hook leaves the host check running. The next hook must not replace the snapshot."""
    repo = hook_fixture(base / "snapshot-lock")
    source = repo / "host" / "src" / "a.rs"
    source.parent.mkdir(parents=True)
    source.write_text("v1\n")
    git(repo, "add", "host/src/a.rs")

    bindir = base / "snapshot-bin"
    bindir.mkdir()
    check_pid = base / "snapshot-check.pid"
    check_ready = base / "snapshot-check.ready"
    check_stop = base / "snapshot-check.stop"
    (bindir / "cargo").write_text(
        "#!/bin/sh\n"
        "set -eu\n"
        'if [ "${1:-}" = "nextest" ] && [ "${2:-}" = "--version" ]; then\n'
        '    echo "cargo-nextest 0.0.0-test"\n'
        "    exit 0\n"
        "fi\n"
        'case "${1:-}" in\n'
        "    fmt|clippy) exit 0 ;;\n"
        "    nextest)\n"
        '        printf "%s\\n" "$$" > "$CHECK_PID"\n'
        '        : > "$CHECK_READY"\n'
        "        trap '' HUP INT TERM\n"
        '        while [ ! -f "$CHECK_STOP" ]; do sleep 0.05; done\n'
        "        exit 0\n"
        "        ;;\n"
        "esac\n"
        "exit 0\n"
    )
    (bindir / "cargo").chmod(0o755)

    env = without_git_env()
    env["PATH"] = str(bindir) + os.pathsep + env.get("PATH", "/usr/bin:/bin")
    env["LINT_LOG"] = str(base / "snapshot-lint")
    env["LINT_EXIT"] = "0"
    env["PRECOMMIT_LOCK_STATUS"] = str(base / "snapshot-status")
    env["CHECK_PID"] = str(check_pid)
    env["CHECK_READY"] = str(check_ready)
    env["CHECK_STOP"] = str(check_stop)
    first = subprocess.Popen(
        ["sh", str(repo / ".githooks" / "pre-commit")], cwd=repo, env=env,
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, start_new_session=True)
    second = None
    try:
        wait_for(lambda: check_ready.is_file(), "the host check did not start", seconds=20)
        pid = int(check_pid.read_text().strip())
        lock = repo / ".git" / "precommit.lock"
        snap = repo / "host" / "target" / "precommit-snapshot" / "host" / "src" / "a.rs"

        def recorded():
            return (lock / "pids" / str(pid)).is_file()

        wait_for(recorded, "the check pid was not stored in the snapshot lock before the check started", seconds=5)
        inode = lock.stat().st_ino
        assert snap.read_text() == "v1\n"
        os.killpg(first.pid, signal.SIGKILL)
        first.wait(timeout=5)
        first = None
        assert alive(pid), "the check died with the hook"
        assert lock.is_dir(), "killing the hook removed the snapshot lock while its check was running"

        source.write_text("v2\n")
        git(repo, "add", "host/src/a.rs")
        second_env = dict(env)
        second_env["PRECOMMIT_LOCK_STATUS"] = str(base / "snapshot-second-status")
        second_env["LINT_LOG"] = str(base / "snapshot-second-lint")
        stdout_lines = []
        stderr_lines = []

        def collect(pipe, dest):
            for line in pipe:
                dest.append(line)

        second = subprocess.Popen(
            ["sh", str(repo / ".githooks" / "pre-commit")], cwd=repo, env=second_env,
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, start_new_session=True)
        threading.Thread(target=collect, args=(second.stdout, stdout_lines), daemon=True).start()
        threading.Thread(target=collect, args=(second.stderr, stderr_lines), daemon=True).start()
        def next_hook_is_waiting():
            return any("Waiting for another commit" in line for line in stdout_lines)

        try:
            wait_for(next_hook_is_waiting, "the next hook did not wait for the snapshot lock", seconds=20)
        except AssertionError:
            raise AssertionError(
                "the next hook did not wait for the snapshot lock\n"
                + "".join(stdout_lines) + "".join(stderr_lines)) from None
        assert alive(pid), "the check exited before the next hook had waited"
        assert lock.is_dir() and lock.stat().st_ino == inode, "the next hook replaced the snapshot lock"
        assert snap.read_text() == "v1\n", "the next hook rewrote the snapshot while the check was still running"

        check_stop.write_text("stop\n")
        wait_for(lambda: not alive(pid), "the check did not exit after it was released", seconds=10)
        assert second.wait(timeout=30) == 0, "".join(stderr_lines) + "".join(stdout_lines)
        second = None
        assert snap.read_text() == "v2\n", "the next hook did not rewrite the snapshot after the check exited"
        assert not lock.exists(), "the snapshot lock was still held after its checks had exited"
    finally:
        stop(first)
        stop(second)
        if check_pid.is_file():
            try:
                os.kill(int(check_pid.read_text().strip()), signal.SIGKILL)
            except (ProcessLookupError, ValueError):
                pass


def failed_check_keeps_its_stderr(base):
    """A host check that fails after the snapshot copy still prints its error, and still blocks the commit."""
    repo = hook_fixture(base / "stderr")
    source = repo / "host" / "src" / "a.rs"
    source.parent.mkdir(parents=True)
    source.write_text("fn a() {}\n")
    git(repo, "add", "host/src/a.rs")
    bindir = base / "stderr-bin"
    bindir.mkdir()
    (bindir / "cargo").write_text(
        "#!/bin/sh\n"
        "set -eu\n"
        'if [ "${1:-}" = "nextest" ] && [ "${2:-}" = "--version" ]; then\n'
        '    echo "cargo-nextest 0.0.0-test"\n'
        "    exit 0\n"
        "fi\n"
        'echo "host check failed: snapshot stderr" >&2\n'
        "exit 1\n"
    )
    (bindir / "cargo").chmod(0o755)
    env = without_git_env()
    env["PATH"] = str(bindir) + os.pathsep + env.get("PATH", "/usr/bin:/bin")
    env["LINT_LOG"] = str(base / "stderr-lint")
    env["LINT_EXIT"] = "0"
    env["PRECOMMIT_LOCK_STATUS"] = str(base / "stderr-status")
    proc = subprocess.run(
        ["sh", str(repo / ".githooks" / "pre-commit")], cwd=repo, env=env,
        text=True, capture_output=True, timeout=30)
    assert proc.returncode != 0, proc.stdout
    assert "host check failed: snapshot stderr" in proc.stderr, proc.stderr


def lock_helper_must_start(base):
    repo = init_repo(base / "helper")
    # An empty directory, not /bin. On Linux /bin is often /usr/bin, which still contains perl.
    no_perl = base / "no-perl"
    no_perl.mkdir()
    missing = run_acquire(repo, str(no_perl), timeout=10)
    assert missing.returncode != 0
    assert "perl" in missing.stderr, missing.stderr

    bindir = base / "fake-perl"
    bindir.mkdir()
    exe = bindir / "perl"
    # Consume the program on stdin, then exit. A helper that never writes a status must not leave the hook waiting.
    exe.write_text("#!/bin/sh\ncat >/dev/null\nexit 9\n")
    exe.chmod(0o755)
    started = time.monotonic()
    exited = run_acquire(repo, str(bindir) + os.pathsep + os.environ.get("PATH", "/bin:/usr/bin"), timeout=5)
    assert time.monotonic() - started < 5
    assert exited.returncode != 0
    assert "lock helper" in exited.stderr, exited.stderr


def main():
    base = pathlib.Path(tempfile.mkdtemp(prefix="precommit-guard-"))
    try:
        scratch_ignores_inherited_git_dir(base)
        cache_cases(base)
        diff_and_worktree_keys(base)
        hook_cache(base)
        wider_diff_reruns(base)
        lock_helper_must_start(base)
        cloud_tools_file_busts_the_host_cache(base)
        check_does_not_keep_the_queue_lock(base)
        surviving_check_keeps_the_snapshot_lock(base)
        failed_check_keeps_its_stderr(base)
        queue_cases(base)
    finally:
        shutil.rmtree(base, ignore_errors=True)
    print("pre-commit-guard: ok")


if __name__ == "__main__":
    main()
