---
description: Read when tools/check-pins.py warns or fails, or before you upgrade Maestro, a security scanner or another tool we download by version.
---
# Pins Dependabot can't read

`tools/check-pins.py` covers the pins no manifest of Dependabot's holds: the [Swift packages in
apps/project.yml](../dependency-updates.md#swift-packages-in-appsprojectyml) and the [command-line tools we
download](#command-line-tools-we-download). For each it looks up the highest GitHub release that is no draft, no
prerelease and no suffixed tag (`-beta`), compared as numbers (WebRTC's `159.0.0`), once it is 7 days old (the same
cooldown as Dependabot's; a younger one is listed as a note with the day it's offered). A newer one is a warning
annotation on the pin's line; a network error or GitHub's rate limit is a warning too, never a failure. GitHub's
GraphQL API wants a token: CI passes the workflow's `GITHUB_TOKEN`; locally `GH_TOKEN=$(gh auth token)`.

The weekly routine that processes Dependabot's pull requests also runs
`GH_TOKEN=$(gh auth token) python3 tools/check-pins.py`, and for each warning upgrades that package or tool itself, as a
change of our own from a worktree of `origin/dev`, as its section says: the release notes read as in steps 1
and 2 of [each pull request's steps](../dependency-updates.md#processing-a-dependabot-pull-request), then steps 5 and 6.

## Command-line tools we download

Tools the workflows and scripts fetch by version, which no manifest names. `tools/check-pins.py` finds each version
where it is pinned (its `TOOLS`; one it can't find fails the check, so a tool that moves doesn't go unwatched):

| Tool | Pinned in | What it is for |
| --- | --- | --- |
| Maestro | `tools/maestro.json` (version and checksum), which `tools/maestro-install.mjs` reads here and in both phone workflows | The phones' flows |
| SwiftLint | `tools/swiftlint/pins.json`: the version, the checksum of its Mac archive and the digest of its Linux image, which `tools/swiftlint/run.mjs` reads here and in CI | [The iPhone's UI rules](../clean-code/lint-rules.md#the-iphones-ui-rules) |
| gitleaks, actionlint, osv-scanner | `.github/workflows/security.yml`: the version in the download's address, the checksum in the list under it | The security scan |
| semgrep, zizmor | The same step: `pipx install <tool>==<version>`, no checksum | The security scan |
| agent-browser, with Chrome for Testing | `host/crates/browser/src/pins.json`: version, address, size and checksum per system | A bot's own browser. Both ship to users; Chrome's own releases aren't watched, so take the newest stable one with it ([the browser's pins](#the-browsers-pins)) |
| Codex CLI | `.github/workflows/issue-triage.yml`: `codex-version`, no checksum | Sorting new issues |

To upgrade one:

1. Read the release notes of every version in between, as in steps 1 and 2 of [those steps](../dependency-updates.md#processing-a-dependabot-pull-request).
2. Change the version and its checksum together. The checksum is the one GitHub has for the file:
   `gh api repos/<owner>/<repo>/releases/tags/<tag> --jq '.assets[] | "\(.name) \(.digest)"'`.
   SwiftLint's `mac` is that of `portable_swiftlint.zip`, and its `linux` [the image's digest](#swiftlints-image).
3. Run what uses it. The security scan runs on the pull request itself, and so does SwiftLint on Linux; on a Mac run
   `node tools/swiftlint/run.mjs`. **Maestro takes the flows on both phones before it merges**: Android's run on the
   pull request (a change to `tools/maestro*` starts them), the iPhone's when you start them on the branch (`gh workflow
   run ios-e2e.yml --ref <branch>`), since a pull request into `dev` doesn't. A flow that fails there and passes on `dev`
   is the new version's, and is fixed in the same pull request. On a Mac, also run an iPhone and an Android at once (the emulator needs [a reason](../test-stack/in-the-cloud.md#android-on-this-computer-after-all)):
   the runner uses two hidden options of Maestro's
   ([several runs at once](../test-stack/maestro.md#several-runs-at-once)), which no release note covers.

### SwiftLint's image

Its digest, `linux` in `tools/swiftlint/pins.json`, is what the registry answers for the version, `sha256:` left out:

```sh
T=$(curl -s 'https://ghcr.io/token?scope=repository:realm/swiftlint:pull' | jq -r .token)
curl -sI -H "Authorization: Bearer $T" -H 'Accept: application/vnd.oci.image.index.v1+json' \
  https://ghcr.io/v2/realm/swiftlint/manifests/<version> | grep -i docker-content-digest
```

With a digest Docker reads no tag, so an old one would go unseen: each run asks SwiftLint for its version, and fails when
it isn't the one in `pins.json`.

### The browser's pins

`host/crates/browser/src/pins.json` holds agent-browser and Chrome for Testing for five systems. Raise both together, at
least when Chrome's stable version moves on, since an old Chrome is an unpatched one:

1. The newest stable Chrome for every system is in
   `https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions-with-downloads.json`. It names no
   checksum, so download each archive and take its size and SHA-256 yourself.
2. agent-browser's checksums are its release's digests (step 2 above). Read what new debugging protocol requests it
   makes: `host/crates/browser/src/rules.rs` refuses every one outside its `DOMAINS` and `BROWSER` lists. Read what the new
   Chrome adds to those domains too: a new method there passes until `REFUSED` names it.
3. Run the real browser: `CODYNC_TEST_BROWSER=/tmp/codync-browser cargo test -p codync-browser --test real` in `host/`.
   The pull request's final run does it on Linux and Windows.

Hosts fetch the new version by themselves after their update, for whoever uses the browser.

Not checked, so looked at by hand: **FFmpeg** in `android-e2e.yml` (a build of BtbN's from its release branch, named
after its day and not its version; BtbN deletes a month's last build after two years), the **Claude Code** in
`claude-review.yml` that only asks whether an account can sign in, and the **computer-use driver** the desktop app ships
(`packaging/cua-driver/driver.json`).
