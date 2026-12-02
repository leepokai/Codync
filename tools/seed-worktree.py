#!/usr/bin/env python3
"""Seeds a new git worktree with build output: docs/guides/build-cache.md.

.githooks/post-checkout runs it when `git worktree add` checks out a new worktree (Codync's, an agent's or one made
by hand). The gitignored paths `.worktreeinclude` names (gitignore syntax, as Claude Code reads it) are cloned
copy-on-write from the checkout of this repository that shares the most tracked files with the new one, and each
tracked file whose content is the same there gets that checkout's mtime, so cargo, which goes by mtimes, finds its
output up to date and rebuilds only what differs.

- Clone, never copy: APFS clonefile(2) on each path at once (a 66 GB target/debug in about a second, no disk used
  until either side writes). Where it can't clone (not macOS, not APFS, another volume) nothing is copied.
- A folder cargo is building (its lock held) is passed over; its locks are held while it is cloned.
- A cargo unit whose rustc dep-info records an environment value naming the other checkout outside the cloned folder
  (`# env-dep:CARGO_MANIFEST_DIR=...`, which cargo doesn't fingerprint) has its fingerprint dropped, so it builds again
  with this worktree's path. Paths into the cloned folder (OUT_DIR) move with it, as cargo supports.
- It never fails the checkout: anything wrong is one line on stderr.
"""

import ctypes
import errno
import fcntl
import os
import subprocess
import sys

INCLUDE = ".worktreeinclude"
CARGO_LOCKS = (".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock")
GLOB = set("*?[\\")
# Git sets these for its hooks; they would point every git run here at the new worktree.
ENV = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}


def git(cwd, *args):
    out = subprocess.run(["git", "-C", cwd, *args], capture_output=True, check=True, env=ENV)
    return out.stdout.decode(errors="surrogateescape")


def git_input(cwd, data, *args):
    out = subprocess.run(["git", "-C", cwd, *args], input=data.encode(errors="surrogateescape"),
                         capture_output=True, env=ENV)
    return out.stdout.decode(errors="surrogateescape")


def patterns(text):
    """The patterns of a `.worktreeinclude`: gitignore syntax, blank lines and `#` comments left out."""
    return [line.strip() for line in text.splitlines() if line.strip() and not line.lstrip().startswith("#")]


def prefix(pattern):
    """The literal folder a pattern starts with (`host/target/debug/` → `host/target/debug`, `**/x` → ``), None for a
    negation, which adds nothing."""
    if pattern.startswith("!"):
        return None
    parts = []
    for part in pattern.strip("/").split("/"):
        if GLOB & set(part):
            break
        parts.append(part)
    return "/".join(parts)


def checkouts(porcelain):
    """The checkouts `git worktree list --porcelain -z` names."""
    return [field[len("worktree "):] for field in porcelain.split("\0") if field.startswith("worktree ")]


def blobs(listed):
    """`git ls-files -s -z`: each tracked file with its blob; symbolic links left out (their time is their own)."""
    found = {}
    for record in filter(None, listed.split("\0")):
        meta, _, path = record.partition("\t")
        mode, blob = meta.split(" ")[:2]
        if mode != "120000":
            found[path] = blob
    return found


def changed(raw):
    """The paths `git diff --raw -z --no-renames` names: `:<meta>\\0<path>\\0` a record."""
    fields, paths = raw.split("\0"), set()
    for i, field in enumerate(fields[:-1]):
        if field.startswith(":"):
            paths.add(fields[i + 1])
    return paths


def same_files(checkout, wanted):
    """The tracked files of `checkout` whose content is `wanted`'s: the same blob, unchanged on disk. Optional locks
    off, so the other checkout's index isn't refreshed (and locked) under whoever works there."""
    have = blobs(git(checkout, "--no-optional-locks", "ls-files", "-s", "-z"))
    dirty = changed(git(checkout, "--no-optional-locks", "diff", "--raw", "-z", "--no-renames"))
    return [p for p, blob in wanted.items() if have.get(p) == blob and p not in dirty]


def best_source(new, prefixes):
    """The other checkout that has a path a pattern names and shares the most files with `new`, with those files."""
    wanted = blobs(git(new, "ls-files", "-s", "-z"))
    best = None
    for checkout in checkouts(git(new, "worktree", "list", "--porcelain", "-z")):
        if os.path.realpath(checkout) == os.path.realpath(new) or not os.path.isdir(checkout):
            continue
        if not any(os.path.exists(os.path.join(checkout, p)) for p in prefixes):
            continue
        try:
            same = same_files(checkout, wanted)
        except subprocess.CalledProcessError:
            continue
        if same and (best is None or len(same) > len(best[1])):
            best = (checkout, same)
    return best


def matches(source, include):
    """The untracked paths of `source` the patterns in `include` match that git also ignores, each folder whole."""
    listed = git(source, "ls-files", "-o", "-i", "--directory", "-z", f"--exclude-from={include}")
    paths = [p for p in listed.split("\0") if p]
    ignored = git_input(source, "\0".join(paths), "check-ignore", "-z", "--stdin")
    return [p.rstrip("/") for p in ignored.split("\0") if p]


def linked(new, path):
    """Whether a folder on the way to `path` in `new` is a link (a shared folder linked in): never written through."""
    parts = path.split("/")[:-1]
    return any(os.path.islink(os.path.join(new, *parts[: i + 1])) for i in range(len(parts)))


