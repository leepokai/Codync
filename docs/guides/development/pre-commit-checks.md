---
description: Read when you set up the git hooks, when a hook refuses a commit or push, or when you ask what CI runs on a pull request and why.
---

# Pre-commit checks, and what CI runs

## Pre-commit checks

Enable the repository's pre-commit hook once per checkout:

```sh
git config core.hooksPath .githooks
```

The same setting turns on `pre-push`, which refuses a push to an open pull request's branch while its gate still waits on a check or reviewer, so a round's fixes go up together ([one push a round](../pr-loops.md#one-push-a-round)), and, on a Mac, a push that changes Rust only macOS runs before `python3 tools/host-tests.py` passed on it ([macOS' own Rust tests](../pr-loops.md#macos-own-rust-tests-before-a-push)), and `post-checkout`, which seeds each new worktree's Rust builds copy-on-write from the warmest checkout ([build cache](../build-cache.md)).

A commit takes seconds. The hook runs `tools/repo-lint.mjs --staged` (the repository rules, on the files the commit
changes as the index holds them, invisible or bidi Unicode and secret files such as `.env` or private keys among
them; a commit that changes a phone app or an interface catalog also has [the texts](../localization.md#what-is-checked) of the
whole app read; on a branch of 1,000 changed lines of code or more it also prints [how many it has](../after-code-change/splitting.md#when-you-hear-about-it),
which refuses nothing), `tools/check-pins.py --offline --staged` when the commit changes `apps/project.yml`, a `Package.swift`,
a `Package.resolved` or `tools/swift-plugins.json` (the Swift pins agree, read from the staged copies: [Swift packages](../dependency-updates.md#swift-packages-in-appsprojectyml))
and, when the commit changes Rust under `host/`, `cargo fmt --all --check` there (on the files as they are on
disk). On a Mac, a commit that changes iPhone Swift is held against [the iPhone's UI rules](../clean-code/lint-rules.md#the-iphones-ui-rules)
as it is staged (about a second; the first run downloads SwiftLint, 12 MB); a computer that can't run them says so and goes on, since CI checks
every pull request. Then the [security scanners](../security-check.md#tools) on the staged changes only: `gitleaks` on the staged
lines (tens of milliseconds), and `actionlint` and `zizmor` when a workflow is staged (under a second). A scanner
that isn't installed is skipped with a warning naming its `brew install`, since CI's *Security scan* runs it on the
pull request anyway; install them once (`brew install gitleaks actionlint zizmor`). `commit-msg` checks the message against
[the commit rules](../../../AGENTS.md#issues-commits-and-pull-requests) (`tools/commit-msg.mjs`). `pre-push` refuses images and videos outside the
asset folders, on any branch, in about a tenth of a second ([screenshots](../after-code-change.md#screenshots)).

Everything else runs in CI on the pull request into `dev`: clippy, tests and builds. Locally, run only the tests of
what you're changing. Each part has its workflow in `.github/workflows/`, picked by the paths the PR touches:
`host.yml`, `release-desktop.yml` (desktop typecheck, lint and tests, the [interface catalogs'](../localization.md#what-is-checked) among them), `android.yml`,
`android-e2e.yml` (the Android instrumented suite and every Maestro flow on emulators), `cloud.yml` (cloud, relay, private-relay, discord), `screen-linux.yml`,
`screen-macos.yml`, `speech-macos.yml`, `desktop-e2e.yml` (on Linux for a PR into `dev`, and on Windows when it touches Windows: [Windows in CI](../test-stack/desktop.md#windows-in-ci)); on a PR into `dev`, `android-e2e.yml`, `desktop-e2e.yml`, `agent-upstream.yml` and `host.yml`'s whole test suite (its lint, formatting and clippy, also [for Windows](../test-stack/host-tests.md#windows-errors-on-every-push), and [the tests of what changed](../test-stack/host-tests.md#what-runs-and-when) run on every push) run only on its [final run](../pr-loops.md#the-outer-loop-final-gate), once its reviews are settled; `macos-tool-tests.yml` (the worktree seeding hook and the dev leftovers cleanup), the macOS-only ones on the release PR into `main` alone ([macOS only on release PRs](../test-stack/ci-jobs.md#macos-only-on-release-pull-requests)); `repo-lint.yml`,
`tool-tests.yml` (every `tools/` self-check, the agent workflows' included, ShellCheck on the git hooks, the user
manual, the website's [ESLint](../clean-code/lint-rules.md) when `web/` changes outside the manual's pages, and on a PR into `main` the [length of the store notes](phone-releases.md#store-notes)) and `security.yml` (the [security scanners](../security-check.md#tools) on what the PR adds) run on every PR, and `prove.yml` on a `fix:` PR into `dev` ([the Prove check](../test-stack/ci-jobs.md#the-prove-check)). `ios-lint.yml` holds iPhone Swift against its UI rules, on Linux. The iPhone's macOS jobs, `kit.yml` (the same rules, the [package plugin check](../dependency-updates.md#package-plugins) and the Kit tests) and `ios-e2e.yml` (every
Maestro flow on 5 simulators, the reconnect test), run only on the release PR into `main`, where `tools/pr-gate.py`
requires them, and every night ([phones in CI](../test-stack/phones-in-ci.md), [why not on a PR into `dev`](../test-stack/ci-jobs.md#accepted-the-iphones-unit-tests-dont-hold-a-pull-request-into-dev)). `host.yml` and `release-desktop.yml` also run for changes to the interface catalogs
(`apps/ios/Kit/Sources/CodyncKit/Resources/Languages/`) and What's new announcements
(`apps/ios/Kit/Sources/CodyncUI/Resources/Announcements/`), and `release-desktop.yml` and `desktop-e2e.yml` for the
[artifact page script](../../features/artifacts/page-script.md).

CI on a pull request: the host runs `cargo nextest run` with retries (a test that passes only on a
retry shows as FLAKY), iOS Kit retries a failing test up to twice (in the same process, and with Xcode
26 the whole test bundle with it, so a test clears what its stubs keep in statics before it starts; a
name under *Failing tests* that the result summary doesn't count passed at first and failed only when
repeated), Android builds the minified release
APK only after a change lands on `dev` or `main`, and the desktop installers are built only when a PR
touches what they're made from (`src/main`, `src/preload`, `src/shared`, build config, tools,
resources, dependencies, `apps/shared/Config`, `apps/screen-macos`, `packaging/`) or targets `main`; every desktop PR still typechecks, tests and builds. A PR into `dev` runs no macOS job: the macOS ones wait for the release PR into `main` ([macOS only on release pull requests](../test-stack/ci-jobs.md#macos-only-on-release-pull-requests)).
Pull requests only restore the Rust caches (the host tests, the desktop e2e host): `rust-cache.yml`
saves them on `dev` when `host/Cargo.lock`, a `Cargo.toml` or the toolchain changes, so every PR into `dev`
starts from `dev`'s dependencies instead of filling the repository's 10 GB cache limit with its own copy
(rust-cache saves nothing while its key exists; after GitHub evicts a cache unread for 7 days,
`gh workflow run rust-cache.yml --ref dev` saves it again). A release PR into `main` can't read
`dev`'s: it reads the host tests' cache `rust-cache.yml` saves on `main` too, and the desktop e2e host the
nightly run saves there. The desktop e2e builds its host once
and runs the specs in two shards ([in CI](../test-stack/desktop.md#desktop-e2e-in-ci)). Superseded runs of the same PR are cancelled.

CI doesn't use sccache. Measured against rust-cache restored from `dev` (PR #759, December 2026), sccache on
the GitHub Actions cache (`SCCACHE_GHA_ENABLED`, `RUSTC_WRAPPER=sccache`) was slower on every build of the re-run
after one fill run, which the cache service's write rate limit had left about half filled: the host tests' clippy
and test build 490 s against 178 s on Ubuntu and 627 s against 412 s on Windows, the desktop e2e host 626 s
against 351 s on macOS, at 45–58% hit rates (31–72% with rust-cache as well). `codync-host` and its integration
tests are binaries, which sccache never caches, so it could only stand in for the dependencies rust-cache already
restores in one download; each crate is its own cache entry instead (about 850–1,850 compiles per job, hundreds of
writes per job refused by the rate limit, about 2,500 entries left after two runs in the repository's 10 GB), and
setting `RUSTC_WRAPPER` changes rust-cache's key, so the two don't combine without saving `dev`'s caches with
sccache on too. CI sets no wrapper, so a local sccache (`RUSTC_WRAPPER` in your own shell or
`~/.cargo/config.toml`) is untouched by it; locally sccache serves the third-party crates as is, and the workspace
crates compile incrementally and miss it, which turning off costs more than it saves
([build cache](../build-cache.md#why-workspace-crates-miss-sccache)).
