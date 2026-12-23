---
description: Read before you run Maestro flows on the iPhone simulator or the Android emulator.
---
# Phones: Maestro

One flow in `apps/maestro/` serves both phones: it launches the iPhone or Android Dev app by platform (`runFlow` with `when: platform`) and asserts the same copy, since the apps match screen for screen. Run the tags [the check needs](e2e-checks/by-tool.md) with the runner, on the phone this computer covers ([minimal e2e](e2e-checks.md#minimal-e2e-by-the-computers-os)):

```sh
node tools/maestro-run.mjs --tags smoke,<area>   # --dry-run prints the runs without starting them
node tools/maestro-run.mjs --flows new-session.yaml   # those flows only, to rerun a failure
```

It finds the worktree's sandbox (port, token; `--name <name>` picks another of this worktree's) and that sandbox's running phone (on a Mac its simulator, elsewhere its emulator; `--phones ios,android` picks one or both, such as both on a Mac when a change needs it, and `--devices "<udid>,<serial>"` names any others), waits for [its turn](maestro/several-runs.md), and passes each flow what its header asks for on a `# maestro-run:` line: the stand-in agents (`-e TASK_AGENT="$PWD/…"`), a value only you can give (`-e LOGIN_PROFILE=<…>`, taken from the environment), a script to start first (`setup <script>`), or a phone with nothing beside it (`alone`).

One `-e` holds one value for a whole Maestro run, so flows naming one variable for different scripts go in runs of their own, and flows that clear the app's state (`clearState: true`: `welcome`, `continue-without-account`, `sign-in-cancel`, …) run last in a run of their own: mixed into one `--include-tags` run they signed the phones out under the others (85 failures in one run, Dec 2026).

When two phones share the sandbox's one host, a flow that reads state of the host's that the other phone's flows change (Claude Code's usage: `usage-guard`, `thread-header`, `usage-logins`; the apps with MCP access, which the other phone's run adds to: `mcp-access`; what the flow itself sets on the computer: `access-rules`, `network-rules`, `computer-name`, `thread-retention`) says `# maestro-run: alone` in its header, and with more than one phone the runner gives it each in turn with nothing beside it: run beside the other phone, the iPhone's cleanup set Claude back to 5% while Android's `usage-guard` still needed 91%, and `usage-chooser` hid Claude under `thread-header`.

Don't run a plain `maestro test --include-tags` over several tags. A run's `commands*.json` and `maestro.log` can hold the sandbox host's token (`HOST_TOKEN`): attach only its pictures to a pull request.

The phones are the sandbox's own simulator `Codync <sandbox name>` (`node tools/ios-simulator.mjs start`) and emulator `codync-<sandbox name>` (`node tools/android-emulator.mjs start`), used [the same way](../dev-app.md#worktree-sandboxes). Install the worktree's builds first: `tools/xcodebuild.sh … -scheme "iOS Dev" -configuration DevDebug -derivedDataPath build/dd` for the simulator, `./gradlew :app:assembleDebug` for the emulator.

Finish Playwright and its cleanup before Maestro on the same host, including reruns: Playwright removes the bots created during its run.

| When you | Read |
|---|---|
| Run a flow that signs in, clears the app or chooses a computer | [Sign-in and first run](maestro/sign-in.md) |
| See a flow fail and doubt it is the app | [Failures that aren't the app's](maestro/not-the-app.md) |
| See a run wait, or test from two worktrees at once | [Several runs](maestro/several-runs.md) |
| Would start `maestro` yourself, or change how the runner does | [What it keeps apart](maestro/kept-apart.md) |
| Write a flow | [Writing flows](writing-tests/maestro-flows.md) |
