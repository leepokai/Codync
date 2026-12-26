---
description: Read before you bump the version, or when you ask whether a change needs a bump and which one.
---

# Versioning

When a change bumps the version, which bump, and how. How a release then goes out: [GitHub releases](development/releases.md#github-releases).

## Every source change ships as a release

A version bump on `main` is the only release trigger (Auto Tag → desktop app for macOS, Linux and Windows, host, Homebrew, in-app update), so any change to shipped code (`apps/`, `host/`, `packaging/`) bumps the version before it reaches `main`, without being asked. Docs, `web/`, `cloud/`, `relay/` and CI-only changes don't bump, nor does an outside contributor's PR (CI fails one that does: [why](security-check/outside-code.md#build-and-dependency-changes-from-outside); the maintainer bumps).

Xcode Cloud archives the `iOS` scheme on every `v*` tag with its own build number and `Submit iOS` sends it to App Review; `Submit Android` uploads the same tags to Google Play; never upload from the local machine ([iOS releases](development/phone-releases.md#ios-releases-xcode-cloud), [Android releases](development/phone-releases.md#android-releases-google-play)). Workers deploy from CI too: [deploying from CI](environments-and-deployment/deploying-from-ci.md#deploying-from-ci).

## Which bump

- Pick it yourself: patch for fixes and small tweaks, minor for new features or protocol additions. Never bump major (stay on 2.x). The version is always a real one: `main` releases whatever `dev` has.
- Bump once before a change reaches `main` (if `MARKETING_VERSION` is already ahead of the latest `v*` tag, leave it), and bump the patch again on `dev` when a `host/` change should reach the dev cloud computers already running: the [dev release channel](development/releases.md#dev-release-channel) serves `dev`'s version, and a host only updates to a higher one.
- A change to `host/crates/memory`, `host/crates/network`, `host/crates/agent` or `host/crates/sandbox` also raises that crate's own 0.x version (`codync-mem`, `codync-network`, `codync-agent`, `codync-sandbox`) once per release (leave it if it's already ahead of `main`'s); CI blocks a PR into `main` that forgets, and the merge mirrors and publishes it to crates.io ([crate releases](development/releases.md#codync-mem-releases)).

## Phone and host versions

Each side names the oldest version of the other it works with (`minApp` in the host's `hello`, `minHost` in each client). Additive changes need nothing; a rename/removal raises `minApp` in the same release, and the release gate holds that release until the App Store has the iPhone app and Google Play the Android app: [compatibility](../reference/compatibility.md).

## How

`tools/bump-version.py patch|minor|X.Y.Z` (it checks every place agrees, then sets them all), commit only its files as `build: bump version to X.Y.Z`. Never touch `CURRENT_PROJECT_VERSION` (Xcode Cloud sets the iOS build number).

When a phone app changes, its users' notes (zh-Hant + en-US) go under *What's New* in the PR's description, never in a `WhatsNew.md`: the release branch writes the version's section from them (sections of `dev`-only bumps move to the version that ships). `apps/ios/WhatsNew.md` becomes the App Store "What's New", `apps/android/WhatsNew.md` the Google Play release notes: [store notes](development/phone-releases.md#store-notes). A whole release has 4000 characters per language on the App Store and 500 on Google Play, so keep a change to one short bullet. Only when the user calls a change important (重要, announce it), also add its in-app [What's new announcement](../features/whats-new.md#announcing-a-release); other releases show nothing.

## Releasing

"pr to main" opens the release PR and works CI and Greptile until the gate passes, then stops; it merges only when the user explicitly says to merge (Claude Code: the `release-pr` workflow, rerun with `{merge: true}`; Codex follows [GitHub releases](development/releases.md#github-releases) step by step).
