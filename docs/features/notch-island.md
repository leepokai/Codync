---
description: Read before you change the desktop app's black shape at the top of the screen that shows the working bots.
---

# Notch island (desktop)

The desktop app shows working bots in a black shape at the top center of the screen. On a
MacBook it grows out of the notch; on a Mac without a notch, and on Windows and Linux, it hangs
from the top edge. It draws Codync's own bot characters. Design inspired by
[@novra.design](https://www.instagram.com/novra.design/).

Turn it on or off in **Settings → General → System** (*Show in Notch* on macOS, *Show at top
of screen* elsewhere) or the menu bar / tray menu's **Settings**. It is off by default while it
is experimental. The setting belongs to the desktop installation (`showIsland` in `host-prefs.json`).

## What it shows

Open, the island is 640 pt wide, with a header of tabs beside the notch
(Bots, Message a bot, Usage, New bot; the working count, a usage meter and Open Codync on the
right) over a card. The card holds the bot in focus as a big character with a glow and a state
badge; alerts tint the card from the bottom (amber, green, red). The other bots sit in a column
on the right.

The working badge is Codync's thinking orb. The usage meter and the Usage tab show the tightest
local plan limit and the limits of the login nearest a limit, with their resets (amber from 70 %,
red from 90 %, like the menu bar). A bot can be messaged from the island, and ⌥Y / ⌥N answer an approval from any app.

| State | When | What it shows |
|---|---|---|
| Hidden | No bot works or waits | Invisible over the notch (a thin strip at a plain top edge still wakes it) |
| Peek | The pointer reaches the bare notch | The notch a little wider, the bot in focus peeking out; opens after 650 ms |
| Compact | A bot works or needs you | The notch widened: the bot in focus with its badge on the left, the others (or an orb) on the right |
| Overview | Pointer rest or a click, bots working | The bot in focus with its last three tool calls (newest brightest) and the other bots as pills; each opens its conversation |
| Nothing running | Opened with no bot working | "Nothing running right now." and Message a bot |
| Approval | A permission card is pending | The command and the card's options in the agent's own words (as on the card), deny left and allow once right (⌥N / ⌥Y from any app while it shows). When the request says more than the line shows (a longer command, a change, arguments), **Open conversation** opens its whole card |
| Choice | A choice card (`request_decision`, or [a silent agent's](chat-messages/silent-turns.md)) with 1 to 4 options is pending | "Asks you to choose", the question and one button per option (no ⌥Y / ⌥N); a card with more options is answered in the chat window |
| Finished | A turn of the bot's own chat ends (a thread's or a routine run's end opens no card) | "*Bot* is done" with the chat's newest message when the bot wrote it in that turn, else no text (it was stopped or only reacted, or the user wrote after it: an older message would read as a new one, #588), Open conversation / OK, for 5.2 s |
| Failed | A turn of the bot's own chat stops on an error | "*Bot* stopped." with the error in red (without an error text, what a done card would show), until OK |
| Message a bot | The header's bubble, or the [voice input shortcut](voice-call.md#voice-input-shortcut) | The bot chip (click for the next bot) and a field with the mic (macOS); Enter sends, Esc closes. Until the shortcut is first used, a tip under the field says how to talk from any app |
| Usage | The header's gauge or the usage meter | Claude and Codex limits side by side: each window's bar, percent and reset |

Opened by hover, the island folds 0.8 s after the pointer leaves; opened by a click or a tab,
10 s after (a 2 pt line counts down). The message field stays until it sends, Esc or a click in
another app; switching to another tab while it dictates stops dictation and keeps the words. An approval opens by itself and stays until answered; the Bots tab puts it off
until another arrives. Answers and messages go through the chat window (`respondPermission`,
`respondDecision` for a choice, `send`), like the chat's own cards and composer. The states, sizes and motion are drawn in the
design canvas the island was built from.

Every open view is the same size, so switching tabs or an alert taking over never moves the
black shape: the next view cross-fades over the last. An alert with more words or buttons than
fit scrolls inside its card, a limit's reset goes under its bar where a language needs the room,
and the working count goes whole rather than run under the notch. When another bot takes the focus
it springs in out of a blur, a bot joining the pills or the column does the same, and the others
slide to their new places.

## How it works

- **Window** (`apps/desktop/src/main/island.ts`): a fixed 720 × 300 transparent, frameless,
  non-focusable window at the top center of the notch's display (else the main display). macOS:
  a non-activating panel at the main-menu level + 3, so it covers the menu bar, every Space and
  full-screen apps. Windows: a toolbar window (out of Alt+Tab). It never resizes; the shape
  animates inside it with CSS (spring open, plain close).
- **Click-through**: the window takes the mouse only over the shape (+8 pt); the renderer
  reports the shape's target rect on every change. macOS and Windows: the main process polls
  the pointer (60 Hz near the panel, ~7 Hz elsewhere), toggles `setIgnoreMouseEvents` and tells
  the renderer when the pointer enters or leaves. Linux (X11) only reports the pointer over the
  app's own windows, so the window is shaped to the island instead (`setShape`, kept at the old
  outline until a shrink's animation ends) and the renderer's own mouseenter/mouseleave is the
  hover.
- **Nothing is drawn while the window is hidden** (screen off or locked: `document.hidden`). The island
  keeps taking the summaries, and goes straight to the newest once it shows (`useShownModel`); no motion
  starts there either (`reduceMotion`). A hidden page has no frames, and Chromium keeps an element removed
  with a CSS animation until the next one, so a night of bots swapping places filled the page's memory
  every hour or two. A view that swaps animated elements by itself, with nobody there, needs the same.
- **Notch size**: Electron has no notch API, so `osascript -l JavaScript` reads each
  `NSScreen`'s `safeAreaInsets.top` and `auxiliaryTopLeftArea` / `auxiliaryTopRightArea`; the
  notch is the width between them (a 14" MacBook Pro: 185 × 32 pt). It is read again when
  displays change.
- **Data**: the chat window owns the stores. `useIslandSummary` (next to the tray's summary)
  sends bots and pending permission and short choice cards when they change; the island window renders them
  (`views/island/`, state in `IslandModel`, pure rules in `shared/island.ts`). Buttons travel back
  as `WindowCommand`s (`openBot`, `respondPermission`, `sendMessage`) to the chat window, which
  calls the host. The island has no host connection of its own: its analytics events go
  through `window.codync.island.track` to the main process, which sends them on with the host
  `track` method (`island_composition_reset`, `island_old_reply_left_out`, see
  [analytics events](../reference/analytics-events.md)). It takes the keyboard when
  the message field opens (`setFocusable`) and gives it back once the island has folded
  (giving it back takes the window off screen for a moment on macOS); ⌥Y / ⌥N are global
  shortcuts only while an approval shows.

## Platforms and other clients

- **Linux on Wayland**: not available (a window can't place itself at the top or stay above
  others), so the setting is hidden. On X11 the transparent corners need a compositing window
  manager (GNOME, KDE and most desktops have one); without one they show as a solid margin.
- **iPhone**: Live Activities and the Dynamic Island already cover this
  ([notifications and Live Activities](../design/push-and-live-activity.md)); no change.
- **Terminal UI**: a terminal can't draw over other apps; its roster already shows working and
  waiting bots.
