#!/usr/bin/env python3
"""Run the host tests of what a branch changed, before each push (docs/guides/after-code-change.md#host-tests-before-each-push).

python3 tools/host-tests.py [--base REF] [--print]
python3 tools/host-tests.py --check SHA [--base REF]

The full host suite (`codync-host / test`, about 24 minutes on each OS) runs in CI only on a pull request's final run,
so during its review rounds this is what checks the host: `cargo nextest` on the crates and modules the branch changed
since `git merge-base <base> HEAD` (committed and uncommitted), as CI runs it (`--profile ci`, in a home of its own).
A crate under host/crates runs whole; a top-level module of the host (`host/src/chat/...`, `host/src/hub.rs`) runs its
unit tests (`chat::`, `hub::`); a test file under host/tests runs that binary; anything else under host/ (Cargo.toml,
main.rs, the shared test code, vendor/) runs the whole workspace. A pass on a clean worktree is recorded for HEAD in the
git folder, and the pre-push hook (tools/push-guard.py) refuses to push a commit that changes host/ without a record
for it or for an ancestor with the same host/: --check SHA exits 0 when SHA has one or changes nothing under host/, 1
when it needs a run.
"""

import argparse
import pathlib
import re
import shutil
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
HOST = "codync-host"
# Changes that reach every test: the manifests, the entry point, the shared test code, vendored crates, nextest's config.
EVERYTHING = re.compile(r"^host/(Cargo\.(toml|lock)|build\.rs|rust-toolchain\.toml|src/main\.rs|tests/common/|vendor/|\.config/)")


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, check=True, capture_output=True, text=True).stdout


def changed(base, head=None):
    """The host/ paths changed since the fork point: up to `head`, or HEAD with the uncommitted and untracked files."""
    fork = git("merge-base", base, head or "HEAD").strip()
    if head:
        return [p for p in git("diff", "--name-only", fork, head, "--", "host").splitlines() if p]
    paths = git("diff", "--name-only", fork, "--", "host").splitlines()
    paths += git("ls-files", "--others", "--exclude-standard", "--", "host").splitlines()
    return sorted({p for p in paths if p})


def crate(directory):
    """The package name of host/crates/<directory>."""
    manifest = ROOT / "host" / "crates" / directory / "Cargo.toml"
    found = re.search(r'^name\s*=\s*"([^"]+)"', manifest.read_text(), re.M) if manifest.exists() else None
    return found[1] if found else None


def filterset(paths):
    """A nextest filterset for the tests of `paths`, "" for none, None for the whole workspace."""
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
    return run if expr is None else [*run, "-E", expr]


def stamp_file():
    return pathlib.Path(git("rev-parse", "--path-format=absolute", "--git-dir").strip()) / "codync-host-tests"


def passed(sha):
    """Whether a recorded pass covers `sha`: it is `sha`, or an ancestor nothing under host/ changed after."""
    path = stamp_file()
    for done in path.read_text().split() if path.exists() else []:
        ancestor = subprocess.run(["git", "merge-base", "--is-ancestor", done, sha], cwd=ROOT, capture_output=True)
        same = subprocess.run(["git", "diff", "--quiet", done, sha, "--", "host"], cwd=ROOT, capture_output=True)
        if ancestor.returncode == 0 and same.returncode == 0:
            return True
    return False


def record(sha):
    path = stamp_file()
    shas = path.read_text().split() if path.exists() else []
    path.write_text("\n".join([*shas[-19:], sha]) + "\n")


def check(sha, base):
    """0 when `sha` may be pushed: it changes nothing under host/, or its host tests passed here."""
    return 0 if not changed(base, sha) or passed(sha) else 1


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("--base", default="origin/dev")
    p.add_argument("--print", action="store_true", help="print the command, run nothing")
    p.add_argument("--check", metavar="SHA")
    a = p.parse_args()
    if a.check:
        sys.exit(check(a.check, a.base))
    cmd = command(changed(a.base))
    if cmd is None:
        print("host-tests: nothing under host/ changed")
        return
    print("host-tests: " + " ".join(cmd), flush=True)
    if a.print:
        return
    if not shutil.which("cargo-nextest") and subprocess.run(["cargo", "nextest", "--version"], capture_output=True).returncode:
        sys.exit("host-tests: cargo-nextest is missing: cargo install cargo-nextest --locked")
    code = subprocess.run(cmd, cwd=ROOT / "host").returncode
    if code:
        sys.exit(code)
    head = git("rev-parse", "HEAD").strip()
    if git("status", "--porcelain", "--", "host"):
        print("host-tests: passed, but host/ has uncommitted changes: commit them and run this again to record it")
        return
    record(head)
    print(f"host-tests: passed on {head[:7]}; recorded for the pre-push hook")


if __name__ == "__main__":
    main()
