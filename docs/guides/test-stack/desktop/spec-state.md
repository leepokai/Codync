---
description: Read when a spec opens a panel, changes a pref, signs an account in or needs the host frozen or restarted, or when the spelling dictionary's version is wrong.
---
# What a spec leaves and finds in the sandbox

A spec never assumes what an earlier one left in the sandbox. The details panel's layout (`prefs.panelLayout`) is shared by every bot and a new panel opens on its chooser alone, so a spec opens a view with `showView` (its tab when the pane has one, else the chooser) or `openDetails` (the panel, then a view), never by clicking a tab it expects to be there.

The sandbox keeps its prefs (localStorage) between runs, so a spec that needs a pref's default sets it with `withPrefs`, and one that changes a pref through the app (a grouping picked in the list's menu) notes it first with `keepPrefs`; both return the function that puts the sandbox's value back in the spec's `finally`.

A sandbox in no account (no Clerk test account, as in a CI run from a fork) would open on the welcome, so `attach()` goes on without one as its "Continue without an account" does; a signed-in sandbox clears that again.

A login profile a spec made is removed with `dropLoginProfile`, which first leaves an open sign-in and then waits until the host lets go of it, so a failed run leaves nothing for the next one.

**The spelling dictionary.** Electron downloads one on Linux, so there `npm run dev -- --cdp` first copies the one in `apps/desktop/e2e/spelling/` into the sandbox's app data (`desktop/Dictionaries`), and no spec waits for the network. When an Electron update asks for another version, `text-menu.spec.ts` fails; [its README](../../../../apps/desktop/e2e/spelling/README.md) says how to replace it. macOS and Windows check with the system's dictionary.

**The host.** A spec can freeze the sandbox's host (`freezeHost`), not restart it: once that host exits, `npm run dev` stops the app too (`apps/desktop/tools/dev.mjs`). What a host restart does is tested in the host's own end-to-end tests (`host/tests/handoff_e2e.rs`, `agent_kept_e2e.rs`). To walk one in the app, start the sandbox with `CODYNC_HOST_BIN` naming a script that runs the real host with the arguments it gets, stops and starts it again when told, and passes on the signal `npm run dev` ends it with, so the app stays open in between (done on macOS for #1476).
