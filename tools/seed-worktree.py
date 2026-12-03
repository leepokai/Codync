#!/usr/bin/env python3
"""Seeds a new git worktree with build output: docs/guides/build-cache.md.

.githooks/post-checkout runs it when `git worktree add` checks out a new worktree (Codync's, an agent's or one made
by hand), from the checkout git runs in, never the new one's copy (which a branch under review could change). The
gitignored paths that checkout's `.worktreeinclude` names (gitignore syntax, as Claude Code reads it) are cloned
copy-on-write from the checkout of this repository that shares the most tracked files with the new one, and each
tracked file whose content is the same there gets that checkout's mtime (the others the time of the clone), so cargo,
which goes by mtimes, finds its output up to date and rebuilds only what differs.

- Clone, never copy: APFS clonefile(2) on each path at once (a 66 GB target/debug in about a second, no disk used
  until either side writes). Where it can't clone (not macOS, not APFS, another volume) nothing is copied.
- A folder cargo is building (its lock held) is passed over; its locks are held while it is cloned.
- A cargo unit whose environment names the other checkout outside the cloned folder has its fingerprint dropped, so it
  builds again with this worktree's path: a value in its rustc dep-info (`# env-dep:CARGO_MANIFEST_DIR=...`, which
  cargo doesn't fingerprint) or in the env list of `.fingerprint/<unit>/dep-*`; so does one whose `dep-*` is in a
  format this doesn't know. Inputs `dep-*` keeps as absolute paths into the other checkout (`include_str!` of a file
  outside the package) are rewritten to the new worktree's, keeping the file's times. Paths into the cloned folder
  (OUT_DIR) move with it, as cargo supports.
- It never fails the checkout: anything wrong is one line on stderr.
"""

import ctypes
import errno
import fcntl
import os
import shutil
import struct
import subprocess
import sys

HERE = os.path.dirname(os.path.dirname(os.path.realpath(__file__)))
INCLUDE = os.path.join(HERE, ".worktreeinclude")
CARGO_LOCKS = (".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock")
GLOB = set("*?[\\")
# Git sets these for its hooks; they would point every git run here at the new worktree.
ENV = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}


def git(cwd, *args, stdin="", check=True):
    out = subprocess.run(["git", "-C", cwd, *args], input=stdin.encode(errors="surrogateescape"),
                         capture_output=True, check=check, env=ENV)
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


def best_source(new, wanted, prefixes):
    """The other checkout that has a path a pattern names and shares the most of the files `wanted` (`new`'s), with
    those files."""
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
    # check-ignore exits 1 when none is ignored.
    ignored = git(source, "check-ignore", "-z", "--stdin", stdin="\0".join(paths), check=False)
    found = [p for p in ignored.split("\0") if p]
    # ls-files also lists a folder the repository ignores whole that holds a match (`target/` for `/target/debug/`):
    # a folder a pattern matched whole is listed alone, so one with a listed path in it is only on the way.
    return [p.rstrip("/") for p in found if not any(q != p and q.startswith(p) for q in found)]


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


def dep_infos(profile):
    """The rustc dep-info files (`.d`) of a cargo profile folder: in `deps`, `examples` and each `build/<unit>`."""
    folders = [os.path.join(profile, "deps"), os.path.join(profile, "examples")]
    build = os.path.join(profile, "build")
    if os.path.isdir(build):
        folders += [e.path for e in os.scandir(build) if e.is_dir(follow_symlinks=False)]
    return [e.path for d in folders if os.path.isdir(d) for e in os.scandir(d) if e.name.endswith(".d")]


def foreign_hashes(infos, source, cloned):
    """The unit hashes (`<name>-<hash>.d`) of the dep-info files `infos` that name `source` outside `cloned`."""
    hashes = set()
    for info in infos:
        try:
            with open(info, encoding="utf-8", errors="replace") as f:
                if names_source(f.read(), source, cloned):
                    hashes.add(os.path.basename(info)[:-2].rpartition("-")[2])
        except OSError:
            continue
    return hashes


# Cargo's encoded dep-info (`.fingerprint/<unit>/dep-*`, cargo 1.99): this header, then each file as type (u8), path
# (u32 length + bytes) and checksum (u8 0, or 1 + u64 + u32 length + bytes), then each env var as key (u32 length +
# bytes) and value (u8 0, or 1 + u32 length + bytes). A file outside the package is an absolute path.
DEP_INFO_HEADER = b"\x01\x00\x00\x00\xff\x01"


def parse_dep_info(data):
    """Cargo's encoded dep-info as (files, env); None for a format this doesn't know."""
    if not data.startswith(DEP_INFO_HEADER):
        return None
    at = len(DEP_INFO_HEADER)

    def take(n):
        nonlocal at
        if at + n > len(data):
            raise ValueError("short")
        at += n
        return data[at - n : at]

    def u32():
        return struct.unpack("<I", take(4))[0]

    def flag():
        return {0: False, 1: True}[take(1)[0]]

    try:
        files = []
        for _ in range(u32()):
            kind, path = take(1)[0], take(u32())
            checksum = (struct.unpack("<Q", take(8))[0], take(u32())) if flag() else None
            files.append((kind, path, checksum))
        env = [(take(u32()), take(u32()) if flag() else None) for _ in range(u32())]
    except (ValueError, KeyError, struct.error):
        return None
    return (files, env) if at == len(data) else None


