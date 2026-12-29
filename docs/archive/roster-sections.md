---
description: Read when you ask why the bot list's own sections work as they do, or before you add dragging a bot into one.
status: built
updated: 2026-12-28
---

# Roster sections

**Now:** [bot order](../features/computer-order.md#bot-order), and [one list across computers](../features/computer-order.md#one-list-across-computers) for a section that several computers have.

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [What the user sees](#what-the-user-sees)
- [Host](#host)
- [Clients](#clients)
- [Tests](#tests)
- [Release](#release)

## Goal

A user files bots and group chats under headings of their own in the bot list, like Slack's custom sidebar sections: "Work", "Personal", each folding open and shut. Done when the desktop, iPhone, Android and the terminal UI all have them in the same release.

## Decided

- 2026-10-29: They are called sections, never folders. Why: "folder" already means a bot's project folder (`folder`, "Choose project folder…").
- 2026-10-29: A bot or group chat is in one section at most, and a section exists while a bot is in it. Why: not recorded.
- 2026-10-29: The lead bot and pinned rows stay on top, outside sections; a pinned bot keeps its section and returns to it once unpinned. Why: not recorded.
- 2026-10-29: Sections are sorted by name, as the device's language sorts. Replaced on 2026-10-31 by the user's own order. Why: "İş" then sorts as Turkish expects.
- 2026-10-29: A bot is dragged only within its section, and moves to another one through the menu. Why: not recorded.
- 2026-10-29: Folds are kept per device, not synced. Why: not recorded.
- 2026-10-29: The section is a field of the bot's config (`section`). Why: the config is one JSON blob, so no schema migration is needed, and an older app that doesn't send the field leaves it alone.
- 2026-10-29: Bots can't set sections. Why: not recorded.
- 2026-10-29: Section names never go to analytics. Why: the [analytics rules](../features/analytics.md#rules) send no content.
- 2026-10-29: `MIN_APP` and `MIN_HOST` stay, and clients show the controls from a 2.32.0 host on. Why: a new optional field and a new method only add to the wire.
- 2026-10-31: The user orders the sections and the Bots group, per device and per computer; a rename keeps the place, a merge the destination's. Why: not recorded.
- 2026-11-30: A folded heading shows its highest dot, no count. Why: one dot per place everywhere ([notification dots](../design/notification-dots.md)).
- 2026-12-02: With Group by computer off, same-named sections of several computers are one block, with one order of their own (saved under `*`). Why: not recorded.

## Parts

| Part | State | Pull request |
|---|---|---|
| Sections on the host and the four clients (2.32.0) | built | #202 |
| The user's own order of sections | built | `036b12d9ff` |
| One dot on a folded heading | built | #707 |
| One block across computers | built | `04fc9bc112` |

## Open decisions

None.

## Not doing

- Moving a bot into a section by dropping it there: the menu does it.
- Sections inside sections: left out of the first version, the reason not recorded.

## What the user sees

```
  ★ Assistant               the lead bot: always first, outside sections
  📌 Reviewer               pinned rows next, also outside sections
▾ Personal (2)
    🤖 Notes Bot
    🤖 Mail Bot
▸ Work (3)  ●               folded: the highest dot of everything inside, no count
Bots                        a plain label (no fold, count or menu), only when there are sections
  🤖 Scratch Bot            rows without a section
```

- A bot or group chat is in at most one section, or none.
- **Order:** the lead bot, then pinned rows, then sections in device-local drag order (initially sorted by name, the way the device's
  language sorts, so "İş" sorts as Turkish expects; the terminal sets case and accents aside), then
  rows without a section initially come last, under a "Bots" label that can also move. Inside a section rows keep
  the roster order (position, then recent activity).
- **Row menu:** "Move to section ▸" lists the existing sections, "New section…" and "Remove from
  section"; the lead bot has none. **Header menu:** "Rename section…" and "Remove section" (its
  bots stay, without a section).
- A section exists while a bot is in it: moving its last bot out removes the header.
- A pinned bot keeps its section and shows in it again once unpinned.
- Tapping a header folds or unfolds it (animated, `Motion`). Folded state is per device, not
  synced; renaming or removing a folded section on this device takes its fold along.
- Dragging moves a bot only within its band: the lead can't be dragged and nothing drops above it;
  pinned bots reorder among all pinned bots (pinned rows show no sections); an unpinned bot also
  stays in its section.
- Moves and renames show at once; one the host refuses is put back.
- Hidden bots keep their section.

## Host

- `BotConfig` (`host/src/store/model.rs`) gains `section: Option<String>`
  (`#[serde(default, skip_serializing_if = "Option::is_none")]`). The config is stored as one JSON
  blob, so there is no schema migration; `bot_json` carries it in `bot` events.
- `updateBot {id, section}`: a string sets it, `null` clears it. `Hub::update_bot` merges the patch,
  so clients that don't send `section` (older apps) leave it alone. The name is trimmed; an empty
  result clears the section; over 40 characters or containing a control character is refused.
  Validation runs for groups too (today `validate()` returns early for them).
- New method `renameSection {from, to}` (`host/src/api/bots.rs`, hub logic
  in `hub/sections.rs`): moves every bot of this computer in `from` to `to` under one
  `emit_lock`, then emits each changed bot. `to: null` removes the section. Renaming onto an
  existing name merges the two. `to` is validated like `updateBot`'s `section`.
- Bots can't set sections: `section` stays out of `chat/manage.rs` `FIELDS`.
- Analytics: `bot_updated` lists `section` among changed fields; `renameSection` gets an event
  (`analytics/observe.rs`, `docs/reference/analytics-events.md`). Names are never sent.
- Compatibility: additive (a new optional field and a new method), so `MIN_APP` / `MIN_HOST` stay.
  Clients show the section controls only when the host's version (from `hello`) is at least
  2.32.0, the release that ships this.

## Clients

Each client gets one pure function that turns the sorted roster into lines (the lead and pinned
rows, section headers with their rows, the "Bots" label, rows without a section) and is
unit-tested. The drag guards compare the band (lead, pinned, the rest), and for unpinned bots the
section too.

| Client | Model | Header | Menus | Name entry | Folded state |
|---|---|---|---|---|---|
| Desktop | `shared/models.ts` `Bot.section`, `normalizeBot` | modeled on `ComputerRosterSection` | `AnchoredMenu kind="actions"` (`components/Menu.tsx`), items from `views/section-menus.ts` (Move to section as a hover or keyboard submenu) | `Dialog` | `prefs.ts`, `collapsedRosterSections` |
| iPhone | `Bot.swift` `Bot.section: String?`; `HostClient.setSection` sends `null` to clear | modeled on `ComputerSection` | system `contextMenu` submenu (`.contextActions`) | `.textPrompt` | `@AppStorage("collapsedRosterSections")` |
| Android | `HostClient.kt` `Bot.section`; `BotDraft.template()` leaves it out | modeled on iOS `ComputerSection` (`RosterSectionViews.kt`) | `contextActions` | `TextPrompt` | `SharedPreferences` |
| Terminal | `tui/app/bot.rs` `Bot.section` | labels beside `PINNED` / `BOTS` in `view/roster.rs` | keys, listed in `view/help.rs` | `section_fields` sheet (`manage/fields.rs`) | in memory |

Desktop drag guards: `makeRoom` (`BotRoster.tsx`) and `moveBot` (`store/computer-roster.ts`), both
through `sameRosterGroup` (`lib/roster-sections.ts`), one block at a time (a computer's, or the merged list's, `roster.reorder`); iPhone `MergedRoster.moving` and `MergedRoster.dropping`, for a computer's bots or the merged list's; Android `moved()`, keyed by `MergedBot.key` in the merged list; terminal `reorder_bot`. The desktop demo host
(`demo/fake-host.ts`) handles `renameSection`.

## Tests

- Host: set and clear; trimming, length and control-character refusal; groups validated;
  `renameSection` rename, merge and remove; re-record `tests/fixtures/wire-shape.json`
  (`CODYNC_UPDATE_WIRE_SHAPE=1 cargo test --test e2e wire_shape`).
- Desktop: the grouping function and the drag guard (`src/renderer/lib/*.test.ts`).
- iPhone: `RosterOrderTests`, `MergedRosterTests`. Android: `RosterMoveTest`, `MergedRosterTest` plus grouping. Terminal: `navigate.rs`.
- End to end on each client: create a section, move bots in, fold it with an unread message
  inside, rename it onto another section's name, remove it.

## Release

This change bumps every version file to 2.32.0, the first host with sections, and clients gate the
section controls on a 2.32.0 host. Its What's New bullets are in the `## 2.32.0` sections of
`apps/ios/WhatsNew.md` and `apps/android/WhatsNew.md`. [Bot order](../features/computer-order.md#bot-order)
and the scope table in [remote relay](../reference/remote-relay.md) cover `renameSection`.

Section headings and the unsectioned Bots group can be reordered on each device, independently per computer, or with Group by computer off once for the merged list (saved under `*`, see [one list across computers](../features/computer-order.md#one-list-across-computers)). A rename keeps its place; a merge keeps the destination's place. Pinned bots stay on top. Terminal Alt+↑/↓ moves the selected bot's group for that terminal session.
