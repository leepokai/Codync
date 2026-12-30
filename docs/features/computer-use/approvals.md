---
description: Read before you change how Codync Screen is signed, named, placed or started, the driver it starts, or the portal session on GNOME and KDE. Any of these can make every user approve again.
---

# Keeping approvals through an update

An update never makes an existing user approve the screen again where the system can remember the approval. Where it can't, the user is told. Why it is so, with the measurements behind it: [the plan](../../plans/computer-use-split/approvals.md).

## Contents

- [macOS](#macos)
- [GNOME and KDE](#gnome-and-kde)

## macOS

macOS keeps Screen Recording and Accessibility for Codync Screen by its bundle id and the signing requirement it was approved with. These would make it ask again:

- Another bundle id (`CODYNC_SCREEN_BUNDLE_ID` in `apps/project.yml`), another team, or another kind of signature.
- Anything else that captures or sends input: the host, or a cua-driver the host starts. macOS would count it under that program.
- Codync Screen started by another app instead of by launchd (`Contents/Library/LaunchAgents/com.pokai.Codync.screen.plist`, `BundleProgram`), or cua-driver started other than directly by Codync Screen.
- `CodyncScreen.app` renamed or moved inside the app: the launchd registration points at it (`helperStamp` in `apps/desktop/src/main/screen.ts`), and the user may be asked for background permission again.

**CI holds them still**: every release build in `release-desktop.yml` compares Codync Screen's whole designated requirement, its launchd label and `BundleProgram`, and cua-driver's requirement with the values written there, so a change to any of them is a deliberate edit.

**By hand, before a release that touches any of it**: on a Mac where the released app has both grants, note `capture` and `input` in `screenStatus`, update to the new build with the same signing, and compare. Both are still true, with no dialog and no visit to System Settings, and a bot reads a background window. Never do it after `tccutil reset`, which hides exactly this fault. Codync Dev is signed with an Apple Development certificate, so an upgrade of Dev shows the flow, not production's requirement.

## GNOME and KDE

`codync-screen` holds the one portal session, for bots and viewers alike, and asks the desktop to remember it until revoked (`host/crates/computer/src/portal/mod.rs`). What the desktop gives for that is in `screen-restore-token` in Codync's data folder, readable by the user alone.

| Desktop | After the host restarts |
| --- | --- |
| GNOME 46 | Shared again by itself, no dialog |
| GNOME 42 | Someone at the computer approves again |
| KDE Plasma 5.27 | Someone at the computer presses **Choose screen and allow control** again |
| KDE Plasma 6 | Not tested; by its source as GNOME 46 |

- **A desktop that forgot after all** shows at most one dialog nobody asked for. Dismissed, the token is deleted and only setup asks again; unanswered for 10 seconds, the computer counts as needing a person. A bot refused for it says once in its chat what to do ([GNOME and KDE](../computer-use.md#gnome-and-kde)).
- **The token is the asking program's**: the portal files it under the caller's app id, which for a program outside a sandbox comes from its systemd unit, and only from a unit named `app-…` (read from xdg-desktop-portal's source, 1.14.4 to 1.20.0). `codync-host.service` and the `codync-screen` it starts have the empty id. Naming the unit `app-…`, starting the host from a desktop entry's own scope, or calling `org.freedesktop.host.portal.Registry` would lose every saved token.
- **Checked in CI** on a headless GNOME 42 and 46 (`apps/screen-linux/e2e/gnome.py`): shared again after a restart (46), waiting for a person (42), and a token the desktop doesn't know. A token made by an earlier release isn't tried there.
