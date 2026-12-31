---
description: Read when a tool refuses to run Android on this computer, or to have cloud CI run chosen Android flows or host tests on a branch before its pull request, or draw Android's screens.
---

# Tests in the cloud, before the pull request

`tools/cloud-tests.mjs` has cloud CI run chosen tests of a pushed branch and brings back what they found. Before a change's pull request, it runs the tests no computer runs, whatever computer the change is made on ([who tests what](who-tests-what.md)): the host's Rust tests, and all of Android: building, unit tests, lint, instrumented tests, Maestro flows, screenshots. Cloud CI is GitHub's machines here, not the Codync cloud in `cloud/`, which has [tests of its own](../cloudflare-testing.md).

## Contents

- [Run it](#run-it)
- [What comes back](#what-comes-back)
- [When a failure isn't clear](#when-a-failure-isnt-clear)
- [In a change](#in-a-change)
- [Why Android runs there](#why-android-runs-there)
- [Android on this computer after all](#android-on-this-computer-after-all)
- [Flows CI can't run](#flows-ci-cant-run)

## Run it

Commit, push the branch (no pull request needed), then:

```sh
python3 tools/run-long.py -- 'node tools/cloud-tests.mjs --tags smoke,tasks --instrumented ChatLayoutTest --gradle all'
```

| Option | Runs |
| --- | --- |
| `--tags <tag>,…` | the Maestro flows with these tags that CI can run; it names the ones it can't |
| `--flows <file>.yaml,…` | these flows |
| `--instrumented <Class>,…` | instrumented tests: `Class`, `Class#method` or `all` |
| `--gradle all` | what `android.yml` runs on a pull request: build, unit tests, lint |
| `--gradle '<tasks>'` | these Gradle tasks, such as `':app:testDebugUnitTest --tests *Roster*'` |
| `--pictures` | the app's main screens, [before and after the branch's change](../ui-screenshots.md#android-in-the-cloud) |
| `--text-fit` | the texts on those screens that [don't fit their box](../ui-screenshots.md#text-that-fits) |
| `--all-android` | everything Android has on a pull request's final run (about half an hour, 8 emulators) |
| `--rust` | the host tests of what the branch changed ([what is picked](host-tests.md#what-runs-and-when)) |
| `--no-wait` | starts the runs, prints their ids and ends |
| `--run <id>,…` | waits for those runs and brings back their results |

- **Ask for all you need at once**, and only for what the change touches: Android and the host each get a run of their own, side by side. A newer run cancels the branch's older one of the same kind, and a second one on the same commit is refused while the first runs.
- **On Windows** run `node tools/cloud-tests.mjs` by itself: `run-long.py` is for macOS and Linux only.
- **Go on meanwhile**: start with `--no-wait` before the walk here, collect with `--run <id>,…` after.
- **Android takes about 12 minutes** for a few flows, two instrumented classes and the Gradle checks together, each job queued 5 to 7 seconds (2026-12-28): 4 to 5 for the builds, the rest on the emulators, up to three for the flows.
- **The host's tests take about 7 minutes** when a change picks some of them and 15 for the whole suite on its four machines ([medians](host-tests.md#what-runs-and-when)), once they have a machine.
- **At a busy hour a run mostly waits for machines.** From 19:07 to 20:26 UTC on 2026-12-30, half of the 29 jobs of five runs waited over 4 minutes for one, the longest 13, while no job ran longer than 17. Two Android flows took 28 and 39 minutes ([run](https://github.com/leepokai/Codync/actions/runs/52819925507), [run](https://github.com/leepokai/Codync/actions/runs/52826002326)), the host's whole suite 25 and 44 ([run](https://github.com/leepokai/Codync/actions/runs/52819922311), [run](https://github.com/leepokai/Codync/actions/runs/52825998783); two short jobs, gone since, still waited before it). All passed: wait on, and past `run-long.py`'s hour collect the run with `--run <id>`.
- It ends 0 when all passed, 1 when something failed, and prints each job with the time it queued and ran, and each flow.

## What comes back

`build/cloud-tests/<run>/` holds one folder per artifact: Maestro's folder of every flow (its report, each `takeScreenshot`, the screen at a failure), logcat, the host's log, the instrumentation output, and what `--pictures` and `--text-fit` drew (`android-screens`). An `--all-android` run brings back only the folders of jobs where something failed, and each flow's result; the host's tests leave none. A failed job's log is in the file the last line names.

- **To see a screen**, add `- takeScreenshot: <name>` to the flow that reaches it. The app's main screens in both themes need no flow: `--pictures` [draws them](../ui-screenshots.md#android-in-the-cloud) without an emulator.
- **Drawing speed can't be measured there**: `gfxinfo.txt` counts the app's frames, but two runs of the same app and flows gave 833 frames with a median of 89 ms and 695 with 150 ms (2026-12-28). The emulator draws in software, on a runner of varying speed.
- **An APK** is in the artifact `android-e2e-apks` of a run with flows: `gh run download <run> -n android-e2e-apks`.
- **A fault before and after its fix** takes two runs: push the test alone, run it, push the fix, run it again. Both links are the evidence.

## When a failure isn't clear

In this order, each only when the one before said nothing:

1. Look at the pictures and logs it brought back.
2. Run that one test again, by its name. One that passes now is [flaky](flaky.md): find why.
3. Run it on this computer: a host test by its name, Android only for [a reason](#android-on-this-computer-after-all).

**A job that stopped before its first flow** has tested nothing: start the same run again. On a machine that took 211 s to boot its emulator, `tools/ci-android-display.sh` found no status bar and ended the job ([run](https://github.com/leepokai/Codync/actions/runs/52782295201), 2026-12-30); the next run on that commit passed.

## In a change

[after-code-change](../after-code-change.md) needs nobody to choose the tests: `tools/after-code-change/plan.mjs` [picks them](../after-code-change/tiers-and-tests.md#how-tests-are-picked) and gives the command that starts them (`e2e.cloud`), the same on every computer. Whoever walks the change adds `--pictures` to it when the change alters what a screen of the Android app shows, since its pull request needs that screen [before and after](../after-code-change.md#screenshots). The plan never adds it: [nothing draws screens by itself](../ui-screenshots.md#why-by-hand).

| When | What runs in the cloud |
| --- | --- |
| The walk before the pull request | That command, started first, while the rest is walked here. The pull request opens only once both passed |
| The walk after the reviews | Only what the review fixes touched of Android; nothing when they changed no code it tests. Their pushes ran the Rust tests |
| The final gate | Everything, on the settled head, as on every pull request into `dev` |

A failure in either walk is fixed and pushed, and only the tests that failed or that the fix touches run again: **three rounds of fixing at most**, then the change stops and is reported, unmerged. Once the second walk passes, the fast checks run again on what it pushed, before the final gate.

A change that stops before its pull request (`"ship": false`) and someone else's branch get no push, so no run either: their pull request's final run covers it, but for the pictures, which it never draws.

## Why Android runs there

**Decided by the maintainer, 2026-12-28 for the Mac, 2026-12-30 for every computer.** An emulator holds 3 to 7 GB and Gradle's Java about 2 more on a computer several worktrees share, and a cloud VM usually has no KVM to run one on, while a Linux runner is there within seconds. The iPhone simulator and the macOS app stay on the Mac: macOS runners are few and queue for up to 40 minutes.

The emulator tools, `apps/android/settings.gradle.kts` and Claude Code's Bash hook refuse and name the command above. CI, Dependabot and Android Studio are let through.

## Android on this computer after all

Only when the maintainer asked for a run on this computer, or a fault was shown not to appear in the cloud. Never for speed or convenience. An outside contributor, who can't start our runs, has a third reason: a fork. They can also leave Android to their pull request, which CI tests by itself. Say which it is, and why, before the command:

```sh
CODYNC_ANDROID_HERE='<which of these, and why>' node tools/android-emulator.mjs start
```

It is for that one command and is printed with it. An emulator started this way closes when its flows end, with the agent that started it, and an hour after its boot at the latest (`--minutes=<n>` for another time).

Unverified, since neither an emulator nor Gradle was started on a computer of ours for it: the refusal in `settings.gradle.kts`, that it lets Dependabot and Android Studio through, and that an emulator closes after its flows and with its agent (its time limit is tested with a stand-in for the emulator).

A release needs neither: CI builds, signs and uploads the Android app.

## Flows CI can't run

A flow's header says why (`# maestro-run: not in CI: <why>`), and [Phones in CI](phones-in-ci.md#the-flows-ci-runs) sums it up. They need a person, a provider's key, a real cloud computer or a second computer. A change to such a flow says in its pull request that Android's side was not walked. The same goes for an Android build on a worktree's own local cloud (`-PcodyncCloudUrl`), which no runner can reach.
