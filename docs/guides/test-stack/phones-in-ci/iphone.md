---
description: Read when a job of ios-e2e.yml or its nightly fails, or before you change the workflows.
---
# iPhone in CI

**iPhone** (`ios-e2e.yml` and `kit.yml`, macOS runners): only on release pull requests (`dev` into `main`), whatever they change, and every night on `dev`, [an accepted trade-off](../macos.md#accepted-the-iphones-unit-tests-dont-hold-a-pull-request-into-dev) ([`ios-e2e-nightly.yml` and `kit-nightly.yml`](nightly.md)).

`ios-e2e.yml` builds the iOS Dev app (`ios-app`, its bundle tarred, artifact `ios-e2e-app`) and the macOS debug host (`ios-host`, `ios-e2e-host`) once, side by side, and five `iPhone simulator · i of 5` jobs (job `iphone`) each download both, boot a simulator and run `tools/ci-e2e-flows.sh` on [its share of the flows](even-shards.md), the same runner, results and job summary as Android's shards.

The whole suite on one simulator ran past its 280-minute limit on 2026-12-12 (the app froze more the longer it ran, and every failed flow ran twice). In December 2026 the flows took about 195 minutes in all: 39 for each of five shards, plus about 5 of setup and up to 8 of Maestro starting, and the two builds take 4 to 9 minutes side by side. Five is as many as the account has macOS runners: the other jobs fill the gaps, and a sixth shard adds its setup without ending the whole sooner ([the five runners](../macos.md#keeping-the-five-runners-busy)). Only the shard with `remote-screen.yaml` installs ffmpeg, which takes Homebrew 3 to 6 minutes.

A shard's flows have a 105-minute step limit inside its 2-hour job (90 cut off a slow runner's retry run), so a cut-off shard still writes its summary and uploads its report (`ios-e2e-shard-<shard>`); whenever Maestro's driver stops answering, `tools/ci-ios-hang-samples.sh` samples the app for 5 seconds into `~/.maestro/tests/hangs/`, uploaded with the report, so a "main thread busy for 30.0s" failure comes with the app's stacks; `iphone-reconnect` runs the [reconnect test](../host-tests/iphone-reconnect.md); `kit.yml` runs the Kit's Swift tests.

Which of these a pull request waits for: [phones in CI](../phones-in-ci.md).
