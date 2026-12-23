---
description: Read when a Maestro run waits for its turn, or before you start several, limit one or split a suite.
---
# Several runs at once

Start `tools/maestro-run.mjs` when you need it, from any worktree and on either phone. There is no lock to look for and nobody to wait for first: a run takes its place in this computer's queue (`tools/work-queue.mjs`, a file in `~/.cache/codync-maestro`) and says what it waits for. Runs start in the order they came, once

- no other run is on their phones or their sandbox's host. Two phones of one sandbox go in one run (`--phones ios,android`), which gives a flow marked `alone` the host to itself; sandboxes [of their own](../../dev-app.md#worktree-sandboxes) go side by side.
- there is room for their phones: one for every 3 cores and 8 GB of memory (`phoneLimit` in `tools/work-queue.mjs`), which is three on a Mac with 10 cores and 32 GB, and one on GitHub's Mac runners (3 cores, 7 GB), where a second simulator took the runner offline. `CODYNC_MAX_PHONES=<n>` sets another number.
- fewer than two other heavy jobs run on this computer, builds and other flow runs included ([heavy work takes turns](../../working-together.md#heavy-work-takes-turns)). So three phones run at once when one of two runs has both its phones.

The iPhone's [pictures](../../ui-screenshots.md) take their place in the same queue while their simulator runs, as one phone.

`--minutes <n>` ends a run that long after its turn came. Give that rather than a `timeout` around the command, which would count the wait. An agent starts it [through `run-long.py`](../../clean-code.md#waiting-for-anything-else), whose `--limit` counts the wait too: leave room for both.

A run that is stopped takes Maestro's driver off the phone, puts the simulator's settings back and leaves the queue. One that was killed outright can't: its place is free as soon as another run looks, and the next run on its phone first ends what it left there: its Maestro, or, when that was killed too, the `xcodebuild` that would start the old iPhone driver again in the middle of the new one's start.

To split a suite over two sandboxes, start two runs, `--name a --shard 1/2` and `--name b --shard 2/2`.

What two Maestro processes would share: [kept apart](kept-apart.md).
