---
description: Read when glass or a scroll edge on a phone costs battery or draws slowly, when glass looks solid, or before you add something that moves for as long as a bot works.
---
# Light glass

Glass blurs what lies behind it again for every frame. On a phone with a weak GPU that is slower than the screen, and
anything that moves under it keeps the cost up, so a phone lay in the hand and got warm while a bot worked (#347).

## What moves while a bot works

A working bot's avatar and the thinking orb move at 30 steps a second at most, whatever the screen can do. On Android both
take their steps from one clock (`rememberAnimationTick`), so the page is drawn once a step and not once for each of them.
Off the screen, in the background and with animations removed they stand still. Something new that moves for as long as a
bot works uses the same clock.

## When glass turns light

There is no setting. Glass turns light by itself and back:

| Reason | iPhone | Android |
|---|---|---|
| Battery | Low Power Mode | battery saver |
| Memory | under 4 GB | a phone Android calls low on memory |
| Slow drawing | — | over half the frames of 6 s of drawing took over 25 ms on the render thread and the GPU; kept until the app is updated |

The iPhone has no slow drawing: every iPhone that runs the app keeps up with the system's glass.

## How it looks

A nearly solid surface with the same shape, edge and shadow, on `lightGlass` (`#ffffff`, `#262626`: in the dark a step
above the buttons that lie on it): 96 % of it on Android, all of it on the iPhone.
Android's scroll edges keep their wash, with more of the ground and no blur, and what lies under a menu is dimmed and not
blurred. The iPhone changes the app's own glass (`glass(in:)`); its bars, sheets and menus are the system's and stay so.

The code: `LightGlass.kt` and `Glass.kt` in Android's `design`, `LightGlass.swift` and `Platform.swift` in `CodyncUI`. The
desktop's and the terminal's surfaces don't change.

## Counting it

`glass_lightened` says why it turned light, `drawing_still_slow` (Android) that light glass wasn't enough
([analytics events](../../reference/analytics-events.md)).