def dump_dep_info(files, env):
    """`parse_dep_info` backwards."""
    out = bytearray(DEP_INFO_HEADER)

    def put(b):
        out.extend(struct.pack("<I", len(b)) + b)

    out += struct.pack("<I", len(files))
    for kind, path, checksum in files:
        out.append(kind)
        put(path)
        out.append(1 if checksum else 0)
        if checksum:
            out += struct.pack("<Q", checksum[0])
            put(checksum[1])
    out += struct.pack("<I", len(env))
    for key, value in env:
        put(key)
        out.append(0 if value is None else 1)
        if value is not None:
            put(value)
    return bytes(out)


def retarget(unit, source, new, cloned):
    """Points the inputs of the fingerprint folder `unit` that are files of `source` outside `cloned` (absolute in its
    `dep-*`) at the same files of `new`: they have the same content and mtime there, or a newer mtime that makes cargo
    build again, and cargo then watches this worktree's copy. False when it can't (a format it doesn't know, or an env
    value naming `source`, which the compiled code may hold): the unit must build again."""
    outside, inside, to = os.fsencode(source + "/"), os.fsencode(cloned), os.fsencode(new + "/")
    for entry in os.scandir(unit):
        if not entry.name.startswith("dep-"):
            continue
        with open(entry.path, "rb") as f:
            data = f.read()
        if outside not in data.replace(inside, b""):
            continue
        parsed = parse_dep_info(data)
        if parsed is None or any(v and outside in v.replace(inside, b"") for _, v in parsed[1]):
            return False
        files = [(k, to + p[len(outside) :] if p.startswith(outside) else p, c) for k, p, c in parsed[0]]
        st = entry.stat()
        with open(entry.path, "wb") as f:
            f.write(dump_dep_info(files, parsed[1]))
        # Cargo compares its inputs' mtimes against this file's: it keeps the time of the build that wrote it.
        os.utime(entry.path, ns=(st.st_atime_ns, st.st_mtime_ns))
    return True


def drop_foreign_units(to, source, new, cloned):
    """Drops the fingerprint of each cargo unit in `to` whose compiled code may hold `source`'s path outside `cloned`
    (`env!`), and points the others' inputs in `source` at `new` ([`retarget`]). How many were dropped."""
    dropped = 0
    for profile in profiles(to):
        hashes = foreign_hashes(dep_infos(profile), source, cloned)
        for unit in os.scandir(os.path.join(profile, ".fingerprint")):
            if unit.name.rpartition("-")[2] in hashes or not retarget(unit.path, source, new, cloned):
                shutil.rmtree(unit.path)
                dropped += 1
    return dropped


def align(source, new, tracked, same):
    """Gives each of the `same` files in `new` the mtime of the file at that path in `source`, and the other `tracked`
    files the time now, after anything the clone holds was built. How many got the source's."""
    count = 0
    for path in tracked:
        try:
            if path in same:
                st = os.stat(os.path.join(source, path), follow_symlinks=False)
                os.utime(os.path.join(new, path), ns=(st.st_atime_ns, st.st_mtime_ns), follow_symlinks=False)
                count += 1
            else:
                os.utime(os.path.join(new, path), follow_symlinks=False)
        except OSError:
            pass
    return count


def clone_path(source, new, path):
    """Clones `path` of `source` into `new` with cargo's locks on it held. The cargo units dropped, or None when it was
    passed over (there already, reached through a link, or being built)."""
    src, dst = os.path.join(source, path), os.path.join(new, path)
    if os.path.lexists(dst) or linked(new, path) or os.path.islink(src):
        return None
    locks = idle(src)
    if locks is None:
        print(f"seed-worktree: {path} is being built in {source}: not cloned", file=sys.stderr)
        return None
    try:
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        clone(src, dst)
    finally:
        for lock in locks:
            lock.close()
    if not os.path.isdir(dst):
        return 0
    try:
        return drop_foreign_units(dst, source, new, src)
    except OSError:
        shutil.rmtree(dst, ignore_errors=True)  # a clone keeping a stale unit would build the other checkout's code
        raise


def seed(new, include=INCLUDE):
    """Seeds the worktree `new` with what `include` names. What it did, as one line, or None when it cloned nothing."""
    try:
        with open(include, encoding="utf-8") as f:
            prefixes = [p for p in map(prefix, patterns(f.read())) if p is not None]
    except OSError:
        return None
    if not prefixes:
        return None
    tracked = blobs(git(new, "ls-files", "-s", "-z"))
    best = best_source(new, tracked, prefixes)
    if best is None:
        return None
    source, same = best
    cloned, dropped = [], 0
    for path in matches(source, include):
        try:
            units = clone_path(source, new, path)
        except Unsupported:
            break
        except OSError as e:
            print(f"seed-worktree: {path} not cloned ({e})", file=sys.stderr)
            continue
        if units is not None:
            cloned.append(path)
            dropped += units
    if not cloned:
        return None
    # A file changed in the source since it was compared may be what the clone was built from.
    same = set(same) & set(same_files(source, tracked))
    aligned = align(source, new, tracked, same)
    # The index's stat data no longer matches the new mtimes: refreshed now, not on the first `git status`.
    git(new, "update-index", "-q", "--refresh", check=False)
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
