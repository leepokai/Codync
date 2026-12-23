---
description: Read before you test a change, or to find the page on a test tool, a CI test job or a failing test.
---
# Test stack

Playwright drives the desktop app, Maestro the iPhone and Android apps, and Computer Use only the native steps neither can reach. Unit and component tests are the folder's own (`npm run typecheck && npm run lint && npm test`, `cargo test`, the Swift tests in `apps/ios/Kit`, the Gradle checks).

## What a change runs

After every change, walk the changed flow on the real apps with the new build (the old one stopped first), and report any check that could not run and why.

- **Minimal e2e** (the default): the phone and the desktop app [of this computer's OS](test-stack/e2e-checks.md#minimal-e2e-by-the-computers-os), with only the specs and Maestro tags of the change's [tier](after-code-change/tiers-and-tests.md#tiers). CI covers the rest.
- **Full e2e** (platform code, packaging, the desktop main process; or when asked): [what it adds](test-stack/e2e-checks.md).

### Headless by default

No e2e run shows a window or takes the screen, the keyboard or the pointer, unless the maintainer asks, in that message, to watch it: [commands, and what only a window shows](test-stack/headless.md).

### Agents on this computer

Never install a coding agent the maintainer's computer doesn't have without their explicit yes: tests use scripted stand-ins, and CI installs what it needs. [The whole rule](test-stack/real-agents.md#agents-on-this-computer).

### Tests never see the real home

Test runners get an empty home folder, so no test reads or writes `~/.codync`, `~/.ssh` or an agent's login: [how](test-stack/host-tests/temporary-home.md).

## Pages

| When you | Read |
|---|---|
| Run or write a Playwright spec | [Desktop](test-stack/desktop.md) |
| Run Maestro flows | [Phones](test-stack/maestro.md) |
| Need a native step: tray, banners, widgets | [Computer Use](test-stack/computer-use.md) |
| Write or run a host test, or a test of `tools/` | [Host tests](test-stack/host-tests.md) |
| Add or change a spec or flow | [Writing tests](test-stack/writing-tests.md) |
| See a test pass here and fail on CI, or fail now and then | [Flaky tests](test-stack/flaky.md), [ranking](test-stack/ranking-flaky-tests.md) |
| See the *burn-in* job fail | [Burn-in](test-stack/burn-in.md) |
| See *Prove* fail on a `fix:` pull request | [Prove check](test-stack/prove-check.md) |
| Think a red check is a download's fault | [Reruns](test-stack/reruns.md) |
| <a id="stand-in-agents"></a>Need a screen that wants a known agent | [Stand-in agents](test-stack/stand-ins.md) |
| Reproduce an agent's bug, or use a real one | [Real agents](test-stack/real-agents.md) |
| See `agent-upstream` fail, or change it | [Upstream agents](test-stack/upstream-agents.md) |
| Ask which e2e job runs when in CI | [Desktop](test-stack/desktop-in-ci.md), [phones](test-stack/phones-in-ci.md), [macOS](test-stack/macos.md) |
| Ask which check runs what, and why | [E2e checks](test-stack/e2e-checks.md), [decisions](test-stack/decisions.md) |
