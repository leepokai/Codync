#!/usr/bin/env python3
"""python3 tools/cleanup-dev-leftovers-test.py: checks tools/cleanup-dev-leftovers.py's decisions, and on a scratch repo
its merge check and worktree removal."""

import importlib.util
import json
import os
import pathlib
import re
import sqlite3
import subprocess
import sys
import tempfile
import time
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("cleanup", ROOT / "tools/cleanup-dev-leftovers.py")
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)
P = pathlib.Path

# Worktree list.
listed = (
    "worktree /repo\nHEAD a\nbranch refs/heads/dev\n\n"
    "worktree /w/b/t\nHEAD b\nbranch refs/heads/codync/x\nlocked\n\n"
    "worktree /w/b/u\nHEAD c\ndetached\nprunable gitdir file points to non-existent location\n"
)
assert mod.parse_worktrees(listed) == [
    {"path": P("/repo"), "branch": "dev", "locked": False, "prunable": False},
    {"path": P("/w/b/t"), "branch": "codync/x", "locked": True, "prunable": False},
    {"path": P("/w/b/u"), "branch": None, "locked": False, "prunable": True},
]

# A worktree goes only when nothing holds it.
ok = {"locked": False, "live_task": False, "agent": "", "dirty": [], "merged": True, "idle": 10.0}
assert mod.worktree_verdict(ok, 6) is None
for key, value, reason in [
    ("locked", True, "locked"),
    ("live_task", True, "its task is still running"),
    ("agent", "claude", "an agent works in it (claude)"),
    ("dirty", ["a.rs"], "uncommitted or untracked changes (a.rs)"),
    ("dirty", list("abcde"), "uncommitted or untracked changes (a, b, c and 2 more)"),
    ("merged", False, "commits not in origin/dev, and no merged pull request into dev has its HEAD"),
    ("idle", 1.0, "git used it 1.0 h ago"),
]:
    assert mod.worktree_verdict({**ok, key: value}, 6) == reason, key

# --after-merge: idle hours don't count, its own agent and running task are waited out, anything else keeps it.
assert mod.after_merge_verdict({**ok, "idle": 0.1}) == "remove"
assert mod.after_merge_verdict({**ok, "live_task": True, "agent": "claude", "idle": 0.1}) == "wait"
assert mod.after_merge_verdict({**ok, "agent": "claude", "merged": False}).startswith("commits not in origin/dev")
assert mod.after_merge_verdict({**ok, "live_task": True, "dirty": ["x"]}) == "uncommitted or untracked changes (x)"
assert mod.after_merge_verdict({**ok, "locked": True}) == "locked"

# Codync's own skill file in a worktree isn't anyone's work; anything else is, listed.
assert mod.dirty("?? skills/system/run-workflow/SKILL.md\n") == []
assert mod.dirty("?? skills/system/run-workflow/SKILL.md\n?? notes.md\n M host/a.rs\n") == ["notes.md", "host/a.rs"]

# Agents and their ACP adapters, by program name or a folder of it (one run by the node it ships with).
named = lambda command: {"name": P(command.split(" ")[0]).name, "command": command, "cwd": "/"}  # noqa: E731
assert mod.is_agent(named("/opt/claude-agent-acp")) and mod.is_agent(named("codex"))
assert mod.is_agent(named("/h/.local/share/cursor-agent/versions/1/node /h/.local/share/cursor-agent/versions/1/index.js"))
assert not mod.is_agent(named("node /opt/x.js")) and not mod.is_agent(named("/opt/Electron"))

# Processes: what runs a program from a worktree that is gone, or works there.
main = P("/repo")
roots = [(P("/h/.codync-dev/worktrees"), 2), (main / ".claude/worktrees", 1)]
gone = "/h/.codync-dev/worktrees/bot/gone"
there = "/h/.codync-dev/worktrees/bot/there"
exists = lambda path: str(path) in (f"{there}/.git", "/repo/.claude/worktrees/kept/.git")  # noqa: E731
pids = iter(range(100, 200))


def proc(command, cwd="/", ppid=1):
    return {"pid": next(pids), "ppid": ppid, "name": P(command.split(" ")[0]).name, "command": command, "cwd": cwd}


