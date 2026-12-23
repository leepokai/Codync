---
description: Read to run Maestro flows on two Android sandboxes, or two iPhone ones, of a worktree.
---
# Several Maestro runs

**Two local Android sandboxes.** On Apple Silicon with Maestro 2.13.0, [prepare two named sandboxes](../../dev-app.md#worktree-sandboxes) in this worktree. Run this from the repository root. Two iPhone sandboxes run one batch after the other: `--name a --phones ios`, then the same with `b`.

```sh
node tools/maestro-run.mjs --android-sandboxes a,b --tags onboarding
```

The runner checks both hosts with authenticated `hello`, looks up each matching AVD and sends alternating selected flows to each sandbox. Use at least two flows. Pair each phone to its own host first for flows that need sign-in. The runner checks serials again before each attempt, assigns driver host ports 27351 and 27352, and prints each attempt's private directory under the sandbox home for its JVM home, logs, screenshots and JUnit report. The batch fails if either side fails. An ADB disconnect can still fail a run. Check the serial and retry after Android is ready.

Keep flows marked `alone` or `setup`, explicit devices, CI results, other versions, iOS and mixed platforms on the ordinary exclusive runner. Maestro 2.1.0 shared Android port 7001 and same-second log directories. The hidden `--driver-host-port` flag was tested here only on 2.13.0. Never launch independent Maestro processes alongside the runner.
