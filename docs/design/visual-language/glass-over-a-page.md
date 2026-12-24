---
description: Read when glass, text on it or a header lies over content the app doesn't color, such as an artifact's page.
---
# Glass over a page

The message box over an open [artifact](../../features/artifacts/viewer.md#message-button-and-box), and the button it
folds into, lie on a page that brings its own colors: a white one in a dark app, a black one in a light app. They keep the
app's theme, and their glass holds enough of the app's own ground for the app's ink to read over both.

| | The ground (`glass`): light, dark | How much of it |
|---|---|---|
| iPhone | `#ffffff`, `#1c1c1c` | 80 %, as the system glass's tint (`glassOverPage`) |
| Android | `#ffffff`, `#1c1c1c` | 93 % (`LocalGlassOverPage`) |
| Desktop | `#ffffff`, `#2d2d2d` | 92 % (`--glass`) |

The page still glows through, and on the phones it bends at the edge; with the system's Reduce transparency on, the
desktop's glass is solid (`--composer-fill`). What the chat's box has in `tertiary` (its placeholder, the desktop's
model name) is `secondary` there. Any other glass over content the app doesn't color does the same; glass over the app's
own screens stays the plain one.

## The header

The artifact's title and the buttons beside it lie over the page too. Elsewhere a header needs only the scroll edge, since
what scrolls under it lies on the app's ground; a page of the other shade would show through as itself. So the app's own
ground lies between the page and the header, at rest as well as scrolled:

| | Behind the title | Behind the buttons |
|---|---|---|
| iPhone | `HeaderWash`: 90 % of `background` at the sheet's top, 75 % below the title, then eased out to nothing 24 pt below the bar | the wash, under the system's glass |
| Android | `ScrollEdge` under `LocalGlassOverPage`: 90 % of `background` at the screen's top, 73 % below the title, then eased out to nothing 24 dp below the header | the wash, under the app's glass at the box's 93 % |
| Desktop | a pill of `--chrome-fill`, on `.scroll-edge` | `--background`, whole |

The title keeps at least 4.5:1 and the buttons 3:1 on a white and on a black page, in both themes, at the page's top and
scrolled. A test on each client measures it (`ArtifactPageTests.swift`, `ArtifactViewerTest.kt`, `artifact.spec.ts`); the
iPhone's can't draw the system's glass, so it measures the title only.
