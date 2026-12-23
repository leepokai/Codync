---
description: Read when Android e2e or iOS e2e fails, or to know which pull requests run the phones.
---
# Phones in CI

Two workflows run the phones' end-to-end tests: `.github/workflows/android-e2e.yml` on Linux for Android, `.github/workflows/ios-e2e.yml` on macOS for the iPhone. A shard where a flow failed, even one that then passed on its retry, keeps Maestro's folders, with the screen at each failure, for 14 days (artifacts `android-e2e-shard-<n>`, `ios-e2e-shard-<n>`): look there before fixing a flaky flow.

| When | Android emulator (Linux, for KVM) | iPhone (macOS) |
| --- | --- | --- |
| PR into `dev` or push to `dev` touching the phone apps, `apps/maestro`, `host/` or the runner | the instrumented suite, and every flow CI can run on 6 emulators | nothing: walked locally on a Mac |
| Release PR (`dev` → `main`) | the same, when it touches those | every flow CI can run on 5 simulators, the reconnect test and the Kit tests, always |
| Every night, on `dev` ([the nightly runs](phones-in-ci/nightly.md)) | the same | the same |

A pull request into `dev` runs none of the iPhone's jobs: a change developed on a Mac walks its iPhone flows on the worktree's simulator ([minimal e2e](e2e-checks.md#minimal-e2e-by-the-computers-os)), and the account's five macOS runners stay free. `tools/pr-gate.py` follows the same split: into `dev` it never waits for them (they don't start), into `main` it isn't settled until `iOS Kit / test`, every `iOS e2e / iPhone simulator · i of n` its checks name and `iOS e2e / iphone-reconnect` have passed on the head commit (`RELEASE_CHECKS`; a shard count change needs no gate change), and `release-pr` waits up to seven hours for them.

The phones' [UI screenshots](../ui-screenshots.md#in-ci) run apart from these: Android's need no emulator and are drawn on every pull request into `dev` that can change one, the iPhone's on a release pull request and every night.

| When you | Read |
|---|---|
| Need the Android jobs | [Android](phones-in-ci/android.md) |
| See the emulator not boot, not launch the app or show a dialog | [Android emulator](phones-in-ci/android-emulator.md) |
| Need the iPhone jobs | [iPhone](phones-in-ci/iphone.md) |
| See taps take minutes | [Speed](phones-in-ci/speed.md) |
| See one shard take much longer than the others | [Even shards](phones-in-ci/even-shards.md) |
| See only the nightly fail | [Nightly runs](phones-in-ci/nightly.md) |
| Look for a failed flow's report, or see Maestro's driver gone | [Results](phones-in-ci/results.md) |
| Leave a flow out of CI, or give it a setup script | [Flows CI runs](phones-in-ci/flows.md) |
| Ask why it is split this way | [Decisions](phones-in-ci/decisions.md) |
