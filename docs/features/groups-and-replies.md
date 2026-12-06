# Group chats and replies

Both features live in the host. Every client (iPhone, Android, desktop, terminal) calls the same
methods and renders the same data: none of them routes messages, parses mentions or builds
quotes itself.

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
  same computer; no nested groups), `workingChat` (where the running turn talks; a member's room turns run in its reply thread, so they
  show on the group, not on the member). A group's
  `status` / `activity` are its busy member's (`"Alice: Writing a reply…"`); its `lastMessage`
  names who spoke (`"Alice: …"`).
- Entry: `data.author` (the bot that wrote it; every agent-made entry has one); on a reply,
  `data.replyTo = {id, author, text}`: the answered message, who wrote it (`"user"` or a bot
  id) and its text (or its files' names when it has none), at most 500 bytes. The host builds
  it from `send`'s `replyTo` (`host/src/chat/replies.rs`), and for a bot's message from
  `send_message` / `send_file`'s `reply_to` ([bots quote too](#bots-quote-too)).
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
| `stop` | `botId` | For a group: ends its room turn and stops members working in it. |
| `react` | `entryId, emoji` | Toggles the user's reaction on a chat message (`data.reactions`, oldest first, at most 8). A reacted-to message never turns unread again. The bot isn't told, except in a group, where members see reactions on the room lines they're shown. Bots react themselves with the `chat` server's `react` ([bot reactions](chat-messages.md#bot-reactions)). |
| `respondPermission` | `entryId, optionId?` | Routed to `data.author`, so cards in a group reach the bot that asked. |
| `markRead` | `botId` | A chat's bot id reads the chat; a thread bot's id marks that thread seen (`work::mark_seen`: its white or red dot goes, amber stays until answered; [read state](../design/notification-dots.md#read-state)). A no-op when nothing arrived since it was last read (a waiting permission card stays counted, `waiting` of `unread`), so clients call it whenever a chat or thread is on screen. `send` marks its chat read, but not a thread. |

## How a group answers (`host/src/chat/group.rs`, `group/rooms.rs`, Grok Bot's design)

- The user's message starts a *room turn* in the group: rounds go on while members @-mention someone who hasn't
  spoken since. The group's **Limits** card (its `limits.groupRounds`, `groupReplies`; off by default, 3 rounds and
  10 replies unless moved: [usage brakes](usage-limits.md#usage-brakes)) stops it sooner, with an info notice in the
  room ("The room stopped after {count} rounds, its limit in the group's settings.", or replies) and
  `group_turn_limited`.
- Who answers the first round: the members the user @-mentioned (full name, name without
  spaces, or first word; `@all` / `@everyone`) or replied to, or everyone if none is. A reply to
  a member's message counts like `@`-mentioning it.
- Typing `@` lists the group's members above the box, filtered by what follows it: each row shows
  the face, name and description, in the same list as the `/` commands
  ([marketplace](marketplace.md#commands)). On the desktop, with the caret at the end of the
  draft, ↑/↓ move the highlight and Tab or Return picks it, and Escape hides the list until the
  draft changes; on the phones a tap picks. A member's full name and its space end the list, so
  the next Return sends, and Return on a whole `@all` / `@everyone` sends, since the list doesn't
  offer them. The terminal has no `@` list: you type the name.
- Who answers a later round: only the members another member @-mentioned in this room turn
  (a member's `@all` / `@everyone`: all the others) and who haven't spoken or been asked since
  (one that passed after seeing the mention isn't asked again). Nobody named,
  and the room turn ends after the round: a member brings a teammate in by naming it, and a
  `(pass)` costs no extra rounds. Members speak one at a time; each round starts one member later.
- A room turn has no `message_bot` (its reply would go to the member's own chat): members
  @-mention each other instead ([bot collaboration](bot-collaboration.md)). Nor `follow_up`, for the
  same reason (its line and its later turn would go to the member's own chat): the member says it
  can't check back there ([follow-ups](follow-ups.md)). Both are refused as they were before; the
  member's reply thread gets a thread's tools, which leave them out, plus `react` and `add_task`
  ([starting work from a group](#starting-work-from-a-group)).
- A group's `description` ("About") tells its members what the room is for.
- A member answers in its **reply thread** for the group (`host/src/chat/group/thread.rs`), never in its
  own chat: a thread bot (`thread-room-<group>.<member>`, `BotConfig::is_room`) with its own actor, agent
  process and session, outside the bot's box (no task, no seat under `maxThreads`, no report, never
  ended by the dispatcher; while it works the member's Details list it under **Threads**, apart from the seated threads with an info button, `bot.replyThreads`,
  [work](work.md#in-the-apps)). So the room never waits for the member's own chat, and the member's own
  chat (and its threads, routines and watchdog) never waits for the room. One thread per (member,
  group); its session goes on across room turns so it remembers the room, and starts over after 60
  room turns, between them (never under an overdue reply still running). A turn whose session is
  new (that one, or a reload that failed, or a new agent) reads the room's recent lines, not only those
  since it last spoke. Removing the member from the group, deleting the member or deleting the group deletes it.
  It carries the bot's instructions (`context::render_room`: who the bot is, its memory and folders,
  the room it answers) and runs on the bot's own agent and settings, copied from the bot before each
  room turn and as soon as the bot's setup changes (an approval turned to Ask holds at once); like any thread it gets computer use and Manage the team when the bot has them, under the
  computer lock and the team lock ([work](work.md)). Since it can't see the bot's
  chat, each prompt opens with what was said there since the member last spoke in the room (the
  newest 6 messages, 300 characters each, marked private) and the work the bot has under way.
  The prompt goes on with who's in the room and what was said since it last spoke there, framed as
  `[Group chat: "<name>" - with …]`. Its final reply is the one message the room sees; replying
  `(pass)` says nothing. A round where nobody speaks ends the room turn. A member can also
  react to someone's message (`react(emoji, to?)`), so it can agree with a reaction and pass.
  Room lines carry their reactions: `Ann: Shipped. (reactions: User 👍, Ben 🎉)`, and a reply
  its quote: `User: [Codync: this replies to Ann's message: "…"] text`.
- A member that runs longer than 10 minutes counts as a pass and the room moves on; its answer
  still lands in the room when it's done. Such a late answer that @-mentions teammates gets a
  *late room turn*: it asks the members named from that answer on who haven't spoken or been asked
  since, then goes on like any room turn. It starts right away when no room turn runs, or as the
  running one ends (a newer message of the user's drops it). Up to 3 late room turns follow one
  user message, and none after the group's Stop until the user writes again.
- Stop in the member's own chat stops only that chat; the group's Stop ends the room turn and
  whatever the members' reply threads there do (the work a card they raised goes on with too).
- A new message in the group, or Stop, ends a running room turn before its next speaker.
- Tool calls, thoughts and permission cards of a member's group turn are written to the
  group (`author`: the member, never its thread), not to the member's own chat. A card's answer
  reaches the reply thread that asked: `work::card_actor` maps a group card's author to its thread.
  A group's `status` / `activity` are its members' reply threads'. One "done" push per room turn.
- What the user says in a group reaches the member's dreaming as the user's words, with what the user says on its calls
  and the member's own replies there (`Store::conversation_since` reads the groups it is in), add-only as
  before: dreaming drops a removal that cites a group's message, so a room can add to memory but not
  take a line out. The member's own chat no longer holds what was
  said in the room: it knows only what dreaming has recorded in memory by then, and the tasks it started
  there ([starting work from a group](#starting-work-from-a-group)).
- Files sent to a group are kept in the group's data folder (`~/.codync/bots/<group>/uploads`);
  each member's prompt lists their paths under the user's line.
- Voice calls work in a group: each final reply is read with its speaker's name, a member's
  pending permission card is announced (a group has no status of its own), and the realtime
  operator is told the room's members.

## Starting work from a group

A member can hand what the room decided to its own work: its reply thread's `chat` server lists `add_task`
(`work::room_add_tool`: `title`, `brief`, `folder?`, `place?`, no `after`, since the room doesn't see the member's
box), the same path as in the bot's own chat (`work::tools::admit`), and nothing else of the box's (`steer_task`,
`tell_thread`, `recall_task` and `work_status` stay refused: a room steers nothing it can't see; the member steers
its tasks from its own chat).

- **The task** lands in the member's own box, as its own work (no `source` on the wire, so it can be steered,
  written to and tried again), takes a seat under `maxThreads` and runs on the member's agent and settings, in its
  default project unless `folder` names another. It carries `group: {id, name}` (`Task::group`, `work[].group`),
  which the apps show under the thread's title ("From group Crew"; terminal: in the thread's heading). It
  starts as soon as a seat is free and the member's own chat isn't mid-turn: it doesn't wait for the room turn,
  and the group's Stop doesn't drop it. Refused outside a room turn of the member's own reply thread
  (`add_task works only while you answer this group chat`), and like any `add_task` past 20 waiting tasks, with a
  bad title, brief or folder, or under the usage brake.
- **The brief** is the member's, written from the room's conclusion: the tool asks it to stand alone and say what
  the room decided.
- **The group** gets a line from the member right away (`chat::group::work`): a final agent message, authored by
  the member, whose `data.groupTask` is `{bot, task, title, status: started}` and whose `text` is "Started: <title>"
  for an app that doesn't know the marker. When the task ends it gets a second one, `status` `done`, `failed` or
  `stopped` with `summary`, the first line of its result (at most 200 characters), and the `text` "Finished: <title>",
  "Couldn't finish: <title>" or "Stopped: <title>" plus that line (`group::work::Line`). Neither starts a room turn, and their words never @-mention anyone into one
  (`group::work_line`), but members read them as room lines; they move no member's read position in the room
  (`Store::last_spoke`). The end line comes once (`Task::group_told`): rounds the user reopens in the thread post
  nothing more; Try again posts a new Started line and later its end, and removing a waiting task posts Stopped. The
  second line is skipped once the group is gone or the member left it. The apps word the lines in the user's language
  from `status` and `title` and open the member's task thread on a click or tap, its chat once the task left the box
  (`groupTaskTarget` / `GroupTask.target`); the terminal words them the same way. The group's row in the bot list
  previews the host's English `text`.
- **The member's own chat** sees the task in its work like any other, and its next prompt opens with
  `[Codync: In the group chat "<name>" you started a task, now in your event box: "<title>". Its brief: …]`
  (the brief up to 2,000 characters; told once, kv `group.work.notes.<member>`, cleared after the prompt that carried it
  went through). The task's report comes to that
  chat as for any of its tasks, as a turn there.
- Analytics: `work_added` with `source: group` (its `outcome` the refusal's category), `work_finished` with
  `fromGroup`, and `group_task_opened` (`found`) for the line's click or tap.

## How a reply reaches the agent (`host/src/chat/prompt.rs` `of_entry`)

In a bot's own chat a reply is an ordinary message in the same session. A note before its text
says which message it answers: `[Codync: this replies to your message: "…"]`, `… to the user's
earlier message: "…"]` or `… to Ann's message: "…"]`. It speaks as Codync, so the agent trusts the
quote even when the quoted message is no longer in its session. Memory never takes the
quote as the user's words: it stays in `data.replyTo`, apart from `data.text`.

A reply can answer one part of a message: `send` takes `replyPart`, the text the user selected in
the message `replyTo` names. The quote's `text` is then that part (up to 4,000 bytes, with
`part: true`) and the note reads `[Codync: this replies to this part of your message: "…"]`.
The host takes the part as the client sent it: what is selected in a rendered message isn't a
substring of its Markdown source, and it comes from the user's own app. An artifact card is
always quoted whole. A host before 2.48.1 ignores `replyPart` and would quote the whole
message, so with one the phones offer no Select Text and the desktop's Reply quotes the whole message.

## Bots quote too

`send_message` and `send_file` take an optional `reply_to`: the id of a message in the bot's own
chat (the user's, its own, an artifact card), built into `data.replyTo` by the same
`replies::quote`, so a late answer shows what it answers (issue #402). The bot learns ids from
the note that leads every user message in its own chat, `[Codync: message <id>]`
(`prompt::of_entry`; left out of a message that is the agent's own `/command`, which only runs
while it starts the prompt, and of what the host wrote, a task's brief), and from `search_history`.
A [thread](work.md)'s file shows in its bot's chat, so its `send_file` quotes
a message of that chat. An id it can't quote (unknown, deleted, another
chat's, not a message) doesn't fail the send: the message goes out unquoted and the tool's
answer carries a `warning`. Group room turns have no `send_message`, so they don't quote.

## Client checklist

Roster row for groups (member avatars), a trace per turn, author label on group replies,
**Reply** on user messages and final replies (desktop: the hover footer beside the time, with
quick reactions and copy, never on the bubble, and the context menu; iPhone and Android:
long-press, reactions on top of the menu; terminal: `r` picks a message, ↵ or `r` replies, esc
cancels). While replying, the composer shows a quote
bar on top (`text.bubble`, “text” on one line, an X to cancel; the terminal: `↳ “…”`), its
placeholder reads "Reply…", and sending includes `replyTo`; leaving the chat cancels it.
Replying to a part: on the desktop, Reply (hover footer or context menu) quotes what is
selected inside that message, and the whole message when nothing is; on iPhone and Android the
long-press menu has **Select Text** before Reply (messages with text that take replies), which
opens the message's text as written in a sheet, where the selection menu gains Reply; the
terminal has no selection inside a message, so it replies to whole messages and shows a part
quote like any other. The quote bar and the bubble show the part, and sending adds `replyPart`. A
user message with `data.replyTo` shows the quote at the top of its bubble; a bot's message, on
the line above its bubble (or file card). Tapping or clicking a quote in a bubble brings the quoted
message to the middle of the chat (terminal: `q` on a picked message picks the one it quotes); only a
message already loaded is found (`quote_opened` reports `found`), and the composer's quote bar doesn't jump. Every client shows a
quote as its first non-empty line without Markdown markers (the roster's message preview rule). Reactions under
a message (the user's: tap to take back; the bots': emoji plus the avatars of who chose it),
group create/edit (name, members), Stop in a group calls `stop` with the group id.

Slack-style reply threads were removed for quote replies; [threads for teams](../plans/threads-for-teams.md)
lists where their code lived and how to bring it back.
