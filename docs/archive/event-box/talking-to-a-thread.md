---
description: Read when you ask why a user can write to a thread, what a message to a working or ended one does, how its page was built on each client, or what no test covered.
---
# The event box: talking to a thread

Part of [the event box](../event-box.md). As planned and built in November 2026; what runs now is in [work](../../features/work.md).

## Contents

- [Stage 11: talking to a thread](#stage-11-talking-to-a-thread)
- [As built (host and terminal, stage 11)](#as-built-host-and-terminal-stage-11)
- [As built (iPhone, Android and desktop, stage 11)](#as-built-iphone-android-and-desktop-stage-11)

## Stage 11: talking to a thread

Decided 2026-11-16. Users can write directly to a thread, queue messages and steer work from the Threads panel. Demo of the desktop panel: https://claude.ai/artifact/ETxnJuT8uNLCLqWy6nkK5H.

- **Opening a thread.** A row of the bot's own task opens the thread **in place of** what listed it, not in a dialog:
  on the desktop the inspector's panel slides to the thread (a back button returns to Details; the chat stays beside
  it); on iPhone and Android the row pushes a thread page inside the details sheet; in the terminal the transcript
  page gains a composer. The Work view of all bots opens the same thread view.
- **Its header.** Title, status and elapsed time, where it works (the folder, or the branch when it has a worktree:
  the folder symbol or the branch symbol before it), and one Stop button. What it was told (the brief) is first in
  the transcript, folded.
- **Writing to it.** A composer like the chat's (text; files and voice are not in this stage). While the thread's
  turn runs, a message waits in its queue and shows Send now and Remove, exactly as in the chat; Send now steers the
  running turn where the agent can, else stops it for the message. With no turn running the message starts one.
- **After it ended.** A done, failed or stopped task of the bot's own whose thread still exists ([kept](../../features/work.md#older-threads) until the user's Delete old threads)
  takes messages too: the first one reopens the task (`working` again, back under Threads, counted against Threads at
  once even past the ceiling, since the user asked), in the same session where the agent can resume it, else in a new
  one told what was done.
- **The bot hears of it.** The task's report to the bot ends with what the user told the thread in between (their
  words, shortened), so the chat's account of the work stays whole. A reopened task reports again when it ends.
- **Read-only threads.** A routine's run and another bot's request can be read and stopped, not written to: their
  result has an owner already. The composer is absent there, with one quiet line saying why.
- **Wording.** A waiting task held back by usage reads `Waiting: {agent} usage near limit` (Built,
  2026-11-30, with Start anyway and the Slow down near usage limit switch).

**Where it works, shown** (decided 2026-11-16, review page https://claude.ai/artifact/AeeXyBAeQFpSB4MR1wSnhd):

- Every row of a task a thread has (Threads, and Recent while its thread is kept) has one more quiet line on iPhone,
  Android and desktop: the folder symbol and the folder (home as `~`) when the thread works in the bot's folder,
  the branch symbol and the branch when it works in a worktree of its own. The row's line copies nothing: the row
  is one button that opens the thread (the desktop shows the full path on hover). The terminal's rows don't have
  the line.
- The thread's header repeats the line, and there a click or tap copies the full path (`Copy path`; the line reads
  `Path copied` for a moment). The terminal's heading shows it and copies nothing.
- Settings > Workspace says under the folder whether it is a git repository: `Git repository`, `Not a git
  repository`, or `Git isn't installed on this computer`, with one information button (`info.circle`, `About
  working folders and git`) that opens the manual's page on working folders and git
  (https://codync.dev/docs/working-folders: what threads working at once do with and without git, and how to install
  git on macOS, Linux and Windows). The terminal has the words in dim text and no button. Only for a bot whose host
  sends `threadWorktrees`, and for the folder the host has saved. `Worktree per thread` stays where it is for a
  repository.
- The host says which of the three it is (`bot.gitRepo`, `bot.gitInstalled`).

Not in this version: a task given to a running thread by the dispatcher (only `after`); priorities the user sets;
preempting without being asked.

## As built (host and terminal, stage 11)

