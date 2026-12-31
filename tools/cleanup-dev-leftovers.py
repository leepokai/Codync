#!/usr/bin/env python3
"""Cleans up what development and e2e runs left on this computer: docs/guides/dev-app.md#cleaning-up-leftovers.

python3 tools/cleanup-dev-leftovers.py           lists what it would do (a dry run, the default)
python3 tools/cleanup-dev-leftovers.py --apply   does it
python3 tools/cleanup-dev-leftovers.py --after-merge <worktree>
                                                 removes that worktree once its pull request is merged (an agent's
                                                 last step after merging: see --after-merge below)

Each step is safe to run again, and daily as a routine:

1. Worktrees of this repository (Codync's task worktrees under ~/.codync*/worktrees, agents' under .claude/worktrees)
   whose commits are all in origin/dev (merged, or applied as the same patches), or whose HEAD GitHub says a merged
   pull request into dev holds (its head, or a commit before it: squash-merged, or merged after dev was merged into
   it), with nothing uncommitted or untracked (ignored build output doesn't count, nor tracked files deleted: the rest
   of a removal that stopped halfway; what does is listed), no git activity for --idle-hours,
   no agent process working in them, no task of a Codync host still running in them, and no other worktree inside
   them that stays by the same rules (one in the `.claude/worktrees` of a task's worktree, which git ignores). What
   runs in them stops first; the shared folders linked into them are unlinked (never what they point to); git removes
   them, then their branch. A folder in those places that is no checkout any more (its `.git` went: a removal cut
   short) is deleted unless a worktree is still in it, and so is what a Codync host left in its worktrees-trash.
2. Processes still running out of a worktree folder that is gone, or working there (a sandbox's `npm run dev`, host
   and app, a watch build). Never an agent, what an agent runs itself, a shell, or a device every session shares.
3. `npm run dev -- --prune` (dry run: `--list`): the sandboxes whose worktree is gone, with their Clerk test account,
   iPhone simulator and Android emulator.
4. The worktrees' own iPhone simulators (`Codync <name>`) and Android emulators (AVDs, `codync-<name>`) with no sandbox
   folder (a sandbox that still has one is step 3's), no worktree of that name left, not running (booted) and in no
   test's queue; one that isn't named after a task id also has to be untouched for --stale-hours, since `<name>` can be
   anyone's choice (`tools/ios-simulator.mjs start <name>`).
5. Test devices no session holds (docs/guides/dev-app.md#worktree-sandboxes): the Lima VMs `codync-linux` and
   `codync-untrusted` stop once their lock is free or stale (the lock is taken while stopping them; `codync-untrusted`
   first deletes pull request copies unused for a week, `tools/untrusted-vm.py prune`); a `Codync <name>`
   simulator or `codync-<name>` Android emulator that is booted while its sandbox's host isn't running shuts down,
   unless a test in the queue is on it, it is in a window, or the process that shuts an unused one down looks after it.
   Gradle and Kotlin daemons are only listed: they end by themselves when idle.
6. Temporary e2e output untouched for --stale-hours: Playwright's artifacts, tracing and profile folders and the e2e
   runs' own (`codync-e2e-*`) in the temporary folder and the user's cache folder, and Maestro's test output in
   ~/.maestro/tests.

--worktree <path> limits step 1 to that worktree and those inside it (repeatable).

--after-merge <path> is the command an agent runs right after it merged a worktree's pull request: it looks only at
that worktree and those inside it, idle hours waived, and removes them now when nothing else holds any (then stops what removed worktrees left
running and prunes the sandboxes and test devices whose worktree is gone); when only its own agent or running task
holds it, it leaves a process in the background that checks again every minute (for a day at most) and removes it once
they ended. Its log: <the repository's git dir>/cleanup-after-merge.log. --only <step>,<step> runs only those steps (`npm run dev -- --prune` runs worktrees,processes,simulators,devices first).

It never touches the main checkout, /Applications, a worktree outside those folders, or anything it can't read: what
it can't decide on is left and said. Exits 1 when a step failed.
"""

# A Mac's own python3 is 3.9, which can't evaluate `str | None`.
from __future__ import annotations

import argparse
import functools
import json
import os
import re
import shutil
import signal
import socket
import sqlite3
import subprocess
import sys
import time
from pathlib import Path
from typing import NamedTuple

HOME = Path.home()
HERE = Path(__file__).resolve().parent.parent
# The Codync hosts whose task worktrees and task boxes this looks at: production and Codync Dev.
HOST_HOMES = (HOME / ".codync", HOME / ".codync-dev")
SANDBOX_PREFIX = ".codync-dev-"
UUID = re.compile(r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$")
# Task statuses whose thread may still work in its worktree (host/src/chat/work/tasks.rs `Status`).
LIVE = {"waiting", "working", "needsYou"}
# Programs that are an agent at work, or its ACP adapter (`claude-agent-acp`): a worktree one runs in is in use,
# whatever git says. The host's copy is host/src/chat/work/leftovers.rs `AGENTS`.
AGENTS = {"claude", "codex", "gemini", "cursor", "opencode", "goose", "amp", "qwen", "droid", "copilot", "kiro"}
# Untracked files Codync writes into a task's worktree itself (the skill it gives the agent): no one's work.
CODYNC_FILES = {"skills/system/run-workflow/SKILL.md"}
# Programs that run a script named next on their command line.
INTERPRETERS = {"node", "python3", "python", "bun", "deno"}
SHELLS = {"sh", "bash", "zsh", "fish", "dash"}
# What every session on this computer shares, whoever started it: never a leftover of one worktree.
SHARED = ("emulator", "qemu-system", "adb", "limactl", "sccache", "ssh")
# Test devices sessions take turns on, each with its lock folder (docs/guides/dev-app.md#worktree-sandboxes).
LOCKS = Path(f"/private/tmp/claude-{os.getuid()}") if sys.platform == "darwin" else Path(f"/tmp/claude-{os.getuid()}")
# The Linux e2e VM, and the one outside pull requests run in (tools/untrusted-vm.py), with their lock folders.
LIMA_VMS = (("codync-linux", "lima-codync-linux.lock"), ("codync-untrusted", "lima-codync-untrusted.lock"))
LOCK_STALE_HOURS = 1
STALE_HOURS = 24
TEMP_PATTERNS = ("playwright-artifacts-", "playwright-tracing-", "playwright_chromiumdev_profile-", "codync-e2e-")


# Git sets these for its hooks; they would point every git run here at the repository the hook runs in.
ENV = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}


