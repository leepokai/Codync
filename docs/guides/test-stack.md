---
description: Read before you test a change, or to find the page on a test tool, a CI test job or a failing test.
---
# Test stack

Playwright drives the desktop app, Maestro the iPhone and Android apps, and Computer Use only the native steps neither can reach. Unit and component tests are the folder's own (`npm run typecheck && npm run lint && npm test`, `cargo test`, the Swift tests in `apps/ios/Kit`, the Gradle checks).

## What a change runs

After every change, walk the changed flow on the real apps with the new build (the old one stopped first), and report any check that could not run and why.

- **Minimal e2e** (the default): this computer's own app, on a Mac the iPhone's too, with only the specs and Maestro tags of the change's [tier](after-code-change/tiers-and-tests.md#tiers); Android's picked tests and the host's Rust tests in the cloud. [Who tests what](test-stack/who-tests-what.md) has every app at every stage.
- **Full e2e** (platform code, packaging, the desktop main process; or when asked): [what it adds](test-stack/e2e-checks.md).

### Headless by default

No e2e run shows a window or takes the screen, the keyboard or the pointer, unless the maintainer asks, in that message, to watch it: [commands, and what only a window shows](test-stack/e2e-checks.md#headless-by-default).

### Agents on this computer

Never install a coding agent the maintainer's computer doesn't have without their explicit yes: tests use scripted stand-ins, and CI installs what it needs. [The whole rule](test-stack/real-agents.md#agents-on-this-computer).

### Tests never see the real home

Test runners get an empty home folder, so no test reads or writes `~/.codync`, `~/.ssh` or an agent's login: [how](test-stack/host-tests.md#tests-never-see-the-real-home).

## Writing and changing tests

- A changed flow that Playwright or Maestro can express gets its spec or flow in the same change. Each changed flow names the tool that covers it.
- Add or update only the tests for the flows this change touches. Leave every other test alone.
- Editing an existing test needs a reason that matches the behavior the change says it changes. List each such edit and its reason in the e2e report. When no such reason exists, the failing test found a regression: fix the code, not the test.
- Computer Use never runs two tasks at once. Playwright and Maestro can run beside it on separate hosts.
- Report every check that didn't run and why.

## Pages

| When you | Read |
|---|---|
| Ask which computer, or the cloud, tests what and when | [Who tests what](test-stack/who-tests-what.md) |
| Ask what a change runs end to end and why, or need a native step (tray, banners, widgets) | [E2e checks](test-stack/e2e-checks.md) |
| Run, write or fix a Playwright spec, here or in CI | [Desktop](test-stack/desktop.md) |
| Run, write or fix a Maestro flow | [Maestro](test-stack/maestro.md) |
| Build, test or look at Android, or run host tests in the cloud, before a pull request | [In the cloud](test-stack/in-the-cloud.md) |
| See a phone job fail in CI | [Phones in CI](test-stack/phones-in-ci.md) |
| See a test fail now and then, or add a wait | [Flaky tests](test-stack/flaky.md) |
| Write or run a host test, or a test of `tools/` | [Host tests](test-stack/host-tests.md) |
| <a id="stand-in-agents"></a>Need a screen that wants a known agent | [Stand-in agents](test-stack/stand-ins.md) |
| Reproduce an agent's bug, or use a real one | [Real agents](test-stack/real-agents.md) |
| See `agent-upstream` fail, or change it | [Upstream agents](test-stack/upstream-agents.md) |
| Cache something in CI, or see a job build its dependencies from nothing | [CI caches](test-stack/ci-caches.md) |
| See *Prove*, *burn-in* or a nightly run fail, think a red check is a download's fault or `dev`'s own, or miss a macOS job | [CI jobs](test-stack/ci-jobs.md) |
