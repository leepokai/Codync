---
description: Read to know why these tools, and why outside code, Windows and the screenshots run where they do.
---
# Decisions about testing

- **2026-12-11: an outside contributor's code runs in a VM until the maintainer approves it for this Mac; tests run in a temporary home.** The security check is an AI reading the diff, and a build script, a test or a dependency hidden in a lockfile can slip past it; run on this Mac it would have every login here (`~/.ssh`, the agents', the gh token, `~/.codync`). In the `codync-untrusted` VM a miss costs a VM with no account in it ([running outside code](../security-check/outside-code.md#running-outside-code)). The cost: the outside PR's walk is slower and Linux-only until the maintainer approves the Mac steps on a card.
- **2026-12-18: the desktop suite runs on Windows in CI; the UTM VM is optional** (replaces the full e2e's Windows walk in the local UTM VM). Fixes that only Windows shows (the host check, the service, long paths) had no end-to-end run unless someone had the VM, and it slows the whole Mac. A `windows-latest` runner runs the whole Playwright suite and the app's own host replacement on release pull requests, every night and on pull requests into `dev` that touch Windows ([Windows in CI](desktop-in-ci/windows.md)); the VM stays for what a runner can't show (the packaged installer, a real agent's sign-in, Windows on ARM).
- **2026-12-23: the main screens are pictured before and after each change, and a difference fails nothing.** The styles are shared, so a change can move screens nobody opens, and no test here sees that. A difference is usually meant, so a check that failed on one would be approved without a look; instead the agent running the pull request says of each changed screen whether it is meant, with the pictures beside it ([UI screenshots](../ui-screenshots.md)).

What the phones run and when: [their decisions](phones-in-ci/decisions.md).

## Why these tools

- Playwright's Electron launch (`_electron`) is documented as experimental, and launching the app directly bypasses the sandbox. Attaching over the DevTools protocol uses the sandbox as `npm run dev` starts it, and matches where Playwright's Electron support is heading.
- Maestro runs one YAML flow on both phones, which fits the rule that every iPhone change lands on Android and is checked on both (one locally, the other in CI). XCUITest stays available for iOS-only checks Maestro can't express.
- Computer Use is slower and holds the one screen and cursor, so it covers only what no in-app driver can reach.
