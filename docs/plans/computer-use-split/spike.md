---
description: Read when you ask what GNOME's and KDE's portals really do with approvals, tokens and scaled monitors, or what codync-screen built on Ubuntu 22.04 runs on.
---

# Computer use split: what the spike found

Phase 0 of [the plan](../computer-use-split.md): measurements of 2026-12-19, not repeated since.

2026-12-19, on `dev` at 529c81da0. Builds and the GNOME 42 runs were on GitHub's runners, from a temporary branch with no secrets and a read-only token, deleted since; GNOME 46 and KDE 5.27 ran headless (virtual monitors) in the existing `codync-linux` VM (24.04, arm64). A script drove the dialogs through the compositor's own debug interface, as a person would click them. No VM was made.

## Contents

- [codync-screen built on Ubuntu 22.04](#codync-screen-built-on-ubuntu-2204)
- [The portals](#the-portals)
- [Coordinates](#coordinates)
- [A fault in the helper before phase 4](#a-fault-in-the-helper-before-phase-4)
- [Not tested](#not-tested)

## codync-screen built on Ubuntu 22.04

[Run 50467367095](https://github.com/leepokai/Codync/actions/runs/50467367095): GStreamer 1.20.3, glibc 2.35, libnice 0.1.18, PipeWire 0.3.48, on x86_64 and arm64.

- Only one `v1_22` API was in use (`WebRTCDataChannel::send_string_full`). With `send_string` it compiles on `v1_20`, Clippy passes, and the newest glibc symbol it needs is `GLIBC_2.34`.
- The walk: Xvfb, a stand-in host on screen.sock, a WebRTC viewer in Node; still, answer, connect, a pointer move over the data channel (checked against X), `tune`, at least 60 H.264 frames decoded and their color checked. 5 of 5 on 22.04, and the **same binary** 5 of 5 on 24.04 (GStreamer 1.24.2), both on x64 and arm64, on 26.04 (1.28.2) and in a Debian 12 container (1.22.0).
- The run is red for one reason: `cargo test` on 22.04 is 32 passed, 1 failed, `stats::tests::a_connected_session_reports_its_selected_pair`. GStreamer 1.20's stats have no candidate pair.
- In one early run the first pointer move was lost on both architectures; it didn't come back in the later runs and isn't explained.

## The portals

| | GNOME 42.9 (22.04, [run 50468322888](https://github.com/leepokai/Codync/actions/runs/50468322888)) | GNOME 46 (24.04) | KDE Plasma 5.27.11 (24.04) |
| --- | --- | --- | --- |
| Portal versions: Screenshot, ScreenCast, RemoteDesktop | 2, 4, 1 | 2, 5, 2 | RemoteDesktop 2 |
| Screenshot, `interactive: false` | Asks for **every** shot, even with the permission stored beforehand | Asks once, then never, also after a new login. The approval covers every unsandboxed program of the user, not only Codync. Each shot leaves a file in the home folder | Failed (response 1), cause unknown |
| RemoteDesktop + ScreenCast | One dialog, **no restore token**: asks again for every new session | One dialog, *Allow Remote Interaction* off by default; a restore token, reusable, still good after restarting the shell and the portals | Started at once with no dialog; no restore token, no `position` |
| Clicks land where shown | Yes, 100 % scale, one monitor | Yes on two monitors, in frame pixels (below) | Yes on two monitors, 100 % scale |
| One process reads another's PipeWire fd (`SCM_RIGHTS`, `pipewiresrc fd= path=`) | Yes | Yes, both monitors | No frame, cause unknown |

On GNOME 46 the first click of each new session didn't reach the window. Perhaps a headless seat without a pointer; check it on a real login before phase 4 ships.

## Coordinates

GNOME 46, a 1920×1080 monitor beside a 2560×1600 one:

| Scales | Stream `size` of the second | Frame | Whole-desktop screenshot |
| --- | --- | --- | --- |
| 100 % + 200 %, GNOME's default layout | 2560×1600 | 2560×1600 | physical, matches |
| 100 % + 200 %, fractional scaling on | 1280×800 | 2560×1600 | 6400×2160 |
| 150 % + 200 %, fractional scaling on (first monitor: `size` 1280×720, frame 1920×1080) | 1280×800 | 2560×1600 | 5120×1600 |

Clicks are in frame pixels in every row: (540, 330) on the 200 % monitor reached window point (270, 165). The rule is the same in Mutter's source from 42 to 49 (`meta-screen-cast-monitor-stream.c`). KDE at mixed scales wasn't tested (KWin ignored `--scale` there).

## A fault in the helper before phase 4

**Fixed.** Reproduced in a headless GNOME 46 at 200 %: aimed at (240, 162), landed at (120, 81). Frame pixels alone don't fix it: xdg-desktop-portal refuses a position past the stream's `size`, which is logical (`check_position` in its source, 1.18.4), so three quarters of the monitor would be out of reach. The rest of the way goes by `NotifyPointerMotion`, which counts logical pixels exactly (measured at 150 % and 200 %).

`codync-screen` sends clicks in the units of the portal's `size` (`portal.rs`, `portal_input.rs`). With GNOME's fractional scaling on, that is the logical size, so by these measurements a click at 200 % lands at half its coordinates, for phone viewers and bots alike. Read from the code against the measured portal, not walked in the app. Phase 4 fixes it; a fix before that scales by frame size over `size`.

## Not tested

- A real login session (physical mouse, GPU, lock screen), hardware encoding (VA-API, NVENC), a real phone against the 22.04 build, TURN and trickle ICE on 1.20, RHEL 9.
- The helper's own portal capture on 22.04 (the walk was on X).
- KDE Plasma 5.24 and 6. From their source only: 5.24 asks every time and keeps nothing; 6.3 restores sessions.
- What a viewer sees when the process holding the portal session dies: inconclusive, no frame came and no error either, but nothing was moving on screen.
