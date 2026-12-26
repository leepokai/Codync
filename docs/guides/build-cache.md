---
description: Read when the first Rust or app build in a new worktree is slow, or before you change what the `post-checkout` hook copies.
---

# Build cache for new worktrees

Every task works in a fresh git worktree, and a fresh worktree has no `host/target` and no `build/dd`, so its first
build is cold. Two layers make it warm:

- **The `post-checkout` hook seeds each new worktree** (`.githooks/post-checkout` → `tools/seed-worktree.py`), however
  it is made: Codync's task worktrees, an agent's `git worktree add .claude/worktrees/…`, one made by hand. The
  gitignored paths [`.worktreeinclude`](../../.worktreeinclude) names (the host's `target/debug` and `dev-app` builds)
  are cloned copy-on-write from the warmest checkout, and the unchanged sources get that checkout's mtimes, so cargo
  rebuilds only what differs.
- **sccache** (`rustc-wrapper` in `~/.cargo/config.toml`, a per-machine setting) serves third-party crates that a
  seeded folder doesn't have yet. Apple builds have their own shared cache: [Xcode build cache](xcode-build-cache.md).

## Contents

- [How the hook seeds](#how-the-hook-seeds)
- [Why workspace crates miss sccache](#why-workspace-crates-miss-sccache)
- [Measured](#measured)
- [Limits](#limits)

## How the hook seeds

`git worktree add` runs `post-checkout` with the null SHA as the old HEAD; every other checkout returns at once, and
the hook never fails (its status would fail `git worktree add`). It needs `core.hooksPath=.githooks`
([pre-commit checks](development/pre-commit-checks.md#pre-commit-checks)) and `python3` (the Command Line Tools'). The script and
`.worktreeinclude` are the ones of the checkout git runs in (where the hook lives), never the new worktree's: a branch
under review can't run its own code or name other files to copy before its diff is read. In the new worktree:

- **`.worktreeinclude`**, at the repository's top: gitignore syntax, the file Claude Code reads to copy gitignored
  files into its worktrees. As there, only paths that match a pattern and that git ignores count (`git ls-files -o -i
  --directory --exclude-from=.worktreeinclude`, then `git check-ignore`), a matching folder whole. Codync's own
  worktree filling ([filling a new worktree](../features/work.md#filling-a-new-worktree)) reads the same file as
  literal paths and copies them file by file, so this repository's lines start with `/` (the same pattern in gitignore
  syntax), which the filler passes over as not a plain relative path; a build folder the hook didn't clone stays cold
  instead of becoming a slow copy cargo can't trust.
- **Source**: among the repository's checkouts (`git worktree list`: the main one and every worktree), the one that has
  a path a pattern names and shares the most tracked files with the new worktree (the same blob, unchanged on disk;
  `git --no-optional-locks`, so nobody working there meets a locked index). Not only the main checkout: on this Mac it
  has no `host/target/debug` at all (agents build in worktrees), so seeding from it alone would clone nothing.
- **Clone, never copy**: each path is cloned with APFS `clonefile(2)`, a folder's whole tree in one call: 1.1 s for a
  66 GB `target/debug` of 100k files, about 36 MB of disk. `cp -c -R` clones file by file (16 s for the same folder)
  and quietly falls back to a full copy where it can't clone, so it isn't used. Not macOS, not APFS, or another
  volume: nothing is copied.
- **Busy builds**: a folder whose cargo locks (`.cargo-lock`, `.cargo-build-lock`, `.cargo-artifact-lock`) are held
  is passed over; the locks are held while it clones, so no build starts there meanwhile.
- **Mtimes**: each shared file gets the source's mtime, so cargo finds its output up to date; the other tracked files
  get the time of the clone, after anything it holds was built. Which files are shared is checked again after the
  clone, so a file edited and built in the source meanwhile isn't trusted. The index is refreshed after
  (`git update-index --refresh`).
- **Paths into the other checkout**: cargo doesn't track `CARGO_MANIFEST_DIR`, so a reused test binary would read
  the other checkout's fixtures through `env!("CARGO_MANIFEST_DIR")`; and it keeps an input outside the package
  (the host's `include_str!` of the iPhone app's translations and the update key) as an absolute path of the
  checkout that built it, so the clone would keep watching that checkout's copy. A unit whose rustc dep-info records
  an environment value naming the source checkout outside the cloned folder has its `.fingerprint` dropped and builds
  again. A unit that only reads files there gets those paths in its `.fingerprint/<unit>/dep-*` rewritten to the new
  worktree's copies (cargo's encoded dep-info, parsed strictly: a format it doesn't know drops the unit instead), so
  cargo watches this worktree's file, which has the same content and mtime or a newer mtime that rebuilds it; the
  rewritten `dep-*` keeps its own mtime, the build time cargo compares inputs against. Paths into the cloned folder
  (`OUT_DIR`) move with it, as cargo supports.

Tests: `python3 tools/seed-worktree-test.py` (CI runs it on a release PR into `main` that changes the hook or the
script).

## Why workspace crates miss sccache

sccache caches third-party crates only. Our own crates miss it for three reasons, so it can't make a new worktree
warm by itself:

- **`codync-host` is a binary.** sccache never caches a crate that links (bin, proc-macro, cdylib), and the host is
  one bin crate, the ~100 s of a cold build.
- **Incremental compilation.** The dev profiles compile workspace crates incrementally, which sccache refuses
  (`incremental` in its non-cacheable reasons). Turning it off (`CARGO_INCREMENTAL=0`) lets the library crates hit,
  but then every edit recompiles the host from scratch.
- **Absolute paths.** Each worktree has its own path, which ends up in the compile's arguments and environment
  (`CARGO_MANIFEST_DIR`); `SCCACHE_BASEDIRS` can strip it, but only for the cacheable crates above.

rustc's incremental cache also records the working directory, so a seeded worktree's first edit of a crate
recompiles that crate once (path-independent incremental needs `trim-paths`, unstable on cargo 1.99); every edit
after that is incremental again.

## Measured

Mac mini (Apple silicon, APFS), cargo 1.99, `cargo build` in `host/` (dev profile); a brand-new worktree at the same
commit as a warm one. A: first build. B: then a one-line change in `codync-host` and a rebuild.

| Setup | A (first build) | B (one-line change) |
| --- | --- | --- |
| Before: fresh worktree, sccache for third-party crates | 133 s | 11 s |
| Clone `host/target` (`cp -c -R`), mtimes as checked out | 117 s | 10 s |
| **Clone + mtimes of unchanged files aligned (shipped)** | **1.4 s** (+ 3.5 s seeding) | 99 s once, then 10 s |
| sccache for workspace crates (`CARGO_INCREMENTAL=0`, `SCCACHE_BASEDIRS`) | 168 s | 311 s |
| Clone + aligned + sccache for workspace crates | 1.4 s | 319 s |
| Clone + aligned + per-worktree `--remap-path-prefix` | 84 s | 10 s |

The host `npm run dev` builds (`native-host.mjs dev`: `dev-app` profile, `aarch64-apple-darwin`), same scenarios:

| Setup | A (first build) | B (one-line change) |
| --- | --- | --- |
| Before: fresh worktree | 341 s | 12 s |
| **Clone + aligned (shipped)** | **1.5 s** (+ 4 s seeding) | 170 s once, then 15 s |

`apps/desktop/node_modules` isn't listed: a clone took 4 s and `npm ci` 5 s from npm's cache, and a clone from a
checkout with another `package-lock.json` would hold the wrong packages.

## Limits

- macOS on APFS only. Linux (btrfs/xfs reflinks) and Windows (ReFS) aren't seeded: the first build there is cold.
- A worktree made with `git worktree add --no-checkout`, or in a clone without `core.hooksPath=.githooks`, isn't
  seeded.
- Claude Code's own `--worktree` copies what `.worktreeinclude` matches from the main checkout too, after this hook;
  Codync doesn't make its worktrees that way.
- Debug info in a seeded build points at the source checkout's files until each crate rebuilds; lldb may show that
  checkout's copy of a file.
- A wrong result after seeding (suspect a stale binary): `cargo clean -p <crate>` in the worktree, or delete its
  `host/target` and build cold.
