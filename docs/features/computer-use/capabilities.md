---
description: Read when a computer shows Partial or Not available for computer use or Remote screen, or before you add or change a reason in the screen state's `capabilities`.
---

# What a computer can do, and why not

The host says it of itself in the screen state (`screenStatus`, the `screen` event), beside `enabled` and `computerUse`, one entry for bots and one for viewers (`host/src/screen/capability.rs`):

```json
"capabilities": [
  {"feature": "computerUse", "level": "partial", "backend": "portal", "reason": "asksAfterRestart"},
  {"feature": "remoteScreen", "level": "unsupported", "reason": "gstreamerMissing", "detail": "gstreamer1.0-nice"}
]
```

- `level` is `full`, `partial` (it works with a gap) or `unsupported`. `backend` is what bots act through: `driver` ([cua-driver](../computer-use.md#the-driver)) or `portal` ([GNOME and KDE](../computer-use.md#gnome-and-kde)).
- `reason` is an enum, never free text, so each client words it in its own language; `detail` only names the package or version it is about.
- `computerUse` stays the live answer a bot's call gets: `capabilities` says why.
- Remote screen being switched off is no reason of its own feature: `enabled` says it, and the clients then show *Off*.

## Contents

- [The reasons](#the-reasons)
- [Where the answers come from](#where-the-answers-come-from)

## The reasons

| Reason | For | It means |
| --- | --- | --- |
| `noDisplay` | both | No desktop session, so nothing is drawn here |
| `needsSetup` | both | macOS's permissions, or the desktop's sharing dialog, aren't granted. *Partial* for viewers who may look but not control |
| `noPortal` | both | A Wayland desktop without the portals |
| `helperNotRunning` | both | Codync Screen isn't connected, or is opening an earlier approval again |
| `helperOutdated` | both | Codync Screen speaks [another protocol](../remote-screen/helper-protocol.md) than the host |
| `helperMissing` | both | Linux: no `codync-screen` beside the host or on `PATH` |
| `gstreamerMissing` | both | Linux: `codync-screen` lacks a library or plugin (`detail`) |
| `systemTooOld` | both | Linux: the C library is older than `codync-screen` needs (`detail`) |
| `remoteScreenOff` | bots | macOS only: bots need Remote screen on there |
| `driverMissing` | bots | Windows, Linux X11 and Sway: cua-driver isn't beside the host |
| `asksAfterRestart` | bots | *Partial*: the desktop keeps no approval, so someone there [approves again](approvals.md#gnome-and-kde) after each restart |
| `noAccessibility` | bots | *Partial*, Linux: no accessibility service, so `type_login` refuses |
| `notOnWindows` | viewers | Windows has [no screen helper](../../plans/windows-remote-screen.md) |

- **What a desktop can do is judged by what it did**, not by its portal's version: KDE 5.27 says RemoteDesktop version 2 and still gives no restore token. Codync Screen reports it as `portal` in its `status`: `missing`, `reopening`, `remembered` or `forgotten`.
- **With no bot allowed to use the computer** on GNOME or KDE, and Remote screen off, nothing runs that could be asked, so computer use counts as `full` until one is turned on. Remote screen switched off counts as `full` the same way, unless something is known to be broken.
- **Windows is `full` for bots**: windows running as administrator are out of reach on every Windows computer, which Computer access says.

## Where the answers come from

On Linux the host runs `codync-screen --check` once a minute, whether the helper is connected or not, since packages come and go while the host runs. It prints the first missing package by its Debian and Ubuntu name; a library the dynamic loader can't find, or a glibc that is too old, is read off the loader's own message. `--check x11` leaves the portals' package out, for a helper that already shows the X display.

The clients word each reason the same (`ScreenCapability.swift`, `ScreenCapability.kt`, `screen-capability.ts`, `tui/view/computer_access.rs`). **Use the computer** can't be turned on only for `noDisplay`, `noPortal` and `systemTooOld`: everything else can be put right on that computer.

`computer_capability` counts a change once it held for 30 seconds, since a helper that connects passes through several ([events](../../reference/analytics-events.md)). A new reason is a variant of `Reason`, a sentence in each of the four clients, their translations, and the event's row.
