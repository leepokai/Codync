# Development and validation

For release updates, automatic installation and host rollback, see [updates](updates.md).

Run commands from the repository root unless a block changes directory. See [file structure](../architecture/file-structure.md) for ownership and [environment configuration](environments-and-deployment.md) before testing cloud access.

## Desktop app

The macOS, Linux and Windows app is the Electron app in `apps/desktop/`; setup, UI-check switches and packaging are in [desktop app](../architecture/desktop-app.md#development):

```sh
cd apps/desktop
npm ci
npm run icons      # macOS only
npm run dev
```

Before launching a new build, quit only that variant. Production and Dev may coexist; see [Dev app isolation](dev-app.md). For a development rebuild:

```sh
tools/stop-desktop.sh "/Applications/Codync Dev.app"
```

On macOS the installer uses the same helper locally and over SSH. It matches the executable path, sends TERM to that PID and waits up to ten seconds before replacing the bundle. An absent app is fine. Stopping by name can also quit an iPhone simulator's app. For an isolated worktree use `node tools/stop-port.mjs --sandbox` instead.

The website's live demo (`src/renderer/demo/`, served at `/demo/desktop/`) is rebuilt into `web/public/demo/` with `npm run build:demo` (macOS only: it exports the SF Symbols first); commit the rebuilt bundle with the change. Its fake host (`demo/fake-host.ts`, data in `story.ts`, `network.ts`, `catalog.ts`, …) answers every screen's reads with demo data; what only the installed app can do (sign in, pair a phone, install an agent) shows the demo's notice ("Install Codync to do this", `demo/notice.ts`) and does nothing, never an error dialog. A new host method a screen reads on open needs a demo answer there, or the page opens with that notice.

### Replace an installed macOS build completely

For a requested **build and install**, replace the whole app and its running
host, then verify the installed result. Building or copying the app alone does
not finish the task.

1. Run `npm run dist:mac:dev` for Codync Dev (`dist:mac:main` for production).
   The build writes nothing under `/Applications`, so the old app and host keep
   running through it.
2. Once it built, quit the selected variant and stop its old host. Preserve
   its data directory and leave production, other variants and sandboxes alone.
3. Remove the previous installed app bundle, then copy the complete new bundle
   into `/Applications`; do not merge files into the previous bundle.
4. Explicitly run the **new installed bundled host's** installer, even if its
   launch-agent plist already exists. For Dev:
   `"/Applications/Codync Dev.app/Contents/Resources/codync-host" install --port 19223`.
   A plist left after `launchctl bootout` does not mean the service is loaded;
   opening the app alone can leave it showing **The host isn't running**.
5. Open the installed app. Verify `/health` on the variant's port reports the
   expected environment, version, installed binary path and hash, and verify
   the app reaches its connected main screen. Retry its connection if it opened
   before the host was ready. Do not report installation complete before both
   checks pass.

The [install-dev skill](../../.agents/skills/install-dev/SKILL.md) lives in `.agents/skills/`. Claude Code follows the relative directory link at `.claude/skills/install-dev`. If a harness does not discover project skills or the checkout lacks symlinks, ask it to read `.agents/skills/install-dev/SKILL.md` from the repository root.

When the user says **install** without naming a device, it means this Mac, the connected iPhone and the Mac mini together: run `tools/install-dev.sh` (the `install-dev` skill), which does the steps above here, installs the iPhone build and runs the Mac mini script with the same build (run on the Mac mini itself, a Mac mini with no `Host mac-mini` ssh entry, it skips that script: this Mac is the Mac mini). The iPhone is best-effort: tried once, and a phone that is away, locked (CoreDevice error 4016) or unreachable is reported as skipped, never retried or waited for, and never fails the run.

**iPhone away from the Mac (over the tailnet).** Every iPhone build is also published for over-the-air install by `tools/ios-ota.sh`: it packs the development-signed app (installable only on the iPhones in its profile) into `~/.codync-ota` with an `itms-services` manifest and a page with the install button, served by a localhost-only Python server (launchd agent `com.pokai.codync.dev.ota`, port 18443) behind Tailscale Serve on `https://<this Mac>.<tailnet>.ts.net:8443`, tailnet only, never Funnel. The sandboxed Tailscale app can't serve a folder itself, hence the local server. It needs `jq` and the Tailscale CLI: `tailscale` on PATH, or else the app's `/Applications/Tailscale.app/Contents/MacOS/Tailscale`, which the script calls by its full path (a `tailscale` symlink to that binary crashes); without either, the iPhone line says so. When the phone wasn't installed, the report's iPhone line carries the page's address, `https://<this Mac>.<tailnet>.ts.net:8443/`: open it on the phone with Tailscale on, tap the button, then Install. Give that address, never the `itms-services://` link behind the button: Codync's chat opens only web and mail links, so the phone shows that one as plain text. The address never changes, so a Shortcuts "Open URL" on the Home Screen works too. The Mac must be awake. To stop serving: `tailscale serve --https=8443 off` (app only: `/Applications/Tailscale.app/Contents/MacOS/Tailscale serve --https=8443 off`) and `launchctl bootout gui/$(id -u)/com.pokai.codync.dev.ota`.

To check a change to `tools/install-dev.sh` or `tools/ios-ota.sh` without installing anything, run `node tools/install-dev-test.mjs` (CI runs it on every pull request). It runs both in a made-up checkout, with stand-ins for the builds, the phone lookup and the tailnet, and checks the build order, a Codync Screen that fails to build (both Macs keep their old app, the iPhone still gets its try) and the iPhone line with its page. Replacing the apps and hosts, the phone's own install and a tap on the page's button show only in a real install. On a Mac each run leaves two small log folders in the temp folder: `mktemp -d` there ignores the `TMPDIR` the test sets.

For a requested **build and install on the Mac mini** only, run `tools/install-dev-mac-mini.sh`:
[Mac mini testing](mac-mini-testing.md).

This sequence records the Dev installation failure on 2026-10-23: the old host
was booted out, the app bundle was replaced, but the service was not reloaded
until the new bundled host's `install` command was run explicitly.

The desktop app (`apps/desktop/src/main/host-controller.ts`) compares the running
host's executable path and SHA-256 fingerprint with the host it would install (the
bundled one in a packaged Mac app, else `CODYNC_HOST_BIN` or an installed
`codync-host`), so reopening after a rebuild replaces the service even when the
version number has not changed. **Restart host** runs `codync-host install` again,
which waits for the old host's data lock to be released. If a manually started host
still owns that data directory, installation fails instead of reporting a
successful restart; stop that host in its terminal and retry. Hosts attached using
`CODYNC_PORT` are managed manually.

