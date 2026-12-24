---
name: install-dev
description: Install or reinstall Codync Dev from a macOS checkout on this Mac, the connected iPhone and the Mac mini. Use for an unqualified "install", "install dev", "裝一下" or "reinstall" in this project. Exclude dependency installs and requests for one specific device.
---

# Install Codync Dev everywhere

Use the requested Codync checkout on macOS. Resolve the commands below from its repository root, even when the harness starts in a bot workspace or a subdirectory. The default targets are this Mac, the real iPhone and the Mac mini.

1. Sync first: in the main checkout on `dev` (normally the one you install from), `git pull --ff-only origin dev`; if it refuses, leave the checkout as it is and say so. A worktree installs its own branch as it is.
2. Run `python3 tools/run-long.py --limit 1200 -- 'tools/install-dev.sh'` from that checkout: it waits in calls of 4 minutes, and while its line says `running` you run its `rerun=` command again ([waiting for anything else](../../../docs/guides/clean-code/waiting.md#waiting-for-anything-else)) (`IPHONE_UDID=<udid>` picks the phone when more than one is connected); what it does is in the script's header and the development guide below.
3. Report its last lines per target: the `/health` JSON of this Mac and the Mac mini (version, `environment: dev`, binary hash), and the iPhone's one line. A Mac or Mac mini target that failed is reported with its log path, never left out. Run on the Mac mini itself (a Mac mini with no `Host mac-mini` ssh entry), this Mac is the Mac mini: it is installed once and the Mac mini line says so, with no ssh.

**iPhone: one try, then move on.** When no phone is connected or reachable, it is locked (CoreDevice error 4016), or the install or launch fails, report one line (e.g. `iPhone: skipped — locked; install over the tailnet: https://<this Mac>.<tailnet>.ts.net:8443/`) and carry on, giving the user that `https://` address as a link: it opens a page on the phone (Tailscale on) whose button installs the app, while an `itms-services://` link can't be tapped in Codync's chat ([over the tailnet](../../../docs/guides/development.md#replace-an-installed-macos-build-completely)). Never rerun the script or `devicectl` for the phone, wait for it, or ask the user to unlock it before finishing; it does not count as a failure of the install (the script exits 0 when this Mac and the Mac mini succeed).

It touches only Codync Dev (bundle `com.pokai.Codync.dev`, host `com.pokai.codync.dev.host`, port 19223). Production and every data directory stay. Bots at work are no reason to wait or ask: replacing the host leaves their agents running under their shims, mid-turn or idle, and the new host takes them over. A turn tied to the old host (a routine run, compaction, a steer, a pending agent or model switch) stops with it and the new host resumes it, and the dev servers that host started stop ([agents that outlive a host restart](../../../docs/architecture/agent-shim.md)).

The host answering is not the app's window: say so when nothing checked that the apps reached their connected main screens. Steps and safety notes: [development guide](../../../docs/guides/development.md#replace-an-installed-macos-build-completely), [Mac mini testing](../../../docs/guides/mac-mini-testing.md).
