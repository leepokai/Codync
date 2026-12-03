#!/usr/bin/env python3
"""Cleans up what development and e2e runs left on this computer: docs/guides/dev-app.md#cleaning-up-leftovers.

python3 tools/cleanup-dev-leftovers.py           lists what it would do (a dry run, the default)
python3 tools/cleanup-dev-leftovers.py --apply   does it

Each step is safe to run again, and daily as a routine:

1. Worktrees of this repository (Codync's task worktrees under ~/.codync*/worktrees, agents' under .claude/worktrees)
   whose commits are all in origin/dev (merged, or applied as the same patches), with nothing uncommitted or untracked,
   no git activity for --idle-hours, no agent process working in them, and no task of a Codync host still running in
   them. Their processes stop first; the shared folders linked into them are unlinked (never what they point to); git
   removes them without --force, then their branch.
2. Processes still running out of a worktree folder that is gone (a sandbox's host and app, a watch build).
3. `npm run dev -- --prune` (dry run: `--list`): the sandboxes whose worktree is gone, with their Clerk test account
   and iPhone simulator.
4. iPhone simulators named `Codync <task id>` with no sandbox folder (a sandbox that still has one is step 3's).
   No other simulator, and never an Android emulator.
5. Temporary e2e output untouched for --stale-hours: Playwright's artifacts, tracing and profile folders and the e2e
   runs' own (`codync-e2e-*`) in the temporary folder, and Maestro's test output in ~/.maestro/tests.

It never touches the main checkout, /Applications, a worktree outside those folders, or anything it can't read: what
it can't decide on is left and said. Exits 1 when a step failed.
"""

import argparse
import json
import os
import re
import shutil
import signal
import sqlite3
import subprocess
import sys
import time
from pathlib import Path

HOME = Path.home()
HERE = Path(__file__).resolve().parent.parent
# The Codync hosts whose task worktrees and task boxes this looks at: production and Codync Dev.
HOST_HOMES = (HOME / ".codync", HOME / ".codync-dev")
SANDBOX_PREFIX = ".codync-dev-"
SIMULATOR_PREFIX = "Codync "
UUID = re.compile(r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$")
# Task statuses whose thread may still work in its worktree (host/src/chat/work/tasks.rs `Status`).
LIVE = {"waiting", "working", "needsYou"}
# Programs that are an agent at work, or its ACP adapter (`claude-agent-acp`): a worktree one runs in is in use,
# whatever git says.
AGENTS = {"claude", "codex", "gemini", "cursor", "opencode", "goose", "amp", "qwen", "droid", "copilot", "kiro"}
# Untracked files Codync writes into a task's worktree itself (the skill it gives the agent): no one's work.
CODYNC_FILES = {"skills/system/run-workflow/SKILL.md"}
# Programs that run a script named next on their command line.
INTERPRETERS = {"node", "python3", "python", "bun", "deno"}
TEMP_PATTERNS = ("playwright-artifacts-", "playwright-tracing-", "playwright_chromiumdev_profile-", "codync-e2e-")


# Git sets these for its hooks; they would point every git run here at the repository the hook runs in.
ENV = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}


def run(args, cwd=None, check=True):
    done = subprocess.run(args, cwd=cwd, env=ENV, capture_output=True, text=True, check=False)
    if check and done.returncode != 0:
        raise RuntimeError(f"{' '.join(map(str, args))}: {(done.stderr or done.stdout).strip()}")
    return done


def git(cwd, *args, check=True):
    return run(["git", *args], cwd=cwd, check=check)


# --- What it reads -------------------------------------------------------------------------------------------------


def main_checkout():
    common = git(HERE, "rev-parse", "--path-format=absolute", "--git-common-dir").stdout.strip()
    return Path(common).parent


def parse_worktrees(porcelain):
    """`git worktree list --porcelain` as dicts: path, branch (none when detached), locked, prunable."""
    out = []
    for block in porcelain.strip().split("\n\n"):
        entry = {"locked": False, "prunable": False, "branch": None}
        for line in block.splitlines():
            key, _, value = line.partition(" ")
            if key == "worktree":
                entry["path"] = Path(value)
            elif key == "branch":
                entry["branch"] = value.removeprefix("refs/heads/")
            elif key in ("locked", "prunable"):
                entry[key] = True
        if "path" in entry:
            out.append(entry)
    return out


