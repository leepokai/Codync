# Group chats and replies

Both features live in the host. Every client (iPhone, Android, desktop, terminal) calls the same
methods and renders the same data: none of them routes messages, parses mentions or builds
quotes itself. A group can have bots of the user's other computers too:
[groups across computers](groups-across-computers.md).

## Words

- **Chat**: a bot's (or group's) one endless conversation.
- **Reply**: a user message that answers an earlier message of the same chat (the user's own
  or a bot's final reply). It stays in the chat, in time order, and carries a quote of the
  message it answers, or of the part of it the user selected.
- **Group**: a roster row (`kind: "group"`) holding several bots and the user. It has a
  transcript but no agent, folder or harness of its own.
- **Lane**: where a turn talks: a bot's own chat or a group's. `host/src/store/model.rs` `Lane`.

## Data (all over the existing sync: `bot` and `entry` events)

- Bot: `kind` (`agent` | `group`), `members` (group: one or more distinct agent bot IDs on the
  same computer; no nested groups), `remoteMembers` (its bots of the user's other computers, which the apps
  offer where the host says `hello.groupsAcross`:
  [groups across computers](../features/groups-across-computers.md)), `workingChat` (where the running turn talks; a member's turns there run in its chat in the group, so they
  show on the group, not on the member). A group's
  `status` / `activity` are its busy members' (`"Alice: Writing a reply…"`, or all their names); its `lastMessage`
  names who spoke (`"Alice: …"`).
- Entry: `data.author` (the bot that wrote it; every agent-made entry has one); on a reply,
  `data.replyTo = {id, author, text}`: the answered message, who wrote it (`"user"` or a bot
  id) and its text (or its files' names when it has none), at most 500 bytes. The host builds
  it from `send`'s `replyTo` (`host/src/chat/replies.rs`), and for a bot's message from
  `send_message`'s `quote` or `send_file`'s `reply_to` ([bots quote too](#bots-quote-too)).
- Read state: one per chat (`read_rev`). A bot's `unread` counts final replies newer than
  it, plus every permission card still pending, read or not; `waiting` says how many of those are
  cards. The roster shows neither number but the bot's `dot` (amber while a card waits, else white while
  something is unread: [notification dots](../design/notification-dots.md)). A reacted-to message doesn't
  count again.
- The `events` catch-up carries each chat's recent entries; `history` pages older ones.

## Methods (`POST /api/<method>`, same on the E2E channel)

| Method | Body | Notes |
|---|---|---|
| `send` | `botId, text, clientNonce, replyTo?` | `botId` is a bot or a group. `replyTo`: the id of a user message or final reply in that chat; anything else is refused. Works in the relay mailbox too. |
| `createBot` | `{kind:"group", name, description?, members}` | Returns the existing group when these exact bots already share one. |
| `updateBot` | `{id, name?, members?, pinned?, hidden?, section?}` | A group can't become a bot or the reverse. `section`: a name, or `null` for none. |
| `deleteBot` | `botId` | A group's bots stay. A deleted bot leaves its groups. |
| `reorderBots` | `ids` | The roster as the user dragged it, top first; groups count as rows. See [bot order](computer-order.md#bot-order). |
| `renameSection` | `from, to` | Every row in section `from` moves to `to`, groups too; an existing name merges them, `null` removes the section. See [bot order](computer-order.md#bot-order). |
| `stop` | `botId` | For a group: ends every turn there and what waits. |
| `react` | `entryId, emoji` | Toggles the user's reaction on a chat message (`data.reactions`, oldest first, at most 8). A reacted-to message never turns unread again. The bot isn't told, except in a group, where members see reactions on the room lines they're shown. Bots react themselves with the `chat` server's `react` ([bot reactions](chat-messages.md#bot-reactions)). |
| `respondPermission` | `entryId, optionId?` | Routed to `data.author`, so cards in a group reach the bot that asked. |
| `markRead` | `botId` | A chat's bot id reads the chat; a thread bot's id marks that thread seen (`work::mark_seen`: its white or red dot goes, amber stays until answered; [read state](../design/notification-dots.md#read-state)). A no-op when nothing arrived since it was last read (a waiting permission card stays counted, `waiting` of `unread`), so clients call it whenever a chat or thread is on screen. `send` marks its chat read, but not a thread. |

## Who answers

The same on every page, a group's and one that bots share (`host/src/chat/rounds/panel.rs`). The user picks by tagging:

| The user's message | Who answers |
|---|---|
| Tags nobody | One: whoever's [card](conversations/cards.md) waits there, else the last that spoke there (a reaction counts), else the first in the list. When it passes or fails, the next in the list gets the message. When all passed, the page says so in one quiet line |
| Tags one | That one alone |
| Tags several | Those alone. The one tagged last waits for the others, who answer at the same time and don't see each other's answers; then it reads them all and gives its own view |
| `@all`, `@everyone` | Everybody. A side tagged beside it goes last, else the one that would answer if nobody were tagged |

- **What counts as a tag**: `@` and the member's full name, its name without spaces, or its first word. Answering a
  message of a member's tags it too, before anything typed: replying to Ann and typing `@Ben` has Ben go last. One tagged
  twice stands where it was tagged last.
- **Bots don't tag.** What a bot writes wakes nobody; it asks with `send_message`. An `@` in its answer that asked
  nobody counts as `stray_mention`.
- **The one that goes last** starts once everybody before it answered, passed or failed, or after ten minutes without them
  (`TURN_WAIT`); a later answer still lands on the page. When it fails, nobody takes over: the answers are there,
  and the user can tag somebody to sum them up.
- **A new message** interrupts nobody. It goes before what hasn't started, and who it asks doesn't depend on who was
  asked before.
- **What each is told** (`rounds/opening/asked.rs`) is [guidance](../design/agent-collaboration-research/our-own-test.md#the-guidance):
  who else answers, to start with what only it knows, to name one thing against its view, to change no files before the
  last one has spoken, and to ask whoever knows instead of guessing.
- **Clients** show who is busy from the row's `answering` (`[{id, name, bot?, working, sumsUp, activity,
  startedAt, needsYou}]`), in the order they were asked: a line for each, with **Sums up at the end** on the one that goes
  last. A message shows whom it asks beside its sender ([wire](conversations/records.md#wire)).
- **A group's Limits** (`limits.groupRounds`, `groupReplies`, off by default, 3 and 10 unless moved: [usage
  brakes](usage-limits.md#usage-brakes)) count from the user's last message: how deep bots ask each other (the answer to the
  user is the first round), and how many
  answers there are, running ones included. One place is kept for the one that goes last. What doesn't fit gets no turn,
  and the group shows one notice (`group_turn_limited`).
- Typing `@` lists the members above the box, filtered by what follows it: each row shows the face, name and
  description, in the same list as the `/` commands ([marketplace](marketplace.md#commands)). On the desktop, with the
  caret at the end of the draft, ↑/↓ move the highlight and Tab or Return picks it, and Escape hides the list until the
  draft changes; on the phones a tap picks. A member's full name and its space end the list, so the next Return sends,
  and Return on a whole `@all` / `@everyone` sends, since the list doesn't offer them. The terminal has no `@` list: you
  type the name.

## A member in a group

A group runs in [rounds](conversations.md#rounds), like every page. A member answers in its **chat in the group**
(`host/src/chat/group/chats.rs`): a [fork](bot-collaboration.md#how-a-conversations-session-begins) of its own chat, made
anew in every round, with that chat's tools, rules and instructions. It is a side row of the bot's
(`groupchat-<group>.<member>`, `store::is_side_id`) with its own actor, agent process and session, outside the bot's box
(no task, no seat under `maxThreads`), so neither chat waits for the other.

- It runs on the bot's own agent and settings, copied before each turn and as soon as the bot's setup changes (an
  approval turned to Ask holds at once), with computer use and Manage the team when the bot has them.
- A group's `description` ("About") tells its members what it is for.
- **It asks others** with `send_message`: a member is asked in the group, with the answer there, and somebody outside on
  the page they share ([bot collaboration](bot-collaboration.md)). `send_message`, `send_file` and `publish_artifact`
  without a recipient post in the group as the member.
- `(pass)` says nothing (`group::only_passes`); an answer that ends in it shows without it
  (`group::without_parting_pass`, `parting_pass_cut`). It can react to a message and pass, to agree without words.
- Each message it reads is a `<room_message id from>`, whose id `quote` and `reply_to` take, with its reactions and the
  quote of a reply (`group::line`).
- Tool calls, thoughts and cards are written to the group (`author`: the member). A card's answer reaches the chat that
  asked (`work::card_actor`). A group pushes once a round, with the last answer.
- What it is worth taking home it hands its own chat with `report_conclusion`, like any fork. A group's record lights no
  dot there: the user reads the group.
- What the user says in a group reaches the member's dreaming as the user's words, add-only: dreaming drops a removal
  that cites a group's message, so a group can add to memory but not take a line out.
- Files sent to a group are kept in its data folder (`~/.codync/bots/<group>/uploads`); each member's prompt lists their
  paths under the user's line.
- **Stop** in the group ends every turn there and what waits, the one that goes last included. Stop in a member's own
  chat stops that chat alone. A host that restarts goes on with each turn that was cut off, once, and with what hadn't
  started.
- Voice calls work in a group: each answer is read with its speaker's name, a member's pending card is announced, and the
  operator is told the members.

## Two bots' conversations

When one bot messages another ([bot collaboration](bot-collaboration.md)), the host opens a group of just the two: bot
record `kind: "group"` with `conversation` (`peer`, `level`, `threads`, `sides`: [the wire](conversations.md#capsule)), a field no
other bot has. A bot and its thread, and two threads, have one the same way. `members` is both sides, or
only this computer's one when the other side is elsewhere (then `peer`, which authors its entries with `peer.id`).
`name` is "A ⇄ B" with their current names; clients show it as is, and the user can't rename it or change its members.
It isn't `hidden`; its unread doesn't count toward badge totals, its waiting cards do. It is never returned for
`createBot` with the same two members: the user's own group of them is another chat.

Everything a group does works in it (composer, attachments, reply, reactions, `@`, cards), but it runs in
[rounds](conversations.md#rounds), as a group does:

- A question wakes only whom it asks. What the user writes is answered as in a group ([who answers](#who-answers)). With a
  `peer`, only this computer's bot reads it.
- Nothing waiting is dropped when you write: whoever is speaking finishes, your turn is next, then the questions and
  reports that hadn't started.
- **Stop** also ends its open questions, and whoever asked is told.
- A bot answers with its last message there, or with `send_message` to `bot:<id>`.

Deleting either bot deletes the conversation.

## Starting work from a group

A member can hand what the room decided to its own work: its chat in the group has the box's tools of its own chat
(`add_task` with `after`, `steer_task`, `send_message` to `thread:<taskId>`, `recall_task`, `work_status`), the same path
(`work::tools::admit`), all working on the bot's one box (`work::chat_owner`). Any of its chats may steer, write to or
recall any task of the box.

- **The task** lands in the member's own box, as its own work (no `source` on the wire, so it can be steered,
  written to and tried again), takes a seat under `maxThreads` and runs on the member's agent and settings, in its
  default project unless `folder` names another. It records the chat it came from (`Task::chat`: `Own`, or
  `Group({id, name})`, apart from `Source`, which decides steering); the wire's `work[].group` comes from it, and the
  apps show it after the thread's status ("From group Crew"; terminal: in the thread's heading). It
  starts as soon as a seat is free: it doesn't wait for the turn or for the member's own chat,
  and the group's Stop doesn't drop it. Refused outside a turn of the member's chat in that group
  (`add_task works only while you answer in this group chat`), and like any `add_task` past the bot's **Limit waiting tasks**
  when that is on, with a
  bad title, brief or folder, or under the usage brake.
- **The brief** is the member's, written from the room's conclusion, standing alone.
- **The group** gets a line from the member right away (`chat::group::work`): a final agent message, authored by
  the member, whose `data.groupTask` is `{bot, task, title, status: started}` and whose `text` is "Started: <title>"
  for an app that doesn't know the marker; Try again posts it again.
- **The report** comes back to the member's chat in that group (`work::deliver`, `rounds::report`), where
  the member [tells the group how it went](#what-comes-back-to-a-group). When the member left the group or
  the group was deleted, the report goes to its own chat instead.
- **The host's end line** comes only when the room would otherwise not see the task end: the report turn said nothing (a
  pass, a failure), the report went to the member's own chat, or the task was stopped, or removed while it waited. It
  has `status` `done`, `failed` or `stopped`, the report's first line (at most 200 characters) as `summary`, and the
  `text` "Finished: <title>", "Couldn't finish: <title>" or "Stopped: <title>" plus that line (`group::work::Line`),
  held as the report is. Skipped once the group is gone or the member left it.
- Task lines wake nobody, but members read them as lines of the group; they don't count as the member speaking last (`Store::spoke_last`). The apps word the
  lines in the user's language from `status` and `title` and open the member's task thread on a click or tap, its
  chat once the task left the box (`groupTaskTarget` / `GroupTask.target`); the terminal words them the same way. The
  group's row on the desktop and in the terminal previews the host's English `text`.
- **The member's own chat** sees the task in its work like any other, through the shared event box, and what the
  room settled through memory.
- Analytics: `work_added` with `source: group` (its `outcome` the refusal's category), `work_finished` with
  `fromGroup`, and `group_task_opened` (`found`) for the line's click or tap.

## What comes back to a group

A report of a task a member started there, a [follow-up](follow-ups.md) it set there and the user's choice on its card
join the group's open round, or open one, as on every page
([what comes back](conversations.md#rounds)).

- The member speaks without the user writing. It asks others with `send_message` if it needs them.
- The user's next message goes first and drops none of it. The group's Stop does: a report goes to the member's own chat,
  a follow-up is cancelled.
- A report the member passes on gets the host's end line in the group; one whose turn failed or never ran goes to the
  member's own chat, with the end line in the group. A task its turn adds carries the report's chain on, so the
  bot's pause near the usage limit applies there too, its Continue notice in the group.
- When the member left the group or the group is gone, a report goes to its own chat and a follow-up runs there.
- For analytics (`turn_finished`'s `source`) a report's turn counts as `host` and a follow-up's as `follow_up`.

## How a reply reaches the agent (`host/src/chat/prompt.rs` `of_entry`)

In a bot's own chat a reply is an ordinary message in the same session. A `<replying_to>` inside its
`<user_message>`, before its text, says which message it answers (`This replies to your message:`, `… to the user's
earlier message:` or `… to Ann's message:`) and quotes it on the next line. It speaks as Codync, so the agent trusts the
quote even when the quoted message is no longer in its session. Memory never takes the
quote as the user's words: it stays in `data.replyTo`, apart from `data.text`.

A reply can answer one part of a message: `send` takes `replyPart`, the text the user selected in
the message `replyTo` names. The quote's `text` is then that part (up to 4,000 bytes, with
`part: true`) and the note reads `This replies to this part of your message:`.
The host takes the part as the client sent it: what is selected in a rendered message isn't a
substring of its Markdown source, and it comes from the user's own app. An artifact card is
always quoted whole. A host before 2.48.1 ignores `replyPart` and would quote the whole
message, so no client checks for it: the desktop sends the part once the host's `hello` came, and the phones, whose `minHost` (2.58.1) is past it,
offer Reply on a selected part without a check.

## Bots quote too

`send_message` takes `to:"user"` and optional `quote`. `send_file` takes an optional `reply_to`: the id of a message in the chat the bot's message lands
in (the user's, its own, an artifact card), built into `data.replyTo` by the same
`replies::quote`, so a late answer shows what it answers (issue #402). The bot learns ids from
the tag every user message in its own chat comes in, `<user_message id="<id>">`
(`prompt::of_entry`; left out of a message that is the agent's own `/command`, which only runs
while it starts the prompt, and of what the host wrote, a task's brief), from the `id` of each `<room_message>` in
a group chat (`group::line`), and from `search_history`.
A [thread](work.md)'s file shows in its bot's chat, so its `send_file` quotes
a message of that chat. An id it can't quote (unknown, deleted, another
chat's, not a message) doesn't fail the send: the message goes out unquoted and the tool's
answer carries a `warning`. In a group chat, `send_message` and `send_file` post in the room and quote its messages
(`outbox::landing`). An artifact card is the one message another chat may quote: a message about an artifact quotes its
card from the bot's own chat or a group the bot is in, wherever the card is (`replies::artifact_card_for`), so an
artifact's message box works where the user opened it.

## Client checklist

Roster row for groups (member avatars), author label on group replies,
**Reply** on user messages and final replies (desktop: the hover footer beside the time, with
quick reactions and copy, never on the bubble, and the context menu; iPhone and Android:
long-press, reactions on top of the menu; terminal: `r` picks a message, ↵ or `r` replies, esc
cancels). While replying, the composer shows a quote
bar on top (`text.bubble`, “text” on one line, an X to cancel; the terminal: `↳ “…”`), its
placeholder reads "Reply…", and sending includes `replyTo`; leaving the chat cancels it.
Replying to a part: on the desktop, Reply (hover footer or context menu) quotes what is
selected inside that message, and the whole message when nothing is; on iPhone and Android the
long-press menu has **Select Text** after Copy (every message with text), which opens the message's
text as written in a sheet, code and tables included, where the selection menu gains Reply on a message that takes replies; the
terminal has no selection inside a message, so it replies to whole messages and shows a part
quote like any other. The quote bar and the bubble show the part, and sending adds `replyPart`. A
user message with `data.replyTo` shows the quote at the top of its bubble; a bot's message, on
the line above its bubble (or file card). Tapping or clicking a quote in a bubble brings the quoted
message to the middle of the chat (terminal: `q` on a picked message picks the one it quotes); only a
message already loaded is found (`quote_opened` reports `found`), and the composer's quote bar doesn't jump. Every client shows a
quote as its first non-empty line without Markdown markers (the roster's message preview rule). Reactions under
a message (the user's: tap to take back; the bots': emoji plus the avatars of who chose it),
group create/edit (name, members), Stop in a group calls `stop` with the group id.

Slack-style reply threads were removed for quote replies; [threads for teams](../archive/threads-for-teams.md)
lists where their code lived and how to bring it back.
