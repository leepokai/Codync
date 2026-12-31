---
description: Read before you build, run, install or test a part of Codync from the command line.
---

# Development and validation

For release updates, automatic installation and host rollback, see [updates](updates.md).

Run commands from the repository root unless a block changes directory. See [file structure](../architecture/file-structure.md) for ownership and [environment configuration](environments-and-deployment.md) before testing cloud access.

## Contents

- [Desktop app](#desktop-app)
- [iOS app](#ios-app)
- [Component checks](#component-checks)
- [Visual checks](#visual-checks)
- [GitHub releases](#github-releases)
- [Dev release channel](#dev-release-channel)
- [codync-mem releases](#codync-mem-releases)
- [Crate releases](#crate-releases)
- [Store notes](#store-notes)
- [iOS releases (Xcode Cloud)](#ios-releases-xcode-cloud)
- [Android releases (Google Play)](#android-releases-google-play)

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

On macOS the installer uses the same helper locally and over SSH. It matches the executable path, sends TERM to that PID and waits up to ten seconds before replacing the bundle. An absent app is fine. An app that macOS paused when memory ran out never handles TERM: that one is then force-closed, and the output says so (tested with a stand-in for the pause; unverified on an app macOS itself paused). One that is only slow stays, and the install fails. Stopping by name can also quit an iPhone simulator's app. For an isolated worktree use `node tools/stop-port.mjs --sandbox` instead.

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

For an alternate Mac mini route, configure the SSH alias `mac-mini-hy2` locally and use [install-dev-hy2](../../.agents/skills/install-dev-hy2/SKILL.md). Run `tools/install-dev-hy2.sh --check` to test SSH and SCP alone. Without the flag it checks the connection first, then runs the usual install with that alias for the Mac mini. This requires a reachable remote Mac mini even when the development computer is a Mac mini. The iPhone fallback still uses the tailnet.

When the user says **install** without naming a device, it means this Mac, the connected iPhone and the Mac mini together: run `tools/install-dev.sh` (the `install-dev` skill), which does the steps above here, installs the iPhone build and runs the Mac mini script with the same build (run on the Mac mini itself, a Mac mini with no `Host mac-mini` ssh entry, it skips that script: this Mac is the Mac mini). The iPhone is best-effort: tried once, and a phone that is away, locked (CoreDevice error 4016) or unreachable is reported as skipped, never retried or waited for, and never fails the run.

**iPhone away from the Mac (over the tailnet).** Every iPhone build is also published for over-the-air install by `tools/ios-ota.sh`: it packs the development-signed app (installable only on the iPhones in its profile) into `~/.codync-ota` with an `itms-services` manifest and a page with the install button, served by a localhost-only Python server (launchd agent `com.pokai.codync.dev.ota`, port 18443) behind Tailscale Serve on `https://<this Mac>.<tailnet>.ts.net:8443`, tailnet only, never Funnel. The sandboxed Tailscale app can't serve a folder itself, hence the local server. It needs `jq` and the Tailscale CLI: `tailscale` on PATH, or else the app's `/Applications/Tailscale.app/Contents/MacOS/Tailscale`, which the script calls by its full path (a `tailscale` symlink to that binary crashes); without either, the iPhone line says so. When the phone wasn't installed, the report's iPhone line carries the page's address, `https://<this Mac>.<tailnet>.ts.net:8443/`: open it on the phone with Tailscale on, tap the button, then Install. Give that address, never the `itms-services://` link behind the button: Codync's chat opens only web and mail links, so the phone shows that one as plain text. The address never changes, so a Shortcuts "Open URL" on the Home Screen works too. The Mac must be awake. To stop serving: `tailscale serve --https=8443 off` (app only: `/Applications/Tailscale.app/Contents/MacOS/Tailscale serve --https=8443 off`) and `launchctl bootout gui/$(id -u)/com.pokai.codync.dev.ota`.

For a second private install site, see [Mirror Codync Dev for iPhone](ios-ota-mirror.md). The mirror publishes completed IPAs independently of the tailnet service.

To check a change to `tools/install-dev.sh` or `tools/ios-ota.sh` without installing anything, run `node tools/install-dev-test.mjs` (CI runs it on every pull request). It runs both in a made-up checkout, with stand-ins for the builds, the phone lookup and the tailnet, and checks the build order, a Codync Screen that fails to build (both Macs keep their old app, the iPhone still gets its try) and the iPhone line with its page. Replacing the apps and hosts, the phone's own install and a tap on the page's button show only in a real install. On a Mac each run leaves two small log folders in the temp folder: `mktemp -d` there ignores the `TMPDIR` the test sets. For a change to `tools/stop-desktop.sh`, `node tools/stop-desktop-test.mjs` (in CI too) checks how the running app is stopped, on apps of its own.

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
| Host checks | `cd host && cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`. Our tests run [in the cloud](test-stack/in-the-cloud.md): `node tools/cloud-tests.mjs --rust` | Local agent credentials are unnecessary for unit tests |
| iOS Kit | `cd apps/ios/Kit && ../../../tools/xcodebuild.sh test -scheme CodyncKit-Package -destination 'platform=iOS Simulator,id=<sim-id>'` | Swift 6 / Xcode; iOS-only package |
| Desktop | `cd apps/desktop && npm ci && npm run typecheck && npm run lint && npm test` | Node and npm; CI uses Node 24 |
| Apple speech | `swift test --package-path apps/speech-apple` ([and the rest](../features/on-device-speech/checking.md)) | macOS |
| iOS app | `xcodegen generate --spec apps/project.yml`, then the build in [iOS app](#ios-app) | Xcode; `brew install xcodegen` |
| iOS lint | `node tools/swiftlint/run.mjs` | Xcode, or Docker on Linux: [its rules](clean-code/lint-rules.md#the-iphones-ui-rules) |
| Android | `cd apps/android && ./gradlew :core:test :design:testDebugUnitTest :app:testDebugUnitTest :app:assembleDebug :app:lintDebug :app:detekt` (CI: `.github/workflows/android.yml`); `adb install -r -d app/build/outputs/apk/debug/app-debug.apk` installs Codync Dev. Ours run [in the cloud](test-stack/in-the-cloud.md): `node tools/cloud-tests.mjs --gradle all` | JDK 21, Android SDK 37.2 (`platforms;android-37.2`) |
| Android lint | `node tools/cloud-tests.mjs --gradle :app:detekt` (`cd apps/android && ./gradlew :app:detekt`) | JDK 21 |
| Repository lint | `node tools/repo-lint.mjs` | Node; rules no language linter reaches: [lint rules](clean-code/lint-rules.md) |
| Package and tool pins | `GH_TOKEN=$(gh auth token) python3 tools/check-pins.py` (`--offline` for the agreement check alone) | Python 3; pins Dependabot can't read: [Swift packages](dependency-updates.md#swift-packages-in-appsprojectyml), [command-line tools](dependency-updates/tools.md#command-line-tools-we-download) |
| Desktop e2e | `cd apps/desktop && npm run dev -- --cdp`, then `npm run e2e` in a second shell | macOS; CI runs it on a headless sandbox ([in CI](test-stack/desktop.md#desktop-e2e-in-ci)) |
| Cloud | `cd cloud && npm ci && npm test && npm run typecheck`; integration checks: [Cloudflare testing](cloudflare-testing.md) | Node and npm; CI uses Node 24 |
| Cloud integration | `cd cloud && env -u CODYNC_CLOUD npm run e2e` | Built host; see [Cloudflare testing](cloudflare-testing.md) |
| APNs relay | `cd relay && npm ci && npm test && npm run typecheck` | Separate package from `cloud/` |
| Website | `cd web && npm ci && npm run lint && npm run check:docs` | Node |
| Dependency vulnerabilities | `git ls-files \| grep -E '(Cargo\.lock\|package-lock\.json\|Package\.resolved\|bun\.lock)$' \| sed 's/^/--lockfile=/' \| xargs osv-scanner scan source --config=osv-scanner.toml` | `brew install osv-scanner`. Fix with the smallest upgrade (in range, then an `overrides` entry or `cargo update -p`); what can't be fixed yet goes in the root `osv-scanner.toml` with a reason and an `effectiveUntil` date |

The macOS helper's socket lifecycle and candidate rule checks run without capture permissions:

```sh
swift test --package-path apps/screen-macos-tests --scratch-path build/dd/screen-macos-tests
```

Host development: `cargo run --manifest-path host/Cargo.toml -- serve`. Avoid competing with an installed host on port 19222; isolated tests should use a temporary `CODYNC_HOME` and another port. Stop test hosts when finished.

### Rust toolchain

`host/rust-toolchain.toml` and `apps/screen-linux/rust-toolchain.toml` each pin the Rust version for their own crates (`host/crates/*` follow the host's). The two files must name the same version: when you bump one, bump the other, run clippy on both and commit them together. CI steps that install Rust run inside the crate's folder so rustup finds its file.

Develop on that same pinned toolchain (now 1.99.0), so local clippy, tests and builds match CI. It only applies when `cargo` and `rustc` are rustup's proxies:

- Install Rust through rustup only, and remove any other Rust (`brew uninstall rust`): a Homebrew `rust` on PATH runs its own version and ignores both pin files.
- With Homebrew's `rustup`, its proxies are not linked into `/opt/homebrew/bin`; put them first on PATH (for zsh, in `~/.zshrc`): `export PATH="/opt/homebrew/opt/rustup/bin:$PATH"`. With rustup.rs's installer they are in `~/.cargo/bin`.
- Check from `host/`: `cargo -V` and `rustc -V` print the pinned version, and `which cargo` points at rustup's proxy.

### Pre-commit checks

Turn the hooks on once per checkout with `git config core.hooksPath .githooks`, and never skip one. A commit takes seconds; clippy, the whole test suites and builds run in CI, so run only the tests of what you change (on a Mac, a push that changes Rust only macOS runs needs `python3 tools/host-tests.py` to pass first). [What each hook and CI job checks](development/pre-commit-checks.md#pre-commit-checks).

## Visual checks

For interface catalogs, supported language choices and translation checks, see [localization](localization.md).

Follow [UI conventions](../design/ui-conventions.md) for native toolbar behavior and [widget design](../design/mobile-widgets.md) for previews. Widget previews live in `apps/ios/Widgets/WidgetPreviews.swift`.

Versions are defined in `apps/project.yml` (`MARKETING_VERSION`, also in the generated Xcode project), `host/Cargo.toml` and `apps/desktop/package.json` (+ their lock files), and must stay equal (the desktop release workflow fails when the app and host differ): change them only with `tools/bump-version.py` ([versioning](versioning.md#how)); `python3 tools/bump-version-test.py` checks it.

## GitHub releases

The maintainer starts one with "pr to main"; the `release-pr` workflow prepares it, works its gate and stops there. It merges only when the maintainer explicitly says to, and nobody deploys by hand. [What it does, step by step](development/releases.md#github-releases).

### After the merge

`release-followup.yml` brings `main` back into `dev`, deletes the release branch and opens an issue for a failed run. [What it does](development/releases.md#after-the-merge).

### Windows signing

SignPath will sign the installers; until its Foundation issues the certificate, tags publish them unsigned and only manual runs are test-signed. [Its project, policies and what is still open](development/releases.md#windows-signing).

## Dev release channel

Each push to `dev` that changes `host/`, `apps/screen-linux/` or `packaging/` publishes a host build to `dev-releases.codync.dev`, for cloud computers on the dev cloud; one already running takes it only with a higher version. [How it works](development/releases.md#dev-release-channel).

## codync-mem releases

The memory crate has a 0.x version of its own, and a pull request into `main` that changes it must raise it. [How it is mirrored and published](development/releases.md#codync-mem-releases).

## Crate releases

The network, agent and sandbox crates ship the same way. [Their workflows and mirrors](development/releases.md#crate-releases).

## Store notes

A pull request into `dev` writes one bullet per change its users see, in zh-Hant and en-US, under *What's New* in its description, never in `WhatsNew.md`: only the release branch writes that. [Limits, and how the release gathers them](development/phone-releases.md#store-notes).

## iOS releases (Xcode Cloud)

Xcode Cloud builds the tagged release for App Store Connect from the checked-in `apps/Codync.xcodeproj`: regenerate and commit it whenever `project.yml` changes, and its `Package.resolved` whenever a package version does. [How it is started, numbered and submitted](development/phone-releases.md#ios-releases-xcode-cloud).

## Android releases (Google Play)

CI builds, signs and uploads the tagged release when something the app is built from changed. [The app, its keys and how it is submitted](development/phone-releases.md#android-releases-google-play).