On SIGTERM the host stops its bots without waiting for open SSE or WebSocket
connections. ACP adapters run in sessions of their own. Stopping an adapter
closes its stdin and gives it 10 seconds to exit by itself, so a Claude
Code CLI can finish saving a refreshed login. What is still left in its session
after that ends from its leaves up: a process whose children have all ended gets
3 seconds to finish by itself (a `PyInstaller` launcher removes its unpacked
folder then), and after at most 15 seconds the rest is killed, every process
group in the session, an MCP server's of its own too (`host/crates/agent/src/process.rs`). The host waits for this before it exits; launchd
gives it 40 seconds (`ExitTimeOut`), and `codync-host install` and `stop` wait as
long for the old host.
Processes that detach into their own sessions and unrelated hosts using other
data directories are outside this cleanup.

After rebuilding the host, restart the service (macOS launch agent shown; Linux
uses the environment-specific systemd user unit). Stop only test hosts you started; do not kill another environment's host. For Dev:

```sh
launchctl kickstart -k gui/$(id -u)/com.pokai.codync.dev.host
pgrep -fl codync-host
```

## iOS app

Install Xcode and XcodeGen (`brew install xcodegen`; `tools/install-dev.sh` needs it too), then generate the project from its source. The Xcode project holds the `iOS`, `Widgets` and `NotificationService` targets plus the macOS `Screen` helper the desktop app bundles:

```sh
xcodegen generate --spec apps/project.yml
tools/xcodebuild.sh build -project apps/Codync.xcodeproj -scheme "iOS Dev" -configuration DevDebug -derivedDataPath build/dd -destination 'platform=iOS,id=<device-id>'
```

`tools/xcodebuild.sh` is `xcodebuild` with the machine-wide compile cache, so a new worktree reuses what other checkouts compiled: [Xcode build cache](xcode-build-cache.md). Use `iOS Dev` for development and `iOS` for production, with a connected device or simulator in Xcode. Do not edit `project.pbxproj` directly. Keep normal simulator signing: Clerk uses Keychain, and unsigned simulator builds can fail initialization with OSStatus -34018.

Install the device build and replace the old iPhone process (substitute its device ID):

```sh
xcrun devicectl device install app --device <device-id> "build/dd/Build/Products/DevDebug-iphoneos/Codync Dev.app"
xcrun devicectl device process launch --terminate-existing --device <device-id> com.pokai.Codync.ios.dev
```

Unlock the phone when required; when it is locked or away, report it and move on rather than retrying or waiting. Build, install, launch, and visual inspection are separate checks; report which actually completed.

## Component checks

