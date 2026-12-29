---
description: Read when you ask what a change must run end to end, here and in CI, whether it may show a window, what only Computer Use can check, or why these tools.
---

# What each e2e check runs

Drive the desktop app with Playwright (`npm run e2e` against the sandbox) and the phone with Maestro (`apps/maestro`: the worktree's own iOS Simulator or Android emulator, always through `tools/maestro-run.mjs`, which runs [several phones at once](maestro.md#several-runs-at-once) and waits for its turn; finish Playwright cleanup first on the same host: [test devices](../dev-app/worktree-sandboxes.md)); Computer Use (cua-driver, in the background) only for the native steps they can't reach.

- **Minimal e2e** (default), by the computer's OS: macOS → iOS Simulator + macOS desktop; Linux → Android emulator + Linux desktop; Windows → Android emulator + Windows desktop; only the Playwright specs and Maestro tags the change's [tier](../after-code-change/tiers-and-tests.md#tiers) picks. CI covers the rest: Android's picked flows [in the cloud, before the PR](android-in-the-cloud.md), Android and the full suites on every PR, the iPhone on the release PR into `main` ([phones in CI](phones-in-ci.md)).
- **Full e2e** (the full tier's platform code, packaging, the desktop main process; or when asked): the whole Playwright suite on macOS and Linux (Lima `codync-linux`; skipped and reported when it isn't installed, not set up), and on Windows in CI: `desktop-e2e.yml` runs it on the pull request; the UTM VM is optional ([Windows testing](../windows-testing.md)).

## Minimal e2e by the computer's OS

A change is walked locally on the phone and desktop app of the computer it's developed on; CI covers the other phone, so every change is checked on both before it reaches `main`:

| Developed on | Phone walked locally | Desktop walked locally | The other phone, in CI |
| --- | --- | --- | --- |
| macOS | iPhone (iOS Simulator) | macOS app | Android: what the change picks [before the pull request](android-in-the-cloud.md#in-a-change), everything on every pull request and push to `dev` ([phones in CI](phones-in-ci.md)) |
| Linux | Android emulator | Linux app | iPhone: the release pull request into `main` |
| Windows | Android emulator | Windows app | iPhone: the release pull request into `main` |

An outside contributor's pull request is normally only read ([our own version](../issue-pr-review/outside-pull-requests.md#our-own-version)). One the
maintainer wants merged itself is the exception: until the maintainer approves it for this Mac, its code is
built, tested and walked only in the `codync-untrusted` Lima VM (the Linux app's Playwright specs with
`tools/untrusted-vm.py desktop-e2e`), and a walk that needs the iPhone simulator or the macOS app waits for that
approval ([running outside code](../security-check/outside-code.md#running-outside-code)).

`tools/after-code-change/plan.mjs` says which (`e2e.phone`, `e2e.desktop`, from `process.platform`), `after-code-change` walks only those (when the plan gives no answer, the walker is told to pick the phone by its own OS), and `tools/maestro-run.mjs` picks that phone by itself. A change developed on Linux or Windows that touches the iPhone app still can't build it there: its iPhone side is first checked by the release pull request's `ios-e2e.yml`, so a Mac walk is worth asking for when it changes iOS-only code.

Which tool runs what in an `after-code-change` e2e: [by tool](#e2e-checks-by-tool).

## E2e checks by tool

| Tool | In every `after-code-change` e2e | Why |
| --- | --- | --- |
| Playwright | The specs [the plan](../after-code-change.md#how-tests-are-picked) picks from the diff (`npm run e2e -- <specs>`); the whole suite (`npm run e2e`) only in the full tier | The whole suite took most of a run (62% of its time in Nov 2026); a change's own specs catch its regressions, and CI runs the suite on pull requests that change the desktop app or the host, and nightly on `dev`. |
| Maestro | Only the flows tagged `smoke` plus the tags the plan picks for the areas the change touches: `node tools/maestro-run.mjs --tags smoke,<area>,…` (no Maestro run for a change that reaches no phone flow) | A flow takes 6–12 s and the computer has [room for a few phones](maestro.md#several-runs-at-once), so a long run holds up the other worktrees. |
| Maestro, whole suite | CI: Android on every pull request and push to `dev` that touches the phones, their flows or the host; the iPhone on the release pull request into `main`; both every night | Every flow CI can run, with Android's instrumented suite and the iPhone's Kit tests ([phones in CI](phones-in-ci.md)). |
| Computer Use | Only the changed flows' native steps | The slowest, and it holds the one screen and cursor. |
| UI screenshots | The iPhone's, on a Mac, when the pull request's comment asks for them; CI pictures the desktop's and Android's main screens before and after every push that can change one, and fails when [a text on them doesn't fit](../ui-screenshots.md#text-that-fits). The agent running the pull request explains the differences ([UI screenshots](../ui-screenshots.md)); `node tools/ui-screenshots/run.mjs <desktop\|android\|ios>` draws any of them here (Android's not on a Mac) | A flow says whether the app works, not whether a page the change never meant to touch looks different. |

Every Maestro flow carries `tags` in its header: one tag per area, named after the feature (`onboarding`, `pairing`, `composer`, …), and `smoke` on the few flows that guard the core path. `tools/after-code-change/plan.mjs` picks the area tags from the diff ([how](../after-code-change.md#how-tests-are-picked)); a change it can't map to an area runs `smoke` only.

## Headless by default

An e2e run never takes the screen, the Dock, the keyboard or the pointer from whoever is using the computer. Every tool runs without a window unless the maintainer asks, in that message, to watch it ("headed"); an agent never chooses headed by itself, not to debug a failure either (it reads the trace and screenshots instead).

| What | Headless (the default) | Headed, only when asked |
| --- | --- | --- |
| Desktop app | `npm run dev -- --cdp`: the app starts with `CODYNC_HEADLESS=1`, so no window is ever shown, it has no Dock icon and it never becomes the front app. The pages render and run as usual and Playwright drives them over the DevTools protocol. | `npm run dev -- --cdp --headed` |
| Playwright | It attaches to that app and opens no browser of its own. | The same |
| iPhone simulator | `node tools/ios-simulator.mjs start` (a booted simulator has no window by itself), driven by Maestro and `simctl`. | The same command with `--window`, which shows it in Device Hub (Xcode 27 has no Simulator app) |
| Android emulator (Linux, Windows; on a Mac [in the cloud](android-in-the-cloud.md)) | `node tools/android-emulator.mjs start` (`emulator -avd codync-<sandbox name> -no-window …`), driven by Maestro and `adb -s <serial>`. | The same command with `--window` |
| Computer Use | cua-driver in the background: it never brings an app to the front ([what it covers](#what-computer-use-covers)). | The same |

**How the desktop app does it** (`apps/desktop/src/main/headless.ts`, development builds only: a packaged app ignores the variable). Every window is shown through `present()`, which does nothing in a headless run, so the chat window, the pairing window and the island stay hidden; `activate()`, the one place that brings the app to the front, does nothing either; the Dock icon is hidden, which also keeps the app from becoming the front one at launch; a hidden chat window counts as looked at, so cloud computers stay connected; and every window takes its `webPreferences` from `webPreferences()`, which turns `backgroundThrottling` off, so a page whose window was never shown still draws, animates and runs its timers at full speed. A new window must be shown through `present()` too, or it would appear in a headless run: `e2e/smoke.spec.ts` asks System Events that the app has no window and isn't the front one (`dev.mjs` writes `headless` into the sandbox's `sandbox.json`, so the check skips on a headed run).

**What a headless run can't show.** Nothing that Playwright checks: the whole suite passes headless, the specs that pick app menu items through System Events (`e2e/find.spec.ts`) included. What needs a window on the screen is a native step no headless sandbox can run: how the chat window itself looks (its title bar, vibrancy, where macOS places it), the approval island, the pairing window's QR, and the windows the tray's items open (the tray icon and its menu are still there). When a change touches one, check it with Computer Use on the packaged `Codync Dev.app` (it ignores `CODYNC_HEADLESS`) or on a headed run the maintainer asked for; otherwise report the step as not run.

No page counts as hidden there either (`backgroundThrottling` decides that too), so a headless run never shows what the app does while the screen is off or locked. A spec for that tells the page it is hidden: `e2e/island-hidden.spec.ts` overrides `document.hidden` and sends `visibilitychange`. That checks what the page draws, not what a page without frames keeps in memory.

Screenshots and traces work the same headless: `page.screenshot()` and `trace: 'retain-on-failure'` read the page, not the screen.

## What Computer Use covers

Computer Use (cua-driver, in the background: never bring an app to the front) checks only these steps. Tag them `@native` in the change's e2e list. Everything else uses Playwright or Maestro. If cua-driver fails, stop and ask the user to reconnect it with `/mcp`.

- **Desktop**: the tray or menu bar icon and its menu; the approval island's global shortcut (not in a headless sandbox, like every step that needs a window: [what a headless run can't show](#headless-by-default)); system notification banners; macOS privacy prompts (screen recording, notifications); Clerk sign-in in the system browser and the `codync-dev://` callback back into the app; anything that needs the packaged `Codync Dev.app` (Codync Screen, computer use, `SMAppService`).
- **Phones**: how system alerts and notification banners look; the desktop QR pairing (Computer Use reads the QR on the Mac, Maestro finishes on the phone; the QR needs the packaged app or a headed run); widgets, Live Activity and the Dynamic Island.

**Covered by none of them**, so check on a physical device and say so in the report: microphone and voice-call audio ([a recording](../../features/on-device-speech/checking.md) tests recognition), and real APNs delivery (a simulator only simulates it with `xcrun simctl push`).

## Decisions about testing

- **2026-12-11: an outside contributor's code runs in a VM until the maintainer approves it for this Mac; tests run in a temporary home.** The security check is an AI reading the diff, and a build script, a test or a dependency hidden in a lockfile can slip past it; run on this Mac it would have every login here (`~/.ssh`, the agents', the gh token, `~/.codync`). In the `codync-untrusted` VM a miss costs a VM with no account in it ([running outside code](../security-check/outside-code.md#running-outside-code)). The cost: the outside PR's walk is slower and Linux-only until the maintainer approves the Mac steps on a card.
- **2026-12-18: the desktop suite runs on Windows in CI; the UTM VM is optional** (replaces the full e2e's Windows walk in the local UTM VM). Fixes that only Windows shows (the host check, the service, long paths) had no end-to-end run unless someone had the VM, and it slows the whole Mac. A `windows-latest` runner runs the whole Playwright suite and the app's own host replacement on release pull requests, every night and on pull requests into `dev` that touch Windows ([Windows in CI](desktop.md#windows-in-ci)); the VM stays for what a runner can't show (the packaged installer, a real agent's sign-in, Windows on ARM).
- **2026-12-23: the main screens are pictured before and after each change, and a difference fails nothing.** The styles are shared, so a change can move screens nobody opens, and no test here sees that. A difference is usually meant, so a check that failed on one would be approved without a look; instead the agent running the pull request says of each changed screen whether it is meant, with the pictures beside it ([UI screenshots](../ui-screenshots.md)).

What the phones run and when: [their decisions](phones-in-ci.md#decisions-about-the-phones-runs).

### Why these tools

- Playwright's Electron launch (`_electron`) is documented as experimental, and launching the app directly bypasses the sandbox. Attaching over the DevTools protocol uses the sandbox as `npm run dev` starts it, and matches where Playwright's Electron support is heading.
- Maestro runs one YAML flow on both phones, which fits the rule that every iPhone change lands on Android and is checked on both (one locally, the other in CI). XCUITest stays available for iOS-only checks Maestro can't express.
- Computer Use is slower and holds the one screen and cursor, so it covers only what no in-app driver can reach.
