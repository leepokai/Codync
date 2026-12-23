---
description: Read before you start an app, simulator or emulator for a test, or when a step needs a window on the screen.
---
# Headless by default

An e2e run never takes the screen, the Dock, the keyboard or the pointer from whoever is using the computer. Every tool runs without a window unless the maintainer asks, in that message, to watch it ("headed"); an agent never chooses headed by itself, not to debug a failure either (it reads the trace and screenshots instead).

| What | Headless (the default) | Headed, only when asked |
| --- | --- | --- |
| Desktop app | `npm run dev -- --cdp`: the app starts with `CODYNC_HEADLESS=1`, so no window is ever shown, it has no Dock icon and it never becomes the front app. The pages render and run as usual and Playwright drives them over the DevTools protocol. | `npm run dev -- --cdp --headed` |
| Playwright | It attaches to that app and opens no browser of its own. | The same |
| iPhone simulator | `node tools/ios-simulator.mjs start` (a booted simulator has no window by itself), driven by Maestro and `simctl`. | The same command with `--window`, which shows it in Device Hub (Xcode 27 has no Simulator app) |
| Android emulator | `node tools/android-emulator.mjs start` (`emulator -avd codync-<sandbox name> -no-window …`), driven by Maestro and `adb -s <serial>`. | The same command with `--window` |
| Computer Use | cua-driver in the background: it never brings an app to the front ([what it covers](computer-use.md)). | The same |

**How the desktop app does it** (`apps/desktop/src/main/headless.ts`, development builds only: a packaged app ignores the variable). Every window is shown through `present()`, which does nothing in a headless run, so the chat window, the pairing window and the island stay hidden; `activate()`, the one place that brings the app to the front, does nothing either; the Dock icon is hidden, which also keeps the app from becoming the front one at launch; a hidden chat window counts as looked at, so cloud computers stay connected; and every window takes its `webPreferences` from `webPreferences()`, which turns `backgroundThrottling` off, so a page whose window was never shown still draws, animates and runs its timers at full speed. A new window must be shown through `present()` too, or it would appear in a headless run: `e2e/smoke.spec.ts` asks System Events that the app has no window and isn't the front one (`dev.mjs` writes `headless` into the sandbox's `sandbox.json`, so the check skips on a headed run).

**What a headless run can't show.** Nothing that Playwright checks: the whole suite passes headless, the specs that pick app menu items through System Events (`e2e/find.spec.ts`) included. What needs a window on the screen is a native step no headless sandbox can run: how the chat window itself looks (its title bar, vibrancy, where macOS places it), the approval island, the pairing window's QR, and the windows the tray's items open (the tray icon and its menu are still there). When a change touches one, check it with Computer Use on the packaged `Codync Dev.app` (it ignores `CODYNC_HEADLESS`) or on a headed run the maintainer asked for; otherwise report the step as not run.

Screenshots and traces work the same headless: `page.screenshot()` and `trace: 'retain-on-failure'` read the page, not the screen.
