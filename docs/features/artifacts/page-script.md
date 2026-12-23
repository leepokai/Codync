---
description: Read when part of an artifact's page is out of reach or oddly placed in its viewer, or you change the script or insets that keep it clear.
---
# An artifact's page under its header and message box

The page fills [the viewer](viewer.md) to its edges, and nothing of it is out of reach:

- It starts below the header, and its end scrolls clear of the message box or the button.
- What it pins to its window's top or bottom (`position: fixed`, or `sticky` against the page's own scroll) stays between
  the two, and a page as tall as its window (`height: 100%`, `100vh`) keeps its last row above the box.
- That follows the box as it opens, grows and folds. The strip beside the button, and beside the desktop's box, takes the
  page's own clicks.

The card's preview and the saved or shared file are the page unchanged.

## The script

One script does it in every app, run in the page before the page's own code and posted the box's height as that changes:
`apps/ios/Kit/Sources/CodyncUI/Resources/ArtifactPage/artifact-page.js`. The desktop (`artifact-viewer-inset.ts`) and
Android (`ArtifactViewerInset.kt`) put it after the page's doctype and any comments before it; the iPhone adds it as a
user script (`ArtifactPage.swift`).

The page gets the height with the script as it loads (the desktop passes it in the frame's address, `covered`), then by
message: as it changes, and again as the page comes (`didCommit`, `onPageCommitVisible`, the desktop frame's `load`),
since what was said before went to the page it replaces. The phones don't wait for all of the page to load, which a slow
picture holds up for seconds.

It pads the root at both ends. It moves what the page pins to its window, or places from it with no positioned ancestor
(`position: absolute`, such as a full-page `main` at `inset: 0`), and measures `vh` and a percentage of the window's
height by what shows between the two. A bar sticky inside its own scrolling box, or fixed inside a box that holds it (a
transform, a filter, containment), stays with that box. What the script writes goes back before each recheck, so a later
class, media query or the page's own value takes effect. The style sheet it adds stays among those a page adopts
(`document.adoptedStyleSheets`) when the page puts others in their place.

**Limits.** A `vh` still measures the whole window in a style from another origin, which can't be read, and in a value
with text or an address in it: the data of a picture or a font written there has a "5vh" in it sooner or later, and would
break. A script that reads `innerHeight` gets the whole window too (on the iPhone, what is below the bar).

**Tests.** Every kind of page is in [artifact-pages.json](../../reference/fixtures/artifact-pages.json), each with a
button `#last` at its end that must stay clear, and is run once in each engine: `artifact-layouts.spec.ts` (Chromium) and
`ArtifactPageTests.swift` (WebKit). `style` goes in before the page's own, `gap` is how far above the box the button ends
(0 when left out), a `long` page shows its button only once scrolled there, and one with `quirks` has no doctype. The
desktop spec also runs one the way an old Android WebView does, which knows neither `lvh` nor `:where`.

## iPhone

- WebKit is told of the bar only (`obscuredContentInsets`), which starts the page below it. The bottom is left to the
  script: WebKit gives a page no taps where it knows it covered, and beside the button the page shows.
- WebKit takes the bar off an `lvh`, once told of it as a viewport inset too (`setMinimumViewportInset`), but never off
  a `vh`, so the script measures by `lvh`, the same as `vh` in Chromium.
- The viewer's web view says it has no safe area: a page's `env(safe-area-inset-bottom)` would clear the Home indicator a
  second time.
- The room for a keyboard that a field of the page's own brings up is the scroll view's, not the page's
  (`ArtifactPage.fit`). WebKit scrolls to the field by where it was as it was tapped, and a page as tall as its window
  would shrink meanwhile and take it along. WebKit's own room for it is off (`contentInsetAdjustmentBehavior`), since it
  stays when the message box takes the keyboard over.

## Android

- The viewer's web view is drawn in a hardware layer: straight into the blur's backdrop it left parts of the page
  unpainted.
- It has `MATCH_PARENT` layout parameters: with Compose's own, Chromium takes the page's window to have no height, and a
  `height: 100%` page collapses.
- With the keyboard up, the page ends at the keyboard.
- A WebView older than Chromium 108 doesn't know `lvh`, so there the script measures by `vh`.
