---
description: Read before you run, write or fix a Playwright spec, or when a desktop e2e job in CI is red, Windows included.
---

# Desktop e2e: Playwright here and in CI

Playwright attaches to the worktree's running sandbox over the DevTools protocol. It doesn't launch Electron itself: the sandbox already owns the host, data, sign-in and single-instance lock, and an app launched without them would open against the shared Codync Dev.

```sh
cd apps/desktop
npm run dev -- --cdp   # the worktree's sandbox, DevTools on its port + 10000
npm run e2e            # in a second shell: e2e/*.spec.ts against that sandbox
```

`e2e/sandbox.ts` finds the sandbox from its `sandbox.json` and attaches to its main window; `e2e/smoke.spec.ts` checks the app renders and runs against the sandbox's own host. A spec reaches the main process only through the `window.codync` bridge, as the renderer does. One worker per worktree, since one app runs per sandbox; worktrees run in parallel with each other.

## Contents

- [On a Linux computer](#on-a-linux-computer)
- [Menu shortcuts and System Events](#menu-shortcuts-and-system-events)
- [Temporary files](#temporary-files)
- [What a spec leaves and finds in the sandbox](#what-a-spec-leaves-and-finds-in-the-sandbox)
- [Desktop e2e in CI](#desktop-e2e-in-ci)
- [A shard of the desktop e2e](#a-shard-of-the-desktop-e2e)
- [Windows in CI](#windows-in-ci)
- [The app's own host on Windows](#the-apps-own-host-on-windows)

## On a Linux computer

The app and its specs run there as on a Mac, once the computer has three things. `tools/desktop-here.mjs` looks for them, and [the plan](../after-code-change/tiers-and-tests.md#how-tests-are-picked) names what is missing beside the specs it picks (`e2e.lacks`).

1. **A user that isn't root**: Electron doesn't start as root.
2. **A display.** A cloud VM has none, so give it one that is only in memory, as CI does: `Xvfb :99 -screen 0 1920x1080x24 &`, then `export DISPLAY=:99`. `tools/untrusted-vm.yaml` lists the packages for Ubuntu 24.04 (`xvfb`, and the libraries Electron needs).
3. **Leave for Chromium's sandbox**, the one around the app's pages. Ubuntu 23.10 and later keep user namespaces, which it is made of, from every program no AppArmor profile names, and the app quits as it starts. Our profile names the Electron of a checkout in your home folder:

```sh
sudo install -m 644 apps/desktop/tools/codync-dev-app.apparmor /etc/apparmor.d/codync-dev-app
sudo apparmor_parser -r /etc/apparmor.d/codync-dev-app
```

Install that rather than switch the protection off for the whole computer (`kernel.apparmor_restrict_unprivileged_userns=0`), as many guides say: then every program on it can make user namespaces, which "have been repeatedly used to exploit kernel vulnerabilities" ([Ubuntu](https://discourse.ubuntu.com/t/understanding-apparmor-user-namespace-restriction/58007)).

What to know of the profile:

- **It goes by the path**, so whatever can write a checkout's `node_modules/electron` gets the same leave.
- **A checkout outside your home folder gets none**, and the plan doesn't say so: `tools/desktop-here.mjs` only looks whether the file is installed.
- **Tried on GitHub's Ubuntu 24.04** ([run](https://github.com/leepokai/Codync/actions/runs/52769545922), 2026-12-30): a checkout's Electron opened a test window with the profile and quit without it, and `unshare` was still refused user namespaces. Not yet on a Linux computer someone works on.
- **CI's Linux job installs the same file** before it starts the app (`desktop-e2e-platform.yml`), so a profile that stops working fails a pull request's final run.

## Menu shortcuts and System Events

Keys sent over the DevTools protocol never reach the app menu's shortcuts (⌘F, ⌘G): `e2e/find.spec.ts` picks those menu items through System Events instead, so it runs on macOS only and needs Accessibility access for the terminal running Playwright.

Without the grants (an agent's session usually has none) its specs and `smoke.spec.ts`'s window check skip themselves, reported as skipped with the reason: `systemEventsAllowed()` in `e2e/system-events.ts` asks System Events once per worker and tells a missing grant (Accessibility -1719 / -25211, Automation -1743 / -1712, or no answer within 10 s) from any other error, which still fails. In CI it never skips: a runner without the grants fails these specs instead of passing without them. A run that skips them hasn't checked them: run them from a terminal that has the grant when a change touches the app menu or the headless window.

Every unpackaged sandbox app is a process named "Electron", so `find.spec.ts` picks the attached app by the process ID its DevTools protocol reports (`SystemInfo.getProcessInfo`), never by name.

## Temporary files

A run's temporary files (Playwright's trace recordings of each test, about 10 GB over a full run) go in a folder of its own that its teardown deletes; what an interrupted run leaves, the daily [cleanup](../dev-app/cleaning-up.md) deletes.

A spec that needs a folder outside the temporary ones, which a bot's [Codync sandbox](../../features/codync-sandbox.md#a-bots-sandbox-setting) leaves writable, makes it in the user's cache folder (`newFolder` in `bot-sandbox.spec.ts`), never in the worktree: a Codync task's worktree lies in the data folder of the Codync that runs the task, and the host refuses to add a folder in any Codync's data folder to a bot's sandbox.

| When you | Read |
|---|---|
| Write a spec that opens a panel, sets a pref or restarts the host, or the spelling dictionary's version is wrong | [What a spec leaves and finds](#what-a-spec-leaves-and-finds-in-the-sandbox) |
| See a spec fail now and then | [Flaky tests](flaky.md) |
| See a spec fail in CI | [In CI](#desktop-e2e-in-ci) |

## What a spec leaves and finds in the sandbox

A spec never assumes what an earlier one left in the sandbox. The details panel's layout (`prefs.panelLayout`) is shared by every bot and a new panel opens on its chooser alone, so a spec opens a view with `showView` (its tab when the pane has one, else the chooser) or `openDetails` (the panel, then a view), never by clicking a tab it expects to be there.

The sandbox keeps its prefs (localStorage) between runs, so a spec that needs a pref's default sets it with `withPrefs`, and one that changes a pref through the app (a grouping picked in the list's menu) notes it first with `keepPrefs`; both return the function that puts the sandbox's value back in the spec's `finally`.

A sandbox in no account (no Clerk test account, as in a CI run from a fork) would open on the welcome, so `attach()` goes on without one as its "Continue without an account" does; a signed-in sandbox clears that again.

A login profile a spec made is removed with `dropLoginProfile`, which first leaves an open sign-in and then waits until the host lets go of it, so a failed run leaves nothing for the next one.

**The spelling dictionary.** Electron downloads one on Linux, so there `npm run dev -- --cdp` first copies the one in `apps/desktop/e2e/spelling/` into the sandbox's app data (`desktop/Dictionaries`), and no spec waits for the network. When an Electron update asks for another version, `text-menu.spec.ts` fails; [its README](../../../apps/desktop/e2e/spelling/README.md) says how to replace it. macOS and Windows check with the system's dictionary.

**A crashed page.** `window-recovery.spec.ts` crashes the app's page on purpose, for which macOS keeps a crash report and shows its "quit unexpectedly" window: on a Mac it is skipped and left to CI. It is skipped on Linux too, where the app didn't come back from the crash (seen in CI under Xvfb). Run it with `CI=1` after a change to the reload after a crash (`renderer-recovery.ts`). It checks that the page loads again, not what `window_recovery` says about the crash.

**The host.** A spec can freeze the sandbox's host (`freezeHost`), not restart it: once that host exits, `npm run dev` stops the app too (`apps/desktop/tools/dev.mjs`). What a host restart does is tested in the host's own end-to-end tests (`host/tests/handoff_e2e.rs`, `agent_kept_e2e.rs`). To walk one in the app, start the sandbox with `CODYNC_HOST_BIN` naming a script that runs the real host with the arguments it gets, stops and starts it again when told, and passes on the signal `npm run dev` ends it with, so the app stays open in between (done on macOS for #1476).

## Desktop e2e in CI

`.github/workflows/desktop-e2e.yml` runs the whole suite (`npm run e2e`) on macOS runners (the System Events specs included, never skipped there), or on Linux under Xvfb for a pull request into `dev` ([macOS only on release pull requests](ci-jobs.md#macos-only-on-release-pull-requests)); a Linux run has no System Events, so those specs skip there. Beside it, Windows runs the suite too ([Windows in CI](#windows-in-ci)). Each OS is one call of `desktop-e2e-platform.yml`, so its checks are named after the calling job (`desktop / Desktop Linux · 1 of 2`, `windows / Desktop Windows · 1 of 3`).

It runs:

- on pull requests that change `apps/desktop/`, `host/` or the workflow: [after-code-change](../after-code-change.md) runs only a change's own specs locally, so a UI or host change that breaks another one shows on its own PR. Into `dev` it runs on the pull request's [final run](../pr-loops.md#the-outer-loop-final-gate), once its reviews are settled, not on each push of its review rounds. A pull request into `dev` runs it on an `ubuntu-24.04` runner under Xvfb, and a release pull request into `main` on macOS (the macOS minutes are free on this public repository; the price there is about 20 minutes of wall time and three macOS runners: the host build, then the two shards).
- nightly on `dev` (19:00 UTC) and by hand (`gh workflow run desktop-e2e.yml`), on macOS and Windows: it catches what pull requests that skip it (the phones, Cloudflare Workers) or two merges together broke. GitHub runs schedules and manual runs from the default branch, so both start once the workflow has reached `main`; the scheduled run checks out `dev`, with `main`'s steps ([a limit](ci-jobs.md#the-nightly-runs)).

It works the way a worktree does: a `host` job builds the host the commit has once (`tools/ci-desktop-host.sh`, which runs `tools/native-host.mjs dev` on macOS and Windows and `cargo build` on Linux, on the dependency cache `rust-cache.yml` saves on `dev`) and hands it to two `e2e` shards (`--shard=1/2`, `2/2`: the spec files split between them), which run on the OS the host job ran on and are named after it (`Desktop Linux · 1 of 2`, `Desktop macOS · 2 of 2` on the checks page), and each shard starts its own headless `npm run dev -- --sandbox --cdp` on that host (`CODYNC_HOST_BIN`; the checkout is a main checkout, so `--sandbox`; the specs that need a real agent skip themselves, and so do `cloud-key.spec.ts` and `cloud-import.spec.ts`, which would send test keys to the real cloud providers).

| When you | Read |
|---|---|
| Read a shard's summary or artifacts, or its sign-in fails | [A shard](#a-shard-of-the-desktop-e2e) |
| See a spec fail on Windows, or ask why Windows ran | [Windows](#windows-in-ci) |
| See the `own-host` job fail | [The app's own host](#the-apps-own-host-on-windows) |
| Want to rerun a red job | [Reruns](ci-jobs.md#downloads-and-reruns) |

## A shard of the desktop e2e

**Its account.** A shard of this repository's own runs signs its sandbox into a Clerk test account on the dev cloud (`--cloud`), with the `CODYNC_CLERK_SECRET_KEY` repository secret ([secrets](../../reference/secrets.md#github-actions-leepokaicodync)); a run from a fork or Dependabot gets no key, so its sandbox is in no account and the specs that need one skip themselves. With a key, each shard first checks that the app really signed in (`signed-in.spec.ts`), so a broken sign-in fails the run instead of skipping those specs. The shard checks out into `ci-<run>-<attempt>-<shard>` (`ci-<run>-<attempt>-w<shard>` on Windows), which names its sandbox and so its account, and deletes the account when it ends; `npm run dev -- --prune` elsewhere leaves a `sandbox-ci-*` account alone for two hours, and deletes one a run failed to delete after that.

**Its result.** Every shard, passed or not, writes its result to its job summary (`tools/ci-e2e-summary.mjs`, from Playwright's JSON report, in a step that runs even when the tests didn't): one ✅ line with its counts, or a table of the failed tests with their file, line and first error line, so a failure shows on the pull request's checks page without opening the log; a spec that passed on its retry is listed as flaky, a shard that stopped before reporting (the sandbox never started) says so, and a shard whose tests all passed but whose job failed or was cancelled anyway (a step that writes no report, a timeout) shows ⚠️ instead of ✅.

A shard that fails also prints the sandbox log and the host log's last 200 lines and uploads its Playwright report, the failed specs' traces and both logs (artifact `desktop-e2e-report-<shard>`, `…-<shard>w` on Windows).

The built host is kept 7 days (artifact `desktop-e2e-host`, `desktop-e2e-hostw` on Windows), so "Re-run failed jobs" reruns a shard on it within a week; later, "Re-run all jobs" builds it again.

Each spec has to pass on a fresh sandbox, whichever specs ran before it in its shard.

**Its window.** A macOS runner's screen (about 1024 × 768; a Linux run's Xvfb screen is 1920 × 1080 and fits it) is smaller than the app's default window: `window-minimum.spec.ts` leaves the window at the size the screen allows, so the specs after it in its shard run in a 1024 × 674 window; the other shard keeps the size the sandbox opens with.

## Windows in CI

The same suite runs on a `windows-latest` runner (the `windows` job, free on this public repository), so no one needs a local Windows VM to see a change on Windows ([Windows testing](../windows-testing.md)). Its host job builds `codync-host.exe` with its service runner `codync-dev-hostw.exe` (`tools/native-host.mjs dev`), and three shards run the specs (`Desktop Windows · 1 of 3`; a Windows runner is slower over the suite than Linux and macOS ones). It runs:

- on every release pull request into `main`, every night and by hand (`gh workflow run desktop-e2e.yml`, with `-f windows_only=true` to leave macOS out);
- on a pull request into `dev` only when it touches what behaves differently on Windows: the job `scope` reads the pull request's files and runs it for what [after-code-change's full tier](../after-code-change/tiers-and-tests.md#tiers) names for Linux and Windows (the desktop main process and preload, its packaging files, `host/src/service/`, `host/src/screen/`, `crates/computer/`, `crates/screen-protocol/`, `crates/agent/src/shell.rs`), the host's binaries (`host/src/bin/`), the app's host check (`src/shared/host-*`), the cua-driver its host build bundles (`packaging/cua-driver/`), the sandbox and these workflows, a file under `apps/desktop/` or `host/` named for Windows, a changed line with Windows-only code (`cfg(windows)`, `target_os = "windows"`, `win32`, `isWindows`), or a Windows-only crate's line in a `Cargo.toml` (any `windows-…` crate, `junction`, `mxc-sdk`; the `cfg(windows)` heading above it isn't a changed line). Other pull requests into `dev` leave Windows to the release pull request and the nightly run: an update in `host/Cargo.lock` alone too, and `keyring`'s line, a crate other systems use as well. A new Windows-only crate with another name is added to `CODE` in that job.

### Specs on Windows

A spec that can't work on Windows skips itself with its reason (`test.skip(process.platform === 'win32', '…')`), as the System Events specs do on Linux: the stand-in agents are Python scripts started by their `#!` line, which Windows doesn't read, so their specs skip there ([stand-in agents](stand-ins.md)).

`freezeHost` (`e2e/sandbox.ts`) suspends the host with ntdll's `NtSuspendProcess` there, as `SIGSTOP` does elsewhere, so `host-not-answering.spec.ts` and the other specs that freeze the host run on Windows too. The two specs of a thread's background work skip there: Windows has no sessions to tell what a thread left running (`host/src/agent/bot/background_work.rs`).

A spec that fails on Windows for a bug in the app is `test.fixme` there until it is fixed, naming its issue; none is today.

The Windows runner's window is about 1000 px wide, so a panel's tabs can be narrow enough (80 px) to hide an unselected tab's close button until it is hovered: a spec hovers the tab first, as a user's pointer does (#1269). A spec that leaves a chat right after starting a turn there must first wait for that turn's reply in the open chat: one that lands after the chat is left gives the row the white unread dot, which a check for no dot reads as a failure on a slow runner (#1270, `waiting-cards.spec.ts`). The window's bar has 70 px more for a title on Windows and Linux than on macOS, where it keeps 84 px clear for the traffic lights (`window-bar.css`), and each system draws the text in its own font. So a name that is just cut on a Mac can fit whole on Windows (`title-bar.spec.ts`, both tries, run 51458621922, December 2026): a spec that needs a cut title gives it a name well over the room, not a few pixels.

The app's own host is tested in [a job of its own](#the-apps-own-host-on-windows).

## The app's own host on Windows

**The app's own host** (`e2e/own-host/`, the `own-host` job, Windows only): a sandbox starts its host itself (`CODYNC_PORT`), so the app's host check never compares builds there. `replace-old-host.spec.ts` runs the app as a user does, on Codync Dev's own port and data folder: it starts another build of the host (a copy elsewhere, its hash changed) through its service runner but without the sign-in entry, as security software leaves it, starts the app, and checks the app replaces it with its own (`other_build` in `src/shared/host-setup.ts`) and attaches. It runs off the dev cloud with its analytics marked as a test machine's, as a sandbox does. The app has a minute to say it's running: until #1275 it waited out `codync-host install`'s 2-minute limit, because the service runner held the pipes the app reads. It installs Codync Dev's service over whatever the computer has, so it skips itself outside CI and outside Windows, and the main suite's config leaves its folder out (`own-host/playwright.config.ts` runs it).