def worktree_roots(main):
    """The folders worktrees are in, each with how deep a worktree sits in it: `<bot>/<task>`, or an agent's `<name>`."""
    return [(home / "worktrees", 2) for home in HOST_HOMES] + [(main / ".claude" / "worktrees", 1)]


def under(path, roots):
    return any(Path(path).is_relative_to(root) for root, _ in roots)


def live_task_paths():
    """The worktrees of tasks a Codync host on this computer may still be working on: their paths and task ids."""
    live = set()
    for home in HOST_HOMES:
        db = home / "codync.db"
        if not db.exists():
            continue
        connection = sqlite3.connect(f"file:{db}?mode=ro", uri=True, timeout=5)
        try:
            rows = connection.execute("select v from kv where k like 'work.%'").fetchall()
        finally:
            connection.close()
        for (value,) in rows:
            for task in json.loads(value):
                if task.get("status") in LIVE:
                    live.add(task.get("id", ""))
                    if (task.get("worktree") or {}).get("path"):
                        live.add(task["worktree"]["path"])
    return live


def processes():
    """Every process of this user: pid, program name, command line and working folder. The name is the command line's
    first word's: macOS cuts `comm` to 16 characters when it isn't the last column."""
    me = os.getuid()
    listed = run(["ps", "-U", str(me), "-o", "pid=,command="]).stdout
    found = {}
    for line in listed.splitlines():
        parts = line.split(None, 1)
        if len(parts) == 2 and int(parts[0]) != os.getpid():
            pid, command = int(parts[0]), parts[1]
            found[pid] = {"pid": pid, "name": Path(command.split(" ")[0]).name, "command": command, "cwd": ""}
    # One lsof for every process's working folder (-F: one field per line, p<pid> then n<path>).
    pid = None
    for line in run(["lsof", "-a", "-d", "cwd", "-u", str(me), "-Fpn"], check=False).stdout.splitlines():
        if line.startswith("p"):
            pid = int(line[1:])
        elif line.startswith("n") and pid in found:
            found[pid]["cwd"] = line[1:]
    return list(found.values())


def is_agent(proc):
    return proc["name"].split("-")[0].lower() in AGENTS


def works_in(proc, folder):
    """Whether `proc` works in `folder`: its working folder is in it."""
    return (proc["cwd"] + "/").startswith(str(folder).rstrip("/") + "/")


def runs_from(proc, folder):
    """Whether `proc`'s program is in `folder` ([`program`]): what goes with it, unlike what was only started there."""
    return program(proc["command"]).startswith(str(folder).rstrip("/") + "/")


def idle_hours(path):
    """Hours since git last did anything in this worktree: its index, HEAD and reflog."""
    gitdir = Path(git(path, "rev-parse", "--absolute-git-dir").stdout.strip())
    times = [p.stat().st_mtime for p in (gitdir / "index", gitdir / "HEAD", gitdir / "logs" / "HEAD") if p.exists()]
    return (time.time() - max(times, default=0)) / 3600


def dirty(status):
    """Whether `git status --porcelain` shows work of someone's: files Codync itself writes into a worktree don't count."""
    return any(line[3:] not in CODYNC_FILES for line in status.splitlines() if line.strip())


def merged(path, base):
    """Whether every commit of the worktree's HEAD is in `base`: merged, or the same patches applied (rebased)."""
    if git(path, "merge-base", "--is-ancestor", "HEAD", base, check=False).returncode == 0:
        return True
    cherry = git(path, "cherry", base, "HEAD").stdout.splitlines()
    return bool(cherry) and all(line.startswith("-") for line in cherry)


# --- What it decides ------------------------------------------------------------------------------------------------


def worktree_verdict(facts, idle_limit):
    """Why a worktree stays (a reason), or None when it goes. `facts` are what was read about it."""
    if facts["locked"]:
        return "locked"
    if facts["live_task"]:
        return "its task is still running"
    if facts["agent"]:
        return f"an agent works in it ({facts['agent']})"
    if facts["dirty"]:
        return "uncommitted or untracked changes"
    if not facts["merged"]:
        return "commits not in origin/dev"
    if facts["idle"] < idle_limit:
        return f"git used it {facts['idle']:.1f} h ago"
    return None


def program(command):
    """The program a command line runs: its first word, or the script an interpreter runs (`node <script>`)."""
    words = command.split(" ")
    if Path(words[0]).name in INTERPRETERS and len(words) > 1:
        return words[1]
    return command


