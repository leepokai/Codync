---
description: Read when a job of ios-e2e.yml or its nightly fails, or before you change the workflows.
---
# iPhone in CI

**iPhone** (`ios-e2e.yml` and `kit.yml`, macOS runners): only on release pull requests (`dev` into `main`), whatever they change, and every night on `dev`, [an accepted trade-off](../macos.md#accepted-the-iphones-unit-tests-dont-hold-a-pull-request-into-dev) (`ios-e2e-nightly.yml`: a schedule starts only from `main`, which has no `ios-e2e.yml` until a release, so this small file, the same on both branches, calls `dev`'s and grants every permission its jobs ask for, or GitHub refuses the run at startup).

`ios-e2e.yml` builds the iOS Dev app (`ios-app`, its bundle tarred, artifact `ios-e2e-app`) and the macOS debug host (`ios-host`, `ios-e2e-host`) once, side by side, and five `iPhone simulator · i of 5` jobs (job `iphone`) each download both, boot a simulator and run `tools/ci-e2e-flows.sh --all --shard i/5`, the same runner, results and job summary as Android's shards.

The whole suite on one simulator ran past its 280-minute limit on 2026-12-12 (the app froze more the longer it ran, and every failed flow ran twice); that run's timings give each of five shards 35 to 40 minutes of flows (round-robin, as Android's) plus about 8 minutes of setup, and the two build jobs take about 20 minutes side by side.

A shard's flows have a 105-minute step limit inside its 2-hour job (90 cut off a slow runner's retry run), so a cut-off shard still writes its summary and uploads its report (`ios-e2e-shard-<shard>`); whenever Maestro's driver stops answering, `tools/ci-ios-hang-samples.sh` samples the app for 5 seconds into `~/.maestro/tests/hangs/`, uploaded with the report, so a "main thread busy for 30.0s" failure comes with the app's stacks; `iphone-reconnect` runs the [reconnect test](../host-tests/iphone-reconnect.md); `kit.yml` runs the Kit's Swift tests.

Which of these a pull request waits for: [phones in CI](../phones-in-ci.md).
