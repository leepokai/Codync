---
description: Read before you build viewing and controlling a Windows computer from the phone. Not built.
status: proposed
updated: 2026-12-28
---

# Windows remote screen

## Goal

Phones and the desktop app can view and control macOS and Linux computers; a Windows computer has no screen helper, so its owner has no remote screen. Bots can already operate Windows through the computer-use driver ([computer use](../features/computer-use.md)). Reached when a phone shows a Windows computer's desktop and controls it, directly and through TURN, and the clients no longer say *Not on Windows yet*.

## Decided

- 2026-11-06: A helper, like the other two: `codync-screen` on Windows speaks the same [helper protocol](../features/remote-screen/helper-protocol.md). Why: the host and the viewers then stay as they are, apart from the "not yet" texts.
- 2026-11-06: Direct sessions (no STUN or TURN) and relayed ones both come with it. Why: the helper takes `iceServers` and its encoding limits from the host, so neither needs Windows-specific work.
- 2026-11-06: It comes after [optional sign-in](optional-sign-in.md), with which it shares no code. Why: not recorded. The apps' part of that was built on 2026-11-07, so it holds nothing up any more.

## Parts

| Part | State | Pull request |
|---|---|---|
| Spike in the Windows VM: the [risks to check first](#risks-to-check-first) | open | |
| Host: accept the helper on a named pipe and start it | open | |
| Helper: capture, encoding and input on Windows | open | |
| Packaging: the GStreamer plugins in both installers, signed | open | |
| Clients, analytics and the user manual | open | |

## Open decisions

- Whether to build it, and when: planned on 2026-11-06 with no yes on record. Recommended: the spike first, because ARM64 coverage, the installer's size and antivirus could each change the design.

## Not doing

- The UAC prompt, the lock screen and windows running as administrator, in the first version: a helper running as the user can't reach them, and a service running as SYSTEM could, at a much higher security cost ([limits](#limits-to-accept)).

## What's there to build on

`apps/screen-linux` is about 4,000 lines of Rust on GStreamer `webrtcbin` (2026-12-28). Tied to Linux: `control/portal_session.rs`, `x11/`, `peer.rs` and the PipeWire source in `source.rs`. The sessions, trickle ICE, negotiation and H.264 code (`viewer/`) should carry over. This comes from reading the file layout; nothing has been ported yet.

## Work

| Area | Change |
| --- | --- |
| Capture | `d3d12screencapturesrc` (or `d3d11screencapturesrc`) in place of `pipewiresrc` |
| Encoding | A Windows encoder list ahead of the software ones: `mfh264enc`, then the vendor encoders, then `openh264enc` or `x264enc` |
| Input | `SendInput`, through a maintained crate such as `enigo`, since the helper forbids `unsafe`. The helper applies its viewers' input itself, as on Linux |
| Host | `serve_helpers` is empty on Windows: accept the helper on a named pipe (`codync_computer::cua` already uses one), with each side checking the other as on [screen.sock](../features/remote-screen.md#who-is-on-screensock), start the helper beside the host as on Linux, and make `graphical_session` true |
| Packaging | Bundle the needed GStreamer plugins in both installers |
| Clients | Remove the `notOnWindows` [reason](../features/computer-use/capabilities.md) and "Remote screen: Not on Windows yet" from setup; update [desktop app](../architecture/desktop-app.md) and the user manual |
| Analytics | `screen_*` events gain nothing new, but failures need a Windows `stage` |

## Risks to check first

Run these as a spike in the Windows VM before building anything else:

1. **ARM64 coverage.** GStreamer's download page lists official MSVC installers for x86_64 and arm64 (checked for 1.28.8). It doesn't say whether the arm64 one has every plugin above: `gst-inspect-1.0` in the VM answers that. The pipeline to prove: capture, H.264, `webrtcbin`, a phone showing a picture.
2. **Installer size.** The whole GStreamer runtime is large; measure the plugin subset.
3. **Signing.** An unsigned program that captures the screen and injects input is what antivirus software looks for. [SignPath](../guides/development/releases.md#windows-signing) signs only the installer so far (the executables inside are unsigned), and this probably needs the host signed first.
4. **Test hardware.** The UTM VM has no hardware encoder, so it only proves software encoding. `mfh264enc` and the vendor encoders need a real Windows PC.

## Limits to accept

These come from Windows itself, from memory rather than tested here: a helper running as the user can't capture the UAC prompt or the lock screen (the secure desktop), and can't click into a window running as administrator. A service running as SYSTEM could, at a much higher security cost. The first version doesn't try; the viewer says so when the picture stops.
