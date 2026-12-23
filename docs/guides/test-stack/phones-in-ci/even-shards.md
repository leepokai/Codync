---
description: Read when one phone shard takes much longer than the others, or before you change how many there are or how flows are split.
---
# Shards that end together

Both phones' suites are split by how long each flow took before, and nobody edits a number.

- **The split.** The job that builds the app plans it once per run (`tools/ci-burn-in.mjs`, `split` in `tools/maestro-times.mjs`): the longest flow first, each to the shard with the least so far. Each shard gets its flows by name, so all of them come from one plan and "Re-run failed jobs" repeats the same flows.
- **The times.** `maestro-run.mjs --results` writes each flow's seconds, and after the shards the `times` job adds them to a small file, `flow-times.json`, in GitHub's cache (`flow-times-ios-…`, `flow-times-android-…`). It keeps the last five runs and only what passed; a flow counts with its median, so one slow machine doesn't move it. Runs of `main` (the nightly) and pushes to `dev` save it, pull requests only read it.
- **A new flow** counts as a middling one until a run has timed it.
- **No times** (the cache is empty, evicted after a week without a run, or unreadable): the flows are dealt out in turn and the whole suite runs.

A cache and not an artifact of the last runs: reading another run's artifacts takes the `actions: read` permission, and a called workflow that asks for more than `main`'s nightly file grants stops the whole night at startup.

**What a split can't even out**: a flow that fails runs once more, after the simulator boots again. `tasks.yaml` alone takes 20 minutes on an iPhone, so its retry made one shard last 100 minutes on 2026-12-23. When a shard is late, look for a retry in its log first.
