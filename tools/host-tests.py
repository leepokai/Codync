#!/usr/bin/env python3
"""Run the host tests of what a branch changed, before each push (docs/guides/pr-loops.md#host-tests-before-each-push).

python3 tools/host-tests.py [--dir WORKTREE] [--base REF] [--print]
python3 tools/host-tests.py [--dir WORKTREE] --check SHA [--base REF]

The full host suite (`codync-host / test`, about 24 minutes on each OS) runs in CI only on a pull request's final run,
so during its review rounds this is what checks the host: `cargo nextest` on the crates and modules the branch changed
since `git merge-base <base> HEAD` (committed and uncommitted), as CI runs it (`--profile ci`, in a home of its own).
A crate under host/crates runs whole; a top-level module of the host (`host/src/chat/...`, `host/src/hub.rs`) runs its
unit tests (`chat::`, `hub::`); a test file under host/tests runs that binary; anything else under host/ (Cargo.toml,
main.rs, the shared test code, vendor/) runs the whole workspace. A pass on a clean host/ is recorded in the git folder by
its host/ tree, unless HEAD moved or a file under host/ changed while the tests ran. The pre-push hook
(tools/push-guard.py) refuses to push a commit that changes host/ whose host/ tree has no record: --check SHA exits 0
when it has one or SHA changes nothing under host/, 1 when it needs a run.
"""

import argparse
import os
import pathlib
import re
import shlex
import shutil
import subprocess
import sys
from typing import NamedTuple

# The checkout whose branch is tested: the working directory's (or --dir's), never this script's own, which may be the
# main checkout's copy run against another worktree.
ROOT = pathlib.Path.cwd()
HOST = "codync-host"
# Changes that reach every test: the manifests, the entry point, the shared test code, vendored crates, nextest's config.
EVERYTHING = re.compile(r"^host/(Cargo\.(toml|lock)|build\.rs|rust-toolchain\.toml|src/main\.rs|tests/common/|vendor/|\.config/)")


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, check=True, capture_output=True, text=True).stdout


# A line a version bump changes in a manifest or the lockfile (tools/bump-version.py): nothing to test.
VERSION_LINE = re.compile(r'^[+-]version = "[^"]*"$')


def changed(base, head=None):
    """The host/ paths changed since the fork point: up to `head`, or HEAD with the uncommitted and untracked files. A
    Cargo.toml or Cargo.lock whose diff only bumps versions isn't one, nor is an AGENTS.md, which no test reads."""
    fork = git("merge-base", base, head or "HEAD").strip()
    span = [fork, head] if head else [fork]
    paths = git("diff", "--name-only", *span, "--", "host").splitlines()
    if not head:
        paths += git("ls-files", "--others", "--exclude-standard", "--", "host").splitlines()
    return sorted({p for p in paths if p and pathlib.PurePosixPath(p).name != "AGENTS.md" and not version_only(p, span)})


def version_only(path, span):
    """Whether the diff of a manifest or the lockfile changes only `version = "…"` lines."""
    if pathlib.PurePosixPath(path).name not in ("Cargo.toml", "Cargo.lock"):
        return False
    lines = [l for l in git("diff", "-U0", *span, "--", path).splitlines()
             if l[:1] in "+-" and not l.startswith(("+++", "---"))]
    return bool(lines) and all(VERSION_LINE.match(l) for l in lines)


def crate(directory):
    """The package name of host/crates/<directory>."""
    manifest = ROOT / "host" / "crates" / directory / "Cargo.toml"
    found = re.search(r'^name\s*=\s*"([^"]+)"', manifest.read_text(), re.M) if manifest.exists() else None
    return found[1] if found else None


def filterset(paths):
    """A nextest filterset for the tests of `paths` (all under host/), None for the whole workspace."""
    parts = set()
    for path in paths:
        if EVERYTHING.match(path):
            return None
        if m := re.match(r"^host/crates/([^/]+)/", path):
            name = crate(m[1])
            if name is None:
                return None
            parts.add(f"package({name})")
        elif m := re.match(r"^host/src/([^/.]+)(/|\.rs$)", path):
            parts.add(f"(package({HOST}) & test(/^{m[1]}::/))")
        elif m := re.match(r"^host/tests/([^/]+)\.rs$", path):
            parts.add(f"binary_id({HOST}::{m[1]})")
        elif path.startswith("host/"):
            return None
    return " | ".join(sorted(parts))


def command(paths):
    """The command that runs `paths`' tests, or None when nothing under host/ changed."""
    if not paths:
        return None
    expr = filterset(paths)
    run = ["node", "../tools/temp-home.mjs", "cargo", "nextest", "run", "--workspace", "--profile", "ci"]
    # A changed module with no test of its own (host/src/local_api.rs) matches nothing, which nextest fails by default
    # (exit 4): it still builds, and passes.
    return run if expr is None else [*run, "-E", expr, "--no-tests=pass"]


