---
description: Read before you change how a computer is identified or named, or the order of computers and bots in a list.
---

# Computer identity and list ordering

A computer's identity is its host signing key's `computerId`, not its display name,
address, Apple login or transport. Pairing and account discovery of the same host
reuse that ID; iOS keeps one store per ID. Different computers may have the same
name without being merged. Resetting the host's data/keys makes a new identity:
its old offline entry may need removing. Signing in with Apple, Google or GitHub shares
this state only when they reach the same Codync account.

Desktop and iOS show one section per selected computer, or no computer headings when
only one is selected. On the phones what is pinned on any of them stands over those sections in one of its own
([the bot list](../design/ui-conventions/phone-bot-list.md)); a pinned bot still moves only among its own
computer's. Drag a section heading to reorder it. Desktop also supports
Alt+Up/Down on the heading; iOS exposes Move up/down accessibility actions.
Filtering, folding and ordering are device-local preferences. The iPhone and each
desktop installation keep their own order, even when signed in to the same account.

## Contents

- [One list across computers](#one-list-across-computers)
- [Display name](#display-name)
- [Local persistence](#local-persistence)
- [Bot order](#bot-order)

## One list across computers

With **Group by computer** off and more than one computer shown, every client (desktop `lib/merged-roster.ts`,
iOS `MergedRoster`, Android `core`) shows one list: pinned bots of every computer on top, same-named sections as
one block (its section order saved under `*` instead of a computer id), and a bot drags freely among every
computer's bots in its drag group (its band, pinned or not, and unpinned its section). Each host still owns its own
bots' order (`reorderBots`, synced to every device); the device keeps only how the computers' bots interleave, as a
list of `computer/bot` keys read group by group as a pattern of computer slots: each slot takes that computer's next
bot of the group in its host's order, so within a group, filtered to one computer, the list is always that host's
order, and grouping again shows exactly that. Each group interleaves apart, so a host's order changing in one
section (another device, auto order) never flips what was dragged in another, and every host sorting its pinned
bots first can't spring a drop back. A bot the device hasn't placed yet goes right after its computer's last placed
bot of its group, else at the group's end. A drop saves the new keys in the slots of the computers it shows (a
computer filtered out keeps its own) and tells each host its order with the dropped group's bots in their new order,
in the places that group already has there (`computerOrders`; a host given the order it has is sent nothing). A
bot's **Move to section** lists every shown computer's sections, as each shows once. Renaming or removing a merged
section does it on every computer that has it, and a rename keeps the section's place in both the merged list's
section order and each renamed computer's. Like the computer order, the interleaving stays on the device: it
doesn't sync, so another device shows each computer's own order but its own interleaving.

## Display name

The name every app shows for a computer is the host's (`computer_name` in `host/src/remote/managed.rs`), sent in
`hello`, pairing, the account claim and `/v1/host/register`. It is the name the user gave it, else its hostname, so
two hosts on one machine (two users) can be told apart. `setComputerName {name}` (Control scope) stores it, trimmed
and cut to the cloud's 64 UTF-16 units; empty goes back to the hostname. Connected apps hear a `name` event, the
others read it in their next `hello`, and the host registers again so the account's computer list has it. A cloud
computer is named in Codync Cloud instead (the call refuses there). iPhone and Android: **Rename…** in the
computer card's long-press menu in Computer management; desktop: the pencil on its card on the Computers page;
terminal UI: **Computer name** in the command palette.

## Local persistence

Desktop saves the order in localStorage, separately for each account and cloud
environment. Signed-out ordering has its own local preference. iOS saves the order
in its App Group UserDefaults, scoped to the local account context. Existing cached
positions remain in place; there are no uploads, downloads, pending writes or polls.
Reordering works offline and survives restarting the app.

Devices show their available computers in their own saved order and append newly
available computers. Missing/filtered computers retain their position for when
they return. Computer names and bots never become ordering keys, and an ordering
entry never grants access to a computer or imports another device's SSH connection.

On iOS, touch and hold a computer heading, then drag up or down and release to save
the order. The computer moves with its bots: while the heading is lifted, every computer's
bots fold into their headings (rows kept at no height, so the system's drag keeps its place),
and they unfold under their computers when it's dropped. Cancelling a drag leaves the saved order unchanged. A tap folds or expands
the section; Move up/down accessibility actions are also available. The desktop
app drags headings the same way (the sections fold while one is lifted, and the others make
room as it passes them) and supports Alt+Up/Down, on macOS, Linux and Windows.
The terminal UI connects to one host, so it has no cross-computer ordering.

The order never leaves the device: the cloud stores no computer order.

## Bot order

A computer's bots (and group chats) keep the order the user drags them into, on every
device: the host stores it as each bot's `position` (`reorderBots`, `host/src/hub/order.rs`)
and syncs it like any bot change. Every client sorts in bands: pinned bots, then the rest
(the [lead bot](lead-bot.md) has no place of its own);
a bot moves only within its band, and an unpinned bot also stays in its section (pinned
rows show no sections, so pinned bots reorder among all pinned bots). Until a computer's
bots are first arranged, every position is 0 and they sort by recent activity; after that they
stay put and a new bot appears at the top of its band. Hidden bots keep their position for when
they return.

**Move active bots to the top** (a switch per computer, off by default; `setAutoOrder`, read from
`hello.autoOrder`, kept in the host's `kv`; apps connected when it's switched hear an `autoOrder` event, so every device's choice shows it): while on, a message the roster preview shows (the
user's, or an agent's finished reply, so conversations and routine runs alike) gives its chat a
position above every other bot (`Hub::order_on_message`). Clients sort as before, so the bot rises to
the top of its band and section; on the phones at the list's next opening, since an open one
[keeps its rows in place](../design/ui-conventions/phone-navigation.md#the-drawer). Dragging still works; the bot's next message moves it again. The phones and
the desktop app show it as **Sort by last active** in the Bots list's filter menu (one choice for the computers shown, on the
phones only while a shown online computer has `hello.autoOrder`), the TUI in the command palette.

A bot or group chat can be in one section, a name the user picks (`section`, set with `updateBot`;
`renameSection` renames, merges into another section's name, or removes one; `host/src/hub/sections.rs`).
The host trims the name, treats an empty one as none, and refuses one over 40 characters or with a
control character. The roster shows pinned rows first, then each section under its header
in device-local order, initially sorted by name (the way the device's language sorts; the terminal UI sets case and accents aside but
has no per-language rules, so Swedish "å" sorts as "a" there), then rows in no section (under a "Bots"
label when there are sections, on the phones also right under pinned rows); inside a section rows keep the order above. A section exists while
a bot is in it. A bot's menu has Move to section and a section header's menu has Rename section and
Remove section, offered on the desktop, iPhone and Android once the host's `hello` came (their `minHost` is 2.58.1, past 2.32.0); the apps show the change at once and put
it back when the host refuses it. A pinned bot keeps its section and shows in it again once unpinned; hidden bots keep
theirs, listed last under their own Hidden heading, where they don't move and can't be pinned or moved to a section
until they return ([UI conventions](../design/ui-conventions.md)). Each device folds sections for itself, by name: renaming or removing a folded section on
this device takes its fold along (a merge folds the section it joins; an unfolded section changes
nothing), while a rename made on another device arrives unfolded.

- **iPhone:** touch and hold a row, then drag it. The roster is a `List` with its styling
  removed, so the system does the reordering: holding still opens the row's menu, and dragging
  the lifted row moves it, also once the menu shows, unless the finger goes into the menu. Lifted,
  the row is a rounded card: it fills while the system holds its drag item (`BotListView.lift`). A bot
  moves only among its computer's bots (with Group by computer off, every shown computer's: see
  [one list across computers](#one-list-across-computers)) with the same pin state and, unpinned, the
  same section: dropped among others (another section, a computer it can't join), it goes first or last
  of its own. The drop saves the order (`BotListView.moveLines` → `MergedRoster.dropping` →
  `AccountStore.reorder`). Dragging a section heading or the Bots label moves that whole group within its computer; each device keeps this order.
  VoiceOver: Move up / Move down, past the row that shows next to it (`MergedRoster.moving`). SwiftUI's own drag and drop can't do this:
  with a context menu on the row, a drag never starts on iPhone.
- **Android:** touch and hold a row, then drag it, or TalkBack's Move up / Move down (`RosterReorder` in `BotListView.kt`), among the
  same bots as on iPhone. The new order shows at once, and until the computer has that very order. Known gap, read in the code and not
  seen in the app: one order is on its way at a time (`AppStore.action`), so a move made before the computer answered the last one is
  not sent. It goes on showing on that phone, and so does an order the computer refused, until the next move or the app's next start.
- **Desktop:** drag a row, or Alt+Up/Down on the selected bot (macOS, Linux, Windows); with Group by computer off, among every shown computer's bots ([one list across computers](#one-list-across-computers)). Drag section headings or the Bots label to move whole groups; Alt+Up/Down on a focused heading does the same.
- **Terminal UI:** `J` / `K` move the selected bot down / up. `w` moves it to a section (empty takes
  it out), `W` renames its section (empty removes it), `z` or a click on a section's label folds or
  unfolds it (in the compact strip a click on a folded section unfolds it); the same on the Hidden label folds or unfolds
  Hidden, and `H` unhides the selected hidden bot. Alt+Up/Down moves the selected bot's whole section, including Bots; section order lasts until quitting.

Only the user files bots: one that manages the team can't set a section (`section` isn't among `FIELDS` in
`host/src/chat/manage.rs`). In each device's section order a renamed section keeps its place, and one merged into
another takes the other's. One function per client turns the sorted list into its lines, headings and the "Bots"
label included: `rosterLines` in the desktop's `lib/roster-sections.ts` and in Android's `RosterSections.kt`,
`RosterSection.lines` on the iPhone, `roster_lines` in the terminal UI's `app/roster.rs`. The phones put what is pinned
above those lines: `lines` in `BotListView.swift`, `listLines` in Android's `RosterList.kt`.
