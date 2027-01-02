---
description: Read when changing the page a thread starts from on iPhone or Android (how it looks, its choices over and in its box, what it opens with and what it sends), or what the desktop's opens with.
---

# A new thread on the phones

The Threads tab's page while a new thread stands in it ([when that is](phone-navigation.md#threads)). It is a chat nothing
was said in yet, under the drawer's button alone, or under nothing in a [wide window](phone-navigation.md#a-wide-window).

- **In the middle** who it is with: the bot's avatar (72 points; without a bot the agent's logo, 56) and **New thread
  with &lt;bot or agent&gt;** (title2, semibold). It shows whole, 8 clear of the bar and of the pills, or not at all:
  where a small phone's keyboard, a long message or large text leaves it less room, it fades out until the room is
  back. VoiceOver and TalkBack then find its words in the page's bar, since without a bot no pill says the agent's name.
- **At the bottom** the chat's composer: "What should it work on?", text only (no files, dictation or commands),
  [one row at rest and two while it is written in](../../guides/composer/phone-box.md). The second has the model beside Send: a
  chat's own button, which shortens a long name as that does.
- **Over the composer** two glass pills (`BoxPillRow`), who and where, which scroll sideways where they don't fit. They come as the box
  is written in and go with the keyboard, but stay while words wait in it, so nobody sends without seeing the folder. The model
  is hidden then, as in a chat. With the box empty and at rest the middle of the page says who it is with.

Code: `NewThreadView` and `NewThreadPills` on iPhone, `NewThread.kt` and `NewThreadPills.kt` on Android; the rules both
follow are in `NewThreadChoice` (CodyncKit, Android's `core`).

## The three choices

| Choice | What its menu has |
| --- | --- |
| **Choose a bot**: who it is with | The bots that can start one, under their computer's name once they are on several. Then **No bot**, where a computer has `threadsWithoutBot`. |
| **Workspace**: where it works. A folder's symbol (the network's, for one on another computer), the folder, and a branch when it gets a worktree | Without a bot, first the computers that can start one, where there is another than its own (which may have gone away). The folders: with a bot its projects, its default first, and its own; without one **Own folder**, a folder of its own (on an older host the home folder). **Browse other folders**: the `FolderPicker`, with the computer's recent folders and, with a bot, its other computers. In a git project of the bot, or in a folder on another computer, **Here** or **New worktree** (`hello.threadPlace`). In such a project **Side by side** stands first where that is the bot's worktree mode. |
| **Model**, in the box: what it runs on | The model panel. Without a bot, every agent ready on that computer, and the mode. With one, the models of the agent and login its threads start on (with Thread settings on, its threads' agent); the bot's own setup stays. |

With a bot the permissions are picked on the desktop only. Known limit: the iPhone's menu shows three lines of **Side by
side**'s explanation, so its end is cut at the largest text size before the accessibility ones.

## What it opens with

**As the last thread started on this phone was**, so one can be sent without choosing: the bot, the folder, the place and
the model picked. It is kept for each account once the computer took the thread (`lastNewThread`).

- Where that can't start any more (the bot is gone, its computer is off): **No bot** on the first shown computer that is
  online and has an agent ready, else the lead bot, else the first (the desktop's `ThreadDetail`).
- **What is as the bot has it is the bot's to say.** Picking the bot's default folder, its worktree mode's place or its
  threads' model keeps nothing, so a change of the bot's reaches the next thread. A model picked holds only while the
  bot's threads start on the agent and login it was picked on.
- Without a bot the agent, login, model and mode are the computer's to remember: `lastPlainThread`
  ([the last choice](../../features/work.md#threads-without-a-bot)).
- **With words in the box it stays with whom it showed** as they were typed, also when that computer goes away, and with
  what was picked for it (`newThread`; without a bot the agent, login, model and mode too) until it is sent or left
  without a word, with the app closed too. Picking a bot on another computer takes the words along; what was written for
  that computer waits on this one.

## What it sends

`startThread`: with a bot only what was picked (`{cwd?, remote?, place?, model?}`), without one its whole `setup` (agent,
login, folder, model with its settings, and mode). The send button is a spinner meanwhile (greyed on Android), and the
three choices are off and faint: the thread goes as it was sent. Words typed once the computer has the message are the
next thread's ([each phone's box](../../features/work/in-the-apps.md#a-threads-page)). The thread takes the page's place
as soon as it runs, or after 10 seconds as one that waits behind others, which its status says. A failure shows under the
box in danger ink and keeps the text.

## On the desktop

The desktop's page (`ThreadStart.tsx`) has its choices in the box's row, and the header's `+` opens it by the same rules: as
the last thread started on that desktop was, else with **No bot**, else with the lead bot. Kept on the device as `lastNewThread`
(`lib/prefs.ts`), by `keptSetup` and `openedSetup` (`views/chat/thread-folders.ts`).

- A bot picked in its menu, or by a group's `+`, starts as it is set up, as on the phones. Each `+` opens the page anew, also over
  one that is open with that very bot (what is in the box stays); in the menu, the bot it is with already changes nothing.
- While a thread is on its way (`BotStore.startingThreads`), every `+` leaves its page as it was sent, with Send off: it shows the
  thread once the computer answers, or why it didn't start (the app says so where that page was left, for another bot's or
  another page). What was typed or attached meanwhile waits in the box for the next thread, without what went.
- With a bot it starts on what the bot's threads start on (`threadsAgent`, as on the phones): with Thread settings on, its
  threads' agent, login, model and permissions.
- Permissions picked for a bot's thread, and another agent than that one, were that thread's alone and aren't kept.

**Each device keeps its own**: the choice names a computer, so no one host could keep it for all of them.
