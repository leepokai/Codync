#!/usr/bin/env python3
"""python3 tools/cleanup-dev-leftovers-test.py: checks tools/cleanup-dev-leftovers.py's decisions, and on a scratch repo
its merge check and worktree removal."""

import importlib.util
import os
import pathlib
import subprocess
import tempfile
import time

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
ok = {"locked": False, "live_task": False, "agent": "", "dirty": False, "merged": True, "idle": 10.0}
assert mod.worktree_verdict(ok, 6) is None
for key, value, reason in [
    ("locked", True, "locked"),
    ("live_task", True, "its task is still running"),
    ("agent", "claude", "an agent works in it (claude)"),
    ("dirty", True, "uncommitted or untracked changes"),
    ("merged", False, "commits not in origin/dev"),
    ("idle", 1.0, "git used it 1.0 h ago"),
]:
    assert mod.worktree_verdict({**ok, key: value}, 6) == reason, key

# Codync's own skill file in a worktree isn't anyone's work; anything else is.
assert not mod.dirty("?? skills/system/run-workflow/SKILL.md\n")
assert mod.dirty("?? skills/system/run-workflow/SKILL.md\n?? notes.md\n") and mod.dirty(" M host/a.rs\n")

# Agents and their ACP adapters, by program name.
assert mod.is_agent({"name": "claude-agent-acp"}) and mod.is_agent({"name": "codex"})
assert not mod.is_agent({"name": "node"}) and not mod.is_agent({"name": "Electron"})

# Processes: only what runs a program from a worktree that is gone.
main = P("/repo")
roots = [(P("/h/.codync-dev/worktrees"), 2), (main / ".claude/worktrees", 1)]
gone = "/h/.codync-dev/worktrees/bot/gone"
there = "/h/.codync-dev/worktrees/bot/there"
exists = lambda folder: str(folder) in (there, "/repo/.claude/worktrees/kept")  # noqa: E731
proc = lambda command, cwd="/": {"pid": 1, "name": "x", "command": command, "cwd": cwd}  # noqa: E731
host = proc(f"{gone}/apps/desktop/build/native/codync-host serve --port 19326")
helper = proc(f"{gone}/apps/desktop/node_modules/electron/dist/Electron.app/Contents/Frameworks/Electron Helper.app/x")
vite = proc(f"node {gone}/apps/desktop/node_modules/.bin/electron-vite dev")
claude_wt = proc("/repo/.claude/worktrees/fix-a/host/target/debug/codync-host serve")
# The shared Android emulator, started from a worktree that went since: its program is the SDK's.
emulator = proc("/u/Library/Android/sdk/emulator/qemu/qemu-system-aarch64-headless -avd codync_worktree", cwd=gone)
shell = proc(f"/bin/zsh -c cd {gone}; ls")
alive = proc(f"{there}/apps/desktop/build/native/codync-host serve")
kept = proc("/repo/.claude/worktrees/kept/x")
app = proc("/Applications/Codync Dev.app/Contents/Resources/codync-host serve")
found = mod.stray_processes([host, helper, vite, claude_wt, emulator, shell, alive, kept, app], roots, exists)
assert found == [host, helper, vite, claude_wt], found
assert mod.runs_from(host, gone) and not mod.runs_from(emulator, gone) and mod.works_in(emulator, gone)

# Simulators: a task id's with no sandbox folder; nothing else (a sandbox with a folder is `--prune`'s).
task, kept_task = "0a1b2c3d-0000-4000-8000-000000000001", "0a1b2c3d-0000-4000-8000-000000000002"
names = ["Codync gone", f"Codync {task}", f"Codync {kept_task}", "Codync Dev", "iPhone 17", "Codync fix-x"]
picked = [d["name"] for d in mod.orphan_simulators([{"name": n} for n in names], lambda name: name == kept_task)]
assert picked == [f"Codync {task}"], picked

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
    # The script's own git: without git's hook variables (the pre-commit hook runs this), which would point it here.
    git = lambda cwd, *a: mod.git(cwd, *a).stdout  # noqa: E731
    repo.mkdir()
    git(repo, "init", "-q", "-b", "dev")
    git(repo, "config", "user.email", "t@t")
    git(repo, "config", "user.name", "t")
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
    # One whose only untracked file is the skill Codync wrote there goes too (git alone would refuse it).
    skill = merged / "skills/system/run-workflow/SKILL.md"
    skill.parent.mkdir(parents=True)
    skill.write_text("s")
    assert mod.idle_hours(merged) < 1
    mod.remove_worktree({"path": merged, "branch": "codync/merged"}, repo, [])
    assert not merged.exists()

print("cleanup-dev-leftovers: ok")
