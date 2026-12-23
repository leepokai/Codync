---
description: Read when a job of android-e2e.yml fails before or beside its flows, or before you change the workflow.
---
# Android in CI

**Android** (`android-e2e.yml`, on every pull request and push to `dev` that touches the phones, `apps/maestro`, `host/` or the runner, and [every night](nightly.md); on a pull request into `dev`, on its [final run](../../pr-loops.md#the-outer-loop-final-gate)). One job builds the debug app and its instrumented tests and another the Linux debug host, once per run (each emulator job used to build its own, and a plugin repository that didn't answer failed one in three); the emulator jobs download both (artifacts `android-e2e-apks`, `android-e2e-host`, kept 7 days so "Re-run failed jobs" reuses them):

- `android-instrumented`: the instrumented suite (`apps/android/app/src/androidTest`) through `am instrument` (`tools/ci-android-instrumented.sh`) on an emulator with a hardware keyboard, about 10 minutes; the `Live*` suites skip themselves without a fixture host, and the tests `tools/ci-android-instrumented-skip.txt` lists are left out, each with why it can't run there (none at the moment: the 17 the suite's first CI run left out on 2026-12-11 were brought up to date or fixed).
- `Android emulator · i of 6` (job `android`, 6 shards): every Maestro flow CI can run, [split by how long each takes](even-shards.md). Each shard starts the downloaded host the way a sandbox does (`tools/ci-e2e-host.sh` writes the `sandbox.json` that `tools/maestro-run.mjs` reads), and its emulator, like the iPhone shards' simulator, has the name that sandbox's would (`codync-Codync`, `Codync Codync`), so `maestro-run.mjs` finds it as it does on a developer's computer.

  `tools/ci-e2e-flows.sh` runs the flows that clear the app, pairs the signed-out phone (`tools/ci-e2e-pair.sh`: it tries pairing up to three times; `signed-out-pairing.js` asks the host for a new link right before the flow types it, and a link's code lasts ten minutes), then runs the flows that need that computer; a flow that fails runs once more.
