---
description: Read to see what a change walks here and what CI runs, by the computer's OS and by tool.
---
# What each e2e check runs

Drive the desktop app with Playwright (`npm run e2e` against the sandbox) and the phone with Maestro (`apps/maestro`: the worktree's own iOS Simulator or Android emulator, always through `tools/maestro-run.mjs`, which runs [several phones at once](maestro/several-runs.md) and waits for its turn; finish Playwright cleanup first on the same host: [test devices](../dev-app.md#worktree-sandboxes)); Computer Use (cua-driver, in the background) only for the native steps they can't reach.

- **Minimal e2e** (default), by the computer's OS: macOS → iOS Simulator + macOS desktop; Linux → Android emulator + Linux desktop; Windows → Android emulator + Windows desktop; only the Playwright specs and Maestro tags the change's [tier](../after-code-change/tiers-and-tests.md#tiers) picks. CI covers the rest: Android and the full suites on every PR, the iPhone on the release PR into `main` ([phones in CI](phones-in-ci.md)).
- **Full e2e** (the full tier's platform code, packaging, the desktop main process; or when asked): the whole Playwright suite on macOS and Linux (Lima `codync-linux`; skipped and reported when it isn't installed, not set up), and on Windows in CI: `desktop-e2e.yml` runs it on the pull request; the UTM VM is optional ([Windows testing](../windows-testing.md)).

## Minimal e2e by the computer's OS

A change is walked locally on the phone and desktop app of the computer it's developed on; CI covers the other phone, so every change is checked on both before it reaches `main`:

| Developed on | Phone walked locally | Desktop walked locally | The other phone, in CI |
| --- | --- | --- | --- |
| macOS | iPhone (iOS Simulator) | macOS app | Android: every pull request and push to `dev` ([phones in CI](phones-in-ci.md)) |
| Linux | Android emulator | Linux app | iPhone: the release pull request into `main` |
| Windows | Android emulator | Windows app | iPhone: the release pull request into `main` |

An outside contributor's pull request is normally only read ([our own version](../issue-pr-review/outside-pull-requests.md#our-own-version)). One the
maintainer wants merged itself is the exception: until the maintainer approves it for this Mac, its code is
built, tested and walked only in the `codync-untrusted` Lima VM (the Linux app's Playwright specs with
`tools/untrusted-vm.py desktop-e2e`), and a walk that needs the iPhone simulator or the macOS app waits for that
approval ([running outside code](../security-check/outside-code.md#running-outside-code)).

`tools/after-code-change/plan.mjs` says which (`e2e.phone`, `e2e.desktop`, from `process.platform`), `after-code-change` walks only those (when the plan gives no answer, the walker is told to pick the phone by its own OS), and `tools/maestro-run.mjs` picks that phone by itself. A change developed on Linux or Windows that touches the iPhone app still can't build it there: its iPhone side is first checked by the release pull request's `ios-e2e.yml`, so a Mac walk is worth asking for when it changes iOS-only code.

Which tool runs what in an `after-code-change` e2e: [by tool](e2e-checks/by-tool.md).
