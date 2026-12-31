---
description: Read before you change what the host stores or sends of a plan thread, how its working thread is made, or its events.
---
# A plan thread in the host

## Contents

- [Data model](#data-model)
- [Making the working thread](#making-the-working-thread)
- [Commands and cards in the host](#commands-and-cards-in-the-host)
- [Wire](#wire)
- [Analytics](#analytics)
- [Compatibility](#compatibility)

## Data model

- **`Task::kind`**: `work` (default, every stored task) or `plan`. A plan is a task of the bot's box, always
  `Source::User` (also one the bot asked for: the user's yes opened it); its thread bot carries `BotConfig::plan`, which
  every actor-side check reads (`ChatOf::of_config`, the sandbox, the session's servers).
- **The plan itself**: table `plans (thread, version, title, text, saved_at)`, one row per save, keyed by the plan
  thread's bot id; deleted with it (`delete_bot`). Text at most 64 KB. `title` is the `title` argument, else the first
  heading.
- **Links**: the working task carries `fromPlan: {task, version}`; the plan task carries `started: [task id]`.
- **Snapshot**: kept on the plan task as `context`, given in the thread's instructions every session, so a session that
  starts over is told it again.
- **Copy**: `copy_of` holds the user's folder when the agent works on a copy (`setup.cwd` is the copy).
- **Start card**: `start_card` holds the last start card's entry id. Whether it is still open is read from the card
  itself (`plan::open_start_card`). A host restart leaves it open (the host answers it alone, `plan::start::answer`);
  before 2.65.0 it expired the card without the plan hearing of it (`plan_work_answered` `restart`).

## Making the working thread

`plan::start::start_work` (from the card's yes or `/start`):

- A task of the bot's box, `Source::Bot`, `title` the plan's title, `brief` the plan of the version on the card
  (`prompts::work_brief`: "carry it out; where what you find differs, do what the plan means and say so"),
  `fromPlan {task, version}`, folder: the plan's (the user's, not a copy).
- **It is the bot's work**: it waits for a seat and reports to the bot's chat, so the bot can follow up. The press
  counts as the user's start: it is first in line.
- Its session is new and told only the plan, nothing of the plan thread's talk.
- **The chat is told** with a notice (`Working from plan · <title>`, `data.planThread`); the bot sees the task in its
  box's lines.
- **Parts**: each part is a task whose brief is the whole plan plus "Your part"; a part may name the one it follows
  (`after`). A plan can start work again later, each start adding to `started`.

## Commands and cards in the host

- `/plan` in `messages::save` (a bot's own chat): `data.plan`, `sent`, and `hand_on` hands it to `plan::handle_command`.
  `plan` is in `BUILT_IN` (`agent/bot/commands.rs`).
- `/start` in a plan thread: `plan::on_message`, first in `work::thread::message`; anywhere else it reaches the agent.
- The start and open cards are decision cards (`data.planStart`, `data.planOpen`) answered through `respondDecision`,
  which hands them to `plan::start::answer`. `data.ours` marks them as
  [the host's own words](../../guides/localization.md#what-the-computer-says).

## Wire

Additive; `hello.planThreads: true` on a host that has it.

- `work[]` and `olderThreads` rows: `kind: "plan"` (absent for work), `planDoc: {version, title, savedAt}` (absent
  until saved), `fromPlan: {task, version}` on a working task, `started: [task id]`, `hold: "sandbox"` (always
  since 2.64.0; `mode`, `gate` or `copy` before; every client names the sandbox only on this word), `folder` (the user's, on a copy), `startCard: true` (while its card is open) and `planOpen: true` (its turn ended
  and no work started from it yet, with no card open: a row reads `needsYou` or `planOpen`, never both; `plan::row_fields` leaves `planOpen` out when the row's status is `needsYou`) on a plan.
- Bots: `planUnavailable: {reason, text}` on a bot's own chat where plan mode isn't available (absent or `null`
  where it is): `reason` one of `agent`, `computer`, `temp_folder`, `agent_folder`, `data_folder` (an app keeps one it doesn't
  know), `text` the host's sentence to show.
- `readPlan {botId, taskId, version?}` → `{version, title, text, savedAt, versions: [{version, title, savedAt}]}`.
- Entries: `Plan saved` (`notice`, `data.planDoc: {version, title}`), the start card (`data.planStart: {version,
  parts}`), `Working · … started` (`data.planWork: [task id]`), the chat's notices (`data.planThread: {id, title}`),
  the lead's ask (`data.planOpen`), and the first message's `data.planContext`.

## Analytics

Host events (no content), listed in [analytics events](../../reference/analytics-events.md):

| Event | Properties |
| --- | --- |
| `plan_opened` | `via` (`command`, `bot`), `agent`, `hold` (`sandbox`), `snapshot` (lines carried) |
| `plan_open_refused` | `reason` (`group`, `not_a_bot`, `limit`, `ceiling`, `not_lead`, `invalid`, `copy`: the throwaway copy of its folder couldn't be made, `unavailable`: plan mode isn't available there) |
| `plan_unavailable` | host: `reason` (as `planUnavailable`), `agent`, `at` (`open`, `turn`, `switch`); iOS, Android, desktop, terminal: `reason`, `at` (`menu`: the + menu, `command`: the `/` list or a bare `/plan`) |
| `plan_saved` | `version`, `size` (`small`, `medium`, `large`), `agent` |
| `plan_work_proposed` | `version`, `parts` |
| `plan_work_answered` | `outcome` (`started`, `not_yet`, `changes`, `superseded`, `stopped`; `restart` before 2.65.0) |
| `plan_work_started` | `via` (`card`, `command`), `threads`, `version` |
| `plan_viewed` (iOS, Android, desktop) | `version` |
| `plan_link_opened` (iOS, Android) | `to` (`working`, `plan`), `stacked` |
| `plan_notice_opened` (desktop) | `panel` (`false`: the plan thread is gone, so nothing opened) |
| `plan_tab_opened` (desktop) | `outcome` (`shown`, `no_tab`: the panel had no tab for it) |

`work_added` and `work_finished` gain `kind` (`plan` / `work`) and `fromPlan`; a plan's `work_finished` carries
`planOpen: true` when no work started from it (it stays open). `kind: plan`, `outcome: done` without `planOpen` from
versions before the fix is the bug of a plan thread moving to Done before it was started.

## Compatibility

All additions; `minApp` doesn't move.

- An app from before sees a plan thread as a thread the user started; its start card is an ordinary decision card it
  can answer. It doesn't show the plan, the links, the Plans label or the clipboard on a plan's row. A typed `/plan …` still works.
- A new app on an older host: no `hello.planThreads`, so no `/plan` row or + menu item. An older host sends no
  `planUnavailable`, so Plan shows as available and the host's own answer applies. Its plans may be held without the
  sandbox (`hold`), so the read-only line then says nothing of one.
- An app from before on this host shows Plan everywhere; where plan mode is unavailable the host refuses the `/plan`
  with why, in the chat.
- `Task::kind` defaults to `work`, so stored boxes read as before.