def run(args, cwd=None, check=True, env=None):
    done = subprocess.run(args, cwd=cwd, env=env or ENV, capture_output=True, text=True, check=False)
    if check and done.returncode != 0:
        raise RuntimeError(f"{' '.join(map(str, args))}: {(done.stderr or done.stdout).strip()}")
    return done


def git(cwd, *args, check=True):
    return run(["git", *args], cwd=cwd, check=check)


# --- What it reads -------------------------------------------------------------------------------------------------


def git_common_dir(cwd):
    return Path(git(cwd, "rev-parse", "--path-format=absolute", "--git-common-dir").stdout.strip())


@functools.cache  # Asked while HERE is there: --after-merge run from the merged worktree removes it.
def main_checkout():
    return git_common_dir(HERE).parent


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


def worktrees_in(main):
    """The worktrees git lists for the repository at `main`, those inside another before it: they go with its folder."""
    listed = parse_worktrees(git(main, "worktree", "list", "--porcelain").stdout)
    return sorted(listed, key=lambda wt: len(wt["path"].parts), reverse=True)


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
    """Every process of this user: pid, parent, program name, command line and working folder. The name is the command line's
    first word's: macOS cuts `comm` to 16 characters when it isn't the last column."""
    me = os.getuid()
    listed = run(["ps", "-U", str(me), "-o", "pid=,ppid=,command="]).stdout
    found = {}
    for line in listed.splitlines():
        parts = line.split(None, 2)
        if len(parts) == 3 and int(parts[0]) != os.getpid():
            pid, ppid, command = int(parts[0]), int(parts[1]), parts[2]
            name = Path(command.split(" ")[0]).name
            found[pid] = {"pid": pid, "ppid": ppid, "name": name, "command": command, "cwd": ""}
    # One lsof for every process's working folder (-F: one field per line, p<pid> then n<path>).
    pid = None
    for line in run(["lsof", "-a", "-d", "cwd", "-u", str(me), "-Fpn"], check=False).stdout.splitlines():
        if line.startswith("p"):
            pid = int(line[1:])
        elif line.startswith("n") and pid in found:
            found[pid]["cwd"] = line[1:]
    return list(found.values())


def is_agent(proc):
    """Whether any folder of `proc`'s program, or of the script an interpreter runs, names an agent: one run by the
    node it ships with (`…/cursor-agent/versions/<v>/node …/index.js`) is one too."""
    first = proc["command"].split(" ")[0]
    script = program(proc["command"], proc["cwd"]).split(" ")[0]
    return any(n.split("-")[0].lower() in AGENTS for n in {proc["name"], *Path(first).parts, *Path(script).parts})


def works_in(proc, folder):
    """Whether `proc` works in `folder`: its working folder is in it."""
    return (proc["cwd"] + "/").startswith(str(folder).rstrip("/") + "/")


def runs_from(proc, folder):
    """Whether `proc`'s program is in `folder` ([`program`]): what goes with it, unlike what was only started there."""
    return program(proc["command"], proc["cwd"]).startswith(str(folder).rstrip("/") + "/")


def idle_hours(path):
    """Hours since git last did anything in this worktree: its index, HEAD and reflog."""
    gitdir = Path(git(path, "rev-parse", "--absolute-git-dir").stdout.strip())
    times = [p.stat().st_mtime for p in (gitdir / "index", gitdir / "HEAD", gitdir / "logs" / "HEAD") if p.exists()]
    return (time.time() - max(times, default=0)) / 3600


def deleted(line):
    """Whether a `git status --porcelain` line is a tracked file deleted and not staged (` D`), as a removal cut short
    leaves them. A deletion staged (`git rm`) is someone's work."""
    return line[:2] == " D"


def dirty(status):
    """The paths `git status --porcelain` shows work of someone's in (none: clean). Ignored files (build output) aren't
    in it; files Codync itself writes into a worktree don't count, nor tracked files deleted and not staged (their
    content is in the commit; a removal that stopped halfway left them so, and one that only deleted files still waits
    out the idle hours)."""
    return [line[3:] for line in status.splitlines() if line.strip() and line[3:] not in CODYNC_FILES and not deleted(line)]


def merged(path, base):
    """Whether every commit of the worktree's HEAD is in `base`: merged, or the same patches applied (rebased)."""
    if git(path, "merge-base", "--is-ancestor", "HEAD", base, check=False).returncode == 0:
        return True
    cherry = git(path, "cherry", base, "HEAD").stdout.splitlines()
    return bool(cherry) and all(line.startswith("-") for line in cherry)


