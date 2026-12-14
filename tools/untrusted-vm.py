#!/usr/bin/env python3
"""Builds, tests and runs an outside contributor's pull request in the Lima VM `codync-untrusted`, never on this Mac:
docs/guides/security-check.md#running-outside-code.

python3 -I tools/untrusted-vm.py setup                 creates and starts the VM (tools/untrusted-vm.yaml), once
python3 -I tools/untrusted-vm.py check                 proves the VM holds nothing of the Mac (exit 1 if it does)
python3 -I tools/untrusted-vm.py sync <worktree>       copies the worktree's files into the VM (git-tracked and
                                                       new files, never ignored ones such as .env or node_modules)
python3 -I tools/untrusted-vm.py run <worktree> -- <command>
                                                       syncs, then runs <command> (a shell line) in that copy as the
                                                       VM's `pr` user, with no sudo and an empty environment
python3 -I tools/untrusted-vm.py desktop-e2e <worktree> [spec ...]
                                                       the Linux desktop app's Playwright specs in that copy (on
                                                       the sandbox's own local cloud when it changes cloud/)
python3 -I tools/untrusted-vm.py prune [--days N] [--cache-gib G] [--dry-run]
                                                       deletes copies not synced or run in N days (default 7) and
                                                       empties the npm, cargo or ~/.cache cache past G GiB (10);
                                                       every `run` prunes first, the daily cleanup before stopping
python3 -I tools/untrusted-vm.py remove <worktree | copy name>
                                                       deletes one pull request's copy, once its review is over
                                                       (a stopped VM keeps it for a later prune: exit 3)
python3 -I tools/untrusted-vm.py stop | delete         stops or deletes the VM

Run it from the main checkout (`-I`: no module from the current folder), never from the pull request's worktree,
whose copy of this file is the contributor's. One run at a time takes the lock folder
/private/tmp/claude-<uid>/lima-codync-untrusted.lock, the way docs/guides/dev-app.md#worktree-sandboxes describes.
"""

import argparse
import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

VM = "codync-untrusted"
TEMPLATE = Path(__file__).with_name("untrusted-vm.yaml")
LOCKS = Path(f"/private/tmp/claude-{os.getuid()}") if sys.platform == "darwin" else Path(f"/tmp/claude-{os.getuid()}")
LOCK = LOCKS / "lima-codync-untrusted.lock"
STALE_SECONDS = 3600
WORK = "/home/pr/work"
# A copy's folder name as copy_name makes it: what prune and remove are allowed to delete under WORK.
SAFE_NAME = re.compile(r"[A-Za-z0-9_][A-Za-z0-9._-]*")
PRUNE_DAYS = 7
CACHE_GIB = 10
KIB_PER_GIB = 1 << 20
# The caches every copy shares, with what is deleted once one is past CACHE_GIB (each refills on the next install).
CACHES = {
    "npm": ("/home/pr/.npm", "/home/pr/.npm/_cacache"),
    "cargo": ("/home/pr/.cargo/registry /home/pr/.cargo/git",
              "/home/pr/.cargo/registry/cache /home/pr/.cargo/registry/src /home/pr/.cargo/git"),
    # Electron's download, node-gyp's headers and whatever else a PR's tools cache (models, browsers).
    "~/.cache": ("/home/pr/.cache", "/home/pr/.cache/*"),
}
# The environment the PR's code gets: nothing from the Mac or from the VM's admin user.
PR_ENV = {
    "HOME": "/home/pr",
    "USER": "pr",
    "LOGNAME": "pr",
    "PATH": "/home/pr/.cargo/bin:/usr/local/bin:/usr/bin:/bin",
    "LANG": "C.UTF-8",
    "CI": "1",
    "CODYNC_UNTRUSTED_VM": "1",
}
# Git variables a hook or a parent git sets would point `git -C` at another repository: drop them.
GIT_LEAKS = ("GIT_DIR", "GIT_INDEX_FILE", "GIT_WORK_TREE", "GIT_OBJECT_DIRECTORY", "GIT_COMMON_DIR", "GIT_PREFIX")


