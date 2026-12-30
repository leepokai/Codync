---
description: Read before you run, write or fix a Maestro flow on the iPhone simulator or the Android emulator, or when a run waits or fails without the app's fault.
---

# Phones: Maestro

One flow in `apps/maestro/` serves both phones: it launches the iPhone or Android Dev app by platform (`runFlow` with `when: platform`) and asserts the same copy, since the apps match screen for screen. Run the tags [the check needs](e2e-checks.md#e2e-checks-by-tool) with the runner, on a Mac's iPhone simulator; Android's run [in the cloud](in-the-cloud.md):

```sh
node tools/maestro-run.mjs --tags smoke,<area>   # --dry-run prints the runs without starting them
node tools/maestro-run.mjs --flows new-session.yaml   # those flows only, to rerun a failure
```

It finds the worktree's sandbox, which must run with `--cdp` so that no flow reaches [a real agent's account](stand-ins.md#no-message-to-an-installed-agent) (port, token; `--name <name>` picks another of this worktree's) and that sandbox's running phone (on a Mac its simulator, elsewhere, as in CI, its emulator: on a Linux or Windows computer, where none starts without [a reason](in-the-cloud.md#android-on-this-computer-after-all), the run ends by naming the cloud; `--phones ios,android` picks one or both, and `--devices "<udid>,<serial>"` names any others), waits for [its turn](#several-runs-at-once), and passes each flow what its header asks for on a `# maestro-run:` line: the stand-in agents (`-e TASK_AGENT="$PWD/…"`), a value only you can give (`-e BOAT_KEY=<…>`, taken from the environment), a script to start first (`setup <script>`; on a sandbox it can't set up it says why, and the flow is left out, which fails the run with `--ci` or when no other flow ran), or a phone with nothing beside it (`alone`).

One `-e` holds one value for a whole Maestro run, so flows naming one variable for different scripts go in runs of their own, and flows that clear the app's state (`clearState: true`: `welcome`, `continue-without-account`, `sign-in-cancel`, …) run last in a run of their own: mixed into one `--include-tags` run they signed the phones out under the others (85 failures in one run, Dec 2026).

When two phones share the sandbox's one host, a flow that reads state of the host's that the other phone's flows change (Claude Code's usage: `usage-guard`, `thread-header`, `usage-logins`; the apps with MCP access, which the other phone's run adds to: `mcp-access`; the account's cloud assistants, which the flow renames and forgets: `cloud-assistants`; what the flow itself sets on the computer: `access-rules`, `network-rules`, `computer-name`, `thread-retention`) says `# maestro-run: alone` in its header, and with more than one phone the runner gives it each in turn with nothing beside it: run beside the other phone, the iPhone's cleanup set Claude back to 5% while Android's `usage-guard` still needed 91%, and `usage-chooser` hid Claude under `thread-header`.

Don't run a plain `maestro test --include-tags` over several tags. A run's `commands*.json` and `maestro.log` can hold the sandbox host's token (`HOST_TOKEN`): attach only its pictures to a pull request.