def github_pulls(path, sha):
    """The pull requests into dev GitHub merged that hold commit `sha`, as (number, head sha): none when GitHub doesn't
    know the commit (never pushed) or can't be asked (no gh, offline), so the worktree stays."""
    try:
        done = run(["gh", "api", f"repos/{{owner}}/{{repo}}/commits/{sha}/pulls"], cwd=path, check=False)
    except OSError:
        return []
    if done.returncode != 0:
        return []
    return [(p["number"], p["head"]["sha"]) for p in json.loads(done.stdout) if p.get("merged_at") and p["base"]["ref"] == "dev"]


def merged_pull(path, pulls=github_pulls):
    """The merged pull request into dev the worktree's HEAD is in, or None: its head is HEAD, or HEAD is an ancestor of
    it, so nothing made after the merge is lost. A squash merge, and a branch that merged dev into itself, leave commits
    `merged` can't find in dev; GitHub knows they went in."""
    head = git(path, "rev-parse", "HEAD").stdout.strip()
    for number, tip in pulls(path, head):
        if tip == head:
            return number
        if git(path, "cat-file", "-e", f"{tip}^{{commit}}", check=False).returncode != 0:
            git(path, "fetch", "--quiet", "origin", f"refs/pull/{number}/head", check=False)
        if git(path, "merge-base", "--is-ancestor", head, tip, check=False).returncode == 0:
            return number
    return None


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
        listed = ", ".join(facts["dirty"][:3]) + (f" and {len(facts['dirty']) - 3} more" if len(facts["dirty"]) > 3 else "")
        return f"uncommitted or untracked changes ({listed})"
    if not facts["merged"]:
        return "commits not in origin/dev, and no merged pull request into dev has its HEAD"
    if facts["idle"] < idle_limit:
        return f"git used it {facts['idle']:.1f} h ago"
    if facts.get("holds"):
        return f"the worktree {facts['holds']} inside it stays"
    return None


def program(command, cwd=""):
    """The program a command line runs: its first word, or the script an interpreter runs (`node --flag <script>`),
    a relative script taken from the working folder `cwd`."""
    words = command.split(" ")
    if Path(words[0]).name in INTERPRETERS:
        script = next((w for w in words[1:] if w and not w.startswith("-")), None)
        if script:
            return os.path.join(cwd, script) if cwd and "/" in script and not script.startswith("/") else script
    return command


def names(proc):
    return {proc["name"], Path(program(proc["command"]).split(" ")[0]).name}


def is_shell(proc):
    return proc["name"].lstrip("-") in SHELLS


def is_shared(proc):
    return any(n == s or n.startswith(s + "-") for n in names(proc) for s in SHARED)


def spared(procs):
    """The pids no cleanup stops: agents, what leads to one (its launcher), what an agent runs itself (its MCP
    servers: an agent above it before any shell), shells, devices every session shares, this script and its parents."""
    by_pid = {p["pid"]: p for p in procs}

    def above(proc):
        seen, parent = set(), by_pid.get(proc.get("ppid"))
        while parent and parent["pid"] not in seen:
            seen.add(parent["pid"])
            yield parent
            parent = by_pid.get(parent.get("ppid"))

    keep = {os.getpid(), os.getppid()}
    for proc in procs:
        first = next((a for a in above(proc) if is_shell(a) or is_agent(a)), None)
        if is_agent(proc) or is_shell(proc) or is_shared(proc) or (first and is_agent(first)):
            keep.add(proc["pid"])
        if is_agent(proc):
            keep.update(a["pid"] for a in above(proc))
    return keep


def gone_worktree(path, roots, exists=os.path.exists):
    """Whether `path` is in a worktree folder (of `roots`) that is gone or no checkout any more (its `.git` went: a
    removal cut short), or in a Codync host's worktrees-trash."""
    for root, depth in roots:
        prefix = str(root) + "/"
        if path.startswith(prefix):
            parts = path[len(prefix):].split("/")
            return len(parts) >= depth and not exists(root.joinpath(*parts[:depth], ".git"))
    return any(path.startswith(str(trash) + "/") for trash in trash_roots())


def borrowed(proc, roots, exists=os.path.exists):
    """Whether `proc` works in a worktree that is still there: run from another one's build (`CODYNC_HOST_BIN`), it is
    the sandbox of the worktree it works in, and goes with that one only."""
    for root, depth in roots:
        prefix = str(root) + "/"
        if proc["cwd"].startswith(prefix):
            parts = proc["cwd"][len(prefix):].split("/")
            return len(parts) >= depth and exists(root.joinpath(*parts[:depth], ".git"))
    return False


def stray_processes(procs, roots, exists=os.path.exists):
    """Processes left by a worktree folder that is gone: its program is there (a sandbox's host and app, its esbuild,
    a watch build) and it isn't [`borrowed`], or it works there (`npm run dev`, Electron run from the main checkout's
    node_modules). Never one [`spared`] keeps: a worktree's Android emulator, adb or an agent's shell, started in a
    folder that went since."""
    keep = spared(procs)
    return [
        proc
        for proc in procs
        if proc["pid"] not in keep
        and (
            gone_worktree(proc["cwd"], roots, exists)
            or (gone_worktree(program(proc["command"], proc["cwd"]), roots, exists) and not borrowed(proc, roots, exists))
        )
    ]


def device_keep(device, worktrees, taken, untouched):
    """Why the test phone `device`, whose sandbox has no folder, stays, "" for an orphan: a worktree of that name is still
    there (`worktrees`: a task that tests a phone without `npm run dev` has no sandbox, and tools/ios-simulator.mjs and
    android-emulator.mjs name its phone after the worktree's folder), it is running, or a run in the queue takes it
    (`taken`: [`phones_taken`]). A name that is no task id may be anyone's choice, with no worktree or sandbox called so
    though someone works with it: such a phone also stays until it is `untouched(device)`."""
    if device.sandbox in worktrees:
        return "its worktree is still there"
    if device.running:
        return "it is running"
    if not taken.isdisjoint((device.id, device.name)):
        return "a run in the queue takes it"
    return "" if UUID.match(device.sandbox) or untouched(device) else "it was made or used a short time ago"