def idle(folder):
    """Cargo's locks on `folder` and the profile folders right in it, held; None while cargo builds there."""
    dirs = [folder]
    if os.path.isdir(folder):
        dirs += [e.path for e in os.scandir(folder) if e.is_dir(follow_symlinks=False)]
    held = []
    for lock in (os.path.join(d, name) for d in dirs for name in CARGO_LOCKS):
        try:
            handle = open(lock, "rb")
        except OSError:
            continue
        try:
            fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            handle.close()
            for h in held:
                h.close()
            return None
        held.append(handle)
    return held


class Unsupported(Exception):
    """The disk can't clone here: nothing is copied instead."""


def clone(src, dst):
    """Clones `src` (a folder: its whole tree at once) to `dst` copy-on-write."""
    if sys.platform != "darwin":
        raise Unsupported
    libc = ctypes.CDLL(None, use_errno=True)
    if libc.clonefile(os.fsencode(src), os.fsencode(dst), 0) != 0:
        code = ctypes.get_errno()
        if code in (errno.ENOTSUP, errno.EXDEV, errno.EOPNOTSUPP):
            raise Unsupported
        raise OSError(code, os.strerror(code), src)


def names_source(info, source, cloned):
    """Whether rustc dep-info `info` records an environment value naming `source` outside the folder `cloned`."""
    for line in info.splitlines():
        if line.startswith("# env-dep:") and "=" in line:
            value = line.split("=", 1)[1]
            if source in value.replace(cloned, ""):
                return True
    return False


def profiles(folder):
    """The cargo profile folders (with a `.fingerprint`) at `folder` or up to two levels in it."""
    found, level = [], [folder]
    for _ in range(3):
        nxt = []
        for d in level:
            if os.path.isdir(os.path.join(d, ".fingerprint")):
                found.append(d)
            elif os.path.isdir(d):
                nxt += [e.path for e in os.scandir(d) if e.is_dir(follow_symlinks=False)]
        level = nxt
    return found


def drop_foreign_units(to, source, cloned):
    """Drops the fingerprint of each cargo unit in `to` whose dep-info names `source` outside `cloned`. How many."""
    dropped = 0
    for profile in profiles(to):
        infos = []
        for sub in ("deps", "examples"):
            d = os.path.join(profile, sub)
            infos += [e.path for e in os.scandir(d)] if os.path.isdir(d) else []
        build = os.path.join(profile, "build")
        if os.path.isdir(build):
            for unit in os.scandir(build):
                if unit.is_dir(follow_symlinks=False):
                    infos += [e.path for e in os.scandir(unit.path)]
        hashes = set()
        for info in (p for p in infos if p.endswith(".d")):
            try:
                with open(info, encoding="utf-8", errors="replace") as f:
                    if names_source(f.read(), source, cloned):
                        hashes.add(os.path.basename(info)[:-2].rpartition("-")[2])
            except OSError:
                continue
        fingerprints = os.path.join(profile, ".fingerprint")
        for unit in os.scandir(fingerprints):
            if unit.name.rpartition("-")[2] in hashes:
                subprocess.run(["rm", "-rf", unit.path], check=False)
                dropped += 1
    return dropped


def align(source, new, same):
    """Gives each of the `same` files in `new` the mtime of the file at that path in `source`. How many."""
    count = 0
    for path in same:
        try:
            st = os.stat(os.path.join(source, path), follow_symlinks=False)
            os.utime(os.path.join(new, path), ns=(st.st_atime_ns, st.st_mtime_ns), follow_symlinks=False)
            count += 1
        except OSError:
            pass
    return count


def seed(new):
    """Seeds the worktree `new`. What it did, as one line, or None when there was nothing to do."""
    include = os.path.join(new, INCLUDE)
    try:
        with open(include, encoding="utf-8") as f:
            wanted = patterns(f.read())
    except OSError:
        return None
    prefixes = [p for p in map(prefix, wanted) if p is not None]
    if not prefixes:
        return None
    best = best_source(new, prefixes)
    if best is None:
        return None
    source, same = best
    cloned, dropped = [], 0
    for path in matches(source, include):
        src, dst = os.path.join(source, path), os.path.join(new, path)
        if os.path.lexists(dst) or linked(new, path) or os.path.islink(src):
            continue
        locks = idle(src)
        if locks is None:
            print(f"seed-worktree: {path} is being built in {source}: not cloned", file=sys.stderr)
            continue
        try:
            os.makedirs(os.path.dirname(dst), exist_ok=True)
            clone(src, dst)
        except Unsupported:
            return None
        finally:
            for lock in locks:
                lock.close()
        cloned.append(path)
        if os.path.isdir(dst):
            dropped += drop_foreign_units(dst, source, src)
    if not cloned:
        return None
    aligned = align(source, new, same)
    # The index's stat data no longer matches the new mtimes: refreshed now, not on the first `git status`.
    subprocess.run(["git", "-C", new, "update-index", "-q", "--refresh"], capture_output=True, env=ENV)
    return (f"seed-worktree: cloned {', '.join(cloned)} from {source} "
            f"({aligned} files at its mtimes, {dropped} cargo units to rebuild)")


def main():
    new = sys.argv[1] if len(sys.argv) > 1 else os.getcwd()
    try:
        done = seed(os.path.realpath(new))
        if done:
            print(done, file=sys.stderr)
    except Exception as e:  # noqa: BLE001 - a hook must never fail the checkout
        print(f"seed-worktree: skipped ({e})", file=sys.stderr)


if __name__ == "__main__":
    main()
