---
description: Read when you ask which computer, or the cloud, tests what at each stage of a change, or work on Codync from Linux or Windows.
---

# Who tests what

A change goes through the same stages whatever computer it is made on. **A computer tests only its own app**: a Mac the macOS app and, in its simulator, the iPhone app; Linux the Linux app; Windows the Windows app. **Android and the host's Rust tests run in cloud CI, whatever the computer**, and cloud CI decides whether a change passes.

| | Writing it | Before the pull request, and again after its reviews | Every push | Before the merge | Every night, on `dev` | A release |
| --- | --- | --- | --- | --- | --- | --- |
| iPhone app | Mac | **Mac**: the flows the change picks, its screens | – | – | Cloud | Cloud |
| macOS app | Mac | **Mac**: the specs the change picks | – | – | Cloud | Cloud |
| Linux app | Linux | **Linux**: the specs the change picks | – | Cloud | – | – |
| Windows app | Windows | **Windows**: the specs the change picks | – | Cloud, when it touches [what differs there](desktop.md#windows-in-ci) | Cloud | Cloud |
| Android app | – | **Cloud**: the flows, instrumented tests and Gradle checks the change picks | Cloud: build, unit tests, lint | Cloud | Cloud | Cloud |
| Rust: the host, the terminal UI | Any | **Cloud**: [the tests of what changed](host-tests.md#what-runs-and-when). **Mac**, before a push: [what only macOS runs](../pr-loops.md#macos-own-rust-tests-before-a-push) | Cloud: the same tests | Cloud, on Linux and Windows | – | Cloud, on macOS too |
| Formatting, lint, types, unit tests | Any | – | Cloud | – | – | Cloud |

- **Writing it** is what answers within a minute or so: compiling, lint, the one or two tests of the code being written, and the sandbox (`npm run dev`) to look at the screen.
- **What the change picks**: a script reads the diff ([how](../after-code-change/tiers-and-tests.md#how-tests-are-picked)). After the reviews, only what their fixes touch. The cloud's runs are started [with one command](in-the-cloud.md).
- **Before the merge**, at night and at a release, whole suites run, before the merge only those the change can reach ([which jobs](../pr-loops.md#which-jobs-run-when)).
- **What no job covers**: native steps, such as permission prompts and the tray, are checked on a Mac's screen, the microphone and real push messages on a real phone ([which](e2e-checks.md#what-computer-use-covers)).

**Working on Linux**, the app needs [a user that isn't root, a display and, on Ubuntu, an AppArmor profile](desktop.md#on-a-linux-computer); `tools/after-code-change/plan.mjs` says what is missing with the specs it picks (`e2e.lacks`).

**Not tried yet on a Linux or Windows computer someone works on.** The plan ran only on a Mac, with Linux and Windows given as its system, and the setup for Linux on GitHub's Ubuntu 24.04.

## Decisions

- **2026-12-30, the maintainer: one flow for every computer.** Android moved off the Mac on 2026-12-28 ([why](in-the-cloud.md#why-android-runs-there)), and the same now holds on Linux and Windows. An emulator needs KVM, which a cloud VM usually lacks, so there a change would have waited for one that can't start. It replaces the rule of 2026-12-11, by which Linux and Windows walked Android on an emulator of their own. The Rust tests left the computers the same day ([why](host-tests.md#what-runs-and-when)).
- **2026-12-30: the cloud doesn't run the desktop specs in a computer's place.** It would help only a Linux computer that isn't set up yet. That one is told what it lacks, and the whole suite runs on Linux before the merge anyway.
- **2026-12-11: the iPhone and the macOS app have no job on a pull request into `dev`.** The account has [five macOS runners at once](ci-jobs.md#keeping-the-five-macos-runners-busy), so a Mac walks them before the pull request, and the night and the release run them whole.
