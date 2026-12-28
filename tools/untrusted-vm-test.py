"""Self-check for untrusted-vm.py (no VM needed): python3 tools/untrusted-vm-test.py"""

import importlib.util
import io
import os
import pathlib
import shlex
import subprocess
import sys
import tarfile
import tempfile
import time

sys.dont_write_bytecode = True

# A git hook runs this with GIT_DIR and friends pointing at the real repository: clear them for the scratch ones.
for name in [n for n in os.environ if n.startswith("GIT_")]:
    del os.environ[name]

spec = importlib.util.spec_from_file_location("vm", pathlib.Path(__file__).with_name("untrusted-vm.py"))
vm = importlib.util.module_from_spec(spec)
spec.loader.exec_module(vm)

# A copy's folder name never carries shell or path characters from a branch or folder name.
assert vm.copy_name("/x/.claude/worktrees/pr-812") == "pr-812"
assert vm.copy_name("/x/a b;rm -rf ~") == "a-b-rm--rf"

# The PR's command runs as `pr` with an empty environment, quoted once for limactl's single ssh line.
argv = vm.as_pr("echo $HOME; touch 'a b'")
assert argv[:6] == ["limactl", "shell", "--workdir", "/", vm.VM, "--"], argv
inner = shlex.split(argv[-1])
assert inner[:8] == ["sudo", "-n", "-u", "pr", "-H", "env", "-i", "HOME=/home/pr"], inner
assert inner[-3:] == ["bash", "-c", "echo $HOME; touch 'a b'"], inner
assert not any(k in " ".join(inner) for k in ("SSH_AUTH_SOCK", "GH_TOKEN", os.path.expanduser("~")))

# Git never runs the branch's own hooks, and a hook's GIT_DIR can't redirect it.
os.environ["GIT_DIR"] = "/elsewhere"
env = vm.git_env()
del os.environ["GIT_DIR"]
assert "GIT_DIR" not in env and env["GIT_CONFIG_KEY_0"] == "core.hooksPath" and env["GIT_CONFIG_VALUE_0"] == "/dev/null"

# The snapshot holds tracked and new files, never ignored ones (.env, node_modules), and a symlink stays a link: an
# archive never copies what it points to (a key outside the worktree).
with tempfile.TemporaryDirectory() as tmp:
    repo = pathlib.Path(tmp) / "repo"
    repo.mkdir()
    git = lambda *a: subprocess.run(["git", "-C", str(repo), *a], check=True, capture_output=True, text=True).stdout  # noqa: E731
    git("init", "-q")
    (repo / ".gitignore").write_text(".env\nnode_modules/\n")
    (repo / "a.txt").write_text("tracked\n")
    git("add", "-A")
    git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "init")
    (repo / "a.txt").write_text("changed\n")
    (repo / "new.txt").write_text("new\n")
    (repo / ".env").write_text("SECRET=1\n")
    (repo / "node_modules").mkdir()
    (repo / "node_modules" / "x.js").write_text("x\n")
    secret = pathlib.Path(tmp) / "id_ed25519"
    secret.write_text("PRIVATE KEY\n")
    (repo / "key").symlink_to(secret)
    # A hook that would run on commit or checkout must not run.
    hooks = repo / ".githooks"
    hooks.mkdir()
    marker = pathlib.Path(tmp) / "hook-ran"
    for name in ("pre-commit", "post-checkout", "post-index-change"):
        (hooks / name).write_text(f"#!/bin/sh\ntouch {marker}\n")
        (hooks / name).chmod(0o755)
    git("config", "core.hooksPath", ".githooks")
    index_before = (repo / ".git" / "index").read_bytes()
    tree = vm.snapshot_tree(repo)
    data = subprocess.run(["git", "-C", str(repo), "archive", "--format=tar", tree], check=True, capture_output=True).stdout
    with tarfile.open(fileobj=io.BytesIO(data)) as t:
        members = {m.name: m for m in t.getmembers()}
        assert set(members) >= {"a.txt", "new.txt", "key", ".gitignore"}, members
        assert ".env" not in members and not any(n.startswith("node_modules") for n in members), members
        assert members["key"].issym() and members["key"].linkname == str(secret)
        assert t.extractfile("a.txt").read() == b"changed\n"
        assert b"PRIVATE KEY" not in data
    assert not marker.exists(), "a branch hook ran"
    assert (repo / ".git" / "index").read_bytes() == index_before, "the worktree's own index changed"

