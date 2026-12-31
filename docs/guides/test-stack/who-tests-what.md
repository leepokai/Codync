---
description: Read when you ask which computer, or the cloud, tests what at each stage of a change, work on Codync from Linux or Windows, or the merge gate asks for a Mac's walk (needs_mac).
---

# Who tests what

A change goes through the same stages whatever computer it is made on. **A computer tests only its own app**: a Mac the macOS app and, in its simulator, the iPhone app; Linux the Linux app; Windows the Windows app. **Android and the host's Rust tests run in cloud CI, whatever the computer**, and cloud CI decides whether a change passes.

| | Writing it | Before the pull request, and again after its reviews | Every push | Before the merge | Every night, on `dev` | A release |
| --- | --- | --- | --- | --- | --- | --- |
| iPhone app | Mac | **Mac**: the flows the change picks | – | **Mac**, for [a change made elsewhere](#a-mac-walks-what-only-it-builds) | Cloud | Cloud |
| macOS app | Mac | **Mac**: the specs the change picks | – | The same | Cloud | Cloud |
| Linux app | Linux | **Linux**: the specs the change picks | – | Cloud | – | – |
| Windows app | Windows | **Windows**: the specs the change picks | – | Cloud, when it touches [what differs there](desktop.md#windows-in-ci) | Cloud | Cloud |
| Android app | – | **Cloud**: the flows, instrumented tests and Gradle checks the change picks | Cloud: build, unit tests, lint | Cloud | Cloud | Cloud |
| Rust: the host, the terminal UI | Any | **Cloud**: [the tests of what changed](host-tests.md#what-runs-and-when). **Mac**, before a push: [what only macOS runs](../pr-loops.md#macos-own-rust-tests-before-a-push) | Cloud: the same tests | Cloud, on Linux and Windows. **Mac**: what only macOS runs, of [a change made elsewhere](#a-mac-walks-what-only-it-builds) | – | Cloud, on macOS too |
| Formatting, lint, types, unit tests | Any | – | Cloud | – | – | Cloud |

- **Writing it** is what answers within a minute or so: compiling, lint, the one or two tests of the code being written, and the sandbox (`npm run dev`) to look at the screen.
- **What the change picks**: a script reads the diff ([how](../after-code-change/tiers-and-tests.md#how-tests-are-picked)). After the reviews, only what their fixes touch. The cloud's runs are started [with one command](in-the-cloud.md).
- **Before the merge**, at night and at a release, the cloud runs whole suites, before the merge only those the change can reach ([which jobs](../pr-loops.md#which-jobs-run-when)).
- **What no job covers**: native steps, such as permission prompts and the tray, are checked on a Mac's screen, the microphone and real push messages on a real phone ([which](e2e-checks.md#what-computer-use-covers)).

**Working on Linux**, the app needs [a user that isn't root, a display and, on Ubuntu, an AppArmor profile](desktop.md#on-a-linux-computer); `tools/after-code-change/plan.mjs` says what is missing with the specs it picks (`e2e.lacks`).

**Not tried yet on a Linux or Windows computer someone works on.** The plan ran only on a Mac, with Linux and Windows given as its system, and the setup for Linux on GitHub's Ubuntu 24.04.

## A Mac walks what only it builds

No other computer builds the iPhone app, or runs what the host and the desktop app do on macOS alone, and no job on a pull request into `dev` does either. So when a change made on Linux or Windows touches such code, a Mac walks it before the merge, and scripts see to that:

1. **The gate asks.** `tools/pr-gate.py`, run anywhere but on a Mac, lists those files as `mac`. Once the reviews are done, `--final` starts the slow jobs and exits 7 (`needs_mac`) at once, so the walk runs beside them. Run again, it waits for those jobs, then exits 7 until the walk is recorded too. With `--approve-ci <head>` it leaves the commit status `walk on a Mac` pending on that head, so from then on a gate run on a Mac asks too.
2. **`python3 tools/mac-walk.py <pr>` says what to do next.** On Linux and Windows it prints the message for a Codync bot on a Mac, whose answer comes back by itself, to the chat or thread that asked and never to a step of a workflow. So `after-code-change` ends here, and its `next` says how to ask and how to finish. With no such bot, the report says that this walk is missing, and the pull request stays open.
3. **The Mac walks it.** There the same command lists what to run: the Swift tests of what changed, which nobody could run while writing it, and the iPhone flows, the macOS app's specs and the host's Rust tests that those files pick. `--passed '<what ran>'` then sets the status to success. It refuses when another commit than the pull request's head is checked out, when something is uncommitted, and while the host's tests for macOS haven't passed there. What the walk finds broken is fixed and pushed without waiting for the slow jobs (`CODYNC_PUSH_UNSETTLED='the walk on a Mac' git push`): they start again on the new head.

- **What counts** (`files()` in that script): the iPhone app, its Xcode project, Apple's speech recognition, the App Store screenshots and any other Swift file under `apps/`; the desktop app's files for macOS and its changed lines that ask for macOS (`darwin`, `isMac`); [the Rust only macOS runs](../pr-loops.md#macos-own-rust-tests-before-a-push). Not what merely reaches the iPhone (the host's other code, `apps/shared/`, the texts every client shows), a page or a version bump.
- **A walk counts until that code changes again**: a push that leaves it alone needs no new one. `dev` merged in asks for one when `dev` changed one of the same files.
- **A change made on a Mac** was walked there before its pull request, so its gate finds no such status and asks nothing.
- **Someone else's pull request** runs on a Mac only [once the maintainer approved it](../security-check/outside-code.md#running-outside-code). The script says so on both computers.
- **What it can't see**: code pushed from Linux or Windows and merged from a Mac before any gate looked at it on the first computer. The gate reads the status on the pull request's last 100 commits only: with the pending one further back, a gate on a Mac asks for nothing. And it looks under `apps/` and `host/` alone: `packaging/dmg/background.swift`, which draws the background of the macOS app's disk image, asks for no walk.
- **Not tried yet**: a whole round trip between a Linux computer someone works on and a Mac. Each half ran on one Mac, the first with Linux given as its system, and posted nothing.

## Decisions

- **2026-12-30, the maintainer: a script asks for the Mac's walk, not an agent's memory.** Until then nothing built the iPhone side of such a change before it was in `dev`: the nightly run was the first to try it. Of the 253 changes to the apps or the host merged in the ten days before, 90 hold such code.
- **2026-12-30, the maintainer: one flow for every computer.** Android moved off the Mac on 2026-12-28 ([why](in-the-cloud.md#why-android-runs-there)), and the same now holds on Linux and Windows. An emulator needs KVM, which a cloud VM usually lacks, so there a change would have waited for one that can't start. It replaces the rule of 2026-12-11, by which Linux and Windows walked Android on an emulator of their own. The Rust tests left the computers the same day ([why](host-tests.md#what-runs-and-when)).
- **2026-12-30: the cloud doesn't run the desktop specs in a computer's place.** It would help only a Linux computer that isn't set up yet. That one is told what it lacks, and the whole suite runs on Linux before the merge anyway.
- **2026-12-11: the iPhone and the macOS app have no job on a pull request into `dev`** that builds or runs them; [the iPhone's UI rules](../clean-code/lint-rules.md#the-iphones-ui-rules) need no Mac and are checked there since 2026-12-31. The account has [five macOS runners at once](ci-jobs.md#keeping-the-five-macos-runners-busy), so a Mac walks them before the pull request, and the night and the release run them whole.
