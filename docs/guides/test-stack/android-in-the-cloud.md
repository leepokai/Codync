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
- It ends 0 when all passed, 1 when something failed, and prints each job with the time it queued and ran, and each flow.

## What comes back

`build/android-cloud/<run>/` holds one folder per artifact: Maestro's folder of every flow (its report, each `takeScreenshot`, the screen at a failure), logcat, the host's log, the instrumentation output.

- **To see a screen**, add `- takeScreenshot: <name>` to the flow that reaches it. The app's screens in both themes and every language are also [drawn without an emulator](../ui-screenshots.md#in-ci) on each pull request into `dev`.
- **An APK** is in the artifact `android-e2e-apks` of a run with flows: `gh run download <run> -n android-e2e-apks`.
- **A fault before and after its fix** takes two runs: push the test alone, run it, push the fix, run it again. Both links are the evidence.

## Android on the Mac after all

Only when the maintainer asked for a run on this Mac, or a fault was shown not to appear in the cloud. Never for speed or convenience. Say which, and why, before the command:

```sh
CODYNC_ANDROID_HERE='<which of the two, and why>' node tools/android-emulator.mjs start
```

It is for that one command and is printed with it. An emulator started this way closes when its flows end, with the agent that started it, and an hour after its boot at the latest (`--minutes=<n>` for another time).

A release needs neither: CI builds, signs and uploads the Android app.

## Flows CI can't run

A flow's header says why (`# maestro-run: not in CI: <why>`), and [Phones in CI](phones-in-ci.md#the-flows-ci-runs) sums it up. They need a person, a provider's key, a real cloud computer or a second computer. A change to such a flow says in its pull request that Android's side was not walked.
