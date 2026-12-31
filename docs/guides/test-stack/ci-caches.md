---
description: Read before a CI job caches anything, when one builds its dependencies from nothing, or when GitHub's 10 GB of caches fill up.
---

# CI caches

GitHub keeps 10 GB of caches for the whole repository. Past that it drops the ones read longest ago, and always the ones nobody read for 7 days. A run reads only what was saved on its own ref, on its pull request's base branch or on `main`. So a cache a pull request saves helps no other pull request, and pushes out one they all read.

**That is why a pull request saves none.** One workflow saves the shared Rust caches, `rust-cache.yml`, and `cache-read-only` in `tools/repo-lint.mjs` refuses a step anywhere else that would save one. It knows the actions named in `tools/ci-caches.mjs` and the `cache:` of any setup action: one that saves in another way gets past it until it is added there.

Until 2026-12-31 every pull request kept its own copy of some. That day they came to 11.7 GB: three pull requests held 4.1 GB of Windows builds, and what they pushed out was gone within hours. The iPhone tests' host had been saved every night for a week, and one of twelve release runs found it.

## What is cached

| Cache | Saved on | Size | Read by | With it | Without |
|---|---|---|---|---|---|
| `host-test`, Linux | `dev` | 1.2 GB | The host's clippy and tests, *Prove*, the agents' check, the host Android's and the desktop's e2e start | clippy 1.6 min, the tests' build 4.3, the desktop's host 2 | 3.5, 7, 4.1 |
| `host-test`, Windows | `dev` | 0.9 GB | The host's tests, the agents' check | the tests' build 9 min | 14 |
| `dev-app`, Windows x64 | `dev` | 0.7 GB | The installer, the desktop e2e's host | the installer 12 min | 24 |
| `dev-app`, Windows ARM64 | `dev` | 0.7 GB | The installer | 11 min | 19 |
| Gradle's | `dev` | 1.3 GB | Android's builds, tests and pictures | the e2e's app 2.8 min | 4.4 |
| `host-test`, macOS | `main` | 0.8 GB | The host's clippy and tests, the iPhone e2e's host | that host 2 min | 8.5 |
| `dev-app`, macOS | `main` | 0.9 GB | The desktop e2e's host | 10 min | 15 |
| Together | | 6.5 GB | | | |