host = proc(f"{gone}/apps/desktop/build/native/codync-host serve --port 19326")
helper = proc(f"{gone}/apps/desktop/node_modules/electron/dist/Electron.app/Contents/Frameworks/Electron Helper.app/x")
vite = proc(f"node {gone}/apps/desktop/node_modules/.bin/electron-vite dev")
claude_wt = proc("/repo/.claude/worktrees/fix-a/host/target/debug/codync-host serve")
# `npm run dev` and its script (relative, after node's flags), and the app run from the main checkout's node_modules:
# only their working folder says where they belong.
npm = proc("npm run dev --cdp", cwd=f"{gone}/apps/desktop")
dev = proc("node --experimental-strip-types tools/dev.mjs --cdp", cwd=f"{gone}/apps/desktop", ppid=npm["pid"])
electron = proc("/repo/apps/desktop/node_modules/electron/dist/Electron.app/Contents/MacOS/Electron .", cwd=f"{gone}/apps/desktop")
# A removed worktree a host moved to its trash.
trashed = proc("node server.js", cwd="/h/.codync-dev/worktrees-trash/1234/web")
# A worktree's Android emulator, started from a worktree that went since: its program is the SDK's.
emulator = proc("/u/Library/Android/sdk/emulator/qemu/qemu-system-aarch64-headless -avd codync-gone", cwd=gone)
shell = proc(f"/bin/zsh -c cd {gone}; ls", cwd=gone)
# An agent whose worktree went, and the MCP server it runs itself.
agent = proc("/opt/bin/claude --print", cwd=gone)
mcp = proc("node /opt/mcp/server.js", cwd=gone, ppid=agent["pid"])
alive = proc(f"{there}/apps/desktop/build/native/codync-host serve")
kept = proc("/repo/.claude/worktrees/kept/x")
app = proc("/Applications/Codync Dev.app/Contents/Resources/codync-host serve")
# A sandbox of a worktree that is still there, run from the gone one's build (`CODYNC_HOST_BIN`).
borrower = proc(f"{gone}/apps/desktop/build/native/codync-host serve --port 19327", cwd=f"{there}/apps/desktop")
everything = [host, helper, vite, claude_wt, npm, dev, electron, trashed, emulator, shell, agent, mcp, alive, kept, app, borrower]
mod.HOST_HOMES = (P("/h/.codync"), P("/h/.codync-dev"))
found = mod.stray_processes(everything, roots, exists)
assert found == [host, helper, vite, claude_wt, npm, dev, electron, trashed], [p["command"] for p in found]
assert mod.gone_worktree(gone, roots, exists) and not mod.gone_worktree(there, roots, exists), "its top folder too"
assert mod.program(dev["command"], dev["cwd"]) == f"{gone}/apps/desktop/tools/dev.mjs"
assert mod.runs_from(host, gone) and not mod.runs_from(emulator, gone) and mod.works_in(emulator, gone)
assert mod.leftovers_in(everything, P(gone), roots, exists) == [host, helper, vite, npm, dev, electron]
assert mod.leftovers_in(everything, P(there), roots, exists) == [alive, borrower], "it goes with the worktree it works in"

# Half removed: `.git` gone, or pointing to a record git no longer has; a running task's folder stays.
with tempfile.TemporaryDirectory() as scratch:
    base = P(scratch) / "worktrees"
    for name in ("bare", "broken", "fine", "live", "elsewhere"):
        (base / "bot" / name).mkdir(parents=True)
    (base / "bot/broken/.git").write_text(f"gitdir: {scratch}/missing")
    (base / "bot/fine/.git").write_text(f"gitdir: {scratch}")
    # Another repository's record that is gone (moved, or on a volume that isn't there): repairable, not deleted.
    (base / "bot/elsewhere/.git").write_text("gitdir: /moved/repo/.git/worktrees/x")
    picked = mod.half_removed([(base, 2)], {"live"}, P(scratch))
    assert sorted(f.name for f in picked) == ["bare", "broken"], picked

# Files deleted and not staged are no one's work (a removal cut short); a staged deletion or anything beside them is.
assert not mod.dirty(" D a\n") and mod.dirty("D  b\n") and mod.dirty(" D a\n M b\n")

# Device locks: free when missing, stale (its owner gone, or over an hour old), else held.
with tempfile.TemporaryDirectory() as scratch:
    mod.LOCKS = P(scratch)
    assert mod.lock_free("x.lock")[0]
    (P(scratch) / "x.lock").mkdir()
    (P(scratch) / "x.lock/owner").write_text(scratch)
    assert not mod.lock_free("x.lock")[0], "held by a worktree that is there"
    assert mod.lock_free("x.lock", now=time.time() + 2 * 3600)[0], "stale after an hour"
    busy = lambda owner: owner == scratch  # noqa: E731
    assert not mod.lock_free("x.lock", now=time.time() + 2 * 3600, busy=busy)[0], "held while its owner runs something"
    (P(scratch) / "x.lock/owner").write_text(f"{scratch}/gone")
    assert mod.lock_free("x.lock")[0], "its owner is gone"
    done = []
    mod.with_lock("x.lock", lambda: done.append((P(scratch) / "x.lock/owner").read_text()))
    assert done == [str(mod.HERE)] and not (P(scratch) / "x.lock").exists(), "taken while stopping, then given back"
    (P(scratch) / "x.lock").mkdir()
    (P(scratch) / "x.lock/owner").write_text(scratch)
    try:
        mod.with_lock("x.lock", lambda: done.append("stole"))
        raise AssertionError("took a fresh lock")
    except RuntimeError:
        pass
    assert done == [str(mod.HERE)] and (P(scratch) / "x.lock/owner").read_text() == scratch, "a fresh lock taken since stays"
    (P(scratch) / "x.lock/owner").write_text(f"{scratch}/gone")
    mod.with_lock("x.lock", lambda: done.append("stale"))
    assert done[-1] == "stale" and not list(P(scratch).iterdir()), "a stale one is taken over, nothing left aside"