def copy_name(worktree):
    """The copy's folder in the VM: the worktree's folder name, reduced to safe characters."""
    name = re.sub(r"[^A-Za-z0-9._-]", "-", Path(worktree).resolve().name).strip(".-")
    if not name:
        raise SystemExit(f"no usable copy name in {worktree}")
    return name


def as_pr(script):
    """The argv that runs `script` (a shell line) in the VM as `pr`, in an empty environment. limactl joins its
    arguments into one ssh command line, so the line is quoted once, here."""
    env = [f"{k}={v}" for k, v in PR_ENV.items()]
    inner = shlex.join(["sudo", "-n", "-u", "pr", "-H", "env", "-i", *env, "bash", "-c", script])
    return ["limactl", "shell", "--workdir", "/", VM, "--", "bash", "-c", inner]


def as_admin(script):
    return ["limactl", "shell", "--workdir", "/", VM, "--", "bash", "-c", script]


def git_env():
    env = {k: v for k, v in os.environ.items() if k not in GIT_LEAKS}
    # The branch's own hooks are its code: no git call here runs them.
    env.update(GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="core.hooksPath", GIT_CONFIG_VALUE_0="/dev/null")
    return env


def snapshot_tree(worktree):
    """A git tree of the worktree as it is now: tracked and new files, never ignored ones, symlinks kept as links (an
    archive never follows one out of the worktree). Built in a throwaway index, so the worktree's own is untouched."""
    with tempfile.TemporaryDirectory() as tmp:
        env = {**git_env(), "GIT_INDEX_FILE": str(Path(tmp) / "index")}
        git = lambda *a: subprocess.run(["git", "-C", str(worktree), *a], env=env, check=True,  # noqa: E731
                                        capture_output=True, text=True).stdout.strip()
        git("read-tree", "HEAD")
        git("add", "-A")
        return git("write-tree")


def vm_status():
    if not shutil.which("limactl"):
        return None
    out = subprocess.run(["limactl", "list", "--format", "{{.Status}}", VM], capture_output=True, text=True)
    return out.stdout.strip() or None if out.returncode == 0 else None


def need_vm():
    status = vm_status()
    if status is None:
        raise SystemExit(f"The VM {VM} isn't set up: `python3 -I tools/untrusted-vm.py setup` (needs `brew install lima`).")
    if status != "Running":
        subprocess.run(["limactl", "start", VM], check=True)


class Lock:
    """The lock folder every session takes before using the VM; stale once its owner is gone or after an hour."""

    def __init__(self, owner, wait_seconds=1800):
        self.owner, self.wait = str(owner), wait_seconds

    def __enter__(self):
        LOCK.parent.mkdir(parents=True, exist_ok=True)
        deadline = time.time() + self.wait
        while True:
            try:
                LOCK.mkdir()
                (LOCK / "owner").write_text(self.owner)
                return self
            except FileExistsError:
                if lock_stale(LOCK):
                    shutil.rmtree(LOCK, ignore_errors=True)
                    continue
                if time.time() > deadline:
                    raise SystemExit(f"{LOCK} is still held by {read_owner(LOCK)}") from None
                time.sleep(10)

    def __exit__(self, *_):
        shutil.rmtree(LOCK, ignore_errors=True)


def read_owner(lock):
    try:
        return (lock / "owner").read_text().strip()
    except OSError:
        return ""


def lock_stale(lock, now=None):
    owner = read_owner(lock)
    try:
        age = (now or time.time()) - lock.stat().st_mtime
    except OSError:
        return False
    return (owner and not Path(owner).exists()) or age > STALE_SECONDS


def sync(worktree):
    """Replaces the VM's copy of the worktree with its current files; build folders (node_modules, target) stay."""
    worktree = Path(worktree).resolve()
    name = copy_name(worktree)
    tree = snapshot_tree(worktree)
    dest = f"{WORK}/{name}"
    unpack = (f"set -e; mkdir -p {dest}; cd {dest}; touch .; "
              "if [ -d .git ]; then git ls-files -z | xargs -0 -r rm -f; fi; "
              "tar -x; git init -q; git add -A; "
              "git -c user.name=untrusted -c user.email=untrusted@invalid commit -q --allow-empty -m snapshot")
    archive = subprocess.Popen(["git", "-C", str(worktree), "archive", "--format=tar", tree],
                               stdout=subprocess.PIPE, env=git_env())
    subprocess.run(as_pr(unpack), stdin=archive.stdout, check=True)
    archive.stdout.close()
    if archive.wait():
        raise SystemExit("git archive failed")
    print(f"synced {worktree} ({tree[:12]}) to {VM}:{dest}")
    return dest