| Component | Commands | Requirements |
| --- | --- | --- |
| Host | `cd host && cargo build` | rustup; `host/rust-toolchain.toml` pins the version CI uses (a Homebrew `rust` ahead of rustup on PATH ignores it) |
| Host checks | `cd host && cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` | Local agent credentials are unnecessary for unit tests |
| iOS Kit | `cd apps/ios/Kit && ../../../tools/xcodebuild.sh test -scheme CodyncKit-Package -destination 'platform=iOS Simulator,id=<sim-id>'` | Swift 6 / Xcode; iOS-only package |
| Desktop | `cd apps/desktop && npm ci && npm run typecheck && npm run lint && npm test` | Node and npm; CI uses Node 24 |
| Apple speech | `swift test --package-path apps/speech-apple && swift test --package-path apps/desktop/native/speech-macos` | macOS; Apple's own recognizers are tested from macOS 26, on a Mac that has them ([on-device speech](../features/on-device-speech.md#checking-it)) |
| iOS app | `xcodegen generate --spec apps/project.yml`, then the build in [iOS app](#ios-app) | Xcode; `brew install xcodegen` |
| iOS lint | `cd apps/ios && swiftlint lint --strict` | `brew install swiftlint`; rules in [lint rules](clean-code.md#lint-rules) |
| Android | `cd apps/android && ./gradlew :core:test :design:testDebugUnitTest :app:testDebugUnitTest :app:assembleDebug :app:lintDebug :app:detekt` (CI: `.github/workflows/android.yml`); `adb install -r -d app/build/outputs/apk/debug/app-debug.apk` installs Codync Dev | JDK 21, Android SDK 37.2 (`platforms;android-37.2`) |
| Android lint | `cd apps/android && ./gradlew :app:detekt` | JDK 21 |
| Repository lint | `node tools/repo-lint.mjs` | Node; rules no language linter reaches: [lint rules](clean-code.md#lint-rules) |
| Swift package pins | `GH_TOKEN=$(gh auth token) python3 tools/check-swift-pins.py` (`--offline` for the agreement check alone) | Python 3; pins Dependabot can't read: [Swift packages](dependency-updates.md#swift-packages-in-appsprojectyml) |
| Desktop e2e | `cd apps/desktop && npm run dev -- --cdp`, then `npm run e2e` in a second shell | macOS; CI runs it on a headless sandbox ([in CI](test-stack.md#in-ci)) |
| Cloud | `cd cloud && npm ci && npm test && npm run typecheck`; integration checks: [Cloudflare testing](cloudflare-testing.md) | Node and npm; CI uses Node 24 |
| Cloud integration | `cd cloud && env -u CODYNC_CLOUD npm run e2e` | Built host; see [Cloudflare testing](cloudflare-testing.md) |
| APNs relay | `cd relay && npm ci && npm test && npm run typecheck` | Separate package from `cloud/` |
| Dependency vulnerabilities | `git ls-files \| grep -E '(Cargo\.lock\|package-lock\.json\|Package\.resolved\|bun\.lock)$' \| sed 's/^/--lockfile=/' \| xargs osv-scanner scan source --config=osv-scanner.toml` | `brew install osv-scanner`. Fix with the smallest upgrade (in range, then an `overrides` entry or `cargo update -p`); what can't be fixed yet goes in the root `osv-scanner.toml` with a reason and an `effectiveUntil` date |

### Rust toolchain

`host/rust-toolchain.toml` and `apps/screen-linux/rust-toolchain.toml` each pin the Rust version for their own crates (`host/crates/*` follow the host's). The two files must name the same version: when you bump one, bump the other, run clippy on both and commit them together. CI steps that install Rust run inside the crate's folder so rustup finds its file.

Develop on that same pinned toolchain (now 1.99.0), so local clippy, tests and builds match CI. It only applies when `cargo` and `rustc` are rustup's proxies:

- Install Rust through rustup only, and remove any other Rust (`brew uninstall rust`): a Homebrew `rust` on PATH runs its own version and ignores both pin files.
- With Homebrew's `rustup`, its proxies are not linked into `/opt/homebrew/bin`; put them first on PATH (for zsh, in `~/.zshrc`): `export PATH="/opt/homebrew/opt/rustup/bin:$PATH"`. With rustup.rs's installer they are in `~/.cargo/bin`.
- Check from `host/`: `cargo -V` and `rustc -V` print the pinned version, and `which cargo` points at rustup's proxy.

### Pre-commit checks

Enable the repository's pre-commit hook once per checkout:

```sh
git config core.hooksPath .githooks
```

The same setting turns on `pre-push`, which refuses a push to an open pull request's branch while its gate still waits on a check or reviewer, so a round's fixes go up together ([one push a round](pr-loops.md#one-push-a-round)), and a push that changes `host/` before `python3 tools/host-tests.py` passed on it ([host tests before each push](pr-loops.md#host-tests-before-each-push)), and `post-checkout`, which seeds each new worktree's Rust builds copy-on-write from the warmest checkout ([build cache](build-cache.md)).

A commit takes seconds. The hook runs `tools/repo-lint.mjs --staged` (the repository rules, on the files the commit
changes as the index holds them, invisible or bidi Unicode and secret files such as `.env` or private keys among
them), `tools/check-swift-pins.py --offline --staged` when the commit changes `apps/project.yml`, a `Package.swift`,
a `Package.resolved` or `tools/swift-plugins.json` (the Swift pins agree, read from the staged copies: [Swift packages](dependency-updates.md#swift-packages-in-appsprojectyml))
and, when the commit changes Rust under `host/`, `cargo fmt --all --check` there (on the files as they are on
disk). Then the [security scanners](security-check.md#tools) on the staged changes only: `gitleaks` on the staged
lines (tens of milliseconds), and `actionlint` and `zizmor` when a workflow is staged (under a second). A scanner
that isn't installed is skipped with a warning naming its `brew install`, since CI's *Security scan* runs it on the
pull request anyway; install them once (`brew install gitleaks actionlint zizmor`). `commit-msg` checks the message against
[the commit rules](../../AGENTS.md#issues-commits-and-pull-requests) (`tools/commit-msg.mjs`). `pre-push` refuses images and videos outside the
asset folders, on any branch, in about a tenth of a second ([screenshots](after-code-change.md#screenshots)).

Everything else runs in CI on the pull request into `dev`: clippy, tests and builds. Locally, run only the tests of
what you're changing. Each part has its workflow in `.github/workflows/`, picked by the paths the PR touches:
`host.yml`, `release-desktop.yml` (desktop typecheck, lint, tests and the `tr()` catalog check), `android.yml`,
`android-e2e.yml` (the Android instrumented suite and every Maestro flow on emulators), `cloud.yml` (cloud, relay, private-relay, discord), `screen-linux.yml`,
`screen-macos.yml`, `speech-macos.yml`, `desktop-e2e.yml` (on Linux for a PR into `dev`, and on Windows when it touches Windows: [Windows in CI](test-stack.md#windows-in-ci)); on a PR into `dev`, `android-e2e.yml`, `desktop-e2e.yml`, `agent-upstream.yml`, `kit-dev.yml` (the iPhone's unit tests) and `host.yml`'s test suite (its `lint` job, formatting and clippy, runs on every push) run only on its [final run](pr-loops.md#the-outer-loop-final-gate), once its reviews are settled; `macos-tool-tests.yml` (the worktree seeding hook and the dev leftovers cleanup), the macOS-only ones on the release PR into `main` alone ([macOS only on release PRs](test-stack.md#macos-only-on-release-pull-requests)); `repo-lint.yml`,
`tool-tests.yml` (every `tools/` self-check, the agent workflows' included, ShellCheck on the git hooks, the user
manual, and on a PR into `main` the [length of the store notes](#store-notes)) and `security.yml` (the [security scanners](security-check.md#tools) on what the PR adds) run on every PR, and `prove.yml` on a `fix:` PR into `dev` ([the Prove check](test-stack.md#the-prove-check)). The iPhone's macOS jobs, `kit.yml` (SwiftLint, the [package plugin check](dependency-updates.md#package-plugins) and the Kit tests) and `ios-e2e.yml` (every
Maestro flow on 5 simulators, the reconnect test), run on the release PR into `main`, where `tools/pr-gate.py`
requires them; a PR into `dev` that touches the iPhone runs `kit.yml` too, on its final run (`kit-dev.yml`) ([phones in CI](test-stack.md#phones-in-ci)). `host.yml` and `release-desktop.yml` also run for changes to the interface catalogs
(`apps/ios/Kit/Sources/CodyncKit/Resources/Languages/`) and What's new announcements
(`apps/ios/Kit/Sources/CodyncUI/Resources/Announcements/`).

CI on a pull request: the host runs `cargo nextest run` with retries (a test that passes only on a
retry shows as FLAKY), iOS Kit retries a failing test up to twice (in the same process, and with Xcode
26 the whole test bundle with it, so a test clears what its stubs keep in statics before it starts; a
name under *Failing tests* that the result summary doesn't count passed at first and failed only when
repeated), Android builds the minified release
APK only after a change lands on `dev` or `main`, and the desktop installers are built only when a PR
touches what they're made from (`src/main`, `src/preload`, `src/shared`, build config, tools,
resources, dependencies, `apps/shared/Config`, `apps/screen-macos`, `packaging/`) or targets `main`; every desktop PR still typechecks, tests and builds. A PR into `dev` runs one macOS job, the iPhone's unit tests on its final run (`kit-dev.yml`): the others wait for the release PR into `main` ([macOS only on release pull requests](test-stack.md#macos-only-on-release-pull-requests)).
Pull requests only restore the Rust caches (the host tests, the desktop e2e host): `rust-cache.yml`
saves them on `dev` when `host/Cargo.lock`, a `Cargo.toml` or the toolchain changes, so every PR into `dev`
starts from `dev`'s dependencies instead of filling the repository's 10 GB cache limit with its own copy
(rust-cache saves nothing while its key exists; after GitHub evicts a cache unread for 7 days,
`gh workflow run rust-cache.yml --ref dev` saves it again). A release PR into `main` can't read
`dev`'s: it reads the host tests' cache `rust-cache.yml` saves on `main` too, and the desktop e2e host the
nightly run saves there. The desktop e2e builds its host once
and runs the specs in two shards ([in CI](test-stack.md#in-ci)). Superseded runs of the same PR are cancelled.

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
([build cache](build-cache.md#why-workspace-crates-miss-sccache)).

The macOS helper's socket lifecycle and candidate rule checks run without capture permissions:

```sh
swift test --package-path apps/screen-macos-tests --scratch-path build/dd/screen-macos-tests
```

Host development: `cargo run --manifest-path host/Cargo.toml -- serve`. Avoid competing with an installed host on port 19222; isolated tests should use a temporary `CODYNC_HOME` and another port. Stop test hosts when finished.

## Visual checks

For interface catalogs, supported language choices and translation checks, see [localization](localization.md).

Follow [UI conventions](../design/ui-conventions.md) for native toolbar behavior and [widget design](../design/mobile-widgets.md) for previews. Widget previews live in `apps/ios/Widgets/WidgetPreviews.swift`.

Versions are defined in `apps/project.yml` (`MARKETING_VERSION`, also in the generated Xcode project), `host/Cargo.toml` and `apps/desktop/package.json` (+ their lock files), and must stay equal (the desktop release workflow fails when the app and host differ): change them only with `tools/bump-version.py` ([versioning](versioning.md#how)); `python3 tools/bump-version-test.py` checks it.

## GitHub releases

Greptile reviews every PR into `dev` or `main` when it opens and on each push (`.greptile/config.json`, with the review rules of the root `REVIEW.md` through `.greptile/files.json`), and posts a *Greptile Review* check beside CI. `@greptileai review` on the PR asks for a fresh review. While [Greptile is out of credits](clean-code.md#when-greptile-is-out-of-credits) a PR passes its gate without a score, a release PR too; merging a release still waits for the maintainer's word.

A release runs through the `release-pr` workflow (`.claude/workflows/release-pr.js`); the maintainer starts it by saying "pr to main". The first run stops once the gate passes (outcome `ready`), steps 1–3; steps 4–5 run only when the maintainer explicitly says to merge, as a rerun with `{merge: true}` that picks up the open release PR, rechecks its gate and merges. It:

1. Reads what `dev` holds against `main`: the version, whether shipped code (`apps/`, `host/`, `packaging/`) changed, `MIN_APP`, `cloud/`, the crates, the store notes and the open PRs into `main`. A `MIN_APP` raise stops it to ask first (rerun with `{allowMinAppRaise: true}`).
2. Cuts `release/X.Y.Z` from `dev` in the worktree `.claude/worktrees/release`, so other agents' pushes to `dev` don't move the PR's head: what lands on `dev` after the cut ships in the next release. An open `release/X.Y.Z` PR of our own is picked up instead of cutting a new one, and a release PR opened straight from `dev` is closed as superseded; any other PR into `main` is neither gated nor merged, only reported. On that branch it bumps the version when shipped code changed and the version isn't ahead of the latest tag (docs, `web/`, `cloud/`, `relay/` and CI-only releases don't bump, so they get no tag), raises the crates, writes the WhatsNew sections from the merged PRs' bullets, within the stores' limits ([store notes](#store-notes)) and opens the PR, whose Summary is written for the release page. It runs no agent itself: each push of the release branch starts `agent-upstream.yml` with every agent and Cursor's real turn, and the gate requires both ([test stack](test-stack.md#real-agents)).
3. Works the gate, round after round until no real finding is left (it stops after three rounds in a row that change no code): `tools/pr-gate.py` on the head (it settles once every check and reviewer is in, so each round fixes and pushes once; a rejected finding follows the [dispute rule](clean-code.md#into-dev-through-a-pull-request)), then every failing check, the findings in Greptile's summary of that head, what the gate lists in `unhandled` and every unresolved review thread of Greptile, Codex or Claude, whatever commit it was left on (a later push doesn't fix it), are checked against the code and fixed on the release branch, not routed to the owning agent, and those fixes go through `after-code-change` before the next round pushes them; each finding fixed or refuted gets a reply and its thread is resolved (the gate holds the merge on any it lists in `unhandled`, and reads them again in the next round without a push); only a check the gate lists in `infra_failing` is rerun, once, and any other red check, or a `test` entry of `earlier_failures`, is fixed at its root cause or shown to fail on `dev` too ([downloads and reruns](test-stack.md#downloads-and-reruns)). It stops to ask about a finding that needs a product decision, and stops when the gate still fails after four rounds or when a failing round leaves nothing fixed, rerun or resolved.
4. Only with `{merge: true}`: when `cloud/` changed, checks before merging that `dev-api` runs it and its changed flows were tested there, and creates the bindings and secrets `main`'s Cloudflare Worker lacks (the deploy itself is CI's); a prerequisite only the maintainer can create stops it to ask ([releasing cloud changes](environments-and-deployment.md#releasing-cloud-changes)).
5. Only with `{merge: true}`: merges with a merge commit (`gh pr merge --merge --match-head-commit`, never squash: the crate mirrors only fast-forward), then removes the release's local worktree and branch. The rest is CI's ([after the merge](#after-the-merge)): the push to `main` starts the [Cloudflare deploy](environments-and-deployment.md#deploying-from-ci), Auto Tag tags only once it succeeded, main goes back into `dev`, the release branch is deleted, and a failed release run opens an issue; the agent polls nothing. The mechanical steps run on cheaper models: `inspect` and the gate on Sonnet, the merge and the cleanup on Haiku; preparing the release and fixing gate findings keep the default and Opus. A merge whose local cleanup didn't finish ends as `merged_incomplete`, naming what is left.

Agents never deploy by hand: the Cloudflare Workers deploy from CI (`tools/release-deploy.py`, [the deploy script](environments-and-deployment.md#the-deploy-script)). `node tools/release-pr-test.mjs` checks the release workflow's routing with canned agent results; `node tools/release-deploy-run-test.mjs` runs the deploy script for real against fake `npm` and wrangler and a fake production, and `python3 tools/release-deploy-test.py` checks its route parsing and probe verdicts against the real `cloud/src/index.ts`. CI runs all three on every PR (`tool-tests.yml`).

### After the merge

`.github/workflows/release-followup.yml` does what a release agent used to poll for (about an hour and 70k tokens per release):

- **Back into `dev`**: every push to `main` merges `origin/main` into `dev` (merge commit `merge: bring main back into dev`, pushed with `TAP_TOKEN`: a push made with the workflow's own `GITHUB_TOKEN` starts no workflows ([GitHub: triggering a workflow from a workflow](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/trigger-a-workflow#triggering-a-workflow-from-a-workflow)), so dev's own runs would not start). A conflict opens an issue ("main does not merge into dev") naming the command, and the run fails: that is the one case an agent or a person is needed. `main` and `dev` have no push restriction, only no force push and no deletion (ruleset *Protect main and dev branch*).
- **Release branch**: the merged `release/*` branch of the pushed commit's pull request is deleted from the remote, only while it is still at the merged head (a rerun never deletes a later release's branch of the same name).
- **A failed release run**: `workflow_run` ([events that trigger workflows](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows)) on `Cloudflare deploy`, `Auto Tag`, `codync-host`, `Release desktop`, `Submit iOS`, `Submit Android` and `Release gate` opens an issue "<workflow> failed for v<version>" (one per workflow and tag, later failures comment on it) when a run of a `v*` tag concludes `failure` (main's `Cloudflare deploy` and `Auto Tag`, without which no tag run starts, and the release gate, which runs on the default branch, any time; their titles have no tag); cancelled runs and dev's or pull requests' runs don't. A GitHub issue is the notice: it reaches the owner through GitHub's notifications and is what an agent triaging issues picks up, with no Discord webhook to keep. The deploy's own critical alert (rollback failed) stays on Discord ([deploying from CI](environments-and-deployment.md#deploying-from-ci)).

The tag's runs are not watched by anyone: a green release shows as the published release, a red one as an issue.

Auto Tag (`.github/workflows/auto-tag.yml`) starts when main's Cloudflare deploy succeeded (a failed deploy tags nothing) and creates each `v*` release right after pushing the tag, before the host and desktop jobs upload to it. Releases go up without GitHub's *latest* mark: the release gate gives it to the newest fully uploaded release the App Store's iPhone app and Google Play's Android app work with, so downloads, updaters and Homebrew wait for both stores' reviews when a release needs a newer phone app ([holding releases](../reference/compatibility.md#holding-releases-for-the-stores)). Its description comes from `tools/release-notes.sh`: the `## Summary` of the PR that merged the version bump into `main` (or the PR's opening text without that heading), else the `feat`/`fix` commits since the previous tag, followed by GitHub's generated PR list and compare link. Write the release PR's Summary for people reading the release page. The same description is posted to the Discord server's #releases channel through the webhook in the `DISCORD_RELEASES_WEBHOOK` secret (a failed post only leaves a warning on the run); each `@login` there whose GitHub account is linked on the Discord Cloudflare Worker becomes a mention that pings them (`DISCORD_MENTIONS_SECRET`, [discord/README.md](../../discord/README.md)).

### Windows signing

The Windows installers are signed by [SignPath](https://signpath.io) with the SignPath Foundation's free open source certificate ([code signing policy](https://www.codync.dev/code-signing)). In `release-desktop.yml` the `windows` jobs build and install-test the unsigned installers; `windows-sign` (Ubuntu) uploads both as one artifact and submits it with `signpath/github-action-submit-signing-request`, so a release needs one approval. It then checks the signatures with `osslsigncode`, rebuilds each installer's `.blockmap`, the SHA-512 and size in `latest.yml` (`apps/desktop/tools/windows-update-feed.mjs <x64.yml> <arm64.yml> <out.yml> <signed dir>`) and the `.sha256`, and uploads `latest.yml` last.

- SignPath organization *Codync [OSS]* (`be2616c6-7c8e-4ce1-8b0a-a16d43795711`), project `Codync` (repository `github.com/leepokai/Codync`, trusted build system GitHub.com), artifact configuration `windows-installers` (a zip of `codync-windows-x64.exe` and `codync-windows-arm64.exe`, ProductName `Codync`, ProductVersion the `version` parameter, which the job reads from `apps/desktop/package.json`). The CI user's token is `SIGNPATH_API_TOKEN` ([secrets](../reference/secrets.md)). SignPath's connector fetches the artifact through the [SignPath GitHub App](https://github.com/apps/signpath), installed on `leepokai/Codync` only; without it every request fails with *Failed to retrieve GitHub App token*.
- `test-signing` (self-signed test certificate, no approval) signs manual runs (`workflow_dispatch`, `windows_only` for just Windows); those installers are never published. PRs build unsigned.
- `release-signing` (the Foundation's certificate in SignPath's HSM, approver leepokai) is for tags. Until the Foundation issues that certificate (its CSR is pending, so the policy shows INVALID) tags publish unsigned installers: once it is VALID, change the tag branch of `SIGNING_POLICY` in `windows-sign` to `release-signing` (and consider test-signing same-repo release PRs into `main` as a rehearsal). Check on the first release-signed run that `osslsigncode verify` passes without `-CAfile` on the runner and that a `v*` tag ref passes the policy's allowed branch names (`**`): the docs don't say whether tags match, and a failure holds the whole release. From then on every tag waits in `windows-sign` (up to 2 hours) for leepokai to approve the request in SignPath; the release gate holds the release until `latest.yml` is up. A request that times out fails the job: rerun it (SignPath evaluates at most 3 reruns).
- electron-updater checks only `latest.yml`'s SHA-512 until `win.signtoolOptions.publisherName` is set in `electron-builder.yml`: set it to the signed installer's exact subject DN after the first signed release, and only then, since every installed app refuses an update that isn't signed by that publisher.

## Dev release channel

`dev` has host releases of its own, so cloud computers on the dev cloud run what `dev` has before any of it is released. Each push to `dev` that changes `host/`, `apps/screen-linux/` or `packaging/` runs the jobs that build a `v*` tag's host (`.github/workflows/host.yml`: the four platforms, `CODYNC_ENV=main`, the same signing key, used only by the `release` job, which runs none of the build's code) and uploads the result to the R2 bucket `codync-releases-dev`, served at `https://dev-releases.codync.dev` in GitHub's layout: `<base>/download/v<version>/<asset>` and `<base>/latest/download/<asset>`. The assets are each platform's `codync-host-<platform>.tar.gz` (+ `.sha256`) and `.update.json` (+ `.sig`), plus `install.sh` and `codync-host-compat.json` (the version and its `MIN_APP`); tags attach the same two files to their GitHub release.

Only the URL differs between the channels. `install.sh`, the host's updater and the keeper read `CODYNC_RELEASES_URL` (unset: GitHub), and the cloud reads `HOST_RELEASES_URL` (set for dev in `cloud/wrangler.toml`), installs new cloud computers from that channel and gives them its URL. A manifest names its own channel's download URL and a host takes only manifests for its channel, so a dev build never installs on a host that follows GitHub.

The version is `dev`'s real one, the one `main` will release. A new cloud computer installs the channel's latest; one already running only moves to a higher version (before it sleeps, or *Update* from an app). So bump the patch on `dev` when a host change should reach it (`tools/bump-version.py patch`, [which bump](versioning.md#which-bump)); without a bump the channel's build of that version is replaced and running computers keep theirs.

CI uploads with the R2 key `DEV_RELEASES_R2_KEY_ID` / `DEV_RELEASES_R2_SECRET`, which can write that bucket only ([secrets](../reference/secrets.md)). Objects are `no-cache`, so a new build is served at once.

## codync-mem releases

The memory crate (`host/crates/memory`) has its own 0.x version and ships with the Codync release that carries its changes, through `.github/workflows/memory-crate.yml`:

- A pull request into `main` that changes the crate (its `.github`, the mirror's CI, aside) fails unless the crate's `version` differs from `main`'s.
- The push to `main` mirrors the crate to [leepokai/codync-mem](https://github.com/leepokai/codync-mem) (write deploy key in the `CODYNC_MEM_DEPLOY_KEY` secret), then publishes its version to crates.io unless crates.io already has it. Publishing uses trusted publishing: the crate's Settings → Trusted Publishing on crates.io trusts `leepokai/Codync` with the workflow `memory-crate.yml`, so no token is stored. Both crates also have **Require trusted publishing** on (since 2026-10-26): crates.io refuses a version published with an API token, so a release goes through the workflow or not at all.

To bump, set `version` in `host/crates/memory/Cargo.toml` (patch for fixes, minor for API changes while 0.x) and run `cargo check -p codync-mem` in `host/` to update its `Cargo.lock` entry. A published version can't be deleted, only yanked.

## Crate releases

`codync-network` (`host/crates/network`) ships the same way as codync-mem, through `.github/workflows/network-crate.yml`: a pull request into `main` that changes it must raise its 0.x `version`, and the push to `main` mirrors it to [leepokai/codync-network](https://github.com/leepokai/codync-network) (deploy key in `CODYNC_NETWORK_DEPLOY_KEY`) and publishes the version on crates.io by trusted publishing (`leepokai/Codync`, `network-crate.yml`). Bump with `cargo check -p codync-network` in `host/`. Its `.github` folder is the mirror's own CI and pull-request redirect, inert in Codync.

`codync-agent` (`host/crates/agent`: finding, installing and starting the agents, ACP, their process trees, the account kind of [login profiles](../features/login-profiles.md), and each agent's plan usage, the `usage` feature) ships the same way through `.github/workflows/agent-crate.yml`: mirror [leepokai/codync-agent](https://github.com/leepokai/codync-agent), deploy key in `CODYNC_AGENT_DEPLOY_KEY`, trusted publishing for `leepokai/Codync` with `agent-crate.yml`. Bump with `cargo check -p codync-agent` in `host/`. It replaced `codync-accounts` (0.1.0, yanked; its mirror is archived).

`codync-sandbox` (`host/crates/sandbox`: a process tree under the OS sandbox, [Codync sandbox](../features/codync-sandbox.md)) ships the same way through `.github/workflows/sandbox-crate.yml`: mirror [leepokai/codync-sandbox](https://github.com/leepokai/codync-sandbox), deploy key in `CODYNC_SANDBOX_DEPLOY_KEY`, trusted publishing for `leepokai/Codync` with `sandbox-crate.yml`. Bump with `cargo check -p codync-sandbox` in `host/`. Its first release (0.1.0) keeps the version `main` had while the crate was `publish = false`: the workflow's version check lets that one through. crates.io lets only a crate that already exists trust a workflow, so 0.1.0 is published by hand with a one-time API token (scope *publish-new*, this crate only, revoked after); then the crate's Settings → Trusted Publishing gets `leepokai/Codync` with `sandbox-crate.yml`, and **Require trusted publishing** is turned on. Until then the workflow's publish job can't log in.

The mirror only fast-forwards: the crate's commits must reach `main` as they are. Merge a branch that touches a crate (no rebase or squash after its commits were mirrored or published), or the next push to the mirror is refused. 0.1.0 was published and mirrored by hand from `feat/codync-network` on 2026-10-26, ahead of its Codync release.

## Store notes

The App Store takes 4000 characters of *What's New* per language, Google Play 500 (`LIMITS` in `tools/store_release.py`). On the release PR into `main`, *Tool tests* runs `python3 tools/store_release.py` on what the release's tag would send: the version's section in `apps/ios/WhatsNew.md` and `apps/android/WhatsNew.md`, or without one the bullets of the PRs merged since the last release. Notes over a limit fail it, naming the language, how far over it is and the file to shorten; keep what users notice most and fold small fixes into one line. Run it by hand to see where a version stands: alone it reads only the `WhatsNew.md` sections, so a version without one passes unmeasured unless `PRS` names the merged PRs' file (`gh pr list --state merged --limit 1000 --json body,mergeCommit`). A version that already has its tag isn't checked. The iPhone notes are measured as written, before `tools/asc-submit.py` takes out emoji and anything that looks like a tag, so the check can be a little stricter than the upload.

PRs into `dev` never touch those sections: each writes its bullets under *What's New* in its description, and *Tool tests* fails one that changes a section (`python3 tools/store_release.py --unwritten HEAD^1`), because every PR adding a line to the same list conflicted with the others. The release branch, where one editor sees them all, writes the version's section from them (`PRS=<file> python3 tools/store_release.py --bullets` lists the bullets merged since the last release) and keeps it within the limits; the merge back into `dev` brings it there.

An upload never sends more than the limit: notes that got past the check (bullets of PRs older than the last release, when a store is further behind) are cut at the last whole line, with a warning on the run.

## iOS releases (Xcode Cloud)

The Xcode Cloud workflow "Release" on the product "iOS" has no automatic start condition (its own tag trigger never fired); it only runs when started through the API, and it archives the `iOS` scheme in Release with deployment preparation **TestFlight and App Store** (the "Internal Testing Only" option produces builds App Review can't take) and uploads it to App Store Connect. Xcode Cloud overrides the build number with its own counter (`CI_BUILD_NUMBER`, configured under Xcode Cloud settings → Build Number in App Store Connect), so `CURRENT_PROJECT_VERSION` in `project.yml` is only the local default. The checked-in `apps/Codync.xcodeproj` is what the cloud builds: regenerate it whenever `project.yml` changes, and commit `apps/Codync.xcodeproj/project.xcworkspace/xcshareddata/swiftpm/Package.resolved` whenever a package version changes (Xcode Cloud never resolves packages itself; copy `apps/ios/Kit/Package.resolved` there if Xcode wrote it to `apps/ios/Kit/`; `tools/check-swift-pins.py` fails when it doesn't hold an exact pin's version). Xcode Cloud reads public package repositories without any connection. After cloning it runs `apps/ci_scripts/ci_post_clone.sh`, which trusts package build-tool plugins (SwiftTerm's) so the archive doesn't stop on Xcode's trust prompt ([package plugins](dependency-updates.md#package-plugins)); SwiftTerm's manifest needs Swift tools 6.2, so the workflow's Xcode must be 26 or later. The `Submit iOS` GitHub workflow (`.github/workflows/ios-submit.yml` → `tools/asc-submit.py`, secrets `ASC_KEY_ID`, `ASC_ISSUER_ID`, `ASC_PRIVATE_KEY`) runs on every `v*` tag (the tags Auto Tag pushes after a version bump on `main`). It compares the tag with the last version sent to App Review (a version never sent or pulled back, such as one a failed run left behind, doesn't count; a rejected one does): when nothing the iPhone app is built from changed (`apps/ios/` including `apps/ios/Kit/`, except `WhatsNew.md` and the Kit tests, `apps/shared/`, the package pins, or `apps/project.yml` beyond its version lines), iOS skips that release, so host- or desktop-only releases neither build nor touch a version in review; a release whose host asks for a newer iPhone app (`MIN_APP`) than that version ships anyway, so the release gate never waits for an iPhone app that isn't coming. Otherwise it starts the Xcode Cloud archive on the tag (or on `main` while `main` is the tagged commit: Xcode Cloud hears of a new tag through a GitHub webhook that sometimes never arrives), waits for that build to finish processing and submits it for App Review, released automatically after approval. The latest version wins: a version still *Waiting for Review* is pulled back, renamed and resubmitted with the new build; one already *In Review* or approved is left alone (rerun the workflow with the version once it is out). *What's New* comes from the version's `## <version>` section in `apps/ios/WhatsNew.md` (one `### <locale>` per App Store language, written on the release branch); without one, the `### zh-Hant` / `### en-US` bullets under `## What's New: iPhone` in the PR template are collected from every PR merged since the last App Store version (changes pushed to `main` without a PR add nothing); with neither, empty fields get a generic "Bug fixes and improvements" line; each language is at most 4000 characters ([store notes](#store-notes)). Running `Submit iOS` by hand with a version ships it even without iPhone changes. After each `Submit iOS` run, the `iOS dSYMs` workflow (`.github/workflows/ios-dsyms.yml` → `tools/upload-dsyms.py`, on macOS) downloads that release's archive from Xcode Cloud and uploads its dSYMs to PostHog (secret `POSTHOG_CLI_API_KEY`), so iPhone crash reports are symbolicated; run it by hand with a version after a manual `Submit iOS` or to upload an older one ([iPhone crash tracing](iphone-crash-tracing.md)). The workflow's Xcode is "Latest Release", so a new SDK reaches the next release unasked: `iOS dSYMs` also [checks each archive for weak imports from Foundation](iphone-crash-tracing.md#a-crash-at-address-0-after-a-back-deployment-thunk), and a red run means pulling back a version still waiting for review. `python3 tools/asc-submit-test.py` checks the PR parsing, the change detection, the `MIN_APP` check, the length of the notes (all four in `tools/store_release.py`, shared with Google Play) and the archive source. `DRY_RUN=1 tools/asc-submit.py <version>` prints the writes without making them.

## Android releases (Google Play)

The Android app is `com.pokai.Codync.android` in the Play Console account *李博凱* (a personal account; production access was granted in November 2026 after its closed test). Google Play re-signs every bundle with its own app signing key (Play App Signing); the build is signed with the upload key `upload` (`~/.codync-release/upload-keystore.p12`, password in `upload.properties` there and in the login Keychain as *Codync Android upload keystore*; Play Console can reset a lost upload key). Gradle signs `release` when `codyncUploadKeystore` and `codyncUploadKeystorePassword` are set (`apps/android/codync.local.properties` or `-P`); otherwise the release bundle stays unsigned. `versionCode` is derived from `MARKETING_VERSION` (`major × 1 000 000 + minor × 1 000 + patch`, so 2.24.0 is 2024000): no counter to keep, and a track's version code names the release it came from. R8 shrinks the release but keeps Codync's own class and method names and line numbers (`proguard-rules.pro`), so the app's PostHog crash reports read without a mapping file, and keeps every class a native library looks up by name (Vosk/JNA, `org.webrtc`: without it the first WebRTC use aborts the app); Play takes the mapping from the bundle for its own reports.

The `Submit Android` GitHub workflow (`.github/workflows/android-submit.yml` → `tools/play-submit.py`) is the counterpart of `Submit iOS` and runs on the same `v*` tags. It compares the tag with the version on the Play track: when nothing the Android app is built from changed (`apps/android/` except its tests, the release acceptance build, README and `WhatsNew.md`; `apps/shared/`; the shared string catalogs, What's new announcements and relay URL it reads from `CodyncKit`), Android skips that release, unless the track is empty or the tag's host asks for a newer app (`MIN_APP`) than the track's version. Otherwise it builds the signed bundle from the tag with the official Firebase configuration and uploads it to the track (repository variable `PLAY_TRACK`, `production`), sent to Google's review and released to everyone once it passes, with the release notes from the version's `## <version>` section in `apps/android/WhatsNew.md`, else the `## What's New: Android` bullets of the PRs merged since the track's version, else a generic line (`zh-Hant` becomes Play's `zh-TW`; each language at most 500 characters: [store notes](#store-notes)). Running it by hand takes a version (without the `v`; it builds that tag) and a track and ships even without Android changes; a version Play already has from another track isn't uploaded again but moved to that track, which is how a release is promoted. Secrets: `PLAY_SERVICE_ACCOUNT` (the `codync-play` service account of the `codync-auth` Google Cloud project, invited in Play Console with *View app information*, *Release apps to testing tracks* and *Release to production*), `ANDROID_UPLOAD_KEYSTORE` (base64 of the upload keystore), `ANDROID_UPLOAD_KEYSTORE_PASSWORD` and `ANDROID_GOOGLE_SERVICES_JSON`. `python3 tools/play-submit-test.py` checks the version codes, the release notes, the paths that count and the track comparison; `DRY_RUN=1 tools/play-submit.py upload <version> <bundle>` reads the track and prints the writes without making them.

Firebase lives in the same `codync-auth` project, with the Android apps `com.pokai.Codync.android` and `.dev` (one `google-services.json` serves both; the local copy is in `~/.codync-release/`, referenced by `codyncGoogleServicesFile`). The push relay sends with the `codync-fcm` service account (role *Firebase Cloud Messaging API Admin*, Cloudflare Worker secret `FCM_SERVICE_ACCOUNT`). Clerk's mobile SSO allowlist has `clerk://com.pokai.Codync.android.callback` and `.oauth` (production) and the `.dev` pair (development).