# The untrusted VM prunes old pull request copies, under the lock it already holds, before it stops; the Linux one only stops.
# A failed prune is reported, and the VM still stops.
assert mod.lima_prune("codync-linux") is None
prune = mod.lima_prune("codync-untrusted")
assert prune[1:2] == ["-I"] and prune[2].endswith("/tools/untrusted-vm.py") and prune[3:] == ["prune", "--locked"], prune
ran, failed = [], []
real_run = mod.run
mod.run = lambda argv, check=True, **_: ran.append(argv) or mod.subprocess.CompletedProcess(argv, 1 if "prune" in argv else 0, "", "disk error")
mod.stop_lima(type("R", (), {"fail": lambda self, what, why: failed.append((what, why))})(), "codync-untrusted")
mod.run = real_run
assert ran == [prune, ["limactl", "stop", "codync-untrusted"]] and failed == [("prune codync-untrusted", "disk error")], (ran, failed)

# The test phones, both by the same rules: a computer of its own with these simulators and emulators.
# A running one stops once its sandbox isn't running. One is deleted once it has no sandbox folder, no worktree and doesn't
# run (a running task's emulator was deleted mid-test: a task that tests a phone without `npm run dev` has no sandbox
# folder), and unless it is named after a task id, nobody touched it for a day. Your own is never listed.
running_task, worktree_task, sandbox_task, gone_task = (f"0a1b2c3d-0000-4000-8000-00000000000{i}" for i in range(1, 5))
PORTS = {"up": 1, "down": 2, "off": 3}
RUNNING = ["up", "down", "none", running_task]
# The sandbox of `fix-long-name--<task id>` can be called `off`, which no worktree is.
MADE = [*RUNNING, "off", "fix-gone", "fix-kept", "just-made", worktree_task, sandbox_task, gone_task]
SANDBOXES, WORKTREES, TOUCHED = ("off", sandbox_task), {"fix-kept", worktree_task}, {"just-made", gone_task}
YOURS = ["iPhone 17", "Codync-icons", "codync-dots", "Codync my phone"]

TABLES = re.findall(r"CREATE TABLE IF NOT EXISTS (?:runs|held|simulators) .*?STRICT", (ROOT / "tools/queue-db.mjs").read_text(), re.DOTALL)
assert len(TABLES) == 3, TABLES


class PhoneComputer:
    """`mod` on a computer whose phones are these: what it runs changes them, and `ran` holds it."""

    def __init__(self, home):
        self.home, self.ran = P(home), []
        self.simulators = {f"Codync {n}": n in RUNNING for n in MADE} | {n: n == "iPhone 17" for n in YOURS}
        self.emulators = {f"emulator-{5556 + 2 * i}": f"codync-{n}" for i, n in enumerate(RUNNING)} | {"emulator-5554": "codync_api36"}
        self.avds = self.home / "avd"
        for name in ["codync_api36", *(f"codync-{n}" for n in MADE)]:
            self.make_folder(self.avds / f"{name}.avd", name.removeprefix("codync-"))
            (self.avds / f"{name}.ini").write_text("")
        for name in self.simulators:
            self.make_folder(self.home / "Devices" / name, name.removeprefix("Codync "))
        for name in SANDBOXES:
            (self.home / f".codync-dev-{name}").mkdir()
        self.patched = {
            "HOME": self.home, "adb": lambda: "adb", "processes": lambda: [], "run": self.run,
            "running_emulators": lambda tool: dict(self.emulators), "worktree_names": lambda: WORKTREES,
            "sandbox_port": PORTS.get, "answers": lambda port: port == 1,
        }

    def make_folder(self, folder, name):
        """Makes a phone's folder, last touched two days ago unless `name` is one of TOUCHED."""
        folder.mkdir(parents=True)
        if name not in TOUCHED:
            os.utime(folder, (time.time() - 48 * 3600,) * 2)

    def queue(self, runs=(), held=(), opened=(), tables=TABLES):
        """The file the queue of tests keeps, with these runs (pid, phones), `held` the ones that wait for their phones, and
        open simulators (udid, shown, watcher)."""
        (self.home / ".cache/codync-maestro").mkdir(parents=True)
        queue = sqlite3.connect(self.home / ".cache/codync-maestro/queue.db")
        for table in tables:
            queue.execute(table)
        for pid, phones in runs:
            queue.execute("INSERT INTO runs (pid, phones, started, sandbox, label) VALUES (?, ?, 0, '', 'a test')", (pid, json.dumps(phones)))
        for pid, phones in held:
            queue.execute("INSERT INTO held (pid, phones, started, sandbox, label, alone) VALUES (?, ?, 0, '', 'a test', 0)", (pid, json.dumps(phones)))
        for row in opened:
            queue.execute("INSERT INTO simulators (udid, name, used, shown, watcher) VALUES (?1, ?1, 0, ?2, ?3)", row)
        queue.commit()
        queue.close()

    def run(self, argv, check=True, **_):
        out = ""
        if argv[:3] == ["xcrun", "simctl", "list"]:
            listed = [
                {"name": n, "udid": n, "state": "Booted" if on else "Shutdown", "dataPath": str(self.home / "Devices" / n / "data")}
                for n, on in self.simulators.items()
            ]
            out = json.dumps({"devices": {"iOS-27-0": listed}})
        elif argv[1:2] != ["--find"]:
            self.ran.append(" ".join(argv))
            if "delete" in argv:
                del self.simulators[argv[-1]]
        return subprocess.CompletedProcess(argv, 0, out, "")

    def __enter__(self):
        self.saved = {name: getattr(mod, name) for name in self.patched}
        self.platform, sys.platform = sys.platform, "darwin"
        self.avd_env = os.environ.get("ANDROID_AVD_HOME")
        os.environ["ANDROID_AVD_HOME"] = str(self.avds)
        for name, value in self.patched.items():
            setattr(mod, name, value)
        return self

    def __exit__(self, *_):
        sys.platform = self.platform
        for name, value in self.saved.items():
            setattr(mod, name, value)
        os.environ.pop("ANDROID_AVD_HOME")
        if self.avd_env is not None:
            os.environ["ANDROID_AVD_HOME"] = self.avd_env

    def avd_names(self):
        return {p.name.removesuffix(".ini") for p in self.avds.glob("*.ini")}


