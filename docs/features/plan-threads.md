---
description: Read before you change plan threads (`/plan`), how one opens, shows, ends or becomes work, or what the bot may do with one.
---
# Plan threads

A plan thread is a thread where the bot plans a piece of work with the user before anyone does it. It has a session and
a page of its own, only reads, keeps its plan in the host, and becomes work only on the user's yes. `/side` is something
else: one answer, as a notice in the chat ([commands](marketplace.md#commands)).

Read next: [what holds it read only](plan-threads/read-only.md) (its tools, the sandbox, where plan mode is unavailable, a
project in a temporary folder) and [the host's side](plan-threads/host.md) (what is stored, the working thread, wire,
events, older apps and hosts). What was decided, and why: [the plan](../archive/plan-threads.md).

Code: `host/src/chat/work/plan/` (`mod.rs` opening, availability and rows, `tools.rs`, `start.rs`, `copy.rs`,
`prompts.rs`), `host/src/store/plans.rs`, `host/src/sandbox/` (the OS sandbox and where plan mode is unavailable);
e2e in `host/tests/work_e2e.rs` (`PLAN_TOPIC`, `sandboxed_host`).

## Contents

- [Opening one](#opening-one)
- [The plan thread](#the-plan-thread)
- [Turning it into work](#turning-it-into-work)
- [Seats, dispatch and status](#seats-dispatch-and-status)
- [The bot's chat and its plan threads](#the-bots-chat-and-its-plan-threads)
- [In the apps](#in-the-apps)
- [Notifications](#notifications)
- [Known limits](#known-limits)

## Opening one

- **`/plan <topic>`** in a bot's own chat (not a group, not a thread). Like `/side`, the host reads it as it saves the
  message: the message is `sent` at once, never queued behind the bot's turn, and never reaches the bot's agent. A
  notice under it says `Planning · <topic>` and opens the plan thread. A bare `/plan` from the slash list fills in
  `/plan `; sent bare, a notice says to write what to plan.
- **The + menu** (iPhone and Android composer: Camera, Photos, Files, Paste, then **Plan**, `list.bullet.clipboard`)
  fills in `/plan ` in the box. On the desktop and the terminal the slash list has it.
- **The lead bot asks**: when it judges a piece of work needs a plan first, `open_plan` posts a card in its chat
  (**Open plan thread** / **Not now**). Only the yes opens the plan thread, with the same `Planning · <title>` notice;
  Not now ends the card and nothing opens. The card alerts as one that needs the user. Only the lead bot lists the tool.

A plan thread opened from the chat starts with the chat's last messages (the `/side` snapshot, and the message a
`/plan` replies to), shown in the thread as one folded **From the chat** block (the first user message's
`data.planContext`). The agent's first turn starts at once: it reads, then writes a first plan with `save_plan` and
asks what it needs.

## The plan thread

The thread page as it is, with:

- **The plan**, once one is saved: a `doc.text` button, `v3` at the end of the thread's status on the desktop and
  `Plan v3` over the message box on the phones ([one of its pills](work.md#a-threads-header)). It opens the latest plan as rendered
  Markdown (iPhone `.codyncSheet`, Android sheet, a tab of the desktop's side panel, an overlay on the terminal's
  `P`), with the earlier versions in a version menu. Each save also leaves one compact row in the thread,
  `Plan saved · v3 · <title>`, which opens that version.
- **A read-only line** under the title: `Planning · read only`; a tap says the OS sandbox holds it (and, on a copy,
  which folder it plans for), only where the row says `hold: "sandbox"`. From a host before 2.64.0, which also held
  plans by `mode`, `gate` or `copy` or named no hold, the line stands alone and claims no sandbox.
- **Cards stay in the plan thread.** Its choice cards (`request_decision`, the start card) are entries of the plan
  thread's own transcript, never posted in the bot's chat (`BotConfig::cards_in_chat` is false for a plan thread). A
  pending card the thread waits on is drawn last (the agent may go on after `request_decision`), so the card to
  answer is at the bottom, by the message box: every client's thread transcript builder does it (`waitingCard`, the
  TUI's `waiting_card`), as for a task's card from the bot's chat. A typed message in the thread, or own words on
  the card's **Something else** row, answers or ends the open one. Its agent's permission requests are cards there too, as any
  thread's.
- **Its links**: once work started from it, a `Working · <title>` line per working thread, which opens it. The working
  thread's page shows `From plan · <title> · v3`, which opens the plan thread. On the phones a link opens its thread
  over the one it is on, so Back returns there; on the desktop it opens as a tab of the panel
  ([threads open beside the user](../design/ui-conventions.md#threads-open-beside-the-user)).

## Turning it into work

1. The agent judges the plan ready and calls `propose_start_work` (the prompt says when: the plan is saved, the user's
   questions are answered, or the user said to start). It must have saved a plan first.
2. A card in the plan thread: **Start working on this plan?** with the plan's title and version and **Start working**
   / **Not yet**; with parts, **Start N threads** / **Start as one thread** / **Not yet**. While it is open the plan
   row reads `needsYou` and the user is notified.
3. **Start working**: the host makes the working thread from the plan as saved at that version
   ([how](plan-threads/host.md#making-the-working-thread)). The plan
   thread gets `Working · <title> started`, the chat gets `Working from plan · <title>`, and the card reads answered.
4. **Not yet**: the card ends and nothing starts. The agent hears nothing until the user writes again (the card's
   answer is in the transcript it reads back).
5. **The user asks for changes instead**: their typed message ends the card and is the agent's next message; it
   revises, saves a new version, and proposes again. A `save_plan` while a card is open also ends it: the card names a
   version, and a yes never starts an older plan than the one shown.
6. **`/start`** typed in a plan thread is a host command: it ends an open card and starts work from the latest saved
   version right away (nothing saved: a notice says so). A word in a message never starts work by itself.

The agent never makes a working thread: `propose_start_work` only shows a card, and the only paths that create work are
the card's press (`respondDecision`, or the option typed) and `/start`, both the user's.

## Seats, dispatch and status

- A plan task never takes a seat and never waits for one, whoever opened it (`seat: false` on the wire, which lists it
  under **Threads**, apart from the seated ones with an info button, on the bot's Details in every app, [work](work.md#in-the-apps)), as a thread
  the user started.
- At most **3 plan threads working at once per bot** (`PLAN_LIMIT`): a further one the user opens waits
  (`plan::held` in `dispatch::standings`), and `open_plan` past it is refused.
- Its status is the task's as today, with `needsYou` while its start card or a `request_decision` card is open (`tasks::asks_user` counts a plan resting between turns). **It stays open until work starts
  from it**: a turn that ends with no working thread started from it (`started` empty) ends as `done` in the box but
  the plan is open (`plan::is_open`): it lists with the live tasks (`tasks::shown`), never leaves the box by age
  (`age`), and its row carries `planOpen: true`, so every client keeps it in the upper Threads block with a
  `Planning` line, never under Recent or Done. Once work started from it, or it failed or was stopped, it ends like
  any thread. It never reports to the bot's chat
  (`work::mark` is none for it).
- It never gets a worktree (`place: here`, forced): the working thread gets the bot's worktree choice.
- Kept like threads (`threadKeepDays`); the archive's cleanup skips a plan while a task it started still exists, and
  deleting a plan removes its copy.

## The bot's chat and its plan threads

A plan thread opens from the bot's chat (`/plan`, or the bot's `open_plan`), so it is that chat's thread as well as
the user's: `Task::seen_by_bot` lets the bot's work tools reach it, where every other thread the user started stays
theirs (`users`).

- `work_status` lists it, with `kind: "plan"`, `planVersion` and `workStarted` on its row; an open plan
  (`plan::is_open`: its turn ended, no work started from it) reads `status: "open"`, not done. `recall_task` finds
  it. The box summary in the bot's instructions counts only seated work and names the open plan threads on a line of
  their own (`plan::summary_line`).
- `update_task` passes words on to it, whether it works or its turn ended ([new words](work/updates.md)): a message in its
  transcript marked `from: host`, `relay` (every client quotes it as what the thread was told). The plan thread hears
  them with its own line (`prompts::relayed(text, Kind::Plan)`): take them into account, go on planning, save again if the
  plan changes; never "your report". The call's note says it plans on and never reports. `send_message` to
  `thread:<taskId>` asks its fork instead, which reads as the thread does and answers (`IN_PLAN_SIDE`). A text that starts with
  `/<skill>` reaches its agent as a message the host wrote does (`market::Words::Written`): the skill is picked.
- `steer_task` may only `stop` it (no seat to move to, no brief to replace); anything else is refused with that
  reason. Stop, the bot's or the user's `stopWork` naming it, ends an open plan too, though it reads done between
  turns, and closes its open start card (`plan_work_answered` `stopped`), so nothing starts from it; one the bot
  stops stays news to the user (unread). Stopping everything (a call's stop, `stopWork` with no task) leaves open
  plans alone. Only the user starts work from its plan.
- Analytics: the bot's `work_steered` carries `kind` (`work`, `plan`), and `refused` when a plan thread is steered any
  other way. An open plan stopped later sends no second `work_finished`.

## In the apps

Every client gets the same pieces; layout follows each platform.

| | iPhone | Android | Desktop | Terminal |
| --- | --- | --- | --- | --- |
| Open from the chat | `/plan` slash row; **Plan** in the composer's + menu | slash row; + menu | slash list | `/plan` |
| Where plans list | in their group of the thread list, under a small **Plans** label above its other threads | same | same, in the sidebar thread list | no Threads list: live and open plans (`Planning`) with their bot's threads on the `E` page, which lists a bot whose only work is an open plan |
| The plan | pill over the message box → sheet with a version menu | same | button in the thread's status → side panel tab | `P` overlay |
| Start card | the decision card, in the thread | same | same | the thread's card keys |
| Links, read-only line | under the title, tap opens / explains | same | same | in the heading |

A plan lists where the list's grouping puts it, with no section of its own: grouped by bot under its bot, by folder
under the folder it works in (in its bot's own folder, under Recent), by computer under its computer. Inside a group
its plans come first, above the group's other threads, under a small **Plans** label (none in a group without plans) that folds on a tap, a chevron, kept per group on the device with the group's own fold (`plans/<group key>`); in a
flat part (Recent, a status group, no grouping) a plan keeps its normal place and its row carries a clipboard
(`list.bullet.clipboard`) that says it is a plan. A plan whose start card or question card is open lists under Needs you until it is
answered. On a bot's Details an open plan (working, or ended with no work started from it: `planOpen`)
lists under **Threads**, apart from the seated ones with an info button (`seat: false`), on every client, the terminal's included. Every entry point shows only with `hello.planThreads`. The chat's `Planning · …` and `Working from plan · …` notices
open the plan thread on every client, without leaving the chat: the desktop opens it as a tab of the panel beside the
conversation, the iPhone pushes its thread page over the chat, Android
opens it in the bot's details sheet and the terminal opens its thread sheet. On the desktop that thread's tab opens its
plan (its `v<n>` button, a `Plan saved` row) as one more tab of the same panel, named by the thread with the plan's
symbol: the bot's panel has no Plan view of its own.

## Notifications

A plan thread notifies like a thread the user started (`origin: "user"`, its dot, `needsYou` while its start card is
open). Starting work notifies nothing extra; the working thread's report alerts through the bot's reply.

## Known limits

- No plan mode on Windows while the host runs outside the signed-in session (a service, SSH), nor on Linux without
  bubblewrap or Landlock 3, nor for the agents on the gaps list.
- The sandbox limits files, not what the agent can reach: loopback servers, Unix sockets and the network stay open
  ([Codync sandbox](codync-sandbox.md)).
- A git copy has no untracked files.
