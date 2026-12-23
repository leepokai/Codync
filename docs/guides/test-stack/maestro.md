---
description: Read before you run Maestro flows on the iPhone simulator or the Android emulator.
---
# Phones: Maestro

One flow in `apps/maestro/` serves both phones: it launches the iPhone or Android Dev app by platform (`runFlow` with `when: platform`) and asserts the same copy, since the apps match screen for screen. Run the tags [the check needs](e2e-checks/by-tool.md) with the runner, on the phone this computer covers ([minimal e2e](e2e-checks.md#minimal-e2e-by-the-computers-os)):

```sh
node tools/maestro-run.mjs --tags smoke,<area>   # --dry-run prints the runs without starting them
node tools/maestro-run.mjs --flows new-session.yaml   # those flows only, to rerun a failure
```

It finds the worktree's sandbox (port, token; `--name <name>` picks another of this worktree's) and that sandbox's running phone (on a Mac its simulator, elsewhere its emulator; `--phones ios,android` picks one or both, such as both on a Mac when a change needs it, and `--devices "<udid>,<serial>"` names any others), takes the Maestro lock, and passes each flow the stand-in agents its header names (`-e TASK_AGENT="$PWD/…"`).

One `-e` holds one value for a whole Maestro run, so flows naming one variable for different scripts go in runs of their own, and flows that clear the app's state (`clearState: true`: `welcome`, `continue-without-account`, `sign-in-cancel`, …) run last in a run of their own: mixed into one `--include-tags` run they signed the phones out under the others (85 failures in one run, Dec 2026).

When two phones share the sandbox's one host, a flow that reads state of the host's that the other phone's flows change (Claude Code's usage: `usage-guard`, `thread-header`, `usage-logins`; the apps with MCP access, which the other phone's run adds to: `mcp-access`) says `# maestro-run: alone` in its header, and the runner gives it each phone in turn with nothing beside it: run beside the other phone, the iPhone's cleanup set Claude back to 5% while Android's `usage-guard` still needed 91%, and `usage-chooser` hid Claude under `thread-header`.

Don't run a plain `maestro test --include-tags` over several tags. A run's `commands*.json` and `maestro.log` can hold the sandbox host's token (`HOST_TOKEN`): attach only its pictures to a pull request.

The phones are the sandbox's own simulator `Codync <sandbox name>` (`node tools/ios-simulator.mjs start`) and emulator `codync-<sandbox name>` (`node tools/android-emulator.mjs start`), used [the same way](../dev-app.md#worktree-sandboxes). Install the worktree's builds first: `tools/xcodebuild.sh … -scheme "iOS Dev" -configuration DevDebug -derivedDataPath build/dd` for the simulator, `./gradlew :app:assembleDebug` for the emulator.

**One Maestro batch per Mac.** Use `tools/maestro-run.mjs`. It holds `/private/tmp/claude-$(id -u)/maestro.lock` across the batch, including retries and both children of a paired run. If busy, wait or skip and report. Never remove another run's lock. The iPhone's [pictures](../ui-screenshots.md) hold it too while their simulator runs, and wait for their turn by themselves (`tools/maestro-lock.mjs`). Finish Playwright and its cleanup before Maestro on the same host, including reruns. Playwright removes bots created during its run.

| When you | Read |
|---|---|
| Run a flow that signs in, clears the app or chooses a computer | [Sign-in and first run](maestro/sign-in.md) |
| See a flow fail and doubt it is the app | [Failures that aren't the app's](maestro/not-the-app.md) |
| Want two Android emulators at once | [Several runs](maestro/several-runs.md) |
| Write a flow | [Writing flows](writing-tests/maestro-flows.md) |