with tempfile.TemporaryDirectory() as home, PhoneComputer(home) as computer:
    r = mod.Run(True)
    mod.clean_idle_phones(r, None)
    assert computer.ran == ["xcrun simctl shutdown Codync down", "adb -s emulator-5558 emu kill"] and not r.failed, computer.ran

with tempfile.TemporaryDirectory() as home, PhoneComputer(home) as computer:
    simulators, avds = set(computer.simulators), computer.avd_names()
    r = mod.Run(True)
    mod.clean_phones(r)
    gone = {"fix-gone", gone_task}
    assert simulators - set(computer.simulators) == {f"Codync {n}" for n in gone}, computer.simulators
    assert avds - computer.avd_names() == {f"codync-{n}" for n in gone}, computer.avd_names()
    assert not (computer.avds / "codync-fix-gone.avd").exists() and not r.failed and len(computer.ran) == 2, computer.ran

# One that a run in the queue is about to open or waits for stays too. That someone once had it in a window keeps none that
# is shut down.
with tempfile.TemporaryDirectory() as home, PhoneComputer(home) as computer:
    computer.queue(
        runs=[(os.getpid(), [f"Codync {gone_task}"])],
        held=[(os.getpid(), ["codync-fix-gone"])],
        opened=[("Codync fix-gone", 1, None)],
    )
    mod.clean_phones(mod.Run(True))
    assert computer.ran == ["xcrun simctl delete Codync fix-gone"], computer.ran
    assert "codync-fix-gone" in computer.avd_names() and f"codync-{gone_task}" not in computer.avd_names(), computer.avd_names()


def refused(action, why):
    try:
        action()
    except RuntimeError as error:
        return why in str(error)
    return False


# A phone that starts, or whose serial another emulator takes, after it was listed is left alone.
with tempfile.TemporaryDirectory() as home, PhoneComputer(home) as computer:
    [(simulator, _), (avd, down)] = [
        [next(d for d in phone.devices() if d.sandbox == name) for name in (gone_task, "down")] for phone in mod.PHONES
    ]
    computer.simulators[simulator.name] = True
    computer.emulators |= {"emulator-5570": avd.name, down.id: "codync_api36"}
    assert refused(lambda: mod.delete_phone(mod.PHONES[0], simulator), "started meanwhile")
    assert refused(lambda: mod.delete_phone(mod.PHONES[1], avd), "started meanwhile")
    assert refused(lambda: mod.PHONES[1].stop(down), "changed before shutdown")
    assert not computer.ran and avd.name in computer.avd_names(), computer.ran

# One phone whose tool fails leaves the other its turn, and the run says it failed.
with tempfile.TemporaryDirectory() as home, PhoneComputer(home) as computer:
    works = computer.run
    mod.run = lambda argv, **kw: works(argv, **kw) if argv[0] == "adb" else 1 / 0
    r = mod.Run(True)
    mod.clean_idle_phones(r, None)
    assert r.failed and computer.ran == ["adb -s emulator-5558 emu kill"], computer.ran

# An emulator started with `-avd` runs even when adb doesn't list it (nor can it be stopped through adb).
with tempfile.TemporaryDirectory() as home, PhoneComputer(home) as computer:
    mod.adb, mod.processes = lambda: None, lambda: [{"command": f"/sdk/emulator/qemu/qemu-system-aarch64 -avd codync-{gone_task} -no-window"}]
    [device] = [d for d in mod.PHONES[1].devices() if d.running]
    assert (device.sandbox, device.id) == (gone_task, None), device
    assert mod.idle_phones([device._replace(sandbox="down")], PORTS.get, lambda port: False, set()) == []

