---
name: install-dev
description: Install the current Codync Dev build on this Mac, the connected iPhone and the Mac mini in one go. Use whenever the user says "install" / "install dev" / "裝一下" / "reinstall" without naming one device; "install" always means all three.
---

# Install Codync Dev everywhere

"install" means three targets, every time: this Mac's Codync Dev, the real iPhone, and the Mac mini.

1. Sync first: `git pull --rebase --autostash origin dev` in the checkout you install from (normally the main checkout on `dev`; a worktree installs its own branch).
2. Run `tools/install-dev.sh` from that checkout, awaited with a 20-minute timeout (`IPHONE_UDID=<udid>` picks the phone when more than one is connected); what it does is in the script's header and the development guide below.
3. Report its last lines per target: the `/health` JSON of this Mac and the Mac mini (version, `environment: dev`, binary hash), and the iPhone's launch or "unlock the iPhone" line. A target that failed is reported with its log path, never left out.

It touches only Codync Dev (bundle `com.pokai.Codync.dev`, host `com.pokai.codync.dev.host`, port 19223). Production and every data directory stay. Before running, check `/health` on 19223 for `busy: true`: a host older than the agent-shim change stops bots mid-turn when replaced, so tell the user first.

The host answering is not the app's window: say so when nothing checked that the apps reached their connected main screens. Steps and safety notes: [development guide](../../../docs/guides/development.md#replace-an-installed-macos-build-completely), [Mac mini testing](../../../docs/guides/mac-mini-testing.md).