# The lock is stale once its owner worktree is gone or it is older than an hour.
with tempfile.TemporaryDirectory() as tmp:
    lock = pathlib.Path(tmp) / "lock"
    lock.mkdir()
    (lock / "owner").write_text(tmp)
    assert not vm.lock_stale(lock)
    assert vm.lock_stale(lock, now=time.time() + vm.STALE_SECONDS + 1)
    (lock / "owner").write_text(str(pathlib.Path(tmp) / "gone"))
    assert vm.lock_stale(lock)

# The VM's copy has no origin/dev, so the Mac decides whether the desktop specs get the sandbox's own local cloud.
with tempfile.TemporaryDirectory() as tmp:
    repo = pathlib.Path(tmp)
    git = lambda *a: subprocess.run(["git", "-C", str(repo), *a], check=True, capture_output=True)  # noqa: E731
    git("init", "-q")
    (repo / "a.txt").write_text("a\n")
    git("add", "-A")
    git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "base")
    git("update-ref", "refs/remotes/origin/dev", "HEAD")
    assert not vm.changes_cloud(repo) and "--local-cloud" not in vm.desktop_e2e(repo, ["x.spec.ts"])
    (repo / "cloud").mkdir()
    (repo / "cloud" / "w.ts").write_text("x\n")
    assert vm.changes_cloud(repo), "an uncommitted cloud/ change counts"
    git("add", "-A")
    git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "cloud")
    command = vm.desktop_e2e(repo, ["cloud-assistants.spec.ts"])
    assert vm.changes_cloud(repo) and "--cdp --local-cloud <" in command and "e2e -- cloud-assistants.spec.ts" in command

# prune deletes only copies unused past its limit, never the one about to run, and never a name copy_name can't make.
now = 1_000_000_000.0
day = 86400
listing = "\n".join([
    f"pr-old\t{now - 8 * day}", f"pr-new\t{now - 1 * day}", f"pr-running\t{now - 30 * day}",
    f".hidden\t{now - 30 * day}", f"..\t{now - 30 * day}", f"a/b\t{now - 30 * day}", f"-rf\t{now - 30 * day}",
    f"x y\t{now - 30 * day}", f"$(reboot)\t{now - 30 * day}", "pr-garbled\tnot-a-time", "",
])
assert vm.stale_copies(listing, now, 7, keep="pr-running") == ["pr-old"], vm.stale_copies(listing, now, 7, "pr-running")
assert vm.stale_copies(listing, now, 0.5, keep="pr-running") == ["pr-old", "pr-new"]
assert vm.stale_copies(listing, now, 7) == ["pr-old", "pr-running"]
# Every name copy_name makes is one prune and remove accept.
for path in ("/x/pr-812", "/x/a b;rm -rf ~", "/x/_tmp", "/x/..weird..", "/x/feat-untrusted.vm_1"):
    assert vm.SAFE_NAME.fullmatch(vm.copy_name(path)), path

# Deleting refuses an unsafe name before reaching the VM, and only ever names folders under /home/pr/work.
calls = []
real_run = subprocess.run
vm.subprocess.run = lambda argv, **kw: calls.append(argv) or subprocess.CompletedProcess(argv, 0, "pr-old\t2048\n", "")
for bad in ("..", ".", "../etc", "/home/pr", "a/b", "", "-rf", ".git"):
    try:
        vm.delete_copies([bad])
    except SystemExit:
        pass
    else:
        raise AssertionError(f"deleted {bad!r}")
assert not calls, calls
assert vm.delete_copies(["pr-old"]) == {"pr-old": 2048}
script = shlex.split(calls[-1][-1])[-1]
assert "/home/pr/work/pr-old" in script and 'rm -rf -- "$p"' in script and '[ ! -L "$p" ]' in script, script
vm.delete_copies(["pr-old"], dry_run=True)
assert "rm -rf" not in shlex.split(calls[-1][-1])[-1], "a dry run deletes nothing"
assert vm.delete_copies([]) == {} and len(calls) == 2
vm.subprocess.run = real_run

# remove on a stopped VM keeps the copy and says so in its exit code, never 0.
real_status = vm.vm_status
vm.vm_status = lambda: "Stopped"
assert vm.main(["remove", "pr-1"]) == vm.COPY_KEPT != 0
vm.vm_status = real_status

# The template shares nothing with the Mac.
template = vm.TEMPLATE.read_text()
for line in ("plain: true", "mounts: []", "forwardAgent: false", "propagateProxyEnv: false", "ignore: true", "loadDotSSHPubKeys: false"):
    assert line in template, line
print("untrusted-vm: ok")