# A phone in use stays open though its sandbox isn't running: a test in the queue is on it or waits for it (an Xcode test
# needs no sandbox), someone has it in a window, or its own process shuts it down once nobody uses it. What a process that
# is gone left in the file holds none.
here, ended = os.getpid(), subprocess.Popen(["true"])
ended.wait()
STOP_SIMULATOR, STOP_EMULATOR = "xcrun simctl shutdown Codync down", "adb -s emulator-5558 emu kill"
for kept, stops in [
    ({}, [STOP_SIMULATOR, STOP_EMULATOR]),
    ({"runs": [(here, ["Codync down"])]}, [STOP_EMULATOR]),
    ({"held": [(here, ["Codync down"])]}, [STOP_EMULATOR]),
    ({"runs": [(here, ["emulator-5558"])]}, [STOP_SIMULATOR]),
    ({"runs": [(ended.pid, ["Codync down", "emulator-5558"])]}, [STOP_SIMULATOR, STOP_EMULATOR]),
    ({"opened": [("Codync down", 1, None)]}, [STOP_EMULATOR]),
    ({"opened": [("Codync down", 0, here)]}, [STOP_EMULATOR]),
    ({"opened": [("Codync down", 0, ended.pid)]}, [STOP_SIMULATOR, STOP_EMULATOR]),
    ({"runs": [(here, ["Codync down"])], "tables": TABLES[:1]}, [STOP_EMULATOR]),  # an older checkout's file
]:
    with tempfile.TemporaryDirectory() as home, PhoneComputer(home) as computer:
        computer.queue(**kept)
        r = mod.Run(True)
        mod.clean_idle_phones(r, None)
        assert computer.ran == stops and not r.failed, (kept, computer.ran)

# The names are the tools' own.
for phone, tool in zip(mod.PHONES, ("ios-simulator", "android-emulator")):
    source = (ROOT / f"tools/{tool}.mjs").read_text()
    assert f"kind: '{phone.kind}'" in source and f"prefix: '{phone.prefix}'" in source, phone.kind

# --after-merge from the merged worktree's own copy of the script, as after a merge: removing the worktree takes the
# script's folder, and the steps after it still know the repository.
with tempfile.TemporaryDirectory() as scratch:
    repo, own = P(scratch).resolve() / "repo", P(scratch).resolve() / "own"
    git = lambda *a: mod.git(repo, "-c", "user.name=t", "-c", "user.email=t@t", *a)  # noqa: E731
    (repo / "tools").mkdir(parents=True)
    (repo / "tools/cleanup-dev-leftovers.py").write_bytes((ROOT / "tools/cleanup-dev-leftovers.py").read_bytes())
    (repo / ".gitignore").write_text("__pycache__/\n")
    git("init", "-q", "-b", "dev")
    git("add", ".")
    git("commit", "-qm", "a")
    git("update-ref", "refs/remotes/origin/dev", "dev")
    git("worktree", "add", "-q", "-b", "fix/own", str(own))
    own_spec = importlib.util.spec_from_file_location("own", own / "tools/cleanup-dev-leftovers.py")
    own_mod = importlib.util.module_from_spec(own_spec)
    own_spec.loader.exec_module(own_mod)
    # Nothing of this computer's is looked at or touched, its phones least of all: only the worktrees the last step asks
    # git for. `patch` refuses a name the script no longer has, which would leave the real thing in place.
    nothing = {"HOST_HOMES": (), "PHONES": (), "processes": list, "clean_processes": mock.DEFAULT, "prune_sandboxes": mock.DEFAULT}
    with mock.patch.multiple(own_mod, **nothing):
        assert own_mod.after_merge_step(own, own_mod.main_checkout()) == "removed" and not own.exists()

