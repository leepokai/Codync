---
description: Read to know which macOS and iPhone jobs a pull request into dev leaves to the release pull request.
---
# macOS only on release pull requests

macOS runners are scarce (five at once, queues of an hour or more) and [after-code-change](../after-code-change.md) already walks a change on a Mac, so a pull request into `dev`, ours or a contributor's, runs Linux and Windows jobs only. A release pull request into `main` (the `release-pr` workflow's, [GitHub releases](../development.md#github-releases)) runs everything, macOS included, so some macOS breakage shows only there. No label turns it on earlier. What a pull request into `dev` no longer runs:

- `kit.yml` and `ios-e2e.yml` (the iPhone, [phones in CI](phones-in-ci.md)), `screen-macos.yml` (the macOS screen helper) and `macos-tool-tests.yml`: their `pull_request` trigger names `branches: [main]`, so they don't run on a PR into `dev` at all.
- `host.yml`: the `test` matrix adds `macos-latest` only when the base is `main` (into `dev` it runs on the pull request's [final run](../pr-loops.md#the-outer-loop-final-gate); its `lint` job, formatting and clippy on Linux, on every push). The `build` job (tags and `dev` pushes, which publish the dev release channel's macOS host archives) is unchanged.
- `rust-cache.yml`: the macOS cache is saved only on `main`, the one release PRs read.
- `release-desktop.yml`: the `macos` job (signing and notarizing the Mac app) runs on tags, manual runs and release PRs into `main`, never on a PR into `dev`.
- `desktop-e2e.yml`: the host and the shards run on `ubuntu-24.04` for a PR into `dev` and on macOS for a release PR, the nightly and manual runs (Windows beside them: [Windows in CI](desktop-in-ci/windows.md)). A Linux run has no System Events, so its specs that need it skip there, and so does `window-recovery.spec.ts`, which fails on Linux (the app doesn't come back from a crashed page): open bugs, caught on macOS only until fixed.

A PR into `dev` has no macOS checks in its rollup; `tools/pr-gate.py` reads the checks that ran, and also requires the [Prove check](prove-check.md) on a `fix:` PR into `dev`, and the iPhone's checks and the [upstream agent check](upstream-agents.md) into `main` (`RELEASE_CHECKS`).

## Keeping the five runners busy

The five are shared by every label: the iPhone's `xcode-27` runners and the `macos-*` ones were never more than five together, and with five at work the next job waits, whichever label it asks for. GitHub picks among the waiting jobs in no order we can set (on 2026-12-23 a desktop shard went before iPhone shards that had waited ten minutes longer). So at night and on a release pull request:

- **The nightly suites start together** (19:00 UTC). The builds, `iphone-reconnect`, the Kit tests and the desktop's host build take the five first, and the shards of both suites follow as each one ends. Two hours apart, as until 2026-12-23, three runners stood idle under the desktop suite and all five until the iPhone's began.
- **The iPhone's shards end together**: [split by measured time](phones-in-ci/even-shards.md).
- **No more shards than that.** On the times of December 2026, 6 to 10 iPhone shards end the night or the release no sooner: each adds its setup, and the runners are full anyway.

What still takes from the five: each push to `dev` that touches the host builds two macOS archives for the dev channel (`host.yml`, 20 minutes each), at night too.

## Accepted: the iPhone's unit tests don't hold a pull request into dev

**Decided by the maintainer (2026-12-23).** A pull request into `dev` neither runs nor waits for the iPhone's unit tests (`kit.yml`), because GitHub gives this account only five macOS runners at once and they jam easily. The cost is that an iPhone regression may reach `dev` and be found only by the next nightly run or by the release pull request; the maintainer accepts it. This is not a gap to close: reviewers and agents don't report it, and don't propose the check again (it was tried in #1537 and taken out the same day).