def orphans(devices, has_sandbox, worktrees, taken, untouched):
    """The phones of `devices` with no sandbox folder (`has_sandbox(name)`: one that has is `--prune`'s) that nothing keeps,
    and the kept ones with their reason ([`device_keep`])."""
    gone, kept = [], []
    for device in devices:
        if has_sandbox(device.sandbox):
            continue
        reason = device_keep(device, worktrees, taken, untouched)
        if reason:
            kept.append((device, reason))
        else:
            gone.append(device)
    return gone, kept


def queue_rows(columns, *tables):
    """These columns of the file the queue of tests keeps (tools/queue-db.mjs), of all the `tables` at once: a run moves from
    one to the other. No rows without the file; an older checkout's has only some of the tables."""
    queue = HOME / ".cache" / "codync-maestro" / "queue.db"
    if not queue.exists():
        return []
    connection = sqlite3.connect(f"file:{queue}?mode=ro", uri=True, timeout=30)
    try:
        made = {name for (name,) in connection.execute("SELECT name FROM sqlite_master")}
        return connection.execute(" UNION ALL ".join(f"SELECT {columns} FROM {table}" for table in tables if table in made)).fetchall()
    finally:
        connection.close()


def phones_taken():
    """The phones (udid, adb serial or name) a run in the queue takes or waits for, such as an Xcode test, which needs no
    sandbox (tools/work-queue.mjs)."""
    return {phone for pid, phones in queue_rows("pid, phones", "runs", "held") if alive(pid) for phone in json.loads(phones)}


def phones_in_use():
    """The running phones that the tools which open them see to: those [`phones_taken`], and the simulators someone has in a
    window or whose own process shuts them down once nobody uses them (tools/open-simulators.mjs)."""
    opened = queue_rows("udid, shown, watcher", "simulators")
    return phones_taken() | {udid for udid, shown, watcher in opened if shown or (watcher and alive(watcher))}


def idle_phones(devices, sandbox_port, answers, in_use):
    """The running phones of `devices` that aren't `in_use` ([`phones_in_use`]) and whose sandbox (`sandbox_port(name)`:
    its port, None without a record) isn't running (`answers(port)`): their test is over."""
    found = []
    for device in devices:
        free = device.running and device.id and in_use.isdisjoint((device.id, device.name))
        port = sandbox_port(device.sandbox) if free else None
        if port is not None and not answers(port):
            found.append(device)
    return found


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


def app_bundle(proc):
    """The macOS app `proc` runs from, "" for none. By its real path: an app starts its helpers by theirs."""
    folder, inside, _ = proc["command"].partition(".app/")
    return os.path.realpath(folder) if inside else ""


def app_helper(proc, by_pid):
    """Whether `proc` is a helper (GPU, network, page) of the macOS app that started it."""
    parent, bundle = by_pid.get(proc["ppid"]), app_bundle(proc)
    return bool(parent and bundle) and app_bundle(parent) == bundle


def stop(procs):
    """Asks each to end, then kills what is left after 5 s. An app's helpers end with it: asked by themselves, they go
    first, and an app whose files are gone crashes (a macOS crash report) as it starts them again."""
    by_pid = {p["pid"]: p for p in procs}
    helpers = [p for p in procs if app_helper(p, by_pid)]
    asked = [p for p in procs if p not in helpers]
    for proc in asked:
        try:
            os.kill(proc["pid"], signal.SIGTERM)
        except ProcessLookupError:
            pass
    deadline = time.time() + 5
    while time.time() < deadline and any(alive(p["pid"]) for p in procs):
        time.sleep(0.2)
    for proc in asked + helpers:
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


def leftovers_in(procs, path, roots, exists=os.path.exists):
    """What runs in the worktree `path` and stops with it: it works there, or its program is there and it isn't
    [`borrowed`]; not [`spared`]."""
    keep = spared(procs)
    return [
        p
        for p in procs
        if p["pid"] not in keep and (works_in(p, path) or (runs_from(p, path) and not borrowed(p, roots, exists)))
    ]


def remove_worktree(wt, main, procs):
    path = wt["path"]
    stop(leftovers_in(procs, path, worktree_roots(main)))
    unlink_shared(path, main)
    remove_codync_files(path)
    # Forced only for files deleted, all that `dirty` passed over: what a removal cut short left.
    force = ["--force"] if git(path, "status", "--porcelain").stdout.strip() else []
    git(main, "worktree", "remove", *force, str(path))
    branch = wt["branch"]
    if branch and git(main, "branch", "-d", branch, check=False).returncode != 0:
        # Merged as other commits (rebased): its patches are in origin/dev, so -d can't tell.
        git(main, "branch", "-D", branch)


def try_remove(r, wt, main, procs):
    """[`remove_worktree`] as a step of the run `r`: whether it went (in a dry run, would go)."""
    return r.do(f"remove worktree {wt['path']} and its branch {wt['branch']}", lambda: remove_worktree(wt, main, procs))


def worktree_facts(wt, procs, live, base):
    """What [`worktree_verdict`] decides on, read from the worktree `wt` (an entry of [`parse_worktrees`])."""
    path = wt["path"]
    working = [p for p in procs if is_agent(p) and (works_in(p, path) or runs_from(p, path))]
    changes = dirty(git(path, "status", "--porcelain", "--untracked-files=all").stdout)
    # GitHub is asked only when git can't tell: a clean worktree whose commits aren't in dev as they are.
    in_dev = merged(path, base) or (not changes and merged_pull(path) is not None)
    return {
        "locked": wt["locked"],
        "live_task": str(path) in live or path.name in live,
        "agent": ", ".join(sorted({p["name"] for p in working})),
        "dirty": changes,
        "merged": in_dev,
        "idle": idle_hours(path),
    }


