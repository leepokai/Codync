# Notification dots

How every client shows that something is new: one dot, no numbers. Agreed with the maintainer on 2026-11-30;
[UI conventions](ui-conventions.md) points here.

## Who notifies

**Who started a thread decides whether it notifies**, not which list or group it shows in.

- **Threads the user started** notify: a thread without a bot (**No bot**), and a thread the user started with a bot
  (`startThread`). Their rows get dots, they count in tab and section dots, and they push. A thread an outside app
  starts over MCP ([MCP access](../features/mcp-access.md)) counts as one the user started and notifies like one.
- **Threads a bot started** never notify: the bot's `add_task` tasks, its routines' runs, other bots' requests. No dot,
  nothing counted in a tab or section dot, no push. Their row shows only its status mark at its trailing end (working,
  needs you, failed or stopped, waiting, done: the marks it always had). An approval card of theirs is in the bot's chat,
  so that chat's amber dot and push carry it.
- **A bot's own chat** notifies: it is where the bot reports to the user.

## The three dots

| Dot | Means | Goes away |
|---|---|---|
| ⚪ **Unread** (the ink: white in dark mode, near-black in light) | A new reply, or a thread the user started finished and isn't seen yet | Once it's opened |
| 🟡 **Needs you** (amber) | A card waits on the user: a permission, a question, a sign-in | Only once answered (opening it isn't enough) |
| 🔴 **Failed** (a soft coral red) | A thread the user started failed or was stopped, and they haven't looked since | Once it's opened |

- Never a number. When several apply, one shows: **amber > red > white**.
- The three are one family: the same size and visual weight (a filled circle, 10 points on the phones, 8 on the desktop,
  no ring or icon), and a thread row's status marks use the same dots.
- A bot's chat has white and amber; red is for threads (a chat's failed turn says so in its row's preview line, in
  danger ink).
- Stopping a thread of one's own isn't news: it ends without a red dot.

### Colors

| Token | Dark | Light | Where |
|---|---|---|---|
| Unread | white (desktop `#DFDFDF`) | black (desktop `#1A1C1F`) | the fill ink (`--accent-fill`, `Palette.accentFill`) |
| Needs you | `#F0A030` | `#F0A030` | `--warning`, `Palette.warning` |
| Failed | `#E07A66` | `#C4503E` | `--dot-failed`, `Palette.dotFailed` (iOS and Android) |

The red is its own token, not `danger`: destructive buttons and error text keep theirs. `#E07A66` (HSL 10° 66% 64%) and
`#C4503E` (7° 53% 51%) are the saturated system red's hue turned toward coral and brick, so they sit with the amber
instead of shouting over it. Contrast for a non-text mark (WCAG 1.4.11, 3:1): `#E07A66` on the dark backgrounds (`#0A0A0A` phones, `#181818`
desktop) is 6.6:1 and 6.0:1, `#C4503E` on white 4.6:1.

## Where the dots are

- **Bot rows** (chats list): one dot at the row's trailing end where the count pill was: amber while a card waits in
  the chat, else white while it has unread messages. The avatar keeps its needs-you status badge; its unread dot is gone
  (the row's dot says it).
- **Thread rows**: one indicator per row, at the trailing end (agreed 2026-11-30, option A; no leading dot before the
  title).
  - A thread the user started: its status mark doubles as the notification. Needs you is an amber dot until answered;
    working stays a spinner, and the host gives a working thread no white dot (`work[].dot`), so no tab or heading
    counts a reply a spinner hides; it turns white when the thread ends. Otherwise, unseen, a solid dot: white for a new reply or done, coral for failed or
    stopped. Once seen, done shows nothing and failed or stopped shows the coral mark dimmed (45% opacity).
  - A thread a bot started: its plain status mark, with no seen or unseen state at all (failed or stopped: the coral
    mark, never dimmed; done: nothing).
  - The failed or stopped mark is the coral `dotFailed` on every thread row, not the saturated danger red.
- **Tab, rail and section dots**: the Threads tab (phones) and the Threads rail entry (desktop), the Bots tab, a folded
  section heading, a computer heading: the highest-priority dot of what's inside, no count; none when all is seen. The
  Threads dot counts only threads the user started. The Bots tab counts the bots' chats.
- **App icon badge** (phones, while turned on in Settings): the number of items that need the user (amber) only.
- **Extensions** install notices: a failed install's notice is red; a finished one gets no dot.
- **Terminal UI**: the same rule in glyphs: `●` white (bold), `●` amber, `●` coral, no counts; a thread's row keeps
  its own status glyph and, for one the user started, the glyph takes the dot's colour while unseen.

## Read state

The host is authoritative, and seen on one device is seen on all ([visible conversation](ui-conventions.md) rules).
A client acknowledges what is on screen with `markRead {botId}`: a bot's id for its chat (as before), a thread bot's id
for a thread. A thread's messages are read up to its thread bot's `read_rev`, as a chat's are (`Store::badge`); how it
ended is seen once the user looks after it ended (`Task::read_at`). Clients acknowledge a thread on screen again when
its row's dot is white or red, as they do a chat whose `unread` is above `waiting`. On screen means visible: a thread chat in a hidden tab (Android keeps every tab composed; iOS's `TabView` calls its `onDisappear`) acknowledges nothing until its tab shows again, and on the desktop neither does a chat or thread its panel covers (maximized, or a window too narrow for it beside): there the panel can stay over the conversation as long as the user works in it. A phone sheet and a terminal UI overlay still count as on screen: they are opened over the conversation for a moment and the conversation shows around or right after them (Android keeps the selected chat read under Full conversation on purpose). The terminal UI sends no receipt while offline, and one that failed again after 5 s, silently. A thread the user started whose end they haven't seen stays in its bot's `work` past the day and the 20 rows the wire otherwise lists, so its dot never goes unseen (until it moves to the older threads, a week after it ended); once seen it stays a day more, so every device gets the row without its dot before it leaves. The first start of a host with dots
records `dots.since`; what came before it counts as seen.

## Push

- **Amber and red always push**: a card waiting on the user (a bot-started thread's card through its bot's chat), a
  failed turn or a failed thread the user started.
- **White** pushes for a bot's chat (its replies, as before) and for replies in threads the user started.
- **Threads a bot started never push** (`push::notify` drops a box thread's alert unless the user started it).
- A thread's alert names its bot (`botId`) and the thread (`threadId`), and its sealed face is its bot's: tapping it
  opens the thread. It follows its bot's notifications setting (a thread has none of its own). A thread without a bot
  alerts too, though its box is hidden.
- The sealed alert carries `waiting`, the computer's amber total, for the app icon (`unread` stays for older apps).

## Protocol

Additive, so older clients keep working:

- Each bot: `dot` (`needsYou` | `unread`, absent for none), beside `unread` and `waiting`.
- Each `work[]` row: `origin` (`user` | `bot`) and, for a thread the user started, `dot` (`needsYou` | `failed` |
  `unread`, absent for none).
- `markRead` takes a thread bot's id (older hosts ignore it).
- Alerts (`alert` events and pushes): `threadId` for a thread's.

Code: `host/src/hub/dot.rs` (the enum, a chat's dot), `host/src/chat/work/seen.rs` (a thread's dot, `mark_seen`, who
started it), `host/src/remote/push.rs` (the gate).
