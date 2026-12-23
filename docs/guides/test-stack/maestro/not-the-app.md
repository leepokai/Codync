---
description: Read when every flow fails at once, a tag matches nothing, a system dialog covers the app or a tap on Send does nothing.
---
# Failures that aren't the app's

Four things that look like failures but aren't the app's:

- Every flow fails on "Connect a computer": the sandbox isn't in the phone's account. An earlier "Not now" on the desktop's *Add to account* (a spec's `attach()`) keeps it out: click *Add to account* in the sandbox app, then on each phone *Ask for access* and approve its code with `CODYNC_HOME=~/.codync-dev-<sandbox name> apps/desktop/build/native/codync-host access --port <sandbox port> approve <code>`.

- A tag no flow carries yet makes Maestro stop with "Include / Exclude tags did not match any Flows" and exit 1. Leave out area tags that have no flows.
- Right after a cold boot the emulator can cover the app with "Pixel Launcher isn't responding", and the flow fails on its first assertion. Maestro's folder, which the runner prints after a failure, has the screen at that moment: when a system dialog covers the app, clear it with `adb -s <serial> shell am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS` and run again. It happened twice in a row on 2026-11-03 until the dialog was cleared.
- On iOS, `inputText` types as a hardware keyboard and hides the simulator's keyboard until the next touch brings it back, which lifts the composer: a `tapOn: "Send"` right after the typing can land on the keyboard and send nothing (`reply-part.yaml` failed this way about half the time). Touch the field first and `waitForAnimationToEnd`, as `reply-part.yaml` does, or wait for a keyboard key, as `compaction.yaml` does.