def clean_worktrees(r, main, args, procs):
    git(main, "fetch", "--quiet", "origin", "dev", check=False)
    base = "origin/dev"
    roots = worktree_roots(main)
    live = live_task_paths()
    staying = []
    for wt in worktrees_in(main):
        path = wt["path"]
        if path == main or not under(path, roots) or not picked(path, args):
            continue
        if not path.exists():
            continue  # git's record of a folder that is gone: `git worktree prune` below
        if wt["prunable"] or not (path / ".git").exists():
            continue  # no checkout any more: `half_removed` below
        staying.append(path)  # until it went
        try:
            facts = {**worktree_facts(wt, procs, live, base), "holds": next((p for p in staying if path in p.parents), None)}
        except Exception as error:  # noqa: BLE001 — what it can't read stays
            r.fail(f"kept {path}", error)
            continue
        reason = worktree_verdict(facts, args.idle_hours)
        if reason:
            print(f"keep {path} ({wt['branch'] or 'detached'}): {reason}")
            continue
        if try_remove(r, wt, main, procs):
            staying.remove(path)
    for folder in [f for f in half_removed(roots, live, main / ".git") if picked(f, args)]:
        inside = checkout_in(folder)
        if inside:
            print(f"keep {folder}: no checkout any more, but the worktree {inside} inside it is")
            continue
        r.do(f"delete {folder}: no checkout any more (a removal cut short)", lambda f=folder: delete_folder(f, procs, roots))
    for trash in trash_roots():
        for entry in trash.iterdir() if trash.is_dir() else []:
            r.do(f"delete {entry} (a removed worktree a Codync host didn't finish deleting)", lambda e=entry: delete_folder(e, procs, roots))
    r.do("git worktree prune", lambda: git(main, "worktree", "prune"))


def picked(path, args):
    """Whether the worktree step looks at `path`: every worktree, or only those `--worktree` names and those inside them."""
    return not args.worktree or any(Path(path).resolve().is_relative_to(Path(w).resolve()) for w in args.worktree)


def trash_roots():
    """Where Codync hosts move a worktree they remove before deleting it (host/src/chat/work/worktree.rs `trash`)."""
    return [home / "worktrees-trash" for home in HOST_HOMES]


def half_removed(roots, live, common):
    """Worktree folders that are no checkout any more: their `.git` file is gone, or points to a record this repository
    (its git dir `common`) no longer has. What a removal cut short leaves (git deletes a folder entry by entry). A
    folder a running task uses stays, and so does one whose record is another repository's: that one moved or sits on
    a volume that isn't there (`git worktree repair` brings it back)."""
    found = []
    for folder in root_folders(roots):
        if str(folder) in live or folder.name in live:
            continue
        dotgit = folder / ".git"
        record = checkout_record(dotgit) if dotgit.is_file() else None
        if not dotgit.exists() or (record and record.is_relative_to(common) and not record.exists()):
            found.append(folder)
    return found


def root_folders(roots):
    """The worktree folders in `roots` (each root with how deep a worktree sits in it), whatever is in them."""
    found = []
    for root, depth in roots:
        folders = [root]
        for _ in range(depth):
            folders = [f for parent in folders if parent.is_dir() for f in parent.iterdir() if f.is_dir() and not f.is_symlink()]
        found += folders
    return found


def checkout_record(dotgit):
    """The record a linked worktree's `.git` file points to (`gitdir: <path>`)."""
    text = dotgit.read_text(errors="replace").strip()
    return Path(text.removeprefix("gitdir:").strip()) if text.startswith("gitdir:") else dotgit


def checkout_in(folder):
    """The first worktree inside `folder`, which is no checkout itself though its own `.git` may still be there: a `.git`
    file that points to its record in some repository (a submodule's points to `modules/<name>` instead)."""
    for at, _, files in os.walk(folder, onerror=raise_error):
        if Path(at) != folder and ".git" in files and checkout_record(Path(at) / ".git").parent.name == "worktrees":
            return Path(at)
    return None


def raise_error(error):
    raise error


def delete_folder(folder, procs, roots):
    stop(leftovers_in(procs, folder, roots))
    shutil.rmtree(folder)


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
    # This run already did what --prune starts with (dev.mjs `leftovers`).
    done = run(["npm", "run", "--silent", "dev", "--", flag], cwd=desktop, check=False, env={**ENV, "CODYNC_CLEANUP_RUNNING": "1"})
    print(done.stdout.rstrip())
    if done.returncode != 0:
        r.fail("npm run dev -- --prune", (done.stderr or "exit " + str(done.returncode)).strip())


def sandbox_dir(name):
    return HOME / (SANDBOX_PREFIX + name)


def has_sandbox(name):
    return sandbox_dir(name).exists()


def sandbox_name(folder):
    """What a worktree's sandbox is called, after its folder (apps/desktop/src/shared/dev-sandbox.ts `sandboxName`)."""
    return re.sub(r"[^A-Za-z0-9._-]+", "-", folder)


def worktree_names():
    """What the sandboxes of the worktrees still on this computer are called, each after its folder: git's of this
    repository, every folder in the worktree roots (a Codync task's worktree of any project is `<bot>/<task id>`), and the
    tasks a Codync host may still be working on. A test device named after one is in use."""
    main = main_checkout()
    listed = parse_worktrees(git(main, "worktree", "list", "--porcelain").stdout)
    names = {wt["path"].name for wt in listed if wt["path"].exists()}
    names |= {f.name for f in root_folders(worktree_roots(main))} | {Path(task).name for task in live_task_paths()}
    return {sandbox_name(name) for name in names}


