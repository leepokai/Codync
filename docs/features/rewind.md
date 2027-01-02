---
description: Read before you change taking a chat back to an earlier message, or stopping a turn with double Esc.
---

# Rewind

The user takes a chat back to one of their own messages: that message and everything after it leave the chat, its
text goes back to the message box, and the bot goes on from there. Double Esc, the desktop and terminal shortcut that
stops a running turn, is described at the end.

## Contents

- [Scope](#scope)
- [What the host does (`agent/bot/rewind.rs`)](#what-the-host-does-agentbotrewindrs)
- [Clients](#clients)
- [Up after a Stop](#up-after-a-stop)
- [Double Esc](#double-esc)

## Scope

- A bot's own chat, and the thread of a task the user may write to (their own threads and the bot's tasks: `talk`).
- Not a group chat, a bot's chats in groups, or a read-only thread (a routine's run): the API
  refuses them (`api/bots.rs`, `rewind` / `rewindPoint`, a thread named by `botId` + `taskId` as for `steer`).
  A thread whose task ended has no actor running: it is started for the rewind and stopped again after
  (`work::wake` / `work::rest`), unless a message reopened the task meanwhile.
- Only a message of the user's own that went out (`kind: user`, not `from: host`, not removed, not queued, sending or
  failed). A stopped turn's message (`cancelled`) can be rewound to.

## What the host does (`agent/bot/rewind.rs`)

1. `Cmd::Rewind` checks the message. A running turn is stopped (`cancel_turn`), as is a compaction
   [beside the chat's work](context-and-memory/compact-beside-work.md); the rewind waits in `rewinding` and
   runs from `next_in_queue` once that has ended, so nothing it writes as it ends is left behind. A second
   rewind before that replaces the first (which fails with `superseded`). With no turn running, `cancel_turn` ends
   what the agent would go on with towards a goal in the session left
   ([after a Stop](chat-messages/own-turns.md#after-a-stop)).
2. `Store::rewind_entries` marks every entry of the chat from that `seq` on, except those of an earlier `turn` (a
   message queued while the turn before ran is stored before that turn's later steps and reply, which stay; the host's
   turn-0 messages after a sign-in go), `removed: true, rewound: true` in one
   transaction, each with a new `rev`, and `Hub::rewind_entries` emits them under the emit lock. Clients already hide
   `removed` entries (the `unqueue` tombstone), so sync needs no new event and older apps hide them too; every host
   read of the chat (`history`, recaps, dreaming, search, Library) skips them. That transaction also deletes what was
   [kept whole](context-and-memory/whole-step-texts.md#where-and-how-long) of the steps taken back.
3. Queued messages after the point leave the actor's queue; an open choice card among them is let go. Messages
   waiting to go out again once a limit resets are withdrawn (`fallback::resend::withdraw`): the resend is let go
   when none of its messages or notices remain, saved and armed again without the removed ones otherwise. A thread's
   waiting card in the chat goes too, and the thread isn't left waiting on it (`tell_threads_cards_taken_back`): a
   choice card stops waiting (`Cmd::CardsTakenBack`) and its thread is told that no answer comes, at once or when the
   turn that still runs ends, and goes on without one (`work::settle`, `question_taken_back`); an approval's call is
   refused, or dismissed when its card offers no refusal, so its turn goes on without it; and the message a sign-in or
   folder trust card held goes out again, so its agent goes on or asks on a new card.
4. The session goes: `forget_session`, every parked fallback session (`drop_parked`, which unlike `newSession` keeps
   the chat's start mark), the compaction handoff, then a handoff owed with `Change::Rewind` (`owe_rewind`). The next
   message opens a new session whose first prompt carries the recap.
5. With `folder`, the bot's folder goes back (below). The reply is `{text, removed, folder}`; the client puts `text`
   in that chat's or thread's draft, with an unsent draft kept after it (every client).

### The new session's recap

No agent truncates a session over ACP: there is no truncate method, `session/fork` copies a whole session, and
Claude's adapter's `resumeSessionAt` needs Claude's own message UUIDs, which ACP never gives. So **every agent** gets
the same path: a fresh session told the chat up to the point (`carry::Recap` with `Change::Rewind`). It is the
handoff recap without the old session's summary (that holds what was taken back), sized to at most 4,000 tokens
(`carry::rewind_room`, 12 KB, or a tenth of the agent's window when smaller): the latest messages in full and the
user's earlier ones shortened, plus the open plan and the ledger of tool calls still in the chat, and a pointer to
`search_history` for the rest. A long chat's rewind recap is therefore about 12 KB at most (plus the plan and ledger),
however long the chat.

### The bot's folder

When a turn of the bot's own chat starts in its own folder, `versions::before` saves the folder and returns the
commit it is then at; `note_version` keeps it per user message of the turn (`kv` `version.<bot>.<entry>`, deleted with
the bot). `rewindPoint` says whether a message has one, and the dialog offers **Rewind with folder** only then.
`versions::restore` saves the folder as it is now ("Before rewind: …"), restores that commit's tree
(`git restore --source --staged --worktree`, which also deletes files added since; `uploads/` and ignored files stay),
and saves the result ("Rewound to: …"). Turns from before this change, turns that worked in a project folder,
threads, and turns whose before-save failed, left out an edit of a tracked file git couldn't read, or took longer than
the wait have no version, so only the conversation
goes back. Project folders are never touched.

### What stays

Messages already delivered to other bots, tasks and routines started since (running tasks keep running and still
report into the chat), artifacts, files sent, dev servers, memory dreaming already took in, and any change outside the
bot's own folder. The confirm dialog says so in one line.

## Clients

- Desktop: **Rewind to here** (`clock.arrow.circlepath`) beside Reply in a user message's hover actions and in its
  right-click menu; in a thread, beside the message on hover and in its menu. `RewindDialog.tsx` asks, with **Rewind**
  and, when offered, **Rewind with folder**. Shown once the host answered with a version this app works with (`store.hostSupported`); its `minHost` (2.58.1) is past 2.57.2, the first host with `rewind`.
- iPhone / Android: **Rewind to here** in the message's long-press menu (`.contextActions` / `contextActions`), the same
  dialog (`RewindDialog.swift`, `Rewind.kt`). The composer shows a draft put back from elsewhere.
- Terminal: pick a message (`v`) in a bot's own chat, then `z`; Enter rewinds the chat, `f` the folder too
  (`tui/app/rewind.rs`, gated on the host version; a group says it can't). Not in the terminal's thread view, which
  has no message picking to point at one of the user's messages; a thread is rewound from the desktop or a phone.
- Analytics: `chat_rewound` from the host with `outcome`, `folder`, `removed`, `stopped`, `thread`.

## Up after a Stop

Right after a Stop, ↑ in the empty message box of a bot's own chat brings back the message the Stop interrupted, as
↑ brings back a queued message ([composer](../guides/composer.md)), so it can be changed and sent again.

- When: no turn runs, the chat's newest entry (by `seq`) is that Stop's "Stopped." notice (`stopReason: cancelled`),
  and no message is queued (a queued one comes back first, as before). Anything after the notice, a new message or a
  task's report, ends it; a turn that ended on its own never qualifies, so a message answered in full never comes
  back. No time limit.
- What the host does (`recallStopped`, `Actor::recall_stopped`): it finds the messages the stopped turn was given (the
  actor's `turn_entries`, so a batch comes back whole, also one Send now moved ahead) and rewinds from the earliest
  stored of them, down to their lowest turn, without the folder. A turn the
  user's messages didn't start (a compaction, a routine) has none, and neither has an older Stop's notice once the
  messages after it were taken back. The stopped message, the partial reply and tool
  steps of that turn, the queued messages the Stop dropped (*Not sent — stopped*) and the notice leave the chat; the
  session goes and the next message opens a new one with the recap, as any rewind. The answer is `recallQueued`'s
  (`{text, attachments, replyTo?, pasted?}`): the words of every message taken back, oldest first and a blank line
  apart, their files, the first one's quote and what was pasted. Otherwise `{refused: "gone"}`.
- **What changed stays**: files the agent edited before the Stop are not put back (the folder is never touched); use
  **Rewind with folder** for that.
- Clients: desktop (`store.recallStopped`, `stopNotice` in `shared/recall.ts`) and the terminal chat
  (`recalls_stopped` / `recall_stopped` in `tui/app/queue.rs`; otherwise ↑ in an empty box scrolls), both gated on a
  2.63.0 host. Not in threads: a thread's Stop ends its task, so ↑ there only recalls queued messages. Not on the
  iPhone or Android, which have no ↑ key.
- Analytics: `chat_rewound` with `via: up_after_stop`, `messages` (the user's messages taken back), `draftMerged`, and
  `reason: not_stopped` when nothing qualified.

## Double Esc

In the desktop chat and thread view and in the terminal chat (not its thread view, where Esc closes the view),
Esc twice within 500 ms while a turn runs stops it, as
the stop button (or `s`) does; in a thread it stops the task without its confirm dialog. A single Esc keeps its
meaning: an Esc a menu, dialog, the quote or the message box used (`defaultPrevented`, or stopped by an overlay) is not
counted (`double-esc.ts`, `tui/app/double_esc.rs`). With a thread open beside its bot's chat, only the innermost
view with a turn running stops. `stop` / `stopWork` carry `via: "doubleEsc"`, reported as
`turn_stopped` / `work_steered` `via: double_esc`. Phones have no Esc.
