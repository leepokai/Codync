---
description: Read when changing what the desktop window's rail shows in a low window (when four of its pages go under More, that menu, its dot), or when you add an entry to the rail or a button to its foot.
---

# The desktop window's rail in a low window

What the rail holds and how it looks: [the window's rail and Settings](../ui-conventions.md#the-windows-rail-and-settings-desktop). Code: `apps/desktop/src/renderer/views/NavRail.tsx`, `nav-rail.css`.

The rail shows every page while they leave one entry's place (44 points) empty above its foot. When they don't, Workflows, Browser, Network and Extensions stand together under one entry, **More** (`circle.grid.2x2`), below Threads. Bots, Threads, Computers, Usage and the foot (the account notice, an update, Settings, the avatar) always keep their places. Why an empty place: the pages and the foot are two groups, and look like one long list once they touch. Why all four at once: a page is then in one of two places, not in another one at every height.

- **When.** The foot takes the height it needs and the pages have the rest, so an update or the account notice takes its room from the pages and never pushes the avatar out. `railCrowded` (`src/shared/chat-layout.ts`) compares that rest with what every page and the empty place need, whichever of the two is drawn: the same height decides on the way up and on the way down, and the rail can't flip back and forth. Every page shows from 552 points on, 588 with an update, 592 with the account notice, 628 with both; the lowest window is 500.
- **The menu** is the app's own (`AnchoredMenu`), its rows the pages with their icons in the rail's order, the page shown checked. Picking that one only closes the menu. It doesn't fold the list beside Workflows and Browser, as their entry pressed again does in a higher window; **Toggle Sidebar** does. When the window gets high enough while the menu is open, the menu goes with More.
- **Marks.** More is drawn as the page shown while one of its pages is, with `aria-current="true"`: `page` would say that More is a page itself. It has the highest [notification dot](../notification-dots.md) of its pages, and in the menu the dot stands after the name of the page it belongs to.

`rail_more_shown` says how often a window is that low, and whether the rail fits it with More; `rail_more_used` which page is opened there ([events](../../reference/analytics-events.md)).