class Device(NamedTuple):
    """A worktree's own test phone: its name, the sandbox it is named after, its udid or adb serial (None while adb
    doesn't list it), whether it runs, and the folder its data is in."""

    name: str
    sandbox: str
    id: str | None
    running: bool
    folder: Path


def is_ours(name, prefix):
    """Whether the phone `name` is a worktree's: the prefix, then one plain word, as in tools/test-phone.mjs (`isOurs`).
    Any other is someone's own."""
    word = name.removeprefix(prefix)
    return name.startswith(prefix) and bool(word) and sandbox_name(word) == word and ".." not in word


class Simulators:
    """The worktrees' iPhone simulators, `Codync <sandbox name>` (tools/ios-simulator.mjs)."""

    kind, prefix = "iPhone simulator", "Codync "

    def devices(self):
        if sys.platform != "darwin" or run(["xcrun", "--find", "simctl"], check=False).returncode != 0:
            return []
        listed = json.loads(run(["xcrun", "simctl", "list", "devices", "--json"]).stdout)["devices"]
        ours = [d for ds in listed.values() for d in ds if is_ours(d["name"], self.prefix)]
        return [Device(d["name"], d["name"].removeprefix(self.prefix), d["udid"], d["state"] != "Shutdown", Path(d["dataPath"]).parent) for d in ours]

    def stop(self, device):
        run(["xcrun", "simctl", "shutdown", device.id])

    def delete(self, device):
        run(["xcrun", "simctl", "delete", device.id])


class Emulators:
    """The worktrees' Android emulators, `codync-<sandbox name>` (tools/android-emulator.mjs); `codync_api36` is yours."""

    kind, prefix = "Android emulator", "codync-"

    def home(self):
        return Path(os.environ.get("ANDROID_AVD_HOME") or HOME / ".android/avd")

    def devices(self):
        """Those that run are the ones adb lists and the ones an emulator process was started with (`-avd <name>`), so a
        missing or failing adb never makes a running one look stopped."""
        tool = adb()
        serials = {avd: serial for serial, avd in (running_emulators(tool) if tool else {}).items()}
        started = {m.group(1) for p in processes() if (m := re.search(r"(?:^|\s)-avd\s+(\S+)", p["command"]))}
        made = {p.name.removesuffix(".ini") for p in self.home().glob("*.ini")}
        ours = sorted(avd for avd in made | set(serials) if is_ours(avd, self.prefix))
        return [Device(avd, avd.removeprefix(self.prefix), serials.get(avd), avd in serials or avd in started, self.home() / f"{avd}.avd") for avd in ours]

    def stop(self, device):
        tool = adb()
        if running_emulators(tool).get(device.id) != device.name:
            raise RuntimeError(f"{device.id} changed before shutdown")
        run([tool, "-s", device.id, "emu", "kill"])

    def delete(self, device):
        shutil.rmtree(self.home() / f"{device.name}.avd", ignore_errors=True)
        (self.home() / f"{device.name}.ini").unlink(missing_ok=True)


PHONES = (Simulators(), Emulators())


def each_phone(r, step):
    """Runs `step(phone, its devices)` for both phones: one's failure doesn't stop the other."""
    for phone in PHONES:
        try:
            step(phone, phone.devices())
        except Exception as error:  # noqa: BLE001 — reported, and the other phone still gets its turn
            r.fail(phone.kind, error)


def delete_phone(phone, device):
    if any(now.running for now in phone.devices() if now.name == device.name):
        raise RuntimeError(f"{device.name} started meanwhile: kept")
    phone.delete(device)


def clean_phones(r, hours=STALE_HOURS):
    """Deletes the worktrees' phones that nothing keeps ([`device_keep`]): never one that runs."""
    worktrees, taken, now = worktree_names(), phones_taken(), time.time()

    def clean(phone, devices):
        gone, kept = orphans(devices, has_sandbox, worktrees, taken, lambda device: stale(device.folder, hours, now))
        for device, reason in kept:
            print(f"keep {phone.kind} {device.name}: {reason}")
        for device in gone:
            r.do(f"delete {phone.kind} {device.name}", lambda d=device: delete_phone(phone, d))

    each_phone(r, clean)


def clean_idle_phones(r, _busy):
    """Stops a running phone whose sandbox's host isn't running, unless it is in use ([`phones_in_use`])."""

    def clean(phone, devices):
        for device in idle_phones(devices, sandbox_port, answers, phones_in_use()):
            r.do(f"stop {phone.kind} {device.name} ({device.id}): its sandbox isn't running", lambda d=device: phone.stop(d))

    each_phone(r, clean)


def lock_free(name, now=None, busy=lambda owner: False):
    """Whether the lock folder `name` in [`LOCKS`] is free: missing, or stale (its owner worktree gone, or older than
    an hour while nothing runs in its owner, `busy(owner)`: a long e2e run holds it longer). The reason it isn't,
    otherwise."""
    lock = LOCKS / name
    if not lock.exists():
        return True, ""
    owner = (lock / "owner").read_text().strip() if (lock / "owner").is_file() else ""
    age = ((now or time.time()) - lock.stat().st_mtime) / 3600
    if (owner and not Path(owner).exists()) or (age > LOCK_STALE_HOURS and not (owner and busy(owner))):
        return True, ""
    return False, f"held by {owner or 'a session'} for {age * 60:.0f} min"


