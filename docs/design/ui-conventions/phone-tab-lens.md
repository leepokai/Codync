---
description: Read when changing what the phones' row of tabs does under a finger (the iPhone's lens, its shader, the slide, the accessibility settings it follows), or when thinking of the system's tab bar, a segmented control or Liquid Glass for it.
---

# A finger on the row of tabs

Part of [phone navigation](phone-navigation.md#the-row-of-tabs). At rest the row is three icons and one ground. Under a finger the ground goes along with it, and the page changes as the finger lifts: a chat slid over isn't opened, so nothing in it is marked read.

## What it does

- **A tap** picks its tab, also the one in front. **A slide** picks the tab it ends on; back on the tab it began at it does nothing, so it is no second tap there. It never opens the drawer (`keepsSwipes` on both phones).
- **Off the row.** On iPhone a finger more than 60 above or below the row has left it, and lifting picks nothing. On Android a finger that goes up from the start is no slide.
- **The icon under the ground** is drawn as the chosen one meanwhile. What VoiceOver and TalkBack say of the tabs changes with the page.
- **iPhone.** From the touch on the ground is a lens of 78 by 54, which enlarges the icons by 7% and bends them along its edge, blue more than red. It comes up with `Motion.lensUp`, follows with `lensAlong` and settles with `lensBack`. Code: `TabRow.swift`, `TabLens.metal`, and `TabTouch` in the package, which holds what a finger picks.
- **Android.** The ground keeps its size and only slides: there is no lens in Android to be like. Code: `TabRow.kt`.
- **With a button, a keyboard or VoiceOver** each tab is pressed as a button; only a finger goes through the slide.

The lens is ours, so iOS changes nothing about it by itself, and `TabRow` follows the settings:

| Setting | The ground under a finger |
| --- | --- |
| Reduce Motion | keeps its size and is where the finger is, with no spring |
| Reduce Transparency | the plain solid ground, no lens |
| Increase Contrast | has an edge in the text's ink |
| The shader isn't compiled yet, or failed | the plain solid ground, no lens |

The shader is compiled as the row comes up (`Shader.compile(as:)`, 37 to 220 ms on a simulator), since the first touch would wait for it. `tabs_slid` tells how often people slide and how the lens was drawn ([events](../../reference/analytics-events.md)).

## Why it is drawn by us

All four were tried on an iOS 27.2 simulator, dark, with public API only.

- **A, built: our own row with a `layerEffect` shader.** The closest to the look wanted, and the icons stay sharp under the lens. Its cost: the look is fixed. It follows neither a new look of iOS nor the reader's Liquid Glass setting, and the accessibility settings are ours to follow.
- **B, the alternative: the same row and slide with the system's `glassEffect` as the lens.** See below.
- **The system's tab bar:** no public API takes its glass capsule away, and the row is to stand on the page without one.
- **A segmented control:** it has the system's lens, but keeps its track whatever the background color; with background images of our own the track goes and the lens with it.

## B, should it be built

The row, the slide and `TabTouch` stay. The ground is drawn only at rest, `TabLens` goes, and over the icons lies the system's glass while a finger is down. Tried with the **clear** variant, interactive:

```swift
.overlay {
    if held != nil {
        Color.clear
            .frame(width: size.width, height: size.height)
            .glassEffect(.clear.interactive(), in: Capsule(style: .circular))
            .position(x: middle, y: Self.place.height / 2)
            .transition(.opacity)
    }
}
```

- **For it:** the system draws it, so a new look of iOS comes by itself, and it adapts to the accessibility settings.
- **Against it:** the icons under the lens are blurred, it is grayer, and its edge has no color.
- **Not tested:** whether the Liquid Glass slider of iOS 27 (Settings, Appearance) changes it in our app, and whether the slider's clearest end removes the blur. A developer reports that [even the clear variant keeps some](https://developer.apple.com/forums/thread/795715).

**Take it up again** when Apple offers the clear lens as public API, when the slider turns out to remove the blur, or when A becomes costly to keep up with iOS.
