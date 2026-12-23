---
description: Read when a spec fails or skips on Windows, or to know which pull requests run the suite there.
---
# Windows in CI

The same suite runs on a `windows-latest` runner (the `windows` job, free on this public repository), so no one needs a local Windows VM to see a change on Windows ([Windows testing](../../windows-testing.md)). Its host job builds `codync-host.exe` with its service runner `codync-dev-hostw.exe` (`tools/native-host.mjs dev`), and three shards run the specs (`Desktop Windows · 1 of 3`; a Windows runner is slower over the suite than Linux and macOS ones). It runs:

- on every release pull request into `main`, every night and by hand (`gh workflow run desktop-e2e.yml`, with `-f windows_only=true` to leave macOS out);
- on a pull request into `dev` only when it touches what behaves differently on Windows: the job `scope` reads the pull request's files and runs it for what [after-code-change's full tier](../../after-code-change/tiers-and-tests.md#tiers) names for Linux and Windows (the desktop main process and preload, its packaging files, `host/src/service/`, `host/src/screen/`, `crates/computer/`, `crates/screen-protocol/`, `crates/agent/src/shell.rs`), the host's binaries (`host/src/bin/`), the app's host check (`src/shared/host-*`), the cua-driver its host build bundles (`packaging/cua-driver/`), the sandbox and these workflows, a file under `apps/desktop/` or `host/` named for Windows, or a changed line with Windows-only code (`cfg(windows)`, `target_os = "windows"`, `win32`, `isWindows`). Other pull requests into `dev` leave Windows to the release pull request and the nightly run.

## Specs on Windows

A spec that can't work on Windows skips itself with its reason (`test.skip(process.platform === 'win32', '…')`), as the System Events specs do on Linux: the stand-in agents are Python scripts started by their `#!` line, which Windows doesn't read, so their specs skip there ([stand-in agents](../stand-ins.md)).

`freezeHost` (`e2e/sandbox.ts`) suspends the host with ntdll's `NtSuspendProcess` there, as `SIGSTOP` does elsewhere, so `host-not-answering.spec.ts` and the other specs that freeze the host run on Windows too. The two specs of a thread's background work skip there: Windows has no sessions to tell what a thread left running (`host/src/agent/bot/background_work.rs`).

A spec that fails on Windows for a bug in the app is `test.fixme` there until it is fixed, naming its issue; none is today.

The Windows runner's window is about 1000 px wide, so a panel's tabs can be narrow enough (80 px) to hide an unselected tab's close button until it is hovered: a spec hovers the tab first, as a user's pointer does (#1269). A spec that leaves a chat right after starting a turn there must first wait for that turn's reply in the open chat: one that lands after the chat is left gives the row the white unread dot, which a check for no dot reads as a failure on a slow runner (#1270, `waiting-cards.spec.ts`).

The app's own host is tested in [a job of its own](own-host.md).