def stray_processes(procs, roots, exists=os.path.exists):
    """Processes whose program is in a worktree folder that is gone: a sandbox's host and app, its esbuild, a watch
    build. Only the program counts: a process merely started in a folder that went (the shared Android emulator, adb,
    an agent's shell) isn't one of them."""
    stray = []
    for proc in procs:
        runs = program(proc["command"])
        for root, depth in roots:
            prefix = str(root) + "/"
            if not runs.startswith(prefix):
                continue
            parts = runs[len(prefix):].split("/")
            if len(parts) > depth and not exists(root.joinpath(*parts[:depth])):
                stray.append(proc)
                break
    return stray


def orphan_simulators(devices, has_sandbox):
    """`Codync <task id>` simulators whose sandbox has no folder (`has_sandbox(name)`): one that has is `--prune`'s."""
    return [
        device
        for device in devices
        if device["name"].startswith(SIMULATOR_PREFIX)
        and UUID.match(sandbox := device["name"][len(SIMULATOR_PREFIX):])
        and not has_sandbox(sandbox)
    ]


def stale(path, hours, now):
    """Whether nothing in `path` (itself or its direct entries) changed for `hours`."""
    try:
        times = [path.lstat().st_mtime]
        if path.is_dir() and not path.is_symlink():
            times += [entry.stat(follow_symlinks=False).st_mtime for entry in os.scandir(path)]
    except OSError:
        return False
    return now - max(times) > hours * 3600


# --- What it does ---------------------------------------------------------------------------------------------------


class Run:
    def __init__(self, apply):
        self.apply = apply
        self.failed = False

    def do(self, what, action):
        print(("" if self.apply else "would: ") + what)
        if not self.apply:
            return True
        try:
            action()
            return True
        except Exception as error:  # noqa: BLE001 — one failed step is reported, the rest go on
            print(f"  failed: {error}", file=sys.stderr)
            self.failed = True
            return False

    def fail(self, what, error):
        print(f"{what}: {error}", file=sys.stderr)
        self.failed = True


def stop(procs):
    for proc in procs:
        try:
            os.kill(proc["pid"], signal.SIGTERM)
        except ProcessLookupError:
            pass
    deadline = time.time() + 5
    while time.time() < deadline and any(alive(p["pid"]) for p in procs):
        time.sleep(0.2)
    for proc in procs:
        if alive(proc["pid"]):
            os.kill(proc["pid"], signal.SIGKILL)


def alive(pid):
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False
    except PermissionError:
        return True


def unlink_shared(path, main):
    """Removes the links to the main checkout's folders a worktree was given (node_modules and the like)."""
    for entry in path.iterdir():
        if entry.is_symlink() and os.path.isabs(os.readlink(entry)) and entry.resolve() == (main / entry.name).resolve():
            entry.unlink()


def remove_codync_files(path):
    """Deletes the files Codync wrote into the worktree ([`CODYNC_FILES`]), and the folders that leaves empty."""
    for name in CODYNC_FILES:
        file = path / name
        file.unlink(missing_ok=True)
        for folder in file.parents:
            if folder == path or not folder.is_dir() or any(folder.iterdir()):
                break
            folder.rmdir()


def remove_worktree(wt, main, procs):
    path = wt["path"]
    stop([p for p in procs if runs_from(p, path)])
    unlink_shared(path, main)
    remove_codync_files(path)
    git(main, "worktree", "remove", str(path))
    branch = wt["branch"]
    if branch and git(main, "branch", "-d", branch, check=False).returncode != 0:
        # Merged as other commits (rebased): its patches are in origin/dev, so -d can't tell.
        git(main, "branch", "-D", branch)


def clean_worktrees(r, main, args, procs):
    git(main, "fetch", "--quiet", "origin", "dev", check=False)
    base = "origin/dev"
    roots = worktree_roots(main)
    live = live_task_paths()
    for wt in parse_worktrees(git(main, "worktree", "list", "--porcelain").stdout):
        path = wt["path"]
        if path == main or not under(path, roots):
            continue
        if wt["prunable"] or not path.exists():
            continue  # git's record of a folder that is gone: `git worktree prune` below
        try:
            working = [p for p in procs if is_agent(p) and (works_in(p, path) or runs_from(p, path))]
            facts = {
                "locked": wt["locked"],
                "live_task": str(path) in live or path.name in live,
                "agent": ", ".join(sorted({p["name"] for p in working})),
                "dirty": dirty(git(path, "status", "--porcelain", "--untracked-files=all").stdout),
                "merged": merged(path, base),
                "idle": idle_hours(path),
            }
        except Exception as error:  # noqa: BLE001 — what it can't read stays
            r.fail(f"kept {path}", error)
            continue
        reason = worktree_verdict(facts, args.idle_hours)
        if reason:
            print(f"keep {path} ({wt['branch'] or 'detached'}): {reason}")
            continue
        r.do(f"remove worktree {path} and its branch {wt['branch']}", lambda wt=wt: remove_worktree(wt, main, procs))
    r.do("git worktree prune", lambda: git(main, "worktree", "prune"))