The phones are the sandbox's own simulator `Codync <sandbox name>` (`node tools/ios-simulator.mjs start`) and emulator `codync-<sandbox name>` (`node tools/android-emulator.mjs start`), used [the same way](../dev-app/worktree-sandboxes.md). Install the worktree's builds first: `tools/xcodebuild.sh … -scheme "iOS Dev" -configuration DevDebug -derivedDataPath build/dd` for the simulator, `./gradlew :app:assembleDebug` for the emulator (Gradle and the emulator [need a reason](in-the-cloud.md#android-on-this-computer-after-all)).

Finish Playwright and its cleanup before Maestro on the same host, including reruns: Playwright removes the bots created during its run.

| When you | Read |
|---|---|
| Run a flow that signs in, clears the app or chooses a computer | [Sign-in and first run](#sign-in-and-first-run-in-flows) |
| See a flow fail and doubt it is the app | [Failures that aren't the app's](#failures-that-arent-the-apps) |
| See a run wait, or test from two worktrees at once | [Several runs](#several-runs-at-once) |
| Would start `maestro` yourself, or change how the runner does | [What it keeps apart](#what-the-runner-keeps-apart) |
| Write a flow | [Writing flows](#writing-maestro-flows) |

## Sign-in and first run in flows

A flow past the welcome screen (`agent-logos.yaml`) needs the phone signed in with `npm run phone-account` and keeps the app's state. `welcome.yaml` (`smoke`) clears it. That signs the Android app out, but the iPhone's sign-in stays in the simulator's Keychain (iOS keeps an app's Keychain across the reinstall a clear is), so `tools/maestro-run.mjs` empties the simulator's Keychain (`xcrun simctl keychain <device> reset`) before the flows that clear the app; a bare `maestro test` of them on a signed-in simulator needs that first.

`sign-in-cancel.yaml` (`sign-in`) clears it the same way and needs the phone online, since it opens Google's page and leaves it. `signed-out-pairing.yaml` needs a sandbox in no account and the phone signed out, and asks the host for a fresh pairing link itself (`signed-out-pairing.js`, `HOST_PORT` and `HOST_TOKEN`) right before typing it, so every try has a fresh one (a link's code lasts ten minutes). `pairing-link.yaml` runs after it, on the phone it paired: it opens such a link from outside the app and answers the question.

Run a flow past the welcome screen in a Maestro run of its own, after the sign-in. Signed in isn't past first-run setup: `agent-logos.yaml` skips the choice page when it's there.

The `computer-choice` flows need setup unfinished (fresh app data) and each finishes or changes it, so each gets its own run with its own start: `computer-choice` and `computer-choice-skip` with a computer in the account (`npm run dev -- --cloud`, or the sandbox's own local cloud on a branch that changes `cloud/`), `computer-choice-empty` without one.

## Several runs at once

Start `tools/maestro-run.mjs` when you need it, from any worktree and on either phone. There is no lock to look for and nobody to wait for first: a run takes its place in this computer's queue (`tools/work-queue.mjs`, a file in `~/.cache/codync-maestro`) and says what it waits for. Runs start in the order they came, once

- no other run is on their phones or their sandbox's host. Two phones of one sandbox go in one run (`--phones ios,android`), which gives a flow marked `alone` the host to itself; sandboxes [of their own](../dev-app/worktree-sandboxes.md) go side by side.
- there is room for their phones: one for every 3 cores and 8 GB of memory (`phoneLimit` in `tools/work-queue.mjs`), which is three on a Mac with 10 cores and 32 GB, and one on GitHub's Mac runners (3 cores, 7 GB), where a second simulator took the runner offline. `CODYNC_MAX_PHONES=<n>` sets another number.
- fewer than two other heavy jobs run on this computer, builds and other flow runs included ([heavy work takes turns](../working-together.md#heavy-work-takes-turns)). So three phones run at once when one of two runs has both its phones.

The iPhone's [pictures](../ui-screenshots.md) take their place in the same queue while their simulator runs, as one phone.

`--minutes <n>` ends a run that long after its turn came. Give that rather than a `timeout` around the command, which would count the wait. An agent starts it [through `run-long.py`](../clean-code/waiting.md#waiting-for-anything-else), whose `--limit` doesn't count the wait either.

A run that is stopped takes Maestro's driver off the phone, puts the simulator's settings back and leaves the queue. One that was killed outright can't: its place is free as soon as another run looks, and the next run on its phone first ends what it left there: its Maestro, or, when that was killed too, the `xcodebuild` that would start the old iPhone driver again in the middle of the new one's start.

To split a suite over two sandboxes, start two runs, `--name a --shard 1/2` and `--name b --shard 2/2`.

What two Maestro processes would share: [kept apart](#what-the-runner-keeps-apart).

## What the runner keeps apart

Each phone gets a Maestro process of its own, and the runner keeps apart what two of them would share (read in the source of Maestro 2.14.0), so never start a `maestro` beside it:

| Shared | What goes wrong | What the runner does |
| --- | --- | --- |
| The iPhone driver's port (simulators share the Mac's network) | Maestro takes a driver that already answers there for its own and drives the other simulator | A port for each phone, from 28100 up (`--driver-host-port`), passing over one that answers: a killed run's |
| The adb server's list of phones | While any emulator boots or shuts down the list comes back empty: "Device … was requested, but it is not connected". A phone that isn't listed is replaced by the first one Maestro finds | Starts Maestro once adb reaches every phone it lists, and starts it again when it still didn't find its own; `--host localhost` keeps it from taking another. An Android phone plugged in but not authorized stops every run: the runner names it. Don't go to the emulator's own adb port (`--port`): the emulator drops that connection in the middle of a large file, and Maestro reads the whole app off the phone each time it opens it (226 MB for the debug build; on a new emulator four runs of four ended so, 2026-12-23) |
| `~/.maestro` | The phones being driven are noted there: a second run finds the first's note and opens no driver. The tools Maestro brings are written there at every start | A home folder for each process (`-Duser.home`), deleted after it; only the adb key and the crash reports are the computer's |
| Logs and reports, in folders named by the second | Two runs in one folder | A folder for each process in `~/.maestro/tests`, named after its time, sandbox and phone |

## Failures that aren't the app's

Six things that look like failures but aren't the app's:

- Every flow fails on "Connect a computer": the sandbox isn't in the phone's account. An earlier "Not now" on the desktop's *Add to account* (a spec's `attach()`) keeps it out: click *Add to account* in the sandbox app, then on each phone *Ask for access* and approve its code with `CODYNC_HOME=~/.codync-dev-<sandbox name> apps/desktop/build/native/codync-host access --port <sandbox port> approve <code>`.
- Flows fail before they open anything and the phone reads "No access": `optional-sign-in.spec.ts` ran before them on a sandbox signed in with `--cloud`. It takes the computer out of its account and back, and a host that leaves its account drops every phone paired with it. Pair each phone again with the command `npm run dev` prints.

- A tag no flow carries yet makes Maestro stop with "Include / Exclude tags did not match any Flows" and exit 1. Leave out area tags that have no flows.
- Right after a cold boot the emulator can cover the app with "Pixel Launcher isn't responding", and the flow fails on its first assertion. Maestro's folder, which the runner prints after a failure, has the screen at that moment: when a system dialog covers the app, clear it with `adb -s <serial> shell am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS` and run again. It happened twice in a row on 2026-11-03 until the dialog was cleared.
- On iOS, `inputText` types as a hardware keyboard and hides the simulator's keyboard until the next touch brings it back, which lifts the composer: a `tapOn: "Send"` right after the typing can land on the keyboard and send nothing (`reply-part.yaml` failed this way about half the time). Touch the field first and `waitForAnimationToEnd`, as `reply-part.yaml` does, or wait for a keyboard key, as `compaction.yaml` does.
- "App crashed" on the iPhone simulator when the crashed thread's queue in the flow's `logs/crash-report.txt` is `AXBinaryMonitorQueue`: Apple's accessibility code, which UI automation switches on, crashed while it went through the loaded libraries (`-[AXBinaryMonitor _loadedImagePathsMatchingName:]`). No frame on it is ours, and Apple's own PosterBoard crashed in that method on iOS 27.2 (2026-12-26). It hit `elicitation.yaml` on `dev` (run 51697704619) and `tasks.yaml` on a release (run 52050208635), December 2026. A crash on any other queue is the app's until its report says otherwise.

## Writing Maestro flows

- A flow starts the app and gets to its lists with the shared steps in `apps/maestro/subflows/`, so a change to where the app lands is made once: `start-app.yaml` starts it; `show-bots.yaml` shows the bot list and waits for the row its `ROW` names; `bot-list.yaml` is both, for the bot in `output.bot`; `show-threads.yaml` shows the Threads tab's list. A flow has a `launchApp` of its own only to give the app arguments, permissions or a state, and goes on with `show-bots.yaml` (`maestro-own-start`).
- A flow opens a `codync-dev://` link through `apps/maestro/subflows/open-link.yaml`: `LINK`, `FROM` (text of the page the app is on, which the link waits for) and `EXPECT` (text of the page it opens). iOS gives an app 10 s to take a link, then `simctl openurl` fails with "Operation timed out", though the page comes up seconds later. On GitHub's Macs a link opened as the app was starting took 2.6 to 14 s and failed 8 times of 37 (`extensions-login-profiles.yaml`, `catalog-added.yaml`, `connector-detail.yaml`, `agent-install.yaml`), one opened in a running app 1.8 to 6.1 s and never failed in 8 (iPhone runs of 2026-12-25 to 29). To see it on a Mac, pause the app's process (`kill -STOP`, then `-CONT`) for 15 s as it starts: a link opened at once fails the same way, one that waits for `FROM` passes. `optional: true` doesn't help: Maestro 2.14.0 turns only its own errors into a warning, not one of simctl's. The lint rule `maestro-first-link` fails a flow whose first command after `launchApp` is `openLink`. So no flow covers a link that starts the app, or reaches it while it starts. iOS doesn't ask "Open in “Codync Dev”?" first: `tools/maestro-run.mjs` writes that answer into the simulator before the flows. When it was left to the flows, a question left up covered the screen for every later flow on that phone: `installed-connector.yaml` never answered it, and failed with the eight flows after it (one CI shard, 2026-12-22). Looking for it in the flow wasn't enough either, since it could come up after the flow had stopped looking. A bare `maestro test` on a new simulator is still asked, until a tap on Open stores the same answer. The runner also marks iOS's typing tip ("Speed up your typing by sliding your finger …") as shown: on a new simulator it takes the keyboard's place the first time a flow types, and `keyboard-back.yaml` then finds no key (`cloud-assistants.yaml` on GitHub's Mac, 2026-12-25).
- A wait for what a bot's agent does first, such as the card it asks with, covers the agent's start too. On a busy CI runner the two together can take from 7 s to most of a minute (`tool-call-titles.yaml`, `permission-language.yaml`), so give it 60 s or more. `sandbox-network-card.yaml` gave its card 30 s, and on GitHub's Mac the chat still read "Thinking…" when that ran out, on both tries (run 51300496758, December 2026); it gives 90 s now.
- A `tapOn` text matches one thing on the screen it taps. When several match, Maestro takes a tappable one before plain text, whichever is higher: `thread-settings.yaml` closed an open agent picker by a text its summary row and the button under it shared, pressed the button, and found the + only when the longer list happened to leave the heading above it on the screen (7 red CI jobs, 2026-12-13 to 15). Give the pattern the part only the target has, then wait for what the tap changes.
- On the iPhone an element in a row that scrolls sideways keeps its whole width in Maestro's eyes, also what lies past the row's edge, and a `tapOn` aims at the middle: the new thread page's `Model` chip on "Default · Medium" (x 263 to 430, the row ends near 336) was "tapped" on Send, on a Mac with Claude Code installed (CI's phones run on [a host with no agent](stand-ins.md)). Tap the part that shows (`point: "15%,50%"`, `tasks.yaml`) or swipe the row first (`thread-folder-model.yaml`).
- On the iPhone Maestro's driver taps *Allow* on the notification prompt by itself when `launchApp` has `notifications: allow`. Don't tap it in the flow: the second tap lands on whatever lies behind the prompt (`notification-level.yaml` opened the level menu that way on a fresh simulator).
- A `scrollUntilVisible` before a tap on one of the phones' tab pages (Settings, …) sets `centerElement: true`. Android's tab bar floats over the list, and Maestro counts a row under it as visible: `routine-runs.yaml`'s scroll ended with Show routine runs behind the bar, so the tap hit the bar and the setting never changed (Android CI, 2026-12-15). In a bot's details use `subflows/show-rows.yaml` instead: the iPhone keeps that page's tabs pinned above it, and centering swipes on by 60% of the screen, which can leave the row behind them. That depends on how long the page is, so it breaks when someone adds a section: `usage-guard.yaml` passed for weeks, then tapped Library instead of its switch (iPhone e2e, 2026-12-22), and `shared-folders.yaml` tapped the tabs instead of its button on both tries (nightly run 52183297421, 2026-12-28). `maestro-centered-row` in `tools/repo-lint.mjs` fails a flow that centers on the way down there. It doesn't look at swipes: don't add one after `show-rows.yaml`, give it the last row you need as `LAST`. `project-settings.yaml` still had a quarter-screen swipe after it, which lifted its row behind the tabs, and the long press there opened no menu (2026-12-28).
- A test that types on Android waits until a typed key arrives (`awaitTyping` in `TerminalSurfaceTest`), not for the focus: just after WebView takes it, the keyboard service still changes its input connection and the page drops keys until it is first painted, and neither says when it is done.
- A swipe that must move a list on Android carries its own `duration` (`queue.yaml`: 3000). Every redraw takes CI's software GPU about a second on a chat screen, and a working bot's timer (1 a second) and the box's cursor (2 a second) redraw it even with animations off, so Maestro's 400 ms swipe ends before the list has seen the finger move. They are the likely reason a tap there can take minutes as well.
- Maestro's `retry` runs its commands again after a tap, wait or assertion that failed, not after a script that throws (since Maestro 2.5.0). What a script finds out goes into `output`, and the flow asserts it: `usage-chooser.yaml` drags a handle again because of its `assertTrue: ${output.moved}`. While its script threw instead, one drag the busy simulator missed failed the flow (iPhone e2e, 2026-12-22).
- A flow that types into a box whose draft the app keeps empties it first, since a run stopped between typing and Send leaves its text there and the retry then finds no placeholder. The new thread page has one draft for the whole computer, so a new bot doesn't help: `tasks.yaml` and `thread-folder-model.yaml` run `subflows/new-thread-empty.yaml`.
- Every run, here and in CI, uses the Maestro that `tools/maestro.json` names, which `tools/maestro-install.mjs` downloads when it is missing and prints the path of; the `maestro` on your PATH is another one. [Upgrading it](../dependency-updates/tools.md#command-line-tools-we-download) takes the flows on both phones.