def run(worktree, command, do_sync=True):
    with Lock(Path(worktree).resolve()):
        need_vm()
        # Nothing an earlier run started (a server, a process waiting to tamper with this one) outlives it.
        subprocess.run(as_admin("sudo pkill -KILL -u pr || true"), check=False)
        try:
            prune(PRUNE_DAYS, CACHE_GIB, keep=copy_name(worktree))
        except subprocess.CalledProcessError as error:  # a failed prune leaves disk to the next one, not this run
            print(f"prune failed, continuing: {error}", file=sys.stderr)
        dest = sync(worktree) if do_sync else f"{WORK}/{copy_name(worktree)}"
        # The copy's mtime is when it was last used: prune goes by it.
        return subprocess.run(as_pr(f"cd {shlex.quote(dest)} && touch . && {command}")).returncode


def stale_copies(listing, now, days, keep=None):
    """The copies in `listing` (`find -printf '%f\\t%T@'` lines: name, mtime) unused for more than `days`. A name that
    isn't one copy_name makes (a dot file, a path, anything odd) is never one of them."""
    old = []
    for line in listing.splitlines():
        name, _, mtime = line.partition("\t")
        try:
            age = now - float(mtime)
        except ValueError:
            continue
        if SAFE_NAME.fullmatch(name) and name != keep and age > days * 86400:
            old.append(name)
    return old


def delete_copies(names, dry_run=False):
    """Deletes WORK/<name> for each name, in the VM as `pr`; prints and returns the KiB each held. Only a real folder
    goes: a symlink a pull request left in WORK is never followed."""
    for name in names:
        if not SAFE_NAME.fullmatch(name):
            raise SystemExit(f"refusing to delete {name!r}: not a copy's name")
    if not names:
        return {}
    paths = " ".join(shlex.quote(f"{WORK}/{n}") for n in names)
    rm = "" if dry_run else ' && rm -rf -- "$p"'
    script = (f'for p in {paths}; do if [ -d "$p" ] && [ ! -L "$p" ]; then '
              f'kb=$(du -sk -- "$p" | cut -f1){rm} && printf "%s\\t%s\\n" "${{p##*/}}" "$kb"; fi; done')
    out = subprocess.run(as_pr(script), capture_output=True, text=True, check=True).stdout
    freed = {name: int(kb) for name, _, kb in (line.partition("\t") for line in out.splitlines()) if kb.isdigit()}
    for name, kb in freed.items():
        print(f"{'would delete' if dry_run else 'deleted'} {WORK}/{name} ({kb / KIB_PER_GIB:.2f} GiB)")
    return freed


def prune(days, cache_gib, dry_run=False, keep=None):
    """Deletes the copies unused for `days` (never `keep`, the one about to run) and empties a shared cache past
    `cache_gib`. Returns the KiB freed (or that would be)."""
    listing = subprocess.run(as_pr(f"find {WORK} -mindepth 1 -maxdepth 1 -type d -printf '%f\\t%T@\\n'"),
                             capture_output=True, text=True, check=True).stdout
    freed = sum(delete_copies(stale_copies(listing, time.time(), days, keep), dry_run).values())
    for cache, (measure, clear) in CACHES.items():
        out = subprocess.run(as_pr(f"du -sck {measure} 2>/dev/null | tail -1 | cut -f1"),
                             capture_output=True, text=True, check=False).stdout.strip()
        kb = int(out) if out.isdigit() else 0
        if kb > cache_gib * KIB_PER_GIB:
            print(f"{'would empty' if dry_run else 'emptied'} the {cache} cache ({kb / KIB_PER_GIB:.2f} GiB)")
            if not dry_run:
                subprocess.run(as_pr(f"rm -rf -- {clear}"), check=True)
            freed += kb
    print(f"{'would free' if dry_run else 'freed'} {freed / KIB_PER_GIB:.2f} GiB in {VM}")
    return freed