The times are medians of the runs from 2026-12-24 to 31. With a cache, macOS' are of the one run that found it, the desktop's host's and the installers' of the first runs that read these (#1921, #1939). Reading a cache takes another 30 to 75 seconds on Linux and Windows. The size of `dev-app` on macOS is an estimate, at most, from a build folder on a Mac.

- **`host-test`** is the debug build: `cargo test`, `cargo clippy` and `cargo build` share its dependencies. **`dev-app`** is the profile Codync Dev is built in ([native-host.mjs](../../../apps/desktop/tools/native-host.mjs)), and the one of an installer on a pull request into `dev`.
- **`main`'s are for release pull requests and the nightly runs**, which can't read `dev`'s, and only for macOS: the five Macs set how long those take ([keeping them busy](ci-jobs.md#keeping-the-five-macos-runners-busy)).
- **A push saves them again** when it changes `Cargo.lock`, a `Cargo.toml` or the toolchain, in 10 to 25 minutes. A version bump alone doesn't: it changes no cache's name. Nor does a change to `.cargo/config.toml` alone, which does change the names: runs go on from the old one until the next push that saves. Each is built from nothing, since one that starts from the old one keeps what that had: `dev`'s Linux copy had grown to 1.7 GB that way, `main`'s took 1.2.
- **A new one replaces the old one.** Until it is there, runs start from the old one, or from nothing when the toolchain changed. Then the old copy is deleted: GitHub would keep it, read a minute ago, and drop `main`'s first, read days ago. While both are there, the total is up to 1.4 GB more.
- **Gradle's** is saved by `android.yml` on pushes to `dev`, under a new name each time a `*.gradle.kts` file or the Gradle wrapper changes (five times in the week to 2026-12-31). Nothing deletes the older ones: GitHub drops them when it needs the room, or once nobody has read them for 7 days.

**Its first run on `dev`** ([2026-12-31](https://github.com/leepokai/Codync/actions/runs/52993857425)) saved both `dev-app` caches, ARM64's in 12 minutes and x64's in 24. It left both `host-test` ones as they were: the old workflow had saved them under the very names the new one looks for. They stay until the next push that changes a name, or until somebody [deletes them and starts the workflow](#a-job-that-builds-everything-from-nothing). Until then Linux's is the one of 1.7 GB, built on Ubuntu 26.04; the desktop e2e's host builds from it on 24.04 all the same. The next one is built on 24.04, the oldest that reads it, since what a newer system compiles need not run on an older one.

**Unverified** until it has happened: that a new cache deletes the one it replaces, and all of it on `main`, where the workflow runs from the next release on. Until that release, the nightly runs of the agents' check and the desktop e2e follow `main`'s steps ([why](ci-jobs.md#the-nightly-runs)) and still save caches of their own.

## What isn't, and why

- **What ships** (the `release` profile) is built from nothing. The Mac installer's dependencies were cached: saving them took a Mac 80 to 105 minutes at each release, when the release needs all five, and a run was 6 to 13 minutes shorter for them.
- **npm's packages**: `npm ci` takes as long with a cache, once the download of that is counted (10 s and 13 on Linux, 27 and 24 on Windows), and a pull request kept up to 390 MB of them.
- **uv's downloads**, for the two Python agents the agents' check installs: 160 MB a pull request.
- **The screen helpers**: Linux's was 15 seconds shorter with a cache, the Mac's no shorter.
- **Linux and Windows on `main`**, Gradle's there too: only release pull requests and the nightly runs would read them, and they wait for the Macs anyway.
- **`lint for Windows`**: [why](host-tests.md#windows-errors-on-every-push).

## A job that builds everything from nothing

`gh cache list --ref refs/heads/dev` lists what is there (`refs/heads/main` for a release pull request). One that is missing comes back with `gh workflow run rust-cache.yml --ref dev`, or `--ref main`.

**It is listed, and the job's log says `No cache found`**: the job looks for another name. A Rust cache is called `v0-rust-<shared-key>-<system>-<Rust>-<dependencies>`, and a job takes an older one whose last part differs, never one whose `<Rust>` does.

- **`<Rust>` stands for every Rust on the runner**: ours (1.99.0 on 2026-12-31) and the one GitHub's image brings (1.100.1). When GitHub updates an image's, no job on that image finds its cache until the next push that saves them. Start `rust-cache.yml` by hand.
- **Two images have to bring the same one**: Linux's cache is saved on Ubuntu 24.04 and mostly read on 26.04 (`ubuntu-latest`), macOS' is saved on `macos-26` and read on `xcode-27` too. On 2026-12-31 they did. While they don't, the jobs on the other image build from nothing, and starting the workflow doesn't help them.
- **A variable the job sets** counts in `<Rust>` too when its name begins with `CARGO`, `RUST`, `CC`, `CFLAGS`, `CXX` or `CMAKE`.
- **Nobody saves its `shared-key`**: `cache-read-only` checks only that the step has one.

**One that is there is never built again**, not even after `rust-cache-save.yml` changes how: its name stays the same. Delete it (`gh cache delete <key> --ref refs/heads/dev`), then start the workflow; until that is done, the jobs that read it build from nothing. A cache whose `shared-key` is renamed or given up isn't deleted either: it goes the way Gradle's older ones do.

## Adding one

1. Look for one with the same profile and target first, and read it: its `shared-key`, with `save-if: false`.
2. Time the job with and without it: each step's time is on the run's page.
3. Add its size to the total above. That stays under 8.5 GB, so that a new copy fits beside the old one.
4. Save it in `rust-cache.yml`, never on a pull request, and give it its row here.
