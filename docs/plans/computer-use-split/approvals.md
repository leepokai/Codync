---
description: Read when you ask why the desktop's screen approval stays with Codync Screen, or why an update of it may ask nobody again. Part of the computer use split.
---

# Computer use split: nobody approves again

Part of [the plan](../computer-use-split.md), as it was built on 2026-12-19. What holds today is in [keeping approvals](../../features/computer-use/approvals.md); "today" below is the day of the plan.

An acceptance condition of every phase: **an update never makes an existing user approve again** where the desktop can remember the approval, and where it can't, the user is told.

## Contents

- [macOS](#macos)
- [GNOME and KDE](#gnome-and-kde)
- [When Remote screen was off](#when-remote-screen-was-off)

## macOS

macOS remembers Screen Recording and Accessibility for Codync Screen by its bundle id and the signing requirement it was approved with. Today's, read with `codesign -d -r-` from the released app (2.60.0):

```
identifier "com.pokai.Codync.screen" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6]
and certificate leaf[field.1.2.840.113635.100.6.1.13] and certificate leaf[subject.OU] = "7FUM8A8H72"
```

What would break it, so no phase does it:

- Another bundle id (`CODYNC_SCREEN_BUNDLE_ID` in `apps/project.yml`), team, or kind of signature (ad hoc, Apple Development, or a re-sign that writes its own requirement).
- Anything else capturing or sending input: the host, or a cua-driver started by the host. macOS would count it under that program, and ask.
- Starting Codync Screen as a child of another app instead of by launchd (`Contents/Library/LaunchAgents/com.pokai.Codync.screen.plist`, `BundleProgram`), which can move the responsibility to that app; starting cua-driver other than directly from Codync Screen.
- Renaming or moving `CodyncScreen.app` inside the app: not part of the requirement, but the launchd registration (`screen.ts`, `helperStamp`) points at it, and the user may be asked for background permission again.

How it is checked:

1. **In CI, every release build** (Built, phase 2): `release-desktop.yml` compares the whole designated requirement, the bundle's path, the launchd label and `BundleProgram`, and cua-driver's signer with the values written there, so a change to any of them is a deliberate edit.
2. **By upgrading, before each release that has a phase of this plan**: on a Mac where the released app has both grants, note `capture` and `input` in `screenStatus`, update to the new build (same signing), and compare: both still true with no dialog and no visit to System Settings, and a bot reads a background window. Never after `tccutil reset`, which hides exactly this fault. Codync Dev is signed with an Apple Development certificate, so an upgrade of Dev shows the flow but not production's requirement: the last check is the signed release build.

## GNOME and KDE

- **The old token keeps working**, because the program asking doesn't change. The portal files a token under the caller's app id, which for a program outside a sandbox comes from its systemd unit: an id only when the unit's name starts with `app-`, else empty (xdg-desktop-portal 1.14.4, 1.18.4 and 1.20.0, read from the source). `codync-host.service` and the `codync-screen` it starts have the empty one; the spike restored a token between two differently named units of that kind. The D-Bus connection doesn't matter for a token that was asked to last until revoked.
- What would break it: naming the unit `app-…`, starting the host from a desktop entry's own scope, or calling `org.freedesktop.host.portal.Registry` (`ashpd::register_host_app`). The check the plan asked for, restoring a token made by the last release's `codync-screen`, wasn't built: `screen-linux.yml`'s GNOME job restores one its own build got.
- An unknown token isn't an error: the portal drops it and shows its dialog (read from the source).

**What a host restart does.** The docs said the session survives a host reconnecting. That is true only while the same host runs: `codync-screen` accepts only the host that started it, and quits when that one is gone (`main.rs`, `peer.rs`), after an update and after a crash alike. Starting again, it deliberately opens nothing, so **today bots on GNOME and KDE stop working after every host restart until someone opens Computer access and presses the button**, with a valid token too.

| After a host restart | Today | If the host held the session | This plan: `codync-screen` holds it |
| --- | --- | --- | --- |
| GNOME 46 (token) | Button pressed at the computer, no dialog | Reopens by itself, no dialog | Reopens by itself, no dialog |
| GNOME 42 (no token) | Button and dialog | Button and dialog | Button and dialog, now announced |
| KDE 5.27 (no token; opened without a dialog in the spike) | Button | Button | Button, now announced |
| KDE 6.3 (from the source, not run) | As GNOME 46 | As GNOME 46 | As GNOME 46 |
| A bot's still | From the session | A second approval (GNOME 46), a dialog for every shot (GNOME 42) | From the session |

So holding the session in the host would restore it just as well where there is a token, but costs new approvals for stills, and wins nothing on GNOME 42. `codync-screen` keeps it everywhere. Keeping the helper alive across host restarts would spare GNOME 42 its dialog, but means accepting a host that isn't its parent, which is what the [peer check](../../features/remote-screen.md#who-is-on-screensock) rests on; not in this plan.

Phase 4 therefore added:

- With a saved token, the helper reopens the session by itself when it starts. If the desktop refuses or the dialog is dismissed, it deletes the token and doesn't ask again by itself: **at most one dialog** nobody pressed a button for. A dialog nobody answers within 10 seconds counts as needing a person, so the bot's chat says what to do (below).
- Without a session, a bot's call is refused with a reason that says what to do, and the first refused call since the session was lost puts one notice in that bot's chat (`EntryKind::Notice`, which every client shows): "ubuntu-desk needs screen approval. On that computer, open Codync → Settings → Computer access." The Computers page says the same.

## When Remote screen was off

Until now, Remote screen off also kept bots from acting on GNOME and KDE. On the first start of the version with phase 4, on such a computer with Remote screen turned off by hand, the host turns **Use the computer** off for the bots that had it on, and puts one notice in each one's chat: "Remote screen no longer stops bots on ubuntu-desk, so Use the computer was turned off for this bot. Turn it on to let it work while Remote screen is off." Nothing can do more than it could before until someone says so. It happens once (a key in the host's store), in the release notes of both phone apps and the release. Other computers are untouched: macOS keeps its rule, and Windows, X11 and Sway have been independent since #960.