# A task's worktree with another inside it, in the `.claude/worktrees` git ignores: the outer one's status says nothing of
# it, and removing the folder takes it along. So the folder stays while the one inside does, and goes with it after.
with tempfile.TemporaryDirectory() as scratch:
    scratch = P(scratch).resolve()
    repo, home = scratch / "repo", scratch / "host"
    outer, inner = home / "worktrees/bot/task", home / "worktrees/bot/task/.claude/worktrees/inner"
    git = lambda cwd, *a: mod.git(cwd, "-c", "user.name=t", "-c", "user.email=t@t", *a).stdout  # noqa: E731
    repo.mkdir()
    git(repo, "init", "-q", "-b", "dev")
    (repo / ".gitignore").write_text(".claude/worktrees/\n")
    git(repo, "add", ".")
    git(repo, "commit", "-qm", "a")
    everything_goes = mod.argparse.Namespace(worktree=None, idle_hours=0)
    alone = {"HOST_HOMES": (home,), "processes": list, "github_pulls": lambda *_: [], "after_removal": lambda *_: None}

    def both():
        git(repo, "worktree", "add", "-q", "-b", "codync/task", str(outer))
        git(outer, "worktree", "add", "-q", "-b", "fix/inner", ".claude/worktrees/inner")
        git(repo, "update-ref", "refs/remotes/origin/dev", "dev")

    def cleaned(failed=False):
        run = mod.Run(apply=True)
        with mock.patch.multiple(mod, **alone):
            mod.clean_worktrees(run, repo, everything_goes, [])
        assert run.failed == failed
        return [path.exists() for path in (outer, inner)]

    def after_merge():
        with mock.patch.multiple(mod, **alone):
            return mod.after_merge_step(outer, repo)

    both()
    (inner / "new_test.py").write_text("x")
    assert cleaned() == [True, True], "a file nobody committed"
    assert "new_test.py" in after_merge() and inner.exists(), "neither after the outer one's merge"
    git(inner, "add", ".")
    git(inner, "commit", "-qm", "b")
    assert cleaned() == [True, True], "a commit dev doesn't have"
    git(repo, "merge", "-q", "--ff-only", "fix/inner")
    git(repo, "update-ref", "refs/remotes/origin/dev", "dev")
    # One that couldn't be removed stays too: a file written there since the look, say.
    remove = mod.remove_worktree
    with mock.patch.object(mod, "remove_worktree", lambda wt, *rest: 1 / 0 if wt["path"] == inner else remove(wt, *rest)):
        assert after_merge() == "failed" and cleaned(failed=True) == [True, True]
    assert cleaned() == [False, False], "nothing would be lost any more"
    assert git(repo, "branch", "--format=%(refname:short)").split() == ["dev"], "with both their branches"
    both()
    assert after_merge() == "removed" and not outer.exists()
    assert git(repo, "branch", "--format=%(refname:short)").split() == ["dev"]

    # What a removal cut short left of the outer one is no checkout any more; the one inside it still is.
    both()
    (inner / "other_test.py").write_text("x")
    (outer / ".git").unlink()
    assert cleaned() == [True, True], "still a file nobody committed"
    (inner / "other_test.py").unlink()
    assert cleaned() == [False, False]

    # Its own `.git` file can outlive git's record of it: that one isn't a worktree inside it.
    git(repo, "branch", "-q", "-D", "codync/task")
    both()
    mod.shutil.rmtree(mod.checkout_record(outer / ".git"))
    (inner / "third_test.py").write_text("x")
    assert cleaned() == [True, True], "still a file nobody committed"
    (inner / "third_test.py").unlink()
    assert cleaned() == [False, False], "nothing is inside it any more"

# Stopping an app asks only the app: a helper asked too goes first, and an app whose files are gone crashes as it starts
# it again. A helper that outlives its app is killed.
with tempfile.TemporaryDirectory() as scratch:
    app = P(scratch) / "Some App.app/Contents"
    app.mkdir(parents=True)
    asked = P(scratch) / "asked"
    (app / "helper.py").write_text(
        f"import signal, time\nsignal.signal(signal.SIGTERM, lambda *_: open({str(asked)!r}, 'w').close())\n"
        "print('up', flush=True)\ntime.sleep(60)\n")
    (app / "app.py").write_text(
        "import signal, subprocess, sys\nsignal.signal(signal.SIGTERM, lambda *_: sys.exit(0))\n"
        f"helper = subprocess.Popen([sys.executable, {str(app / 'helper.py')!r}], stdout=subprocess.PIPE)\n"
        "helper.stdout.readline()\nprint(helper.pid, flush=True)\nhelper.wait()\n")
    main_app = subprocess.Popen([sys.executable, app / "app.py"], stdout=subprocess.PIPE, text=True)
    helper_pid = int(main_app.stdout.readline())
    mod.stop([
        {"pid": helper_pid, "ppid": main_app.pid, "command": f"{app.resolve()}/Frameworks/Some App Helper.app/helper"},
        {"pid": main_app.pid, "ppid": os.getpid(), "command": f"{app}/MacOS/Some App"},
    ])
    assert main_app.wait(5) == 0 and not asked.exists(), (main_app.returncode, asked.exists())
    main_app.stdout.close()
    ps = subprocess.run(["ps", "-o", "stat=", "-p", str(helper_pid)], capture_output=True, text=True).stdout.strip()
    assert not ps or ps.startswith("Z"), f"the helper is still running: {ps}"

# What a killed e2e run left in the user's cache folder goes like what it left in the temporary one, once it is old.
with tempfile.TemporaryDirectory() as scratch:
    home, temporary = P(scratch) / "home", P(scratch) / "tmp"
    cache = home / ("Library/Caches" if sys.platform == "darwin" else ".cache")
    left = [place / name for place in (temporary, cache) for name in ("codync-e2e-old", "codync-e2e-new", "another-apps")]
    then = time.time() - 2 * 86400
    for folder in left:
        folder.mkdir(parents=True)
        if not folder.name.endswith("-new"):
            os.utime(folder, (then, then))
    with mock.patch.multiple(mod, HOME=home, temp_dir=lambda: temporary):
        mod.clean_temp(mod.Run(apply=True), 24)
    kept = [folder.name for folder in left if folder.exists()]
    assert kept == ["codync-e2e-new", "another-apps"] * 2, kept

