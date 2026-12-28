---
description: Read before you build, test or look at the Android app from a Mac, when a tool refuses to start an emulator or Gradle there, or to run chosen Android flows on a branch before its pull request.
---

# Android in the cloud

**On a Mac, all Android work of a change runs in cloud CI**: building, unit tests, lint, instrumented tests, Maestro flows, screenshots. Decided by the maintainer on 2026-12-28. An emulator holds 3 to 7 GB and Gradle's Java about 2 more on a Mac several worktrees share, while a Linux runner is there within seconds. The iPhone simulator and the desktop walk stay on the Mac: macOS runners are few and queue for up to 40 minutes.

Tools hold this, not this page: the emulator tools, `apps/android/settings.gradle.kts` and Claude Code's Bash hook refuse on macOS and name the command below. CI, Linux and Windows are as they were, and so is Android Studio.

## Run it

Commit, push the branch (no pull request needed), then:

```sh
python3 tools/run-long.py -- 'node tools/android-cloud.mjs --tags smoke,tasks --instrumented ChatLayoutTest --gradle all'
```

| Option | Runs |
| --- | --- |
| `--tags <tag>,…` | the Maestro flows with these tags that CI can run; it names the ones it can't |
| `--flows <file>.yaml,…` | these flows |
| `--instrumented <Class>,…` | instrumented tests: `Class`, `Class#method` or `all` |
| `--gradle all` | what `android.yml` runs on a pull request: build, unit tests, lint |
| `--gradle '<tasks>'` | these Gradle tasks, such as `':app:testDebugUnitTest --tests *Roster*'` |
| `--all` | everything a pull request's final run has (about half an hour, 8 emulators) |
| `--no-wait` | starts the run, prints its id and ends |
| `--run <id>` | waits for that run and brings back its results |

- **Ask for all you need in one run**, and only for what the change touches. A newer run cancels the branch's older one, and a second one on the same commit is refused while the first runs.
- **Go on meanwhile**: start with `--no-wait` before the iPhone's and the desktop's walk, collect with `--run <id>` after.
- **It takes about 12 minutes** for a few flows, two instrumented classes and the Gradle checks together, each job queued 5 to 7 seconds (2026-12-28): 4 to 5 for the builds, the rest on the emulators. Flows go on up to three of them.
- It ends 0 when all passed, 1 when something failed, and prints each job with the time it queued and ran, and each flow.

## What comes back

`build/android-cloud/<run>/` holds one folder per artifact: Maestro's folder of every flow (its report, each `takeScreenshot`, the screen at a failure), logcat, the host's log, the instrumentation output. An `--all` run brings back only the folders of jobs where something failed, and each flow's result.

- **To see a screen**, add `- takeScreenshot: <name>` to the flow that reaches it. The app's screens in both themes and every language are also [drawn without an emulator](../ui-screenshots.md#in-ci) on each pull request into `dev`.
- **Drawing speed can't be measured there**: `gfxinfo.txt` counts the app's frames, but two runs of the same app and flows gave 833 frames with a median of 89 ms and 695 with 150 ms (2026-12-28). The emulator draws in software, on a runner of varying speed.
- **An APK** is in the artifact `android-e2e-apks` of a run with flows: `gh run download <run> -n android-e2e-apks`.
- **A fault before and after its fix** takes two runs: push the test alone, run it, push the fix, run it again. Both links are the evidence.

## In a change

[after-code-change](../after-code-change.md) does this by itself on a Mac, when the change reaches Android ([what is picked](../after-code-change/tiers-and-tests.md#how-tests-are-picked)):

| When | What runs in the cloud |
| --- | --- |
| The walk before the pull request | The flows, instrumented tests and Gradle checks the change picks, started first, while the iPhone and the desktop are walked here. The pull request opens only once it passed |
| The walk after the reviews | Only what the review fixes touched; nothing when they changed no code Android has |
| The final gate | Everything, on the settled head, as on every pull request into `dev` |

A failure in either walk is fixed and pushed, and only the flows that failed or that the fix touches run again: **three rounds of fixing at most**, then the change stops and is reported, unmerged. Once the second walk passes, the fast checks run again on what it pushed, before the final gate.

A change that stops before its pull request (`"ship": false`) and someone else's branch get no push, so no run either: their pull request's final run covers Android.

## Android on the Mac after all

Only when the maintainer asked for a run on this Mac, or a fault was shown not to appear in the cloud. Never for speed or convenience. Say which, and why, before the command:

```sh
CODYNC_ANDROID_HERE='<which of the two, and why>' node tools/android-emulator.mjs start
```

It is for that one command and is printed with it. An emulator started this way closes when its flows end, with the agent that started it, and an hour after its boot at the latest (`--minutes=<n>` for another time).

Unverified, since neither an emulator nor Gradle was started on a Mac for it (2026-12-28): that an emulator closes after its flows and with its agent (its time limit is tested with a stand-in for the emulator), the refusal in `settings.gradle.kts`, and that Android Studio still syncs.

A release needs neither: CI builds, signs and uploads the Android app.

## Flows CI can't run

A flow's header says why (`# maestro-run: not in CI: <why>`), and [Phones in CI](phones-in-ci.md#the-flows-ci-runs) sums it up. They need a person, a provider's key, a real cloud computer or a second computer. A change to such a flow says in its pull request that Android's side was not walked. The same goes for an Android build on a worktree's own local cloud (`-PcodyncCloudUrl`), which no runner can reach.
