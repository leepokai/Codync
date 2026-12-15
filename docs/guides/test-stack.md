# Test stack

How the end-to-end (e2e) checks drive the apps: Playwright for the desktop app, Maestro for the iPhone and Android apps, and Computer Use only for the native steps neither can reach. Unit and component tests stay as they are (`npm run typecheck && npm run lint && npm test`, `cargo test`, the Swift tests in `apps/ios/Kit`, the Gradle checks).

## Headless by default

An e2e run never takes the screen, the Dock, the keyboard or the pointer from whoever is using the computer. Every tool runs without a window unless the maintainer asks, in that message, to watch it ("headed"); an agent never chooses headed by itself, not to debug a failure either (it reads the trace and screenshots instead).

| What | Headless (the default) | Headed, only when asked |
| --- | --- | --- |
| Desktop app | `npm run dev -- --cdp`: the app starts with `CODYNC_HEADLESS=1`, so no window is ever shown, it has no Dock icon and it never becomes the front app. The pages render and run as usual and Playwright drives them over the DevTools protocol. | `npm run dev -- --cdp --headed` |
| Playwright | It attaches to that app and opens no browser of its own. | The same |
| iPhone simulator | `xcrun simctl boot <udid>`, driven by Maestro and `simctl`: a booted simulator has no window by itself. | Open the Simulator app on it |
| Android emulator | `node tools/android-emulator.mjs start` (`emulator -avd codync-<sandbox name> -no-window …`), driven by Maestro and `adb -s <serial>`. | The same command without `-no-window` |
| Computer Use | cua-driver in the background: it never brings an app to the front ([what it covers](#what-computer-use-covers)). | The same |

**How the desktop app does it** (`apps/desktop/src/main/headless.ts`, development builds only: a packaged app ignores the variable). Every window is shown through `present()`, which does nothing in a headless run, so the chat window, the pairing window and the island stay hidden; `activate()`, the one place that brings the app to the front, does nothing either; the Dock icon is hidden, which also keeps the app from becoming the front one at launch; a hidden chat window counts as looked at, so cloud computers stay connected; and every window takes its `webPreferences` from `webPreferences()`, which turns `backgroundThrottling` off, so a page whose window was never shown still draws, animates and runs its timers at full speed. A new window must be shown through `present()` too, or it would appear in a headless run: `e2e/smoke.spec.ts` asks System Events that the app has no window and isn't the front one (`dev.mjs` writes `headless` into the sandbox's `sandbox.json`, so the check skips on a headed run).

**What a headless run can't show.** Nothing that Playwright checks: the whole suite passes headless, the specs that pick app menu items through System Events (`e2e/find.spec.ts`) included. What needs a window on the screen is a native step no headless sandbox can run: how the chat window itself looks (its title bar, vibrancy, where macOS places it), the approval island, the pairing window's QR, and the windows the tray's items open (the tray icon and its menu are still there). When a change touches one, check it with Computer Use on the packaged `Codync Dev.app` (it ignores `CODYNC_HEADLESS`) or on a headed run the maintainer asked for; otherwise report the step as not run.

Screenshots and traces work the same headless: `page.screenshot()` and `trace: 'retain-on-failure'` read the page, not the screen.

## Host tests

`host/tests` drive real hosts against fake agents (the Python scripts in `tests/fixtures`). `tests/common` starts every test host with `CODYNC_AGENT_CHECKS=off`, as do `cloud/test/e2e/relay.e2e.ts` and `tools/check-connectors.py`, so it never runs the computer's agent CLIs for their sign-in and usage checks and never touches your logins. A test of those checks turns them back on (`tests/agent_checks_e2e.rs`). `tests/common` also sets `CODYNC_VAULT=folder`, so a test's credential key stays out of the system's credential store and goes with its data; `tools/check-connectors.py` keeps a real Keychain key on purpose. All three set `CODYNC_AGENT_SHIMS=off` too: a test host's agents stay its children, so a host stopped mid-turn leaves no agent running and its turn resumes the way a crash's does; `tests/agent_kept_e2e.rs` turns shims on to test [agents that outlive a host restart](../architecture/agent-shim.md). They also point `CODYNC_NET_PROBE` at the host's own port (desktop e2e: `npm run dev -- --cdp`), so it always reads itself online and an agent's failure never waits for the machine's network ([agent fallbacks](../features/agent-fallback.md#the-network)); `tests/fallback_network_e2e.rs` points it at a closed port. `tests/common` also sets `CODYNC_PLAN_COPIES` inside the host's folder, so the copy a plan of a project in a temporary folder works on never lands in the computer's cache folder, and starts every test host with `CODYNC_SANDBOX=off` (its scripted agents log into the folder they work in), where plan mode is unavailable; `sandboxed_host` in `tests/work_e2e.rs` turns the sandbox on, with a home outside the temporary folders, for the plan thread tests ([plan threads](../plans/plan-threads.md#read-only-enforcement)).

A test that gives its host a stub CLI (a fake `ps`, `gh` or agent) puts the stub's folder in `CODYNC_PATH_FIRST` (`common::PATH_FIRST`), not first on `PATH`: a host puts the login shell's `PATH` ahead of the one it started on, so a real CLI of the same name there would win over a stub on `PATH` (`tests/search_path_e2e.rs` checks that order).

### Tests never see the real home

Every test runner gives its tests an empty home folder of their own: `node tools/temp-home.mjs <command>` points
`HOME` (and `USERPROFILE` on Windows) at a new temporary folder (on Windows under `C:\codync-test-homes`, since its
temporary folder is inside the profile), names it in `CODYNC_TEST_HOME`, keeps cargo's and
rustup's own folders, drops `CODYNC_HOME` and `CODYNC_BOT` (a bot's shell names its host's real data folder there),
and deletes it afterwards. So a test that writes `~/.codync`, reads an agent's login or looks for
`~/.ssh` finds an empty folder instead of the maintainer's (and of an outside contributor's code, once the maintainer
lets it run on this Mac, none of what it reads by the name `~` is theirs). `apps/desktop`'s `npm test` runs through it
and loads `tools/temp-home-guard.mjs` first, and CI runs the host's suite as `node ../tools/temp-home.mjs cargo nextest
run --workspace --profile ci`. Both fail loudly when a test process got the real home: the guard exits before any
test, and the host's `tests_run_in_a_temporary_home` (Unix; Windows finds the home without `HOME`) fails. Run host
tests the same way locally; a filtered `cargo test -p … <name>` skips that guard. `node tools/temp-home-test.mjs`
checks the wrapper.

This keeps tests from touching the real home by its usual name; it doesn't stop code that reads an absolute path.
What stops an outside contributor's code from reading this Mac at all is that it runs in a VM:
[running outside code](security-check.md#running-outside-code).

Run them one at a time: never start a test binary several times in parallel, or several copies of the suite, not even to hunt a flake. Repeat it one run after another, a few times at most. On 2026-11-04 parallel repeats left about 200 `claude -p /usage` processes behind, using 55 GB on a 32 GB Mac, and froze it.

`tests/iphone_reconnect_e2e.rs` drives the iPhone's own store and channel (`HostRestartCatchUpTests.swift` in `apps/ios/Kit`, run with `tools/xcodebuild.sh` on a simulator) through `private-relay/` against a host it restarts, with 30 chats and five days of history, and checks the phone stays on the relay, its catch-up after each restart holds only what is new, and no relayed device link overflows. It needs macOS, Xcode and Node, so it runs in CI on the release pull request into `main` and every night ([phones in CI](#phones-in-ci)), or when asked, after `npm ci` in `private-relay`: `CODYNC_IOS_SIMULATOR=<udid> cargo test --test iphone_reconnect_e2e -- --ignored`.

### Tests never touch the real repository

Tool tests (`tools/**/*-test.{mjs,py}`) build scratch repositories, and one started from inside a git hook inherits
the hook's environment. Git gives a hook `GIT_DIR`, `GIT_INDEX_FILE` and friends pointing at the
repository being committed, and those beat `git -C <scratch>`: a test that kept them once committed its scratch commits onto the real branch, set `core.bare` and wrote
`user.email t@t` into the shared `.git/config`, so the next commits there were authored `t <t@t>`. So a tool test
clears every `GIT_*` variable from its own environment first (or hands git one without them), and gives commits their
identity per command (`git -c user.name=t -c user.email=t@t commit`, or `GIT_AUTHOR_*` / `GIT_COMMITTER_*`), never
with `git config user.*`. `tools/repo-lint.mjs`'s `tool-test-git` rejects a git call that keeps the caller's variables
and an identity written into a config.

## Real agents

Everyday tests use the fake agents, which only answer the way we expect. Every agent the [upstream agents](#upstream-agents) check covers is tested through it (`node check.mjs … --all`, aimock in place of the model, no logins); only Cursor, which aimock can't stand in for, still runs as a real agent, one short turn on its cheapest model (it uses your own plan), when:

1. A new Claude Code or Codex CLI release, which Codync's own adapter drives ([native adapters](../architecture/native-adapters.md)).
2. A change touches how the host talks to an agent: ACP methods, sessions, turns.
3. Before a release.

Each check runs its host with `CODYNC_AGENT_SHIMS=off`, so its agents stay its children ([agent shim](../architecture/agent-shim.md)), and ends by stopping the host: no agent process may outlive it, except a daemon an agent detaches on purpose and shares with its other clients, which its [upstream page](../upstream-agents/README.md) lists (Hermes's `gateway run --idle-exit`, omp's `__omp_worker_daemon`, Cline's `--cline-hub-daemon`).

## Upstream agents

Every computer running Codync takes an adapter's new [ACP registry](https://agentclientprotocol.com/registry) version within a day (`registry.rs` refreshes it daily), so a daily CI job (`.github/workflows/agent-upstream.yml`) runs scripted scenarios on each agent in [`tools/agent-upstream/accepted.json`](../../tools/agent-upstream/accepted.json): each registry adapter whose version moved, and every day each agent Codync runs from its own CLI (`registry: false`). Each runs in a real host built from the branch, with the agent's latest CLI, new bots on that agent in its asking mode, and `codync-host send --wait`. The adapter is the real one the host downloads (for Claude Code and Codex, Codync's own in the host binary, [native adapters](../architecture/native-adapters.md)); only the model is a stand-in, an [aimock](https://www.npmjs.com/package/@copilotkit/aimock) server on the runner speaking the provider's own API (Anthropic Messages, OpenAI Responses and Chat Completions, Gemini), on an API key in a home of the check's own, so no login or token is used.

Each agent gets one host and each scenario (`scenarios.mjs`) a new bot in it, driven through `driver.mjs`; `model.mjs` is the scripted model, which answers by the mark a scenario's message starts with (`CODYNC-<NAME>`). `agents.mjs` points each agent at the mock and makes its shell tool ask first where it wouldn't by itself (a pi extension, an OpenCode `permission`, a Hermes hook). Every agent runs:

| Scenario | Passes when |
| --- | --- |
| `turn` | `printf beta > notes.txt` through the agent's own shell tool: the tool call is in the transcript, its permission card was answered, the file reads `beta`, and the reply came after the command's result reached the model |
| `deny` | the card refused: the file still reads `alpha` and the turn ends |
| `stop-tool` | Stop while the approved command (two minutes of `perl`) runs: the command ends with the turn |
| `stop-asking` | Stop while the command's permission card waits for the user |
| `stop-thinking` | Stop while the model's request is out and nothing has come back yet (25 s before its first chunk) |
| `stop-stream` | Stop while the model streams a long answer (aimock's per-chunk `latency`) |
| `stop-early` | Stop right after the message, before the agent may have read it |
| `mcp` | the model reads the bot's MEMORY.md with `read_memory` (Codync's own MCP server) and gets its content back: by name where the agent lists it, else through the agent's own way to its MCP tools (OpenCode's Code Mode `execute`, Hermes's `tool_search` / `tool_call`, oh-my-pi's `xd://` devices or `eval` session tools; Grok's `use_tool` and Antigravity's `call_mcp_tool` aren't followed yet) |
| `resume` | after the host restarts, the agent's next request still holds the earlier turn: its session was loaded again, not started over |

Antigravity runs as two entries: `agy` (`registry: false`, `server: cli`: the installed `agy acp`) and `antigravity-acp` (`server: registry`: `agents.mjs` `withOldCli` puts an `agy` 1.0.0 stub first on the `PATH`, so the host runs the registry build). An entry with a `server` gets a `server` row, which fails when the other server ran (the host's data folder has a downloaded build or not), and the check prints which one ran. Antigravity also runs `model` (the bot's model changed: the next request names it). Grok Build and Antigravity also run `stop-subagent` (Stop while a subagent of the turn runs the long command: the command ends with the turn) and `stop-waiting` (Stop while the agent waits on the long command it sent to the background, which may outlive the turn). A Stop passes when the turn ends `cancelled` within 8 s (past it, the host's 15 s `CANCEL_GRACE` kill ended it, not the agent), the bot is idle, and its next turn answers. Claude Code also runs what only its adapter does, each tied to a row or section of [claude-code.md](../upstream-agents/claude-code.md): `stop-hook` (Stop during a `UserPromptSubmit` hook, which the check's home has: the message must never reach the model), `stop-queued` (a second message handed into the running turn with `steer`, then Stop: it must never reach the model; other agents take a steered message differently, so only Claude Code runs it), `model` (the bot's model changed: the next request names it), `mode` (changed live to `bypassPermissions`: the next command asks nothing), `compaction` (`/compact`: a compaction notice and a next turn), `background` (a thread's command sent to the background is reported and then ends), `commands` (a skill in the check's home is among the bot's commands) and, last because the agent rests after it, `limit` (a 429 usage limit, with `CLAUDE_CODE_MAX_RETRIES=0`: the turn fails and the chat names the usage limit). Every check also fails when an agent process outlives the stopped host, at the end or at `resume`'s restart.

An agent known not to pass a scenario lists it in `accepted.json` (`known`: scenario → the reason, naming its row on the agent's [upstream page](../upstream-agents/README.md), and a `match` regex of the failure it expects): that failure reads `known` and doesn't fail the check (any other failure of the scenario still does), and once it passes it reads `fixed?`, so an upstream fix shows up and the entry is dropped. A new registry version is suggested for `accepted.json` only when every other scenario passed on it.

Covered: Claude Code, Codex, Copilot, pi, oh-my-pi, OpenCode, Grok Build, DeepSeek Harness, Hermes, Antigravity, Gemini CLI, Qwen Code, Kilo, goose, Kimi Code and Cline. Not covered: Cursor, whose CLI speaks Cursor's own protobuf RPC (`aiserver.v1`) to its backend, which aimock doesn't, WorkBuddy, which ships only inside the macOS and Windows desktop app, and Doubao, which isn't in this check yet (its npm install puts the runtime in the user's app-data folder, outside the npm prefix: [doubao.md](../upstream-agents/doubao.md)). Adding an agent: its setup in `agents.mjs`, its row in `accepted.json` (with the `mode` in which its shell tool asks) and its install line in the workflow (npm where the CLI ships there, else the install script in the host's catalog).

A failing scheduled run opens an issue labeled `agent-upstream` (later failures comment on the open one). Opening it starts the "Codync upstream agent fix" Claude routine (claude.ai, the maintainer's account, no connectors). The routine builds `dev` and runs the check again on the failing agents (`--only <backend>`, with the workflow's CLIs installed), and stops there if `dev` already passes. Otherwise it fixes the adapter, opens a PR into `dev` (its body fills the template's *Validation* section, as every PR must) and merges that PR itself when all three hold: the PR changes only agent code (`host/crates/agent`, `host/src/agent`, `host/tests`, `docs/upstream-agents`, `accepted.json`'s version), every check passes and its [gate](clean-code.md#into-dev-through-a-pull-request) passes (Greptile 4/5 or more, every Greptile, Codex and Claude finding answered and its thread resolved, a real P0 or P1 fixed). It never touches the check or CI. After three PRs for one adapter version (for a `registry: false` agent, one issue) it leaves the issue to a person. These limits live in the routine's prompt, so the `main` release gate's [real agents](#real-agents) check is what catches a wrong fix. A passing run on a new registry version says so in its summary: raise that version in `accepted.json` (`registry: false` rows have none). A pull request that changes the check, or the host's agent code (`host/crates/agent`, `host/src/agent`), runs every agent. To run it on this computer, with the CLIs of the agents it runs installed (the workflow's install step; a missing one fails its row; one agent at a time, each scenario a few seconds to a minute, and it prints the seconds each agent took and in all; it starts each agent in a home of its own, never on your logins, without your shell's provider keys; `--only <backend>` runs one agent and `--scenario <name>[,<name>…]` only those scenarios):

```sh
cd host && cargo build --bin codync-host
cd ../tools/agent-upstream && npm ci && node check.mjs ../../host/target/debug/codync-host --all
```

## Desktop: Playwright

Playwright attaches to the worktree's running sandbox over the DevTools protocol. It doesn't launch Electron itself: the sandbox already owns the host, data, sign-in and single-instance lock, and an app launched without them would open against the shared Codync Dev.

```sh
cd apps/desktop
npm run dev -- --cdp   # the worktree's sandbox, DevTools on its port + 10000
npm run e2e            # in a second shell: e2e/*.spec.ts against that sandbox
```

`e2e/sandbox.ts` finds the sandbox from its `sandbox.json` and attaches to its main window; `e2e/smoke.spec.ts` checks the app renders and runs against the sandbox's own host. A spec reaches the main process only through the `window.codync` bridge, as the renderer does. Keys sent over the DevTools protocol never reach the app menu's shortcuts (⌘F, ⌘G): `e2e/find.spec.ts` picks those menu items through System Events instead, so it runs on macOS only and needs Accessibility access for the terminal running Playwright. Without the grants (an agent's session usually has none) its specs and `smoke.spec.ts`'s window check skip themselves, reported as skipped with the reason: `systemEventsAllowed()` in `e2e/system-events.ts` asks System Events once per worker and tells a missing grant (Accessibility -1719 / -25211, Automation -1743 / -1712, or no answer within 10 s) from any other error, which still fails. In CI it never skips: a runner without the grants fails these specs instead of passing without them. A run that skips them hasn't checked them: run them from a terminal that has the grant when a change touches the app menu or the headless window. Every unpackaged sandbox app is a process named "Electron", so it picks the attached app by the process ID its DevTools protocol reports (`SystemInfo.getProcessInfo`), never by name. One worker per worktree, since one app runs per sandbox; worktrees run in parallel with each other.

A spec never assumes what an earlier one left in the sandbox. The details panel's layout (`prefs.panelLayout`) is shared by every bot and a new panel opens on its chooser alone, so a spec opens a view with `showView` (its tab when the pane has one, else the chooser) or `openDetails` (the panel, then a view), never by clicking a tab it expects to be there. The sandbox keeps its prefs (localStorage) between runs, so a spec that needs a pref's default sets it with `withPrefs`, and one that changes a pref through the app (a grouping picked in the list's menu) notes it first with `keepPrefs`; both return the function that puts the sandbox's value back in the spec's `finally`. A sandbox in no account (no Clerk test account, as in a CI run from a fork) would open on the welcome, so `attach()` goes on without one as its "Continue without an account" does; a signed-in sandbox clears that again. A login profile a spec made is removed with `dropLoginProfile`, which first leaves an open sign-in and then waits until the host lets go of it, so a failed run leaves nothing for the next one.

A run's temporary files (Playwright's trace recordings of each test, about 10 GB over a full run) go in a folder of its own that its teardown deletes; what an interrupted run leaves, the daily [cleanup](dev-app.md#cleaning-up-leftovers) deletes.

### Flaky specs

No e2e waits on time. `tools/repo-lint.mjs` (`fixed-sleep`) rejects a `sleep`, `setTimeout`, `SystemClock.sleep` or `delay` in the e2e scripts, `apps/maestro` helpers, `apps/desktop/e2e` and Android instrumented tests, and ESLint rejects `waitForTimeout`: wait for the event instead (`expect.poll`, `frames(page, n)`, Maestro `extendedWaitUntil`, `until(check, {timeout})` from `tools/until.mjs`, `pollUntil` in the Android tests). A sleep that is a poll interval, or a duration the product needs, says why on a `sleep-ok: <reason>` comment. Maestro's `waitForAnimationToEnd` is allowed: it returns as soon as the screen is still. Two more Maestro rules come from the iPhone flows' failures on CI (release 2.63.0): a flow never waits for a notice that shows for a moment, such as `Copied` (1.5 s, less than one screen read on a busy CI phone; `maestro-transient-text`), and checks what the action did instead (the paste that proves a copy); and an `extendedWaitUntil` for something to show gives it at least 10 s (`maestro-short-wait`): it returns as soon as it shows, so the budget costs a pass nothing, while 5 s was too short on a CI phone. A probe that may find nothing is `optional: true`; a shorter wait the flow needs says why on a `wait-ok: <reason>` comment.

What made specs fail on CI and pass here, and what now stands in its way (counts from the 46 failed `desktop-e2e` runs of 2026-11-30 to 2026-12-02):

- **The time budget, not the app.** CI's macOS runners take about twice as long as a developer's Mac: the login profile and voice server specs took 22 to 30 s there against the 30 s default. `playwright.config.ts` gives a spec 60 s and an assertion 10 s; every wait is on a condition, so the budget costs nothing on a pass.
- **A failure that took the next specs with it.** A spec stopped by its timeout never reaches its `finally`, so a model panel, menu or sign-in it left open took the next fourteen specs' clicks. `attach()` loads the page again whenever one is still open (`LEFT_OPEN`), and only then.
- **Leftover bots and login profiles.** A spec stopped midway leaves its bots and login profiles, and a sandbox used for weeks gathered hundreds of bots (each one more row and more to sync) and a login profile per failed run (rows of the same name, which the next run's clicks couldn't tell apart). `leftovers.ts` (the config's global setup) writes a note when a run starts (its process, its start and a time it touches every 30 s), remembers the login profiles the sandbox has, and, when the run ends or gets SIGTERM, deletes the bots made since it started and the login profiles that weren't there. A run killed outright (SIGKILL, a crash) is cleaned up by the next one, which deletes only the bots made while the dead run was alive, bots named with a 13-digit `Date.now()` stamp, and every login profile of a [stand-in agent](#stand-in-agents) (only specs make those; a real agent's is left alone, since it may be a person's signed-in account). A second run started while one is going leaves every bot and login profile alone and says so. Bots and login profiles a person makes in the sandbox during a run go with the run's. Before it reads the app's bots, it waits until the host has no bot or entry change the app hasn't seen (`localBots`): `hello.rev` counts every change, settings included, which the app's rev never reaches, so waiting on it skipped the cleanup in every run until 2026-12-06. A spec finds its own login profile's row by id (`loginProfileRow`), never by a name an earlier run may have left.
- **Leftover state other than rows.** `attach()` thaws a host a spec froze with `freezeHost` and never thawed (stopped by its timeout), and drops an app language other than `useEnglish`'s that a stopped spec left set. A spec that turns an agent's Usage switch uses `withUsageShown`, which puts back no choice at all when the sandbox had none: put back as an explicit "off", it hid that agent's rings from every later spec. `thread-usage.spec.ts` leaves a low Claude reading, not its full one.
- **The machine's own accounts.** A `--cdp` sandbox host never reads the plan of this computer's own default logins (`CODYNC_DEFAULT_LOGIN_USAGE=off`), so the usage a spec or Maestro flow posts through Claude's status line is the only reading: the computer's real Claude plan used to replace it within seconds, and the ring, `thread-header.yaml`'s Session row and `usage-guard.yaml`'s near-limit wait depended on what this Mac had used. Login profiles are the sandbox's own folders and are still read (`usage-logins.spec.ts` needs that).
- **Fixed sleeps.** A wait for a state on time alone (`page.waitForTimeout`) is long enough on this Mac and too short on a loaded runner; ESLint refuses it in `e2e/` unless the line says why (a check that something does *not* happen within a time, or a duration the app itself needs). Wait on the state instead: `expect(locator)`, `expect.poll`, `expect(…).toPass`, or `animationsDone(locator)` and `frames(page, n)` from `sandbox.ts`.
- **Reading another spec's leftovers once.** A value read from rows another spec left (their dots, their order) can change while the spec runs: read it again inside the poll that compares against it (`notification-dots.spec.ts`).
- **Clicking or dragging a row mid-slide.** Reordered roster rows and a bot's fallback rows slide into place for 420 ms (`useSlide`); a click or drag mid-slide can land on the row sliding past. Wait for the rows' animations to finish and check the row reads selected before pressing keys (`merged-roster.spec.ts`); drag with `dragRow`, which waits the same way. A click that finds another row under the pointer makes Playwright scroll the panel and retry, so a position measured before it no longer points at the row: wait with `animationsDone(rows)` before measuring and before clicking, and measure a row again before pressing it a second time (`fallback-reorder.spec.ts` on Linux CI).
- **A key pressed before the focus moved.** A submenu takes the focus a frame or more after it shows, so a ← pressed as soon as it appears reached the parent menu, did nothing, and left the submenu open (`menu-keyboard.spec.ts`, about one run in four after another spec). Wait for the menu that should take the key to hold the focus (`menuHasFocus`) before pressing it.
- **Reloading before a save is written.** `page.reload()` drops an IndexedDB write still in flight, so a chip removed just before "reopening" came back (`draft-files.spec.ts`). Wait until the saved state holds what the screen shows (its `savedFiles`) before reloading.
- **Typing into a sheet still opening.** A key pressed in the stand-in's sign-in terminal as its prompt first showed was lost while the sheet still opened. `finishStandInSignIn` waits for the sheet to settle with the terminal focused (`animationsDone`, which counts an animation cancelled on the way as done).

A retry is never the fix: CI runs a failed spec once more (`retries` in `playwright.config.ts`) so one hiccup doesn't hold a pull request, and the run's summary lists a spec that passed then as `flaky`. A shard's job summary names the flaky specs of its run. To see whether a spec is still flaky on CI, rank the failures of the recent runs: `gh run list -w desktop-e2e.yml -L 100`, then count the `✘` lines per spec in `gh run view <id> --log`; a failing shard's uploaded `desktop-e2e-report-<shard>` holds each failure's trace.

### In CI

`.github/workflows/desktop-e2e.yml` runs the whole suite (`npm run e2e`) on macOS runners (the System Events specs included, never skipped there), or on Linux under Xvfb for a pull request into `dev` ([macOS only on release pull requests](#macos-only-on-release-pull-requests)); a Linux run has no System Events, so those specs skip there. It works the way a worktree does: a `host` job builds the host the commit has once (`tools/ci-desktop-host.sh`, which runs `tools/native-host.mjs dev` on macOS and `cargo build` on Linux, on the dependency cache `rust-cache.yml` saves on `dev`) and hands it to two `e2e` shards (`--shard=1/2`, `2/2`: the spec files split between them), which run on the OS the host job ran on and are named after it (`Desktop Linux · 1 of 2`, `Desktop macOS · 2 of 2` on the checks page), and each shard starts its own headless `npm run dev -- --sandbox --cdp` on that host (`CODYNC_HOST_BIN`; the checkout is a main checkout, so `--sandbox`; the specs that need a real agent skip themselves, and so do `cloud-key.spec.ts` and `cloud-import.spec.ts`, which would send test keys to the real cloud providers).

A shard of this repository's own runs signs its sandbox into a Clerk test account on the dev cloud (`--cloud`), with the `CODYNC_CLERK_SECRET_KEY` repository secret ([secrets](../reference/secrets.md#github-actions-leepokaicodync)); a run from a fork or Dependabot gets no key, so its sandbox is in no account and the specs that need one skip themselves. With a key, each shard first checks that the app really signed in (`signed-in.spec.ts`), so a broken sign-in fails the run instead of skipping those specs. The shard checks out into `ci-<run>-<attempt>-<shard>`, which names its sandbox and so its account, and deletes the account when it ends; `npm run dev -- --prune` elsewhere leaves a `sandbox-ci-*` account alone for two hours, and deletes one a run failed to delete after that.

Every shard, passed or not, writes its result to its job summary (`tools/ci-e2e-summary.mjs`, from Playwright's JSON report, in a step that runs even when the tests didn't): one ✅ line with its counts, or a table of the failed tests with their file, line and first error line, so a failure shows on the pull request's checks page without opening the log; a spec that passed on its retry is listed as flaky, a shard that stopped before reporting (the sandbox never started) says so, and a shard whose tests all passed but whose job failed or was cancelled anyway (a step that writes no report, a timeout) shows ⚠️ instead of ✅. A shard that fails also prints the sandbox log and the host log's last 200 lines and uploads its Playwright report, the failed specs' traces and both logs (artifact `desktop-e2e-report-<shard>`). The built host is kept 7 days (artifact `desktop-e2e-host`), so "Re-run failed jobs" reruns a shard on it within a week; later, "Re-run all jobs" builds it again. Each spec has to pass on a fresh sandbox, whichever specs ran before it in its shard. It runs:

- on pull requests that change `apps/desktop/`, `host/` or the workflow: [after-code-change](after-code-change.md) runs only a change's own specs locally, so a UI or host change that breaks another one shows on its own PR. A pull request into `dev` runs it on an `ubuntu-24.04` runner under Xvfb, and a release pull request into `main` on macOS (the macOS minutes are free on this public repository; the price there is about 20 minutes of wall time and three macOS runners: the host build, then the two shards).
- nightly on `dev` (19:00 UTC) and by hand (`gh workflow run desktop-e2e.yml`), on macOS: it catches what pull requests that skip it (the phones, Cloudflare Workers) or two merges together broke. GitHub runs schedules and manual runs from the default branch, so both start once the workflow has reached `main`; the scheduled run checks out `dev`.

A macOS runner's screen (about 1024 × 768; a Linux run's Xvfb screen is 1920 × 1080 and fits it) is smaller than the app's default window: `window-minimum.spec.ts` leaves the window at the size the screen allows, so the specs after it in its shard run in a 1024 × 674 window; the other shard keeps the size the sandbox opens with.

#### Downloads and reruns

A failed download is retried inside its own step, and only a download: `tools/ci-gradle.sh` runs `android.yml`'s Gradle build again (three tries, a minute and then two apart, with `--refresh-dependencies`) only when its log says a dependency download failed (Maven Central's HTTP 429 to GitHub's runners), never after a failed test, lint or compile; `android-e2e.yml` installs the emulator and its system image in a step of its own, three tries a minute apart, before the emulator runner. A job whose first failed step only downloads or installs, or whose annotations say a download failed, is infrastructure: `tools/pr-gate.py` lists it in `infra_failing`, and that is the one failure a rerun (`gh run rerun --job <job>`, the job `infra_failing` gives) may clear. Every other red job, a flaky test and a lost runner included, is a test failure: its root cause is fixed, or shown to fail on `dev` too, never rerun to green. A rerun hides an attempt's failures from the pull request's checks, so the gate also lists them in `earlier_failures` with their kind.

#### Phones in CI

Two workflows run the phones' end-to-end tests: `.github/workflows/android-e2e.yml` on Linux for Android, `.github/workflows/ios-e2e.yml` on macOS for the iPhone.

**Android** (`android-e2e.yml`, on every pull request and push to `dev` that touches the phones, `apps/maestro`, `host/` or the runner, and every night). One job builds the debug app and its instrumented tests and another the Linux debug host, once per run (each emulator job used to build its own, and a plugin repository that didn't answer failed one in three); the emulator jobs download both (artifacts `android-e2e-apks`, `android-e2e-host`, kept 7 days so "Re-run failed jobs" reuses them):

- `android-instrumented`: the instrumented suite (`apps/android/app/src/androidTest`) through `am instrument` (`tools/ci-android-instrumented.sh`) on an emulator with a hardware keyboard, about 10 minutes; the `Live*` suites skip themselves without a fixture host, and the tests `tools/ci-android-instrumented-skip.txt` lists are left out, each with why it can't run there (none at the moment: the 17 the suite's first CI run left out on 2026-12-11 were brought up to date or fixed).
- `Android emulator · i of 6` (job `android`, 6 shards): every Maestro flow CI can run, `--all --shard i/6`. Each shard starts the downloaded host the way a sandbox does (`tools/ci-e2e-host.sh` writes the `sandbox.json` that `tools/maestro-run.mjs` reads); `tools/ci-e2e-flows.sh` runs the flows that clear the app, pairs the signed-out phone (`tools/ci-e2e-pair.sh`: it tries pairing up to three times; `signed-out-pairing.js` asks the host for a new link right before the flow types it, and a link's code lasts ten minutes), then runs the flows that need that computer; a flow that fails runs once more. When an attempt ends with Maestro's driver gone (no report, or one saying port 7001 refused or the app no longer launching), `maestro-run.mjs` boots the iPhone simulator again before the next attempt or run: after an app crash the driver otherwise never came back, and one shard lost its pairing and every flow after it (2026-12-12). A pairing that still fails runs none of the rest, but `maestro-run.mjs --not-run <why>` notes each of them in the results, so the summary names every flow the shard didn't run and why. The iPhone shards also upload the app's crash reports (`~/Library/Logs/DiagnosticReports/Codync*`) with Maestro's, and give Maestro's driver five minutes to start (`MAESTRO_DRIVER_STARTUP_TIMEOUT`: it missed its start time on a busy runner after a simulator boot). `maestro-run.mjs --results` notes each flow's outcome per attempt from Maestro's JUnit report, and a step that runs even when the emulator died writes the shard's job summary from it (`tools/ci-e2e-summary.mjs`): one ✅ line with its counts, or the failed flows with their file in `apps/maestro`, the flows that passed only on the retry, or that the shard stopped before any flow reported; like the desktop's, a passed line on a job that failed outside its flows (pairing the phone, a timeout) turns ⚠️. A runner has its own emulator, so there is no Maestro or emulator lock to take there: `maestro-run.mjs` takes the lock all the same, on a machine where nothing else holds it.

Every emulator is API 36 Google APIs (Pixel 7, 4 cores, 3 GB, `swangle`, no window, camera or audio), made fresh by `reactivecircus/android-emulator-runner`: booting it takes about 1.5 minutes, so no AVD snapshot is cached (the repository's Actions cache is near its 10 GB cap). A failed job uploads what shows why (`android-e2e-shard-<shard>`, `android-e2e-instrumented`): Maestro's report per flow with the screen at the failure (`~/.maestro/tests`), the screenshots the flows took, the emulator's logcat and the host log, or the instrumentation output. Like every check, a red one holds the merge ([`tools/pr-gate.py`](../../tools/pr-gate.py) waits for every check on the head commit).

**iPhone** (`ios-e2e.yml` and `kit.yml`, macOS runners): only on release pull requests (`dev` into `main`), whatever they change, and every night on `dev` (`ios-e2e-nightly.yml`: a schedule starts only from `main`, which has no `ios-e2e.yml` until a release, so this small file, the same on both branches, calls `dev`'s). `ios-e2e.yml` builds the iOS Dev app (`ios-app`, its bundle tarred, artifact `ios-e2e-app`) and the macOS debug host (`ios-host`, `ios-e2e-host`) once, side by side, and five `iPhone simulator · i of 5` jobs (job `iphone`) each download both, boot a simulator and run `tools/ci-e2e-flows.sh --all --shard i/5`, the same runner, results and job summary as Android's shards. The whole suite on one simulator ran past its 280-minute limit on 2026-12-12 (the app froze more the longer it ran, and every failed flow ran twice); that run's timings give each of five shards 35 to 40 minutes of flows (round-robin, as Android's) plus about 8 minutes of setup, and the two build jobs take about 20 minutes side by side. A shard's flows have a 105-minute step limit inside its 2-hour job (90 cut off a slow runner's retry run), so a cut-off shard still writes its summary and uploads its report (`ios-e2e-shard-<shard>`); whenever Maestro's driver stops answering, `tools/ci-ios-hang-samples.sh` samples the app for 5 seconds into `~/.maestro/tests/hangs/`, uploaded with the report, so a "main thread busy for 30.0s" failure comes with the app's stacks; `iphone-reconnect` runs the [reconnect test](#host-tests); `kit.yml` runs the Kit's Swift tests. A pull request into `dev` runs none of them: a change developed on a Mac walks its iPhone flows on the worktree's simulator ([minimal e2e](#minimal-e2e-by-the-computers-os)), and the account's five macOS runners stay free. `tools/pr-gate.py` follows the same split: into `dev` it never waits for them (they don't start), into `main` it isn't settled until `iOS Kit / test`, every `iOS e2e / iPhone simulator · i of n` its checks name and `iOS e2e / iphone-reconnect` have passed on the head commit (`RELEASE_CHECKS`; a shard count change needs no gate change), and `release-pr` waits up to seven hours for them.

| When | Android emulator (Linux, for KVM) | iPhone (macOS) |
| --- | --- | --- |
| PR into `dev` or push to `dev` touching the phone apps, `apps/maestro`, `host/` or the runner | the instrumented suite, and every flow CI can run on 6 emulators | nothing: walked locally on a Mac |
| Release PR (`dev` → `main`) | the same, when it touches those | every flow CI can run on 5 simulators, the reconnect test and the Kit tests, always |
| Every night, on `dev` (Android and the Kit tests once their workflows are on `main`) | the same | the same |

A flow CI can't run says why in its header (`# maestro-run: not in CI: <why>`), and `--ci` leaves it out: it needs a real cloud computer, a provider key, an account with a computer, a second paired computer (`computer-heading`), a person restarting the host, Claude Code's own model list (`model-effort`) or the account's cloud assistant apps (`cloud-assistants`; CI's host runs with `CODYNC_CLOUD=off`). The 27 flows once marked "fails on the CI emulator" (2026-12-11) run again since #901: each had its cause fixed in the app, the flow or a stand-in, none by a retry. `voice-note` runs too, though the CI emulator starts with `-noaudio`: a player's clock still runs there (its first CI failures stopped at 0:08 and 0:11), and reading the screen of a playing note takes 10–30 s a step, so its stand-in note lasts three minutes and each wait on the playing clock allows 30 s, room for at least two reads (a 10 s wait got one read, taken as playback started at 0:00). A flow that needs the computer to stand something up first names a script beside it (`# maestro-run: setup chain-continue-setup.mjs`): the runner starts it with the sandbox's port, token and data folder, waits for its `ready` or `-e …` line (passed on to Maestro), runs that flow in a run of its own and stops the script with SIGTERM after it; a setup that fails fails only its run. `dictation-send` uses a stand-in OpenAI-compatible server, `remote-screen` the desktop e2e's screen helper stand-in, `chain-continue` two bots on `team_agent.py`. `computer-choice-empty.yaml` runs with a Clerk test account of the run's own (`tools/ci-e2e-account.sh`, secret `CODYNC_CLERK_SECRET_KEY`), so not on a fork's PR. Every stand-in agent a flow's scripts start is named in that flow's own header (`-e TASK_AGENT="$PWD/…"`, checked by `tools/maestro-run-test.mjs`): a shard runs flows apart from the ones they were written beside, and a flow that relied on another's header started `python3 'undefined'`.

### The Prove check

A test written after its fix can pass without it and prove nothing, ours and our agents' too. A pull request into
`dev` whose title is `fix:` (or `fix(scope):`, `fix!:`) therefore runs `.github/workflows/prove.yml` →
`tools/pr-prove.mjs` on GitHub's runners (`pull_request`, read-only token, no secrets, so forks too):

1. the changed tests run on the merge commit and must pass;
2. every other changed file goes back to the base's copy (files the PR adds are deleted; a Rust file's test module at
   its end stays), and they run again: at least one must fail.

The job's summary and log hold both runs' pass and fail lines and failure messages. The check can't tell why a test
failed, so the reviewer reads them: a failure that isn't the bug proves nothing.

| Result | When | Check |
| --- | --- | --- |
| Proven | A test fails without the fix | passes, and so does `Prove / proven` |
| Nothing to prove | Only tests and docs changed | passes |
| Not proven | The tests pass without the fix too | fails, whatever the description says |
| Cannot be proven | Only compile or load errors without the fix, or no test it can run (none that the runner's OS compiles) | fails, unless the description has a line `Prove: N/A: <why>` |

It runs Rust tests in `host/`, the desktop app's `node --test`, the tests of `cloud/`, `relay/`, `private-relay/` and
`discord/`, Android unit tests and `tools/*-test.{mjs,py}`; never iOS, Playwright or Maestro (no macOS runner, no app).
Other titles run nothing, so a reviewer treats a bug fix under another type as a finding.

The workflow runs the base branch's copy of the script, but GitHub takes the workflow file from the pull request, and
the PR's tests run in the same job. So a PR that edits `.github/workflows/`, the script or the helpers it runs is never counted
as proven (`PROVE_PATHS` in `tools/pr-gate.py`), and the check is a guard against tests that prove nothing, not against
a hostile author: that is the [security check](security-check.md)'s job. `pr-gate.py` waits for the check on a `fix:`
PR, and `--require-proven` (the [review shortcut](issue-pr-review.md#steps)) accepts only a proven one.
`node tools/pr-prove-test.mjs` tests the script.

### macOS only on release pull requests

macOS runners are scarce (five at once, queues of an hour or more) and [after-code-change](after-code-change.md) already walks a change on a Mac, so a pull request into `dev`, ours or a contributor's, runs Linux and Windows jobs only. A release pull request into `main` (the `release-pr` workflow's, [GitHub releases](development.md#github-releases)) runs everything, macOS included, so some macOS breakage shows only there. No label turns it on earlier. What a pull request into `dev` no longer runs:

- `kit.yml` and `ios-e2e.yml` (the iPhone, [phones in CI](#phones-in-ci)), `screen-macos.yml` (the macOS screen helper) and `macos-tool-tests.yml`: their `pull_request` trigger names `branches: [main]`, so they don't run on a PR into `dev` at all.
- `host.yml`: the `test` matrix adds `macos-latest` only when the base is `main`. The `build` job (tags and `dev` pushes, which publish the dev release channel's macOS host archives) is unchanged.
- `rust-cache.yml`: the macOS cache is saved only on `main`, the one release PRs read.
- `release-desktop.yml`: the `macos` job (signing and notarizing the Mac app) runs on tags, manual runs and release PRs into `main`, never on a PR into `dev`.
- `desktop-e2e.yml`: the host and the shards run on `ubuntu-24.04` for a PR into `dev` and on macOS for a release PR, the nightly and manual runs. A Linux run has no System Events, so its specs that need it skip there, and so do `window-minimum.spec.ts` and `window-recovery.spec.ts`, which fail on Linux (the page ends 27px short of the window's minimum height; the app doesn't come back from a crashed page): open bugs, caught on macOS only until fixed.

A PR into `dev` has no macOS checks in its rollup; `tools/pr-gate.py` reads the checks that ran, and also requires the [Prove check](#the-prove-check) on a `fix:` PR into `dev` and the iPhone's checks into `main` (`RELEASE_CHECKS`).

### Stand-in agents

Some screens need an agent the host knows by name: an agent's sheet in Extensions, its sign-in terminal, its [login profiles](../features/login-profiles.md). A scripted agent on a custom command (the `echoBot` kind) can't reach them, and the real agents on the computer must not be signed in and out by a test: repeated automated sign-ins can get an account banned by its provider. So an e2e sandbox runs stand-ins of real agents' CLIs.

**How it works.** The host finds an agent by its CLI's name on `PATH`. `npm run dev -- --cdp` puts `host/tests/fixtures/bin` first on the sandbox host's search path, ahead of the login shell's `PATH` too (`CODYNC_PATH_FIRST`, set by `apps/desktop/tools/dev.mjs`), so a script there named like an agent's CLI is that agent for this host: listed as installed, signed in by the host's own sign-in command, started by the host's own ACP command. Nothing in the host knows about the stand-ins, so a spec on one runs the same code a real agent does. Only a `--cdp` sandbox has them: a sandbox started without the flag, Codync Dev and every released build see the computer's real agents only.

The one stand-in so far is `host/tests/fixtures/bin/devin`, for the Devin CLI: an agent whose account login profiles sign in in a terminal and keep the login as a file in the profile's folder. What each of its commands does, and how to try one by hand, is in [`host/tests/fixtures/bin/README.md`](../../host/tests/fixtures/bin/README.md).

**What runs on it.** `e2e/login-profiles.spec.ts` (with `fallback-resend.spec.ts`, through `signedInAccount` and `finishStandInSignIn`), in the whole suite every time: Add account opens the sign-in terminal and leaving it signs nothing in; the row's Sign in finishes the sign-in and the row reads Signed in; a bot on the login profile answers from it; the bot's settings move it back to the default login and its fallbacks follow; an API key login profile gets its keys from its sign-in card and its key form; and each login profile is removed once no bot uses it. A spec that needs a stand-in asks for it with `standInAgent` (`e2e/sandbox.ts`), which checks the agent's `path` in `hello` is the script and fails with the command to start the sandbox when it isn't.

**Phones.** A phone paired with a `--cdp` sandbox (as `after-code-change` pairs them) sees the stand-in Devin as installed too. The Maestro flow `apps/maestro/login-profiles.yaml` (tag `agents`) gives each phone an agent whose accounts sign in in a terminal: the iPhone the first in the host's list, which is a real agent on the computer (Claude Code when it is installed), and Android the last, which in such a sandbox is the stand-in Devin. The flow adds its login profiles through the host API and never opens a sign-in, so neither half signs an account in; the iPhone's half still runs on the real agent's CLI.

**Not on a stand-in.** `e2e/usage-logins.spec.ts` (the limits per login) runs the computer's real Claude Code, and skips itself without it: the host reads the default login's limits with `claude -p /usage`, and runs the CLI's own checks on an empty throwaway login profile, which the spec marks signed in through the host's store. It never opens a sign-in.

**Limits.** The stand-ins are Python scripts started by their `#!` line: they don't run on Windows, where `dev.mjs` doesn't add them and the spec is skipped. In a `--cdp` sandbox Devin shows as installed, and a real Devin on the computer is hidden behind the stand-in. Start the sandbox without `--cdp` to use the real one.

**Adding one.** The steps are in the same [README](../../host/tests/fixtures/bin/README.md#adding-a-stand-in): pick the catalog agent whose sign-in and login storage match the screen under test, name the script after its CLI, and add its row to the README's table.

### Real login tests

`e2e/login-profiles-real.spec.ts` is the one spec that opens a real agent's own sign-in: on Claude Code or Codex it adds an account, checks the sign-in terminal opens, leaves without signing in and removes the login profile. It is skipped unless it is asked for, so `npm run e2e` and `after-code-change` never run it:

```sh
cd apps/desktop
npm run dev -- --cdp                                          # the worktree's sandbox
CODYNC_E2E_REAL_LOGINS=1 npm run e2e -- login-profiles-real   # in a second shell
```

Run it only when the maintainer asks for a real login test. It needs Claude Code or Codex installed on the computer, and skips itself without.

## Phones: Maestro

One flow in `apps/maestro/` serves both phones: it launches the iPhone or Android Dev app by platform (`runFlow` with `when: platform`) and asserts the same copy, since the apps match screen for screen. Run the tags [the check needs](#what-each-e2e-check-runs) with the runner, on the phone this computer covers ([minimal e2e](#minimal-e2e-by-the-computers-os)):

```sh
node tools/maestro-run.mjs --tags smoke,<area>   # --dry-run prints the runs without starting them
node tools/maestro-run.mjs --flows new-session.yaml   # those flows only, to rerun a failure
```

It finds the worktree's sandbox (port, token) and this computer's phone (on a Mac the worktree's booted simulator, elsewhere the running emulator; `--devices "<udid>,<serial>"` names others, such as both phones on a Mac when a change needs it), takes the Maestro lock, and passes each flow the stand-in agents its header names (`-e TASK_AGENT="$PWD/…"`). One `-e` holds one value for a whole Maestro run, so flows naming one variable for different scripts go in runs of their own, and flows that clear the app's state (`clearState: true`: `welcome`, `continue-without-account`, `sign-in-cancel`, …) run last in a run of their own: mixed into one `--include-tags` run they signed the phones out under the others (85 failures in one run, Dec 2026). When two phones share the sandbox's one host, a flow that reads state of the host's that the other phone's flows change (Claude Code's usage: `usage-guard`, `thread-header`, `usage-logins`; the apps with MCP access, which the other phone's run adds to: `mcp-access`) says `# maestro-run: alone` in its header, and the runner gives it each phone in turn with nothing beside it: run beside the other phone, the iPhone's cleanup set Claude back to 5% while Android's `usage-guard` still needed 91%, and `usage-chooser` hid Claude under `thread-header`. Don't run a plain `maestro test --include-tags` over several tags.

The devices are the worktree's own simulator `Codync <sandbox name>` (a Mac) and its own emulator `codync-<sandbox name>` (Linux, Windows, or a Mac asked to run Android), each started with `node tools/android-emulator.mjs start`; in CI (`CI` set) the one emulator its runner started ([worktree sandboxes](dev-app.md#worktree-sandboxes)). Install the worktree's builds first: `tools/xcodebuild.sh … -scheme "iOS Dev" -configuration DevDebug -derivedDataPath build/dd` for the simulator, `./gradlew :app:assembleDebug` for the emulator.

A flow past the welcome screen (`agent-logos.yaml`) needs the phone signed in with `npm run phone-account` and keeps the app's state. `welcome.yaml` (`smoke`) clears it. That signs the Android app out, but the iPhone's sign-in stays in the simulator's Keychain (iOS keeps an app's Keychain across the reinstall a clear is), so `tools/maestro-run.mjs` empties the simulator's Keychain (`xcrun simctl keychain <device> reset`) before the flows that clear the app; a bare `maestro test` of them on a signed-in simulator needs that first. `sign-in-cancel.yaml` (`sign-in`) clears it the same way and needs the phone online, since it opens Google's page and leaves it. `signed-out-pairing.yaml` needs a sandbox in no account and the phone signed out, and asks the host for a fresh pairing link itself (`signed-out-pairing.js`, `HOST_PORT` and `HOST_TOKEN`) right before typing it, so every try has a fresh one (a link's code lasts ten minutes). Run a flow past the welcome screen in a Maestro run of its own, after the sign-in. Signed in isn't past first-run setup: `agent-logos.yaml` skips the choice page when it's there. The `computer-choice` flows need setup unfinished (fresh app data) and each finishes or changes it, so each gets its own run with its own start: `computer-choice` and `computer-choice-skip` with a computer in the account (`npm run dev -- --cloud`, or the sandbox's own local cloud on a branch that changes `cloud/`), `computer-choice-empty` without one.

Four things that look like failures but aren't the app's:

- Every flow fails on "Connect a computer": the sandbox isn't in the phone's account. An earlier "Not now" on the desktop's *Add to account* (a spec's `attach()`) keeps it out: click *Add to account* in the sandbox app, then on each phone *Ask for access* and approve its code with `CODYNC_HOME=~/.codync-dev-<sandbox name> apps/desktop/build/native/codync-host access --port <sandbox port> approve <code>`.

- A tag no flow carries yet makes Maestro stop with "Include / Exclude tags did not match any Flows" and exit 1. Leave out area tags that have no flows.
- Right after a cold boot the emulator can cover the app with "Pixel Launcher isn't responding", and the flow fails on its first assertion. Each run keeps a screenshot of the failure in `~/.maestro/tests/<run>/`: when a system dialog covers the app, clear it with `adb -s <serial> shell am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS` and run again. It happened twice in a row on 2026-11-03 until the dialog was cleared.
- On iOS, `inputText` types as a hardware keyboard and hides the simulator's keyboard until the next touch brings it back, which lifts the composer: a `tapOn: "Send"` right after the typing can land on the keyboard and send nothing (`reply-part.yaml` failed this way about half the time). Touch the field first and `waitForAnimationToEnd`, as `reply-part.yaml` does, or wait for a keyboard key, as `compaction.yaml` does.

**One Maestro process per Mac.** Two at once break each other: with Maestro 2.1.0, an iPhone run beside an Android run made the Android driver refuse connections on port 7001 in three of three tries, and two runs starting in the same second removed each other's log folder in `~/Library/Logs/maestro`. Shard inside one run instead. The same holds for two emulators: Maestro 2.1.0 forwards every Android driver to host port 7001, and with `emulator-5554` and `emulator-5556` each running its own `maestro test`, the second never got its forward (`dadb TcpForwarder` timed out, 1 of 1 tries, 2026-12-12); one after the other each ran fine. Maestro has no option for another driver port, so each worktree's emulator is its own and only Maestro takes turns. Across worktrees, take the lock folder `/private/tmp/claude-$(id -u)/maestro.lock` the way a lock folder works: `mkdir` it (it fails while another run holds it), write your worktree's path into `owner` (and the runner's process id into `pid`), `rm -r` it when done; one whose worktree is gone or whose `pid` no longer runs (with no `pid`: one older than an hour) is stale, and a run removes the lock only while its `pid` is still the run's own. `tools/maestro-run.mjs` does all of this.

## What Computer Use covers

Computer Use (cua-driver, in the background: never bring an app to the front) checks only these steps. Tag them `@native` in the change's e2e list. Everything else uses Playwright or Maestro. If cua-driver fails, stop and ask the user to reconnect it with `/mcp`.

- **Desktop**: the tray or menu bar icon and its menu; the approval island's global shortcut (not in a headless sandbox, like every step that needs a window: [what a headless run can't show](#headless-by-default)); system notification banners; macOS privacy prompts (screen recording, notifications); Clerk sign-in in the system browser and the `codync-dev://` callback back into the app; anything that needs the packaged `Codync Dev.app` (Codync Screen, computer use, `SMAppService`).
- **Phones**: how system alerts and notification banners look; the desktop QR pairing (Computer Use reads the QR on the Mac, Maestro finishes on the phone; the QR needs the packaged app or a headed run); widgets, Live Activity and the Dynamic Island.

**Covered by none of them**, so check on a physical device and say so in the report: microphone and voice-call audio, and real APNs delivery (a simulator only simulates it with `xcrun simctl push`).

## Minimal e2e by the computer's OS

A change is walked locally on the phone and desktop app of the computer it's developed on; CI covers the other phone, so every change is checked on both before it reaches `main`:

| Developed on | Phone walked locally | Desktop walked locally | The other phone, in CI |
| --- | --- | --- | --- |
| macOS | iPhone (iOS Simulator) | macOS app | Android: every pull request and push to `dev` ([phones in CI](#phones-in-ci)) |
| Linux | Android emulator | Linux app | iPhone: the release pull request into `main` |
| Windows | Android emulator | Windows app | iPhone: the release pull request into `main` |

An outside contributor's pull request is the exception: until the maintainer approves it for this Mac, its code is
built, tested and walked only in the `codync-untrusted` Lima VM (the Linux app's Playwright specs with
`tools/untrusted-vm.py desktop-e2e`), and a walk that needs the iPhone simulator or the macOS app waits for that
approval ([running outside code](security-check.md#running-outside-code)).

`tools/after-code-change/plan.mjs` says which (`e2e.phone`, `e2e.desktop`, from `process.platform`), `after-code-change` walks only those (when the plan gives no answer, the walker is told to pick the phone by its own OS), and `tools/maestro-run.mjs` picks that phone by itself. A change developed on Linux or Windows that touches the iPhone app still can't build it there: its iPhone side is first checked by the release pull request's `ios-e2e.yml`, so a Mac walk is worth asking for when it changes iOS-only code.

## What each e2e check runs

| Tool | In every `after-code-change` e2e | Why |
| --- | --- | --- |
| Playwright | The specs [the plan](after-code-change.md#how-tests-are-picked) picks from the diff (`npm run e2e -- <specs>`); the whole suite (`npm run e2e`) only in the full tier | The whole suite took most of a run (62% of its time in Nov 2026); a change's own specs catch its regressions, and CI runs the suite on pull requests that change the desktop app or the host, and nightly on `dev`. |
| Maestro | Only the flows tagged `smoke` plus the tags the plan picks for the areas the change touches: `node tools/maestro-run.mjs --tags smoke,<area>,…` (no Maestro run for a change that reaches no phone flow) | A flow takes 6–12 s and the Maestro lock lets one run at a time on the Mac, so a long run holds up every other worktree. |
| Maestro, whole suite | CI: Android on every pull request and push to `dev` that touches the phones, their flows or the host; the iPhone on the release pull request into `main`; both every night | Every flow CI can run, with Android's instrumented suite and the iPhone's Kit tests ([phones in CI](#phones-in-ci)). |
| Computer Use | Only the changed flows' native steps | The slowest, and it holds the one screen and cursor. |

Every Maestro flow carries `tags` in its header: one tag per area, named after the feature (`onboarding`, `pairing`, `composer`, …), and `smoke` on the few flows that guard the core path. `tools/after-code-change/plan.mjs` picks the area tags from the diff ([how](after-code-change.md#how-tests-are-picked)); a change it can't map to an area runs `smoke` only.

## Writing and changing tests

- A changed flow that Playwright or Maestro can express gets its spec or flow in the same change. Each changed flow names the tool that covers it.
- Add or update only the tests for the flows this change touches. Leave every other test alone.
- Editing an existing test needs a reason that matches the behavior the change says it changes. List each such edit and its reason in the e2e report. When no such reason exists, the failing test found a regression: fix the code, not the test.
- Computer Use never runs two tasks at once. Playwright and the one Maestro run go beside it.
- A flow opens a `codync-dev://` link through `apps/maestro/subflows/open-link.yaml` (`LINK`, and `EXPECT`: text of the page it opens), never a bare `openLink`: iOS may ask "Open in “Codync Dev”?", and an alert left up covers the screen for every later flow on that phone.
- CI's phones run Maestro 2.1.0 (`MAESTRO_VERSION` in the workflows); reproduce a CI-only failure with that version, not a newer local one.
- Report every check that didn't run and why.

## Decisions

- **2026-12-11: an outside contributor's code runs in a VM until the maintainer approves it for this Mac; tests run in a temporary home.** The security check is an AI reading the diff, and a build script, a test or a dependency hidden in a lockfile can slip past it; run on this Mac it would have every login here (`~/.ssh`, the agents', the gh token, `~/.codync`). In the `codync-untrusted` VM a miss costs a VM with no account in it ([running outside code](security-check.md#running-outside-code)). The cost: the outside PR's walk is slower and Linux-only until the maintainer approves the Mac steps on a card.
- **2026-12-11: the full Maestro suite runs at night, in CI** (replaces 2026-11-03's "no full suite for now"). It costs no one's machine there, and a phone regression outside a change's tags shows up within a day. `after-code-change` still runs only `smoke` and the changed areas locally.
- **2026-12-11: minimal e2e follows the computer's OS; the iPhone's macOS CI runs on release pull requests only** (replaces walking both phones locally on every change, and the iPhone Kit tests on every PR that touched `apps/ios`). A Mac walks the iPhone and the macOS app, Linux and Windows the Android emulator and their own app ([minimal e2e](#minimal-e2e-by-the-computers-os)); Android runs whole in CI on every PR, and the iPhone's suite, reconnect and Kit tests on the release PR into `main`, which `pr-gate.py` holds until they pass. It freed the one shared Android emulator on the Mac, which every worktree queued for (since 2026-12-12 each worktree has its own, [worktree sandboxes](dev-app.md#worktree-sandboxes)), and the account's five macOS runners; the cost is that an iPhone regression from a change developed off a Mac shows only on the release PR.
- **2026-12-11: every Android e2e test runs on each pull request, in CI** (extends the entry above): the whole Maestro suite and the instrumented suite on every PR and push to `dev` that touches the phones, their flows or the host, so a phone regression holds its own PR instead of showing the next night. Linux runners cost nothing on a public repository, and with the app and host built once a run takes about 45 minutes from push to green (first green run, 2026-12-11: build 4 min, host 3, instrumented suite 14, Maestro shards 13 to 24).

## Why these tools

- Playwright's Electron launch (`_electron`) is documented as experimental, and launching the app directly bypasses the sandbox. Attaching over the DevTools protocol uses the sandbox as `npm run dev` starts it, and matches where Playwright's Electron support is heading.
- Maestro runs one YAML flow on both phones, which fits the rule that every iPhone change lands on Android and is checked on both (one locally, the other in CI). XCUITest stays available for iOS-only checks Maestro can't express.
- Computer Use is slower and holds the one screen and cursor, so it covers only what no in-app driver can reach.
