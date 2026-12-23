---
description: Read before you run Playwright on the desktop app, or write a spec for it.
---
# Desktop: Playwright

Playwright attaches to the worktree's running sandbox over the DevTools protocol. It doesn't launch Electron itself: the sandbox already owns the host, data, sign-in and single-instance lock, and an app launched without them would open against the shared Codync Dev.

```sh
cd apps/desktop
npm run dev -- --cdp   # the worktree's sandbox, DevTools on its port + 10000
npm run e2e            # in a second shell: e2e/*.spec.ts against that sandbox
```

`e2e/sandbox.ts` finds the sandbox from its `sandbox.json` and attaches to its main window; `e2e/smoke.spec.ts` checks the app renders and runs against the sandbox's own host. A spec reaches the main process only through the `window.codync` bridge, as the renderer does. One worker per worktree, since one app runs per sandbox; worktrees run in parallel with each other.

## Menu shortcuts and System Events

Keys sent over the DevTools protocol never reach the app menu's shortcuts (⌘F, ⌘G): `e2e/find.spec.ts` picks those menu items through System Events instead, so it runs on macOS only and needs Accessibility access for the terminal running Playwright.

Without the grants (an agent's session usually has none) its specs and `smoke.spec.ts`'s window check skip themselves, reported as skipped with the reason: `systemEventsAllowed()` in `e2e/system-events.ts` asks System Events once per worker and tells a missing grant (Accessibility -1719 / -25211, Automation -1743 / -1712, or no answer within 10 s) from any other error, which still fails. In CI it never skips: a runner without the grants fails these specs instead of passing without them. A run that skips them hasn't checked them: run them from a terminal that has the grant when a change touches the app menu or the headless window.

Every unpackaged sandbox app is a process named "Electron", so `find.spec.ts` picks the attached app by the process ID its DevTools protocol reports (`SystemInfo.getProcessInfo`), never by name.

## Temporary files

A run's temporary files (Playwright's trace recordings of each test, about 10 GB over a full run) go in a folder of its own that its teardown deletes; what an interrupted run leaves, the daily [cleanup](../dev-app.md#cleaning-up-leftovers) deletes.

| When you | Read |
|---|---|
| Write a spec that opens a panel, sets a pref or restarts the host | [What a spec leaves and finds](desktop/spec-state.md) |
| See a spec fail now and then | [Flaky tests](flaky.md) |
| See a spec fail in CI | [In CI](desktop-in-ci.md) |
