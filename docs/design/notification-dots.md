---
description: Read before you change when a dot, a badge or a push shows that something is new, in any client.
---

# Notification dots

How every client shows that something is new: one dot, no numbers. Agreed with the maintainer on 2026-11-30;
[UI conventions](ui-conventions.md) points here.

## Contents

- [Who notifies](#who-notifies)
- [The three dots](#the-three-dots)
- [Cards that wait on you](#cards-that-wait-on-you)
- [Where the dots are](#where-the-dots-are)
- [Show bot threads' status](#show-bot-threads-status)
- [Read state](#read-state)
- [Push](#push)
- [Protocol](#protocol)

## Who notifies

**Who started a thread decides whether it notifies**, not which list or group it shows in.

- **Threads the user started** notify: a thread without a bot (**No bot**), and a thread the user started with a bot
  (`startThread`). Their rows get dots, they count in tab and section dots, and they push. A thread an outside app
  starts over MCP ([MCP access](../features/mcp-access.md)) counts as one the user started and notifies like one.
- **Threads a bot started** never notify: the bot's `add_task` tasks, its routines' runs, other bots' requests. They
  stay listed in the Threads list and open as before, but by default **show no status at all**: no spinner, no amber,
  no coral, no dot, nothing in a tab, section, folded group or computer heading, no push, no app-icon badge. An approval
  card of theirs is in the bot's chat, so that chat's amber dot and push carry it.
- **Show bot threads' status** (off by default, decided with the maintainer on 2026-12-01; see
  [the setting](#show-bot-threads-status)) brings back their status marks: working, needs you, failed or stopped
  (coral, plain, never dimmed), waiting. A folded heading then also shows the highest of them. Even with it on, they
  never notify: no white dot, no seen or unseen state, no push, no tab or Threads dot, no badge.
- **A bot's own chat** notifies: it is where the bot reports to the user.

## The three dots

| Dot | Means | Goes away |
|---|---|---|
| ⚪ **Unread** (the ink: white in dark mode, near-black in light) | A new reply, or a thread the user started finished and isn't seen yet | Once it's opened |
| 🟡 **Needs you** (amber) | A card waits on the user: a permission, a question, a sign-in | Only once answered (opening it isn't enough) or [no longer valid](#cards-that-wait-on-you); a question's card is also answered by any message the user writes where it waits (its chat, or a thread's own thread), which clears the dot |
| 🔴 **Failed** (a soft coral red) | A thread the user started failed or was stopped, and they haven't looked since | Once it's opened |

- Never a number. When several apply, one shows: **amber > red > white**.
- The three are one family: the same size and visual weight (a filled circle, no ring or icon), and a thread row's
  status marks use the same dots. Size: 10 points in the phones' lists (rows, headings), 9 on a tab (phones) and 8
  everywhere on the desktop (rows, headings, rail).
- A tab's dot stands at its icon's top-right corner in a ring of 2 in the page's color, which keeps it clear of the
  glyph ([the row of tabs](ui-conventions/phone-navigation.md#the-row-of-tabs)). VoiceOver and TalkBack say its meaning
  after the tab's name. An iPad keeps the system's bar along the top, where a dot is the tab badge's text, a `●` at a
  10-point font (8 points across) on a clear badge (`TabDots.swift`): that bar draws a badge's fill at its own large size,
  and VoiceOver reads the dot as its `●`, whatever label the item has.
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

## Cards that wait on you

One rule in the host says whether a card waits on the user (`store/entries.rs` `WAITING_CARD`, `Entry::waits_on_user`).
The amber dot, the app icon's number, Needs you, the Live Activity and a task row's card all read it; clients only
draw what the host says. A card is in one of three states: **waiting**, **answered** or **no longer valid**
(`expired` or `cancelled` on the wire). A card a rewind took doesn't count.

| Card | Does the agent stop? | Answered by | No longer valid when |
|---|---|---|---|
| Choice (`request_decision`, or the browser's `ask_user`) | No: it asks and goes on, or ends its turn | A press (for `ask_user` also handing the browser back), or any message the user writes where it waits (a number, an option or their own words); in a bot's chat a thread's card takes a press only, or a message written in the thread | The bot asks again, Stop, a `/command`, its thread's task ends or is cut off by a host restart (otherwise a restart keeps it) |
| The agent's own question | Yes | A press, or a typed option or number (own words too when the agent takes them) | Any other message, its turn ends, the agent cancels it, a host restart |
| Approval (a tool, Manage the team, a dev server, a workflow) | Yes | A press only; typing doesn't answer it | Its turn ends, Stop, a host restart; Codync's own also after 270 s unanswered |
| Plan start | No: the plan thread's turn ended | A press, the option typed, or `/start` | Any other message (the user wants changes), a new plan version, the plan is stopped, a host restart (the agent may ask again) |
| Open a plan thread? | No | A press only | A host restart |
| Agent sign-in | The turn failed or a fallback took it over; the messages no agent answered wait on the card | Signing in (anywhere) | Nobody needs the sign-in any more: the bot runs other agents, one above a fallback answered, its task is over ([the rule](../features/marketplace/sign-in-cards.md)); a restart keeps any other |
| Folder trust ([folder trust](../features/folder-trust.md)) | The turn failed; the messages wait on the card | Trust or Not now (a press on any client, `y`/`n` in the terminal UI) | Never by itself (no 24-hour expiry), and a restart keeps it |
| Password, login, connector or app request | No: the bot ends its turn | Filling it in | Cancel, its connector or app is removed (`market::requests::connector_removed`), or 24 hours unanswered (`connectionRequest.status: "expired"`, checked every ten minutes); a restart keeps it |

Removing a connector cancels the requests that name it, and the requests to install it from the registry, which name
only the registry's entry. An answer whose check still runs then no longer counts: the card stays cancelled and the
bot isn't resumed (`market::requests::finish`). Limits:

- A request to install the connector, or to connect its app, is cancelled although it could still be answered; a bot
  that still needs it has to ask again.
- One registry entry can be installed twice, run in different ways (hosted and as a package, say). Removing either
  copy cancels the open requests to install that entry, though the other copy stays.

A card in a plan thread counts on its bot (the bot's dot and the icon's number). A task row that needs the user names
the card in the bot's chat it waits on (`work[].card`): its newest waiting card by task or thread, or, when that is a
sign-in and another holds the task's message, that one.

## Where the dots are

- **Bot rows** (chats list): one dot at the row's trailing end where the count pill was: amber while a card waits in
  the chat, else white while it has unread messages. The avatar keeps its needs-you status badge; its unread dot is gone
  (the row's dot says it). On the phones a [workflow pinned over them](ui-conventions/phone-bot-list.md)
  has the amber dot while its run waits for an approval.
- **Thread rows**: one indicator per row, at the trailing end (agreed 2026-11-30, option A; no leading dot before the
  title).
  - A thread the user started: its status mark doubles as the notification. Needs you is an amber dot until answered;
    working stays a spinner, and the host gives a working thread no white dot (`work[].dot`), so no tab or heading
    counts a reply a spinner hides; it turns white when the thread ends. Otherwise, unseen, a solid dot: white for a new reply or done, coral for failed or
    stopped. Once seen, done shows nothing and failed or stopped shows the coral mark dimmed (45% opacity).
  - A thread a bot started: nothing by default. With **Show bot threads' status** on, its plain status mark, with no
    seen or unseen state at all (failed or stopped: the coral mark, never dimmed; done: nothing). By default it isn't
    in **Needs you** either: it sits in its group or under Recent like any other row, and Group by status puts it
    under Done.
  - The failed or stopped mark is the coral `dotFailed` on every thread row, not the saturated danger red.
- **The name beside a dot**: a bot's name and a thread's title are semibold while their row has a dot (not a seen
  failure's dimmed mark), on the phones and the desktop. Not in the terminal: there every bot's name is bold, dot or not,
  and a thread's title is bold on the row the cursor is on.
- **Tab, rail and section dots**: the Threads tab (phones) and the Threads rail entry (desktop), the Bots tab, a folded
  section heading, a computer heading: the highest-priority dot of what's inside, no count; none when all is seen. The
  Threads dot counts only threads the user started. The Bots tab counts the bots' chats, not a workflow pinned there. The phones' More tab has the
  amber dot while a workflow's run on any computer waits for an approval, and so has what it is behind: the [card](ui-conventions/phone-more.md),
  or the badge that picks the computer while the run is on another one. In a low window the desktop rail's [More](ui-conventions/desktop-rail.md)
  has the highest dot of the pages under it, and its menu shows each page's.
- **The phones' tab in front has none**: its page shows what it would say. The [drawer's button](ui-conventions/phone-navigation.md#the-drawer)
  has the highest dot of the bots the tab doesn't show: on Bots all but the one whose chat it is, and on More too, where the
  Bots tab then speaks for that one alone; on Threads it is the highest dot of the threads the tab doesn't show. So each dot
  leads to where its bot or thread is one tap away. In a [wide window](ui-conventions/phone-navigation.md#a-wide-window)
  there is no button: the list beside the page has those dots on its rows.
- **Folded Threads headings** (a folder, routine, bot or computer group of the Threads list): the highest dot of the
  threads the user started in it; else the highest status mark the group's rows show (failed or stopped, then
  working; a row that needs the user with its status shown is under **Needs you**, not in a group), which by default means only the user's own working threads (a spinner); with **Show bot
  threads' status** on, bot-started threads count too. Nothing else: no fallback to a failed thread's mark, so a
  heading never keeps a dot nobody can clear.
- **App icon badge** (phones, while turned on in Settings): the number of items that need the user (amber) only.
- **Extensions** install notices: a failed install's notice is red, and while it is up so is the dot on the desktop
  rail's Extensions entry; a finished one gets no dot.
- **Terminal UI**: the same rule in glyphs: `●` white (bold), `●` amber, `●` coral, no counts; a thread's row keeps
  its own status glyph and, for one the user started, the glyph takes the dot's colour while unseen.

## Show bot threads' status

One switch for the user's whole account, **off by default**: the Threads list's options menu (iPhone, Android,
desktop: *Show bot threads' status*, "Working, needs-you and failed marks on threads your bots started"), beside the
sorting choices.

- **Kept by the host** in its `kv` (`botThreadStatus`), like *Sort by last active* ([computer order](../features/computer-order.md)):
  `hello.botThreadStatus`, `setBotThreadStatus {enabled}`, and a `botThreadStatus` event to the apps connected when it
  changes, so every device sees the same choice at once. An app switches it on every computer it shows, so a phone or
  desktop that reaches several computers sets them all; the product targets one computer per account, where the
  computer's setting is the account's.
- **Why the host, not the cloud account**: the host already owns what every client shows and every client reads its
  `hello`, signed in or not; the cloud holds no display settings (an account-wide order in D1 was tried and removed,
  [environments](../guides/environments-and-deployment.md)). A phone paired directly with one computer, with no
  account, gets the same switch per computer.
- **Older hosts** don't send `hello.botThreadStatus`: apps offer no switch for them and hide nothing on them (their
  threads show as before; a host before dots says nothing about who started a thread anyway). Older apps ignore the
  field and show bot threads' marks as before.
- **Before `hello`** (a cold launch drawn from the cache, which keeps no `hello`), apps go by the switch as their
  mirror last saved it (iPhone and desktop: the mirror's cache file / localStorage copy, Android: its SQLite mirror's
  `meta`), so the Threads list opens in its last order instead of moving bot-started threads into Needs you or their
  status group once the `hello` comes; with no saved copy they hide bot-started threads' status until then. They
  report no `threads_heading_mark` before the `hello`; a list that moved when it came reports
  `thread_list_moved_on_open` ([events](../reference/analytics-events.md)).
- Analytics: `setting_changed` with `setting: bot_thread_status`.
- The terminal UI has no cross-bot Threads list (only each bot's own Details, which lists that bot's work with its
  status as a queue), so it has no switch.

## Read state

The host is authoritative, and seen on one device is seen on all ([visible conversation](ui-conventions.md) rules).
A client acknowledges what is on screen with `markRead {botId}`: a bot's id for its chat (as before), a thread bot's id
for a thread. A thread's messages are read up to its thread bot's `read_rev`, as a chat's are (`Store::badge`); how it
ended is seen once the user looks after it ended (`Task::read_at`). Clients acknowledge a thread on screen again when
its row's dot is white or red, as they do a chat whose `unread` is above `waiting`. On screen means visible: a thread chat in a hidden tab (Android keeps every tab composed; iOS's `TabView` calls its `onDisappear`) acknowledges nothing until its tab shows again, and on the desktop neither does a chat or thread its panel covers (maximized, or a window too narrow for it beside), nor one an [artifact](../features/artifacts.md) is open over: there the panel or the artifact can stay over the conversation as long as the user works in it, an artifact even while they visit other conversations. A phone sheet and a terminal UI overlay still count as on screen: they are opened over the conversation for a moment and the conversation shows around or right after them. The terminal UI sends no receipt while offline, and one that failed again after 5 s, silently. A thread the user started whose end they haven't seen stays in its bot's `work` past the day and the 20 rows the wire otherwise lists, so its dot never goes unseen (until it moves to the older threads, a week after it ended); once seen it stays a day more, so every device gets the row without its dot before it leaves. The first start of a host with dots
records `dots.since`; what came before it counts as seen.

## Push

- **Amber and red always push**: a card waiting on the user (a bot-started thread's card through its bot's chat), a
  failed turn or a failed thread the user started.
- **Levels** decide whether to send a push, never whether it shows a dot: [levels](push-and-live-activity.md#levels).
- **One card, one push**: a turn that ends while the choice card it raised still waits doesn't also push that it is
  done (`alert_skipped`). Nor does a compaction Codync starts by itself.
- **White** pushes for a bot's chat (its replies, as before) and for replies in threads the user started (only at All: `source` `thread`).
- **Threads a bot started never push** (`push::notify` drops a box thread's alert unless the user started it), whatever *Show bot threads' status* says.
- A thread's alert names its bot (`botId`) and the thread (`threadId`), and its sealed face is its bot's: tapping it
  opens the thread. It follows its bot's notifications setting (a thread has none of its own). A thread without a bot
  alerts too, though its box is hidden.
- The sealed alert carries `waiting`, the computer's amber total, for the app icon (`unread` stays for older apps).

## Protocol

Additive, so older clients keep working:

- Each bot: `dot` (`needsYou` | `unread`, absent for none), beside `unread` and `waiting`.
- Each `work[]` row: `origin` (`user` | `bot`) and, for a thread the user started, `dot` (`needsYou` | `failed` |
  `unread`, absent for none).
- A `work[]` row that needs the user: `card` `{id, agent?, tool?, title?}`, the card in the bot's chat it waits on and
  what it asks (an agent to sign in to, a tool sentence clients translate, or the card's own words). Apps from this
  change show no such line on a host without it.
- `markRead` takes a thread bot's id (older hosts ignore it).
- Alerts (`alert` events and pushes): `threadId` for a thread's.
- `hello.botThreadStatus`, `setBotThreadStatus {enabled}` and the `botThreadStatus {enabled}` event (*Show bot
  threads' status*).

Code: `host/src/hub/dot.rs` (the enum, a chat's dot), `host/src/chat/work/seen.rs` (a thread's dot, `mark_seen`, who
started it), `host/src/remote/push.rs` (the gate).