def changes_cloud(worktree):
    """Whether the worktree changes cloud/ against origin/dev, as apps/desktop/tools/local-cloud.mjs's changesCloud
    decides on this Mac: the VM's copy is a single snapshot commit with no origin/dev, so it can't tell there."""
    git = lambda *a: subprocess.run(["git", "-C", str(worktree), *a], env=git_env(),  # noqa: E731
                                    capture_output=True, text=True).stdout.strip()
    base = git("merge-base", "origin/dev", "HEAD")
    return bool(base and (git("diff", "--name-only", base, "--", "cloud") or git("status", "--porcelain", "--", "cloud")))


def desktop_e2e(worktree, specs):
    """The VM command for the Linux desktop app's specs, with the sandbox on its own local cloud when cloud/ changes."""
    cloud = "--local-cloud" if changes_cloud(worktree) else ""
    return DESKTOP_E2E.replace("{cloud}", cloud).replace("{specs}", shlex.join(specs))


# `npm run dev` builds the Linux host itself (apps/desktop/tools/dev.mjs).
DESKTOP_E2E = """set -e
# rustup picks the toolchain by the folder it runs in, and npm runs cargo from apps/desktop: name the host's pin.
export RUSTUP_TOOLCHAIN=$(sed -n 's/^channel = "\\(.*\\)"/\\1/p' host/rust-toolchain.toml)
cd apps/desktop
npm ci
log=$(mktemp)
# Its own process group, so the whole sandbox (Vite, Electron, the host) stops with it below.
setsid xvfb-run -a npm run dev -- --sandbox --cdp {cloud} < /dev/null > "$log" 2>&1 &
sandbox=$!
up=
for _ in $(seq 1 150); do
  cdp=$(grep -o 'DevTools protocol *127.0.0.1:[0-9]*' "$log" | grep -o '[0-9]*$' || true)
  if [ -n "$cdp" ] && curl -sf "http://127.0.0.1:$cdp/json/version" > /dev/null; then up=1; break; fi
  sleep 2
done
[ -n "$up" ] || { tail -100 "$log"; kill -- -"$sandbox" 2> /dev/null; exit 1; }
status=0
npm run e2e -- {specs} || status=$?
kill -- -"$sandbox" 2> /dev/null || true
exit $status
"""


