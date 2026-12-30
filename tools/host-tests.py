#!/usr/bin/env python3
"""The host tests a change takes, and their runs: in CI on each push (`codync-host / changed`), and on a Mac, before a
push, those of the code only macOS runs (docs/guides/test-stack/host-tests.md#what-runs-and-when).

python3 tools/host-tests.py --since COMMIT --machines | --machine I/N        what host.yml runs
python3 tools/host-tests.py [--dir WORKTREE] [--base REF] [--print]          before a push, on a Mac
python3 tools/host-tests.py [--dir WORKTREE] --check SHA [--base REF]

A change's tests are `cargo nextest` on the crates and modules it touched, as the whole suite runs (`--profile ci`, in a
home of its own). A crate under host/crates runs whole; a top-level module of the host (`host/src/chat/...`,
`host/src/hub.rs`) runs its unit tests (`chat::`, `hub::`); a test file under host/tests runs that binary; anything else
under host/ (Cargo.toml, main.rs, the shared test code, vendor/) runs the whole workspace.

In CI the change is what came after COMMIT (a pull request's merge commit: `HEAD^1`, its base). --machines prints the
machines its tests take as JSON, none when it needs none, and --machine I/N runs the share of the I-th of N.

Pull requests into dev get no macOS machine, so what a branch changes of the code only macOS runs (macos()) is tested on
a Mac: without --since this runs the tests of that code, or nothing on another system or when the branch changes none.
Where that code reaches the whole workspace (a crate only macOS builds), it runs those of every part that has such code.
The branch is what changed since `git merge-base <base> HEAD`, committed and uncommitted. A pass on a clean host/ is
recorded in the git folder by its commit, unless HEAD moved or a file under host/ changed while the tests ran. The
pre-push hook (tools/push-guard.py) refuses a push without one: --check SHA exits 0 when SHA needs none or has one, 1
when it needs a run. A later commit needs a new one only when it changes that code again.
"""

import argparse
import json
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
MAC = sys.platform == "darwin"
# The machines that share the whole suite in CI, as many as host.yml's `test` job has on each OS.
MACHINES = 4
# Changes that reach every test: the manifests, the entry point, the shared test code, vendored crates, nextest's config.
EVERYTHING = re.compile(r"^host/(Cargo\.(toml|lock)|build\.rs|rust-toolchain\.toml|src/main\.rs|tests/common/|vendor/|\.config/)")

# What names code that neither Linux nor Windows runs: an attribute, a `cfg!` branch, a manifest's table.
ONLY_MACOS = re.compile(r'(?<!not\()(?<!not\(any\()target_os\s*=\s*"macos"|all\(unix, not\(target_os\s*=\s*"linux"\)')
# The last line of a top-level item of a Rust file, as rustfmt lays it out: no comment and no attribute.
ITEM_END = re.compile(r"(?=[^\s/#]).*[;}]$")


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, check=True, capture_output=True, text=True).stdout


# The files a version bump changes for the host and the iPhone app, and its lines there (tools/bump-version.py): nothing to
# test.
VERSIONED = ("Cargo.toml", "Cargo.lock", "project.yml", "project.pbxproj")
VERSION_LINE = re.compile(r'^[+-](version = "[^"]*"|\s*MARKETING_VERSION(:| =) [\d.]+;?)$')


def fork_point(base, head="HEAD"):
    """The commit `head` left `base` at."""
    return git("merge-base", base, head).strip()


def changed(since, head=None, paths=("host",)):
    """The paths changed since a commit, all of host/ or among `paths`: up to `head`, or HEAD with the uncommitted and
    untracked files. One of VERSIONED whose diff only bumps versions isn't one, nor is an AGENTS.md, which no test reads."""
    span = [since, head] if head else [since]
    found = git("diff", "--name-only", *span, "--", *paths).splitlines()
    if not head:
        found += git("ls-files", "--others", "--exclude-standard", "--", *paths).splitlines()
    return sorted({p for p in found if p and pathlib.PurePosixPath(p).name != "AGENTS.md" and not version_only(p, span)})


def version_only(path, span):
    """Whether the diff of one of VERSIONED changes only its version lines."""
    if pathlib.PurePosixPath(path).name not in VERSIONED:
        return False
    lines = [l for l in git("diff", "-U0", *span, "--", path).splitlines()
             if l[:1] in "+-" and not l.startswith(("+++", "---"))]
    return bool(lines) and all(VERSION_LINE.match(l) for l in lines)


def macos(since, head=None, paths=("host",)):
    """Those of `changed`'s paths where the change touches code only macOS runs."""
    span = [since, head] if head else [since]
    return [p for p in changed(since, head, paths) if only_macos(p, span)]


def only_macos(path, span):
    """Whether the change of `path` touches code only macOS runs: a file named or marked (`#![cfg(...)]`) for it, or an item
    that names it. An item is a top-level one of a Rust file (a function, an impl, a test module) with the attributes over
    it, or a table of a manifest."""
    if "macos" in path:
        return True
    if not path.endswith((".rs", ".toml")):
        return False
    diff = git("diff", "-U1000000", *span, "--", path)
    # A file git doesn't know yet has no diff: all of it is new.
    lines = diff.partition("\n@@ ")[2].splitlines()[1:] if diff else ["+" + line for line in (ROOT / path).read_text().splitlines()]
    if any(line[1:].startswith("#![") and ONLY_MACOS.search(line) for line in lines):
        return True
    manifest = path.endswith(".toml")
    names = touched = False
    for line in lines:
        code = line[1:]
        if manifest and code.startswith("["):
            names = touched = False
        names = names or bool(ONLY_MACOS.search(code))
        touched = touched or line[:1] in ("+", "-")
        if names and touched:
            return True
        if not manifest and ITEM_END.match(code):
            names = touched = False
    return False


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