def with_lock(name, action, busy=lambda owner: False):
    """Takes the lock `name`, does `action`, gives it back. Taken with `mkdir`, which fails while a session holds it; a
    lock still stale now ([`lock_free`]) is first moved aside in one step, so one taken since the caller looked stays."""
    lock = LOCKS / name
    LOCKS.mkdir(parents=True, exist_ok=True)
    try:
        lock.mkdir()
    except FileExistsError:
        free, why = lock_free(name, busy=busy)
        if not free:
            raise RuntimeError(f"{name} was taken meanwhile: {why}") from None
        aside = LOCKS / f"{name}.stale-{os.getpid()}"
        lock.rename(aside)
        shutil.rmtree(aside, ignore_errors=True)
        lock.mkdir()  # fails if another session took it in between: theirs stays
    (lock / "owner").write_text(str(HERE))
    try:
        action()
    finally:
        shutil.rmtree(lock, ignore_errors=True)


def adb():
    sdk = os.environ.get("ANDROID_HOME") or str(HOME / "Library/Android/sdk")
    found = Path(sdk) / "platform-tools" / "adb"
    return str(found) if found.exists() else shutil.which("adb")


def running_emulators(tool):
    """serial: AVD name of every emulator adb lists."""
    listed = run([tool, "devices"], check=False).stdout.splitlines()[1:]
    return {
        serial: run([tool, "-s", serial, "emu", "avd", "name"], check=False).stdout.split("\n")[0].strip()
        for serial in [line.split()[0] for line in listed if line.startswith("emulator-")]
    }


def clean_lima(r, busy):
    if not shutil.which("limactl"):
        return
    listed = run(["limactl", "list", "--json"], check=False).stdout.splitlines()
    vms = [json.loads(line) for line in listed if line.startswith("{")]
    for name, lock in LIMA_VMS:
        if not any(vm.get("name") == name and vm.get("status") == "Running" for vm in vms):
            continue
        free, why = lock_free(lock, busy=busy)
        if not free:
            print(f"keep the Lima VM {name}: its lock is {why}")
            continue
        # Its CPU and memory stay as they were set.
        prune = "prune old pull request copies in, then " if lima_prune(name) else ""
        r.do(f"{prune}stop the Lima VM {name}: no session holds its lock",
             lambda n=name, k=lock: with_lock(k, lambda: stop_lima(r, n), busy))


def lima_prune(name):
    """What the VM `name` runs before it stops: the untrusted VM deletes the pull requests' copies unused for a week
    (tools/untrusted-vm.py prune), so its disk doesn't fill up. It already holds the VM's lock."""
    return [sys.executable, "-I", str(HERE / "tools" / "untrusted-vm.py"), "prune", "--locked"] if name == "codync-untrusted" else None


def stop_lima(r, name):
    """Prunes (a failure is reported, and the VM still stops), then stops the VM."""
    prune = lima_prune(name)
    if prune:
        done = run(prune, check=False)
        print(done.stdout.strip())
        if done.returncode:
            r.fail(f"prune {name}", (done.stderr or done.stdout).strip())
    run(["limactl", "stop", name])


def answers(port):
    try:
        with socket.create_connection(("127.0.0.1", port), timeout=1):
            return True
    except OSError:
        return False


def sandbox_port(name):
    record = sandbox_dir(name) / "sandbox.json"
    return json.loads(record.read_text()).get("port", 0) if record.exists() else None


def list_daemons():
    """Gradle and Kotlin daemons: listed only, they end by themselves after a while idle (Gradle: 3 hours)."""
    daemons = [p for p in processes() if re.search(r"GradleDaemon|KotlinCompileDaemon", p["command"])]
    for proc in daemons:
        elapsed = run(["ps", "-o", "etime=", "-p", str(proc["pid"])], check=False).stdout.strip()
        kind = "Gradle" if "GradleDaemon" in proc["command"] else "Kotlin"
        print(f"  {kind} daemon {proc['pid']}, running {elapsed} (left: it ends by itself when idle)")
    if daemons:
        print("  to stop them now: (cd apps/android && ./gradlew --stop)")


def clean_devices(r):
    procs = processes()

    def busy(owner):
        return any(works_in(p, owner) or runs_from(p, owner) for p in procs)

    for step in (clean_idle_phones, clean_lima):
        try:
            step(r, busy)
        except Exception as error:  # noqa: BLE001 — one device's failure doesn't stop the others
            r.fail(step.__name__, error)
    list_daemons()


def temp_dir():
    if sys.platform == "darwin":
        found = run(["getconf", "DARWIN_USER_TEMP_DIR"], check=False).stdout.strip()
        if found:
            return Path(found)
    return Path(os.environ.get("TMPDIR", "/tmp"))


def clean_temp(r, hours):
    now = time.time()
    # The cache folder holds what a spec needs outside the temporary ones (apps/desktop/e2e/bot-sandbox.spec.ts).
    cache = HOME / ("Library/Caches" if sys.platform == "darwin" else ".cache")
    places = [place for place in (temp_dir(), cache) if place.is_dir()]
    folders = [entry for place in places for entry in place.iterdir() if entry.name.startswith(TEMP_PATTERNS)]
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


# --- After a merge -------------------------------------------------------------------------------------------------

AFTER_MERGE_EVERY = 60
AFTER_MERGE_FOR_HOURS = 24


def after_merge_verdict(facts):
    """What --after-merge does with a worktree: "remove", "wait" (only its agent or running task holds it), or the
    reason it stays for good. Idle hours don't count: its pull request was just merged."""
    now = {**facts, "idle": float("inf")}
    if worktree_verdict(now, 0) is None:
        return "remove"
    reason = worktree_verdict({**now, "live_task": False, "agent": ""}, 0)
    return reason or "wait"