def clean_processes(r, main):
    stray = stray_processes(processes(), worktree_roots(main))
    for proc in stray:
        print(f"  {proc['pid']} {proc['command'][:140]}")
    if stray:
        r.do(f"stop {len(stray)} process(es) running out of removed worktrees", lambda: stop(stray))


def prune_sandboxes(r, main):
    desktop = main / "apps" / "desktop"
    flag = "--prune" if r.apply else "--list"
    print(("" if r.apply else "would run --prune; now: ") + f"npm run dev -- {flag}")
    done = run(["npm", "run", "--silent", "dev", "--", flag], cwd=desktop, check=False)
    print(done.stdout.rstrip())
    if done.returncode != 0:
        r.fail("npm run dev -- --prune", (done.stderr or "exit " + str(done.returncode)).strip())


def clean_simulators(r):
    if sys.platform != "darwin" or run(["xcrun", "--find", "simctl"], check=False).returncode != 0:
        return
    listed = json.loads(run(["xcrun", "simctl", "list", "devices", "--json"]).stdout)["devices"]
    for device in orphan_simulators(
        [d for ds in listed.values() for d in ds], lambda name: (HOME / (SANDBOX_PREFIX + name)).exists()
    ):

        def delete(device=device):
            if device["state"] != "Shutdown":
                run(["xcrun", "simctl", "shutdown", device["udid"]], check=False)
            run(["xcrun", "simctl", "delete", device["udid"]])

        r.do(f"delete simulator {device['name']} ({device['udid']}, {device['state']})", delete)


def temp_dir():
    if sys.platform == "darwin":
        found = run(["getconf", "DARWIN_USER_TEMP_DIR"], check=False).stdout.strip()
        if found:
            return Path(found)
    return Path(os.environ.get("TMPDIR", "/tmp"))


def clean_temp(r, hours):
    now = time.time()
    folders = [entry for entry in temp_dir().iterdir() if entry.name.startswith(TEMP_PATTERNS)]
    maestro = HOME / ".maestro" / "tests"
    if maestro.is_dir():
        folders += list(maestro.iterdir())
    old = [f for f in folders if stale(f, hours, now)]
    if not old:
        return
    size = sum(du(f) for f in old) if len(old) < 2000 else None
    about = f", {size / 1e9:.1f} GB" if size is not None else ""
    r.do(f"delete {len(old)} e2e temporary folder(s) untouched for {hours} h{about}", lambda: [remove(f) for f in old])


def du(path):
    if not path.is_dir() or path.is_symlink():
        return path.lstat().st_size
    total = 0
    for folder, _, files in os.walk(path):
        for name in files:
            try:
                total += os.lstat(os.path.join(folder, name)).st_size
            except OSError:
                pass
    return total


def remove(path):
    if path.is_dir() and not path.is_symlink():
        shutil.rmtree(path, ignore_errors=True)
    else:
        path.unlink(missing_ok=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--apply", action="store_true", help="do it (default: only list what it would do)")
    parser.add_argument("--idle-hours", type=float, default=6, help="a worktree git used more recently stays")
    parser.add_argument("--stale-hours", type=float, default=24, help="temporary e2e output newer than this stays")
    args = parser.parse_args()
    r = Run(args.apply)
    main_dir = main_checkout()
    steps = [
        ("worktrees", lambda: clean_worktrees(r, main_dir, args, processes())),
        ("processes", lambda: clean_processes(r, main_dir)),
        ("sandboxes", lambda: prune_sandboxes(r, main_dir)),
        ("simulators", lambda: clean_simulators(r)),
        ("temporary files", lambda: clean_temp(r, args.stale_hours)),
    ]
    for name, step in steps:
        print(f"== {name}")
        try:
            step()
        except Exception as error:  # noqa: BLE001 — a step that fails doesn't stop the others
            r.fail(name, error)
    if not args.apply:
        print("Dry run: nothing was changed. Run again with --apply to do it.")
    return 1 if r.failed else 0


if __name__ == "__main__":
    sys.exit(main())