What is built is in [work](../../features/work.md#talking-to-a-thread); where it settles or
differs from the text above:

- **API**: no new method. `send`, `steer` and `unqueue` take `taskId` beside `botId`: the message is for the thread
  that has or had that task of that bot, and a thread's own id as `botId` is refused. `send` answers `{entry,
  reopened, queued}`. The thread's messages are user entries of the thread's transcript (`threadEntries`, `threadEntry`),
  with the chat's `status` (`queued`, `sent`, `cancelled`, `failed`) and `removed`; what the host told the thread has
  `from: "host"`.
- **Wire**: `work[].talk` (the bot's own task whose thread bot exists) and `work[].folder` (where its thread works: the
  thread's own folder, which is the worktree's for one in a worktree; the bot's `cwd` alone would be wrong once the
  bot's folder changed, and `worktree.path` is the worktree's top, not where the thread is in it). A worktree removed
  with nothing in it names no folder: the thread bot's row still points into the deleted checkout (`tasks::folder_of`).
- **One report, not two.** A message that waits while the task's turn ends doesn't let the task end: it stays
  `working` through the message's turn, whose last message is the result and the one report. Only a message to an
  task that already ended reopens it and makes it report again.
- **Send now** on an agent that can't take a message into its turn stops that turn; the task isn't `stopped` by
  it, since the message's turn follows, and the thread gets no `Stopped.` line: drawn under the user's message, it
  read as if their message was stopped (e2e). A Stop meanwhile, or a Remove that leaves nothing waiting, keeps it.
- **Reopening** uses the thread bot's saved session as a restart does: `session/load` or `session/resume` where the
  agent has one, else a new session told the task, the user's words and notes and what it reported. The thread's
  agent process is started again either way (it stopped when the task ended).
- **Cut in and replace**: the messages that waited in the thread go with the task as `notes` (the session that
  starts it again reads them); the closed thread's entries end `cancelled`. **Stop** drops them.
- **A host restart** fails a waiting message, as in a chat. It is not sent on its own afterwards.
- **Memory**: a thread still only adds, also in a turn the user's message started.
- **A message to an ended task whose thread now works a task that followed it** goes to that session and waits
  behind its turn; the ended task isn't reopened.
- **Analytics**: `work_messaged {outcome, reopened, queued}`, or `{outcome: failed, error}` with the refusal's
  category (`thread::Refused`: `read_only`, `not_started`, `gone`, `unsupported`, else `other`); Send now and Remove
  in a thread are `work_steered` with `how` `sendNow` / `remove` (`by: user`), and the agent-level
  `message_steered` still says what became of a Send now.
- **Wording**: the new key is in the ten catalogs, and all four clients read it. `Waiting for usage`, read by none
  any more, left the catalogs.
- **Terminal**: the transcript page has the composer under the steps. `i` or `↵` gives it the keys (so `q`, `T`,
  `X` type), `↵` sends, `⇧↵` / `^j` is a new line, `esc` gives the keys back. What waits shows over the composer
  as in the chat, with the chat's keys: `S` sends the next one now, `D` takes back the last. The heading has `⎇
  <branch>` or the folder (home as `~`) after the status. Another bot's request has no
  composer and one dim line: `Read only: another bot's request` (a routine's run takes messages as any thread). The composer's
  placeholder is `Message this thread`. What the thread put in the bot's chat (the entries `app::is_shared` names:
  cards, answered or not, a sign-in, files, voice notes, artifacts) shows among the steps where it came as the chat
  draws it (`view::transcript::shared_entry_lines`): a waiting card whole, with its keys, an answered one as its
  decided line, a file or an artifact as the bot's message. The thread's waiting card answers here with the chat's
  keys (`y` / `a` / `n` an approval, `N` denies and gives the keys to the thread's composer to say why, `F1`… a
  choice, `1`–`9` either, `C` its agent's sign-in), the picked one first, else the newest; the chat's other keys on a
  picked message (reply, reactions, copy) stay the chat's, which `↵` opens. `tab` picks the newest of them and goes up,
  `⇧tab` down, `esc` lets go; on a picked file or artifact `o` opens it in the browser and `f` saves it, as in the
  chat; `↵` on a picked one closes the page for the bot's chat at that entry: a card still waiting is at the
  chat's end, and anything else is picked there (an answered card counts as a message for that), which brings it on
  screen. `tab` picks the page's [conversation capsules](../../features/conversations.md#capsule) too, and `↵` on one
  opens the conversation. The page (`view/thread.rs`, `manage/threads.rs`) still opens over Details as before, not
  in its place.
- **Where it works, shown (host, terminal, manual)**: `bot.gitInstalled` (bool, beside `bot.gitRepo`; absent =
  installed) from a cached look for git that never holds a snapshot up, refreshed at most every five minutes, so
  a git installed meanwhile shows after a restart or within that time. The terminal's Settings form has the state
  in dim text under Workspace, for the folder the bot has (not one picked and not saved yet, and nothing from a
  host before worktrees); it has no information button and names no URL. The nine words are in the ten catalogs.
  The manual's page is `/docs/working-folders`, with `#without-git` for the two cases without copies.

## As built (iPhone, Android and desktop, stage 11)

The rules are one set, written three times: `apps/desktop/src/shared/work.ts` (`readOnlyReason`, `whereLine`,
`wherePath`, `gitState`, `threadEntries`), the iPhone's
`CodyncKit/Models/WorkThread.swift` and Android's `core/Work.kt`; whether a thread takes a message is the host's
`talk`, read as it is. Where the three settle or differ from the text above:

- **Opening.** Desktop: the row opens the thread as a tab of the inspector's pane (`DetailsPanel` → `ThreadChat`,
  the chat's own form, as on the Threads page); a thread whose task left the box closes. What follows (one line per
  shared entry) is the terminal's; the desktop and the phones show each shared entry as the chat's own row, answered
  and opened in the thread, with the chat's composer. iPhone: the row pushes `ThreadChatView` inside the details
  sheet (or, from the Threads tab, in that tab's stack) under the system navigation bar (`threadBar` in
  `ThreadChatView.swift`: the system back and edge swipe, the bot, the title over the status line in the middle,
  then the pull request and one capsule trailing: Try again, the plan usage ring and ⋯ (`ThreadMenu`, with Details
  outside the details), a soft scroll-edge blur); Android draws the bot chat's glass `Back` and the same capsule
  (`threadMenuItems`) over a blurred top edge ([a thread's header](../../features/work.md#a-threads-header)). Android pushes `ThreadChat.kt` by the design module's `NavStack`.
- **A row that needs you.** Everywhere (the bot's details, the page of every bot's work, the Threads list or tab) a
  row whose task has a thread opens that thread (a task without one opens the chat at its card): a resend waiting for
  a usage limit's reset needs the user with no card in the chat, so the chat led nowhere. Wherever a
  needs-you thread is open, the card it waits on is the chat's own row there, paged back for when the chat's loaded
  rows don't hold it (desktop `cardOf`, iPhone `card(for:in:)`, Android `holdChat`).
- **Header**: Back, the bot (a thread without a bot: its agent), the title over the status word with its mark and the
  time (and where it works when there is no composer to say it), and `Details` outside the details. Stop is the
  composer's while the thread works (it asks first), or the read-only line's.
- **Transcript**: `What it was told` folded on top (the host's first words to the thread; since 2.65.0 a task the
  bot's own chat handed out has a [capsule](../../features/work.md#whose-words-a-thread-got) there); what the host told
  it later (a task picked up again) is a quiet quote where it happened; the user's messages are the chat's bubbles;
  the thread's final replies (kind `agent` and `final`) are the chat's agent message, read only (Copy; no reactions
  or reply); its steps are no rows, only the working line's while it works. A thread's own transcript holds no
  file or artifact (what it shares goes to the chat), so its replies are text on every client. What the thread put
  in the bot's chat (the entries whose `data.thread.id` is the thread's id: approval and choice cards, answered ones
  too, its agent's sign-in card, files, voice notes, artifact cards) joins the transcript in time order
  (`createdAt`, each side kept in its order, the thread's own first at the same moment) as the chat's own row,
  answered, downloaded and opened in the thread as in the chat (desktop `buildChat`, iPhone `ChatItem.thread`,
  Android `threadChatItems`, the terminal `shared_entry_lines`, above).
- **Composer**: the chat's (`Message this thread`), with its + and file chips where the host takes files
  (`talkFiles`), but on the phones no dictation, commands, reply or call (the desktop's has dictation). Each
  client keeps a draft per task, under the bot's (desktop `<bot>/thread/<task>`, phones `<bot>/task/<task>`), so it
  goes with the bot. Off while the computer is offline.
- **Messages that wait.** Desktop: the bubble stays in the transcript with `Queued`, **Send now** and **Remove**
  under it. iPhone and Android: they leave the transcript for the chat's tray above the composer, with the same
  two buttons. On the desktop a message that never arrived has a **Try again** link under it and Delete in its menu, and one dropped by Stop reads
  `Not sent — stopped`; the phones show the chat's own lines for both.
- **Read-only threads**: no composer and one quiet line, `Read only: another bot's request`, with Stop beside it
  while it runs. A routine's run is not one on a host that lets it take messages (`talk`); an older host's still
  shows `Read only: a routine's run`. An own task whose thread is gone (`talk` false) has neither.
- **Where line.** Every client writes the computer's home (`hello.home`) as `~`, with one rule (`homeRelative`,
  the terminal's `tilde`): at a separator boundary only, `/` or `\`; any other path shows whole and is cut in the
  middle.
- **Git state** in Settings > Workspace as [above](#stage-11-talking-to-a-thread): `GitStateLine.tsx`,
  `GitStateRow.swift`, `GitLine` in `BotSettingsForm.kt`. The button reports `link_opened` with `link: docs`.
- **Analytics**: screen `thread` is the thread view; the rest is the host's (`work_messaged`, `work_steered`). The
  tap on a shared line is navigation and reports nothing of its own.

**What no test covers.** The desktop's Playwright spec (`e2e/work.spec.ts`) and the phones' Maestro flow
(`apps/maestro/tasks.yaml`) walk opening a thread from its row, writing to a working thread (the message waits,
Send now and Remove show) and, on the desktop, reopening a done task, a card's line in an open thread that shows
the card in the chat and turns `Answered` once it is answered there, and writing to a routine's run. Neither
has a step for: copying the path from the header, the git state line and its button, Escape, Resend of a failed
message, a shared line on the phones, or a Windows path in the where line.
Whether a real iPhone, a real Android phone, and the desktop on Linux and Windows were looked at is not recorded
here.