def check():
    """Proves, as the PR's user in the VM, that none of the Mac is reachable. Prints each check; exit 1 on a failure."""
    need_vm()
    home = str(Path.home())
    probe = f"""
fail=0
ok() {{ echo "ok    $1"; }}
bad() {{ echo "FAIL  $1"; fail=1; }}
[ "$HOME" = /home/pr ] && ok "HOME is /home/pr" || bad "HOME is $HOME"
[ ! -e {shlex.quote(home)} ] && ok "the Mac's home folder {home} doesn't exist here" || bad "{home} exists in the VM"
mounts=$(findmnt -rn -o TARGET,FSTYPE | grep -E ' (virtiofs|9p|fuse[.]sshfs|nfs|smb3?|cifs)$' || true)
[ -z "$mounts" ] && ok "no folder of the Mac is mounted" || bad "mounted from the Mac: $mounts"
[ -z "$SSH_AUTH_SOCK" ] && ! ls /tmp/ssh-* >/dev/null 2>&1 && ok "no SSH agent" || bad "an SSH agent is reachable"
[ -z "$(env | grep -iE 'token|secret|_key=|password|gh_|github' || true)" ] && ok "no token in the environment" || bad "a token-like variable is set"
for f in .ssh .config/gh .claude .codex .codync .aws .npmrc .gitconfig; do
  [ ! -e "$HOME/$f" ] || bad "$HOME/$f exists"
done; ok "no credentials in /home/pr"
sudo -n true 2>/dev/null && bad "pr can sudo" || ok "pr can't sudo"
for port in 22 19222 3000 5173 8080; do
  if timeout 3 bash -c "exec 3<>/dev/tcp/192.168.5.2/$port" 2>/dev/null; then bad "reaches the Mac's localhost:$port"; fi
done; ok "the Mac's localhost (192.168.5.2) is unreachable"
timeout 3 bash -c 'exec 3<>/dev/tcp/192.168.1.1/80' 2>/dev/null && bad "reaches the local network" || ok "the local network is unreachable"
timeout 3 bash -c 'exec 3<>/dev/tcp/169.254.169.254/80' 2>/dev/null && bad "reaches link-local metadata" || ok "link-local addresses are unreachable"
curl -fsS -o /dev/null --max-time 15 https://registry.npmjs.org/ && ok "the internet (npm registry) is reachable" || bad "no internet for package installs"
exit $fail
"""
    status = subprocess.run(as_pr(probe)).returncode
    # And the other way: a port the PR's code opens in the VM must not show up on the Mac.
    port = 47311
    server = subprocess.Popen(as_pr(f"timeout 20 python3 -m http.server {port} --bind 0.0.0.0"),
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(8)
    reached = subprocess.run(["curl", "-s", "-o", "/dev/null", "--max-time", "3", f"http://127.0.0.1:{port}/"]).returncode == 0
    server.kill()
    print(("FAIL  a port opened in the VM reaches the Mac" if reached else "ok    ports opened in the VM stay in the VM"))
    return 1 if status or reached else 0


def setup(recreate=False):
    if not shutil.which("limactl"):
        raise SystemExit("Lima isn't installed: `brew install lima`, then run this again.")
    if recreate and vm_status():
        subprocess.run(["limactl", "delete", "--force", VM], check=True)
    if not vm_status():
        subprocess.run(["limactl", "create", "--tty=false", f"--name={VM}", str(TEMPLATE)], check=True)
    subprocess.run(["limactl", "start", VM], check=True)
    return check()


# remove's exit code when the copy stays (the VM is stopped): not 0, so a caller never reports it removed.
COPY_KEPT = 3


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="cmd", required=True)
    sub.add_parser("setup").add_argument("--recreate", action="store_true", help="delete the VM and make it again")
    sub.add_parser("check")
    sub.add_parser("sync").add_argument("worktree")
    r = sub.add_parser("run")
    r.add_argument("worktree")
    r.add_argument("--no-sync", action="store_true")
    r.add_argument("command", nargs=argparse.REMAINDER)
    d = sub.add_parser("desktop-e2e")
    d.add_argument("worktree")
    d.add_argument("specs", nargs="*")
    pr = sub.add_parser("prune")
    pr.add_argument("--days", type=float, default=PRUNE_DAYS, help="copies used more recently stay")
    pr.add_argument("--cache-gib", type=float, default=CACHE_GIB, help="a shared cache past this is emptied")
    pr.add_argument("--dry-run", action="store_true", help="only list what it would delete")
    pr.add_argument("--locked", action="store_true", help="the caller already holds the VM's lock")
    sub.add_parser("remove").add_argument("copy")
    sub.add_parser("stop")
    sub.add_parser("delete")
    a = p.parse_args(argv)
    if a.cmd == "setup":
        return setup(a.recreate)
    if a.cmd == "check":
        return check()
    if a.cmd == "sync":
        with Lock(Path(a.worktree).resolve()):
            need_vm()
            sync(a.worktree)
        return 0
    if a.cmd == "run":
        command = a.command[1:] if a.command[:1] == ["--"] else a.command
        if not command:
            p.error("run needs a command after --")
        return run(a.worktree, command[0] if len(command) == 1 else shlex.join(command), not a.no_sync)
    if a.cmd == "desktop-e2e":
        return run(a.worktree, desktop_e2e(a.worktree, a.specs))
    if a.cmd == "prune":
        if a.locked:
            prune(a.days, a.cache_gib, a.dry_run)
            return 0
        with Lock(Path(__file__).resolve()):
            need_vm()
            prune(a.days, a.cache_gib, a.dry_run)
        return 0
    if a.cmd == "remove":
        if vm_status() != "Running":
            print(f"{VM} isn't running: its copy stays until a later prune")
            return COPY_KEPT
        with Lock(Path(__file__).resolve()):
            delete_copies([copy_name(a.copy)])
        return 0
    if a.cmd in ("stop", "delete"):
        return subprocess.run(["limactl", a.cmd, *(["--force"] if a.cmd == "delete" else []), VM]).returncode
    return 2


if __name__ == "__main__":
    sys.exit(main())
