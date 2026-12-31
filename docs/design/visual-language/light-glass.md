---
description: Read when glass or a scroll edge on a phone costs battery or draws slowly, when glass looks solid, or before you add something that moves for as long as a bot works.
---
# Light glass

Glass blurs what lies behind it again for every frame. On a phone with a weak GPU that is slower than the screen, and
anything that moves under it keeps the cost up: the app was slow and drained the battery (#347).

## What moves while a bot works

A working bot's avatar and the thinking orb move at 30 steps a second at most, whatever the screen can do. On Android both
take their steps from one clock (`rememberAnimationTick`), so the page is drawn once a step and not once for each of them.
Off the screen, in a closed [drawer](../ui-conventions/phone-navigation.md#the-drawer), in the background and with
animations removed they stand still. Something new that moves for as long as a bot works uses the same clock (on iPhone,
which has none, it rests when `ThinkingOrb` does). One thing doesn't yet: Android's Computer button in the chat's header
pulses at the screen's own rate while a bot operates the computer.

## When glass turns light

There is no setting. Glass turns light by itself, and back when the reason ends:

| Reason | iPhone | Android |
|---|---|---|
| Battery | Low Power Mode | battery saver |
| Memory | under 4 GB | a phone Android calls low on memory |
| Slow drawing | — | over half the frames of 6 s of drawing took over 25 ms on the render thread and the GPU; kept until the app is updated |

The iPhone doesn't measure its drawing: a slow one with 4 GB or more keeps full glass outside Low Power Mode.

## How it looks

A nearly solid surface of the same shape, on `lightGlass` (`#ffffff`, `#262626`: in the dark a step above the buttons
that lie on it). Android draws 96 % of it, with full glass's lit edge and shadow; the iPhone all of it, with a shadow and
without the glass's rim.
Android's scroll edges keep their wash, with more of the ground and no blur, and what lies under a menu is dimmed and not
blurred. The iPhone changes the app's own glass (`glass(in:)`); its bars, sheets, menus and glass buttons (Jump to latest,
Use this folder) are the system's and stay so.

What this saves was measured on Android emulators only. On real phones, and for the iPhone's Low Power Mode switched on
by the system, it is unverified.

The code: `LightGlass.kt` and `Glass.kt` in Android's `design`, `LightGlass.swift` and `Platform.swift` in `CodyncUI`. The
desktop's and the terminal's surfaces don't change.

## Counting it

`glass_lightened` says why it turned light, `drawing_still_slow` (Android) that light glass wasn't enough
([analytics events](../../reference/analytics-events.md)).
