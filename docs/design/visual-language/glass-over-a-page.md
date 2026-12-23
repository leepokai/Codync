---
description: Read when glass, or text on it, lies over content the app doesn't color, such as an artifact's page.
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