def macos_parts(paths):
    """The files whose tests a Mac runs for `paths`, code of its own that a branch changed: those, but every file that has
    such code when they reach the whole workspace (a crate only macOS builds)."""
    if filterset(paths) is not None:
        return paths
    found = git("grep", "-lE", r'target_os = "macos"|all\(unix, not\(target_os = "linux"\)', "--", "host", ":!host/vendor").splitlines()
    return [p for p in found if filterset([p]) is not None]


def command(paths, machine=None):
    """The command that runs `paths`' tests, or the share of one CI machine ("2/4"); None when nothing under host/ changed."""
    if not paths:
        return None
    expr = filterset(paths)
    run = ["node", "../tools/temp-home.mjs", "cargo", "nextest", "run", "--workspace", "--profile", "ci"]
    if machine:
        run += ["--partition", f"slice:{machine}"]
    # A changed module with no test of its own (host/src/local_api.rs) matches nothing, which nextest fails by default
    # (exit 4): it still builds, and passes.
    return run if expr is None else [*run, "-E", expr, "--no-tests=pass"]


def machines(paths):
    """The CI machines `paths`' tests take: one for the parts a change picks, MACHINES when it picks the whole suite."""
    if not paths:
        return []
    return list(range(1, MACHINES + 1)) if filterset(paths) is None else [1]


def stamp_file():
    return pathlib.Path(git("rev-parse", "--path-format=absolute", "--git-dir").strip()) / "codync-macos-tests"


def recorded():
    """The commits whose tests passed here, the oldest first, that git still has."""
    path = stamp_file()
    commits = path.read_text().split() if path.exists() else []
    return [c for c in commits if subprocess.run(["git", "cat-file", "-e", f"{c}^{{commit}}"], cwd=ROOT, capture_output=True).returncode == 0]


def passed(sha, paths):
    """Whether the tests passed here on a commit with the same code for macOS in `paths` as `sha`."""
    # The newest pass first: it is the likeliest to hold, and each one compared takes several git calls.
    return any(not macos(c, sha, paths) for c in reversed(recorded()))


def record(sha):
    stamp_file().write_text("\n".join([*recorded()[-19:], sha]) + "\n")


NOTHING_HERE = ("host-tests: nothing to run here: " + ("the branch changes no code that only macOS runs" if MAC else "only a Mac runs tests here")
                + ". The cloud tests what it changed under host/ on each push, and before the pull request with "
                "`node tools/cloud-tests.mjs --rust`.")


class Snapshot(NamedTuple):
    """What the tests are built from. An edit put back later still shows, by the file's new modification time."""
    files: dict
    head: str
    dirty: bool


def snapshot():
    """host/ as it is now. HEAD is read after the files and before `dirty`, so whatever changes in between shows in the
    next snapshot."""
    files = {}
    for path in git("ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "host").split("\0")[:-1]:
        try:
            stat = os.lstat(ROOT / path)
        except (FileNotFoundError, NotADirectoryError):
            continue  # deleted, but still in the index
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


def untested(sha, base):
    """What `sha`'s branch changed of the code only macOS runs, when this is a Mac and its tests haven't passed here."""
    paths = macos(fork_point(base, sha), sha) if MAC else []
    return paths if paths and not passed(sha, paths) else []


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
    p.add_argument("--since", metavar="COMMIT", help="in CI: what changed after this commit")
    p.add_argument("--machines", action="store_true", help="print the machines those tests take, run nothing")
    p.add_argument("--machine", metavar="I/N", help="run the share of the I-th of N machines")
    a = p.parse_args()
    if (a.machine or a.machines) and not a.since:
        # A share is a part of the tests: a pass of it recorded here would let a push through on the rest untested.
        p.error("--machine and --machines need --since: on this computer the tests run whole")
    global ROOT
    ROOT = toplevel(a.dir)
    if a.check:
        sys.exit(1 if untested(a.check, a.base) else 0)

    def paths():
        if a.since:
            return changed(a.since)
        return macos_parts(macos(fork_point(a.base))) if MAC else []

    if a.machines:
        print(json.dumps(machines(paths())))
        return
    cmd = command(paths(), a.machine)
    if cmd is None:
        print("host-tests: nothing under host/ changed" if a.since else NOTHING_HERE)
        return
    if a.print:
        print("host-tests: " + " ".join(cmd))
        return
    if a.since:
        print("host-tests: " + " ".join(cmd), flush=True)
        sys.exit(subprocess.run(cmd, cwd=ROOT / "host").returncode)
    if not shutil.which("cargo-nextest") and subprocess.run(["cargo", "nextest", "--version"], capture_output=True).returncode:
        sys.exit("host-tests: cargo-nextest is missing: cargo install cargo-nextest --locked")
    # Its turn with this computer's other heavy work; its place is free again when this process ends.
    queue = pathlib.Path(__file__).resolve().with_name("work-queue.mjs")
    subprocess.run(["node", "--disable-warning=ExperimentalWarning", queue, "take", "--for", str(os.getpid()), "--label", "host tests"], cwd=ROOT, check=True)
    before = snapshot()
    # Its turn may have come long after it was asked for: test what is there now.
    cmd = command(paths())
    if cmd is None:
        print(NOTHING_HERE)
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