def after_merge_step(path, main):
    """One look at the worktree `path` for --after-merge: "removed" or "gone" (another removed it first: a Codync host
    removes its task's worktree), both then followed by what a removal leaves ("failed" when a step of it failed),
    "wait", or why it stays."""
    listed = worktrees_in(main)
    entry = next((wt for wt in listed if wt["path"].resolve() == path), None)
    r = Run(apply=True)
    if entry is None or not (path / ".git").exists():
        outcome = "gone"
    else:
        git(main, "fetch", "--quiet", "origin", "dev", check=False)
        procs, live = processes(), live_task_paths()
        # Those inside it, which go with its folder, before it.
        going = [wt for wt in listed if wt["path"].is_relative_to(entry["path"]) and (wt["path"] / ".git").exists()]
        verdicts = [after_merge_verdict(worktree_facts(wt, procs, live, "origin/dev")) for wt in going]
        for wt, verdict in zip(going, verdicts):
            if verdict not in ("remove", "wait"):
                return f"keep {path}: {wt['path']} ({wt['branch'] or 'detached'}): {verdict}"
        if "wait" in verdicts:
            return "wait"
        for wt in going:
            if not try_remove(r, wt, main, procs):
                break
        outcome = "removed"
    after_removal(r, main)
    return "failed" if r.failed else outcome


def after_removal(r, main):
    """What a removed worktree leaves: the programs still running out of it, its sandbox (with its Clerk account and
    test devices) and simulators."""
    steps = (("processes", lambda: clean_processes(r, main)), ("sandboxes", lambda: prune_sandboxes(r, main)), ("simulators", lambda: clean_phones(r)))
    for name, step in steps:
        print(f"== {name}")
        try:
            step()
        except Exception as error:  # noqa: BLE001 — a step that fails doesn't stop the others
            r.fail(name, error)


def after_merge(path, main, waiting):
    """--after-merge: removes the worktree `path` once its pull request is merged and nothing else holds it (see the
    module docs). `waiting`: this is the background process, looking again every minute until it can, or the day is over."""
    path = Path(path).resolve()
    if not under(path, worktree_roots(main)):
        print(f"{path} isn't in the folders this cleans (Codync's task worktrees, .claude/worktrees): nothing to do")
        return 1
    deadline = time.time() + AFTER_MERGE_FOR_HOURS * 3600
    while True:
        outcome = after_merge_step(path, main)
        if outcome != "wait":
            print({"gone": f"{path} is gone already", "removed": f"removed {path}"}.get(outcome, outcome), flush=True)
            return 1 if outcome == "failed" else 0
        if not waiting:
            return wait_in_background(path, main)
        if time.time() > deadline:
            print(f"keep {path}: its agent or task was still at work after {AFTER_MERGE_FOR_HOURS} h (the daily cleanup takes it later)")
            return 0
        time.sleep(AFTER_MERGE_EVERY)


def wait_in_background(path, main):
    """Leaves --after-merge running on its own, out of this session, logging to the repository's git dir. It runs a
    copy of this script there, in the main checkout: one running a program out of the worktree is what a Codync host
    stops when the worktree's task ends, and what removing the worktree takes."""
    common = git_common_dir(main)
    log = common / "cleanup-after-merge.log"
    with log.open("a") as out:
        out.write(f"\n{time.ctime()}: waiting to remove {path}\n")
        subprocess.Popen(
            [sys.executable, "-I", str(lasting_copy(common)), "--after-merge", str(path), "--waiting"],
            cwd=main, env=ENV, stdin=subprocess.DEVNULL, stdout=out, stderr=out, start_new_session=True,
        )
    print(f"{path}: merged, with its agent or task still at work there: a background process removes it once they end (log: {log})")
    return 0


def lasting_copy(common):
    """This script copied into the git dir `common` (replaced in one step: a waiter already running it keeps its own).
    Run from there, its HERE is the main checkout."""
    copy = common / "cleanup-after-merge.py"
    staged = common / f"cleanup-after-merge.{os.getpid()}.tmp"
    shutil.copyfile(Path(__file__).resolve(), staged)
    staged.replace(copy)
    return copy


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--apply", action="store_true", help="do it (default: only list what it would do)")
    parser.add_argument("--idle-hours", type=float, default=6, help="a worktree git used more recently stays")
    parser.add_argument("--stale-hours", type=float, default=STALE_HOURS, help="temporary e2e output, and a test phone, newer than this stay")
    parser.add_argument("--only", help="comma-separated steps to run (default: all)")
    parser.add_argument("--worktree", action="append", help="look only at this worktree (repeatable; default: all)")
    parser.add_argument("--after-merge", metavar="PATH", help="remove this worktree, its pull request just merged (see above)")
    parser.add_argument("--waiting", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    main_dir = main_checkout()
    if args.after_merge:
        return after_merge(args.after_merge, main_dir, args.waiting)
    r = Run(args.apply)
    steps = [
        ("worktrees", lambda: clean_worktrees(r, main_dir, args, processes())),
        ("processes", lambda: clean_processes(r, main_dir)),
        ("sandboxes", lambda: prune_sandboxes(r, main_dir)),
        ("simulators", lambda: clean_phones(r, args.stale_hours)),
        ("devices", lambda: clean_devices(r)),
        ("temporary files", lambda: clean_temp(r, args.stale_hours)),
    ]
    only = set(args.only.split(",")) if args.only else None
    unknown = (only or set()) - {name for name, _ in steps}
    if unknown:
        parser.error(f"unknown steps: {', '.join(sorted(unknown))}")
    for name, step in steps:
        if only and name not in only:
            continue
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