def stamp_file():
    return pathlib.Path(git("rev-parse", "--path-format=absolute", "--git-dir").strip()) / "codync-host-tests"


def tree(sha):
    """The hash of `sha`'s host/ tree: a pass holds for every commit with the same host/, whatever else changed."""
    return git("rev-parse", f"{sha}:host").strip()


def passed(sha):
    path = stamp_file()
    return path.exists() and tree(sha) in path.read_text().split()


def record(sha):
    path = stamp_file()
    trees = path.read_text().split() if path.exists() else []
    path.write_text("\n".join([*trees[-19:], tree(sha)]) + "\n")


class Snapshot(NamedTuple):
    """What the tests are built from. An edit put back later still shows, by the file's new modification time."""
    files: dict
    head: str
    dirty: bool


def snapshot():
    """host/ as it is now. HEAD is read after the files and before `dirty`, so whatever changes in between shows in the
    next snapshot."""
    files = {}
    for path in git("ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "host").split("\0"):
        try:
            stat = os.lstat(ROOT / path) if path else None
        except (FileNotFoundError, NotADirectoryError):
            stat = None
        if stat:
            files[path] = (stat.st_ino, stat.st_size, stat.st_mtime_ns)
    head = git("rev-parse", "HEAD").strip()
    return Snapshot(files, head, bool(git("status", "--porcelain", "--", "host")))


def moved(before, after):
    """Why a pass says nothing sure about any commit: what changed while the tests ran, None when nothing did."""
    if before.head != after.head:
        return f"HEAD moved from {before.head[:7]} to {after.head[:7]}"
    touched = sorted(p for p in before.files.keys() | after.files.keys() if before.files.get(p) != after.files.get(p))
    if not touched:
        return None
    more = f" and {len(touched) - 3} more" if len(touched) > 3 else ""
    return f"{', '.join(touched[:3])}{more} changed"


def check(sha, base):
    """0 when `sha` may be pushed: it changes nothing under host/, or its host tests passed here."""
    return 0 if not changed(base, sha) or passed(sha) else 1


def toplevel(path):
    """The top of the git checkout holding path; exits when there is none."""
    r = subprocess.run(["git", "rev-parse", "--show-toplevel"], cwd=path, capture_output=True, text=True)
    if r.returncode != 0:
        sys.exit(f"host-tests: {path} is not inside a git checkout")
    return pathlib.Path(r.stdout.strip())


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("--dir", type=pathlib.Path, default=pathlib.Path.cwd(), help="the worktree (default: here)")
    p.add_argument("--base", default="origin/dev")
    p.add_argument("--print", action="store_true", help="print the command, run nothing")
    p.add_argument("--check", metavar="SHA")
    a = p.parse_args()
    global ROOT
    ROOT = toplevel(a.dir)
    if a.check:
        sys.exit(check(a.check, a.base))
    cmd = command(changed(a.base))
    if cmd is None:
        print("host-tests: nothing under host/ changed")
        return
    if a.print:
        print("host-tests: " + " ".join(cmd))
        return
    if not shutil.which("cargo-nextest") and subprocess.run(["cargo", "nextest", "--version"], capture_output=True).returncode:
        sys.exit("host-tests: cargo-nextest is missing: cargo install cargo-nextest --locked")
    # Its turn with this computer's other heavy work; its place is free again when this process ends.
    queue = pathlib.Path(__file__).resolve().with_name("work-queue.mjs")
    subprocess.run(["node", "--disable-warning=ExperimentalWarning", queue, "take", "--for", str(os.getpid()), "--label", "host tests"], cwd=ROOT, check=True)
    before = snapshot()
    # Its turn may have come long after it was asked for: test what is there now.
    cmd = command(changed(a.base))
    if cmd is None:
        print("host-tests: nothing under host/ changed any more")
        return
    print("host-tests: " + " ".join(cmd), flush=True)
    code = subprocess.run(cmd, cwd=ROOT / "host").returncode
    if code:
        sys.exit(code)
    if why := moved(before, snapshot()):
        print(f"host-tests: passed, but not recorded: {why} while the tests ran, so what they tested isn't sure. Leave "
              f"the worktree alone and run them again: python3 {shlex.join(sys.argv)}")
        return
    if before.dirty:
        print("host-tests: passed, but host/ has uncommitted changes: commit them and run this again to record it")
        return
    record(before.head)
    print(f"host-tests: passed on {before.head[:7]}; recorded for the pre-push hook")


if __name__ == "__main__":
    main()