if sys.platform != "darwin":
    print("cleanup-dev-leftovers: decision checks pass (Apple's Python, process listing and the scratch repo are macOS only)")
    sys.exit(0)

# A Mac with no newer Python runs the script on Apple's (3.9), started as apps/desktop/tools/dev.mjs does.
apple = subprocess.run(["/usr/bin/python3", "-I", str(ROOT / "tools/cleanup-dev-leftovers.py"), "--help"], capture_output=True, text=True)
assert apple.returncode == 0, apple.stderr

# A process's name is its program's, even past the 16 characters macOS keeps of `comm`.
with tempfile.TemporaryDirectory() as bin_dir:
    long_name = P(bin_dir) / "claude-agent-acp-with-a-long-name"
    long_name.symlink_to("/bin/sleep")
    sleeper = subprocess.Popen([str(long_name), "30"])
    try:
        listed_procs = {p["pid"]: p for p in mod.processes()}
        assert listed_procs[sleeper.pid]["name"] == long_name.name, listed_procs.get(sleeper.pid)
        assert mod.is_agent(listed_procs[sleeper.pid])
    finally:
        sleeper.kill()
        sleeper.wait()

with tempfile.TemporaryDirectory() as scratch:
    scratch = P(scratch)
    # Stale: by the folder's own time and its entries'.
    old = scratch / "playwright-artifacts-old"
    old.mkdir()
    (old / "trace").write_text("x")
    then = time.time() - 2 * 86400
    for path in (old / "trace", old):
        os.utime(path, (then, then))
    assert mod.stale(old, 24, time.time())
    (old / "new").write_text("x")
    os.utime(old, (then, then))
    assert not mod.stale(old, 24, time.time()), "an entry written now keeps it"
    assert not mod.stale(scratch / "missing", 24, time.time())

    # A scratch repository: merged, rebased (same patches) and unmerged work.
    repo = scratch / "repo"
    # The script's own git: without git's hook variables (a hook running this sets them), which would point it here.
    git = lambda cwd, *a: mod.git(cwd, "-c", "user.name=t", "-c", "user.email=t@t", *a).stdout  # noqa: E731
    repo.mkdir()
    git(repo, "init", "-q", "-b", "dev")
    (repo / "a").write_text("a")
    git(repo, "add", "a")
    git(repo, "commit", "-qm", "a")
    shared = repo / "node_modules"
    shared.mkdir()
    (shared / "keep").write_text("k")
    (repo / ".git/info/exclude").write_text("/node_modules\n")

    def worktree(name, file):
        path = scratch / "wt" / name
        git(repo, "worktree", "add", "-q", "-b", f"codync/{name}", str(path))
        (path / file).write_text(name)
        git(path, "add", file)
        git(path, "commit", "-qm", name)
        return path

    merged = worktree("merged", "m")
    git(repo, "merge", "-q", "--ff-only", "codync/merged")
    rebased = worktree("rebased", "r")
    git(repo, "cherry-pick", "codync/rebased")
    unmerged = worktree("unmerged", "u")
    assert mod.merged(merged, "dev") and mod.merged(rebased, "dev") and not mod.merged(unmerged, "dev")

    # Removal: the shared folder's link goes, never what it points to; the rebased branch goes too.
    os.symlink(shared, rebased / "node_modules")
    mod.remove_worktree({"path": rebased, "branch": "codync/rebased"}, repo, [])
    assert not rebased.exists() and (shared / "keep").exists(), "the main checkout's folder stays"
    assert "codync/rebased" not in git(repo, "branch", "--list")

    # The worktrees a test device's name keeps it for: git's (one removed no longer), a task folder in a host's
    # worktree root, and a host's live task (by path and by id); a finished task's doesn't. A phone's name has other
    # characters of the folder's as `-`.
    host_home = scratch / "host"
    for folder in ("task-folder", "odd+name"):
        (host_home / "worktrees/bot" / folder).mkdir(parents=True)
    db = sqlite3.connect(host_home / "codync.db")
    tasks = [
        {"id": "live-id", "status": "working", "worktree": {"path": "/elsewhere/live-path"}},
        {"id": "done-id", "status": "done", "worktree": {"path": "/elsewhere/done-path"}},
    ]
    db.execute("create table kv (k text primary key, v text)")
    db.execute("insert into kv values ('work.bot', ?)", (mod.json.dumps(tasks),))
    db.commit()
    db.close()
    saved = mod.main_checkout, mod.HOST_HOMES
    mod.main_checkout, mod.HOST_HOMES = lambda: repo, (host_home,)
    try:
        names = mod.worktree_names()
    finally:
        mod.main_checkout, mod.HOST_HOMES = saved
    assert {"merged", "unmerged", "task-folder", "odd-name", "live-id", "live-path"} <= names, names
    assert not names & {"rebased", "done-id", "done-path"}, names
    # One whose only untracked file is the skill Codync wrote there goes too (git alone would refuse it).
    skill = merged / "skills/system/run-workflow/SKILL.md"
    skill.parent.mkdir(parents=True)
    skill.write_text("s")
    assert mod.idle_hours(merged) < 1
    mod.remove_worktree({"path": merged, "branch": "codync/merged"}, repo, [])
    assert not merged.exists()
    # Merged by GitHub as other commits: squash-merged, and a branch that merged dev into itself first. Git alone can't
    # tell; a merged pull request into dev whose head is HEAD, or after it, can.
    def commit(path, file):
        (path / file).write_text(file)
        git(path, "add", file)
        git(path, "commit", "-qm", file)

    # Two commits each: squashed into one, no patch of theirs is in dev as it is.
    squashed = worktree("squashed", "s")
    commit(squashed, "s1")
    git(repo, "merge", "-q", "--squash", "codync/squashed")
    git(repo, "commit", "-qm", "squashed (#1)")
    synced = worktree("synced", "y")
    commit(synced, "y1")
    commit(repo, "d")
    git(synced, "merge", "-q", "--no-edit", "dev")
    git(repo, "merge", "-q", "--squash", "codync/synced")
    git(repo, "commit", "-qm", "synced (#2)")
    assert not mod.merged(squashed, "dev") and not mod.merged(synced, "dev")
    head = lambda path: git(path, "rev-parse", "HEAD").strip()  # noqa: E731
    pulls = {head(squashed): [(1, head(squashed))], head(synced): [(2, head(synced))]}
    asked = lambda _path, sha: pulls.get(sha, [])  # noqa: E731
    assert mod.merged_pull(squashed, asked) == 1 and mod.merged_pull(synced, asked) == 2
    # HEAD before the pull request's head (the PR got a later commit elsewhere): nothing here is lost.
    earlier = head(squashed)
    commit(squashed, "s2")
    pulls[earlier] = [(1, head(squashed))]
    git(squashed, "checkout", "-q", earlier)
    assert mod.merged_pull(squashed, asked) == 1
    # A commit made after the merge: GitHub doesn't know it, and an older pull request's head isn't after it.
    git(squashed, "checkout", "-q", "codync/squashed")
    assert mod.merged_pull(squashed, asked) is None
    pulls[head(squashed)] = [(1, earlier)]
    assert mod.merged_pull(squashed, asked) is None
    # A pull request GitHub didn't merge, or none at all: kept.
    assert mod.merged_pull(unmerged, asked) is None

    # One a removal left half done (tracked files deleted) is finished.
    half = worktree("half", "h")
    git(repo, "merge", "-q", "--ff-only", "codync/half")
    (half / "a").unlink()
    assert not mod.dirty(git(half, "status", "--porcelain"))
    mod.remove_worktree({"path": half, "branch": "codync/half"}, repo, [])
    assert not half.exists()

    # --after-merge on a worktree another removed first (a Codync host removes its task's): what the removal left is
    # still cleaned, and a step that fails says so.
    cleaned = []
    after = {name: getattr(mod, name) for name in ("clean_processes", "prune_sandboxes", "clean_phones")}
    for name in after:
        setattr(mod, name, lambda *_, n=name: cleaned.append(n))
    try:
        assert mod.after_merge_step(half, repo) == "gone" and cleaned == list(after), cleaned
        mod.prune_sandboxes = lambda *_: 1 / 0
        assert mod.after_merge_step(half, repo) == "failed"
    finally:
        for name, real in after.items():
            setattr(mod, name, real)

    # The background waiter runs a copy outside the worktree, in the main checkout: a host stops what runs a program
    # out of a worktree, or works there, when its task ends, and removing the worktree would take the script.
    started = []
    # Only the script's own Popen is replaced: its git calls go through subprocess.run, which uses the real one.
    mod.subprocess = type("Sub", (), {"Popen": staticmethod(lambda argv, **kw: started.append((argv, kw))), "__getattr__": lambda _, name: getattr(subprocess, name)})()
    try:
        assert mod.wait_in_background(unmerged, repo) == 0
    finally:
        mod.subprocess = subprocess
    [(argv, kw)] = started
    copy, real_repo = P(argv[2]), repo.resolve()
    assert copy == real_repo / ".git/cleanup-after-merge.py" and argv[3:] == ["--after-merge", str(unmerged), "--waiting"], argv
    assert P(kw["cwd"]).resolve() == real_repo and not mod.under(copy, [(unmerged.resolve(), 0)])
    assert copy.read_bytes() == (ROOT / "tools/cleanup-dev-leftovers.py").read_bytes()
    waiter_spec = importlib.util.spec_from_file_location("waiter", copy)
    waiter = importlib.util.module_from_spec(waiter_spec)
    waiter_spec.loader.exec_module(waiter)
    assert waiter.HERE == real_repo and waiter.main_checkout().resolve() == real_repo, waiter.HERE

print("cleanup-dev-leftovers: ok")
