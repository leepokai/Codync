# Chat messages

How a bot's work turns into what the user reads, copied from Grok Bot.

## Choice cards

When the user should pick among a few ways forward, a bot sends a card instead of listing them: `request_decision {question, options, recommended?}` on its `chat` server (two to twelve different options). The card shows the question, a numbered button per option (the suggested one marked) and a last row for the user's own words (marked with a pencil, since a typed number picks an option), in the bot's chat on the phone, the computer and the terminal UI (where the message box takes the own words); clients that don't draw the card yet still show its text (the question, the options, and the suggestion).

The card is a `notice` entry with optional additive data: `decision: true`, `question`, `choices` (strings), `recommended` (an index or null), `status` `pending`/`answered`/`expired`, and `selected`. `text` always holds the full question, numbered choices and suggestion. It does not reuse permission `options`, whose elements remain objects for older phone decoders. Older clients already render notices. Any message the user writes in the chat (or the thread) where the card waits answers it: an exact option, its one-based number, or else the message itself as the user's own words, which the agent reads as it likes (a message with files and no text answers with the files' names). Exact labels take priority, including numeric labels. Only `/` commands (skills and agent commands, which must reach the agent as typed) and speech from a call are ordinary messages that expire the waiting card; a call's own transcript can still name an option or its number. What the host, the bot or an outside app writes never answers it with words. The card's own-words row sends an ordinary message, so it needs no host method and degrades to a plain message on an older host.

The call is [asynchronous](../architecture/conversation-runtime.md): it puts the card up and returns at once (`{asked: true, decisionId, note}`), so nothing holds the bot's turn while the user decides. The card stays `pending` as the actor's open card (one per chat) past the turn that asked it, and past a host restart too: it is marked `asker: tool`, `expire_pending_but` leaves it, and the next actor takes it back (`Actor::reopen_card`); a thread no actor starts for at host start (its task cut off or ended) has its card expired there (`decision::expire_idle`). The bot shows as needing the user while the asking turn runs, and the usual response-needed notification goes out; between turns its chat reads idle (every client takes `needsYou` for a running turn), a thread's task as needing the user. A press marks it answered and posts the choice as the user's next message (`from: decision`, `decisionId`, `replyTo` quoting the question); the user's next message answers it under the typed rules above (it goes to the bot as their next message, with `decisionId`, `decisionChoice` and the same `replyTo`, plus a `<decision_answer>` (`Selected:` and the option) when they typed an option or its number; a message that quotes something else keeps its own `replyTo` and adds a `<decision_answer>` `Answers your card:` with the question), or expires it when it's a `/` command. One question a turn: a second `request_decision` in the turn that asked is refused; one in a later turn (a thread's, say) replaces the open card (`asked_again`). Stop or a new card expires it; a thread's card also expires when its task ends. A thread's card is answered by a press in the bot's chat, where what the user types is for the bot, or by the user's message in the thread itself; either way the answer becomes the thread's next message ([work](work.md#asking-and-sharing-from-a-thread)). Answers and expiry clear the waiting state unless a permission card still waits.

**An answer reaches a turn that already runs** (`host/src/agent/bot/answers.rs`), pressed or typed, in a chat or in a thread, the asking turn included: an agent with `_session/steering` takes it into that turn at once. The turn never stops for it. Where it can't take the answer (the agent takes nothing mid-turn, refuses it or leaves it for its next turn, or the turn isn't the user's), the answer goes first in line and the agent reads it once that turn ends, also after a host restart. An answer held stricter than the running turn (an outside app's pick) keeps its place in line and waits for a turn of its own ([levels](../architecture/permissions.md)). While it waits, the card carries `answerWaits` (why: `agent`, `other_turn`, `held`, `next`, `failed`), and every client says on it *The bot reads it once this turn ends*, with *Send now*: `steer` with the card's id, which stops the user's turn for the answer as it does for a queued message (`S` in the terminal, with no message queued). A pressed option is in no client's queue and enters the chat once the agent has it; a typed answer is the user's own message, so it waits in the queue as one too. Taken back before the agent has it (*Remove*, *Edit*, a rewind to before it; an older app still lists a pressed option there), its card asks again, or expires (`asked_again`) when another question took its place; dropped by Stop, its card expires.

A press (`respondDecision {entryId, option}`, the option's full text) answers the card; the API succeeds once the actor took it, so a stale card can't claim success. Room turns, routines, bot requests and other host-started turns ask in a message instead. The actor reports `decision_asked` after publication and `decision_answered` after an answer (`via`: a press or typed words; `chat`: in a chat or a thread), `decision_answer_waited` once the agent read an answer that had to wait, and `decision_reopened` when one was taken back. Terminal keys F1–F12 reach all choices; keys 1–9 also select the first nine by position while the bot waits on the card or the card is picked, and otherwise jump to a bot, so a card left open between turns never takes a jump key.

### An agent's own questions (ACP elicitation)

An agent can ask the user something mid-turn without the chat MCP server, and this question does wait: it is the agent's own protocol request, which the agent keeps open until the card is answered (an exception to [asynchronous by default](../architecture/conversation-runtime.md)): the host advertises `clientCapabilities.elicitation: {form: {}}` in `initialize`, and an `elicitation/create` (ACP's unstable surface; form mode, for the running turn's session) shows on the same choice card (`host/src/agent/elicitation.rs`, `host/src/agent/bot/elicitations.rs`). Hermes sends its clarify questions this way when the capability is there, and otherwise as a permission request, which **Approve automatically** would answer with its first option. A question is never a permission: the bot's approval setting doesn't answer it, and nothing picks the form's `default`, which shows as the suggested option.

A form with exactly one field and a question of at most 2000 characters (as `request_decision` allows) maps onto the card: a string `enum` (or titled `oneOf`, whose titles show and whose `const` goes back) with 2 to 12 options becomes the options; a `boolean` becomes **Yes** / **No**; a plain string (no `pattern`, `format`, `maxLength` or `minLength` above 1) becomes a card with no options, answered by the user's own words (its own-words row or a plain typed message; every client draws such a card as the question and that row). A card with options takes only an option or its number (`ownWords: false` in its data, so every client hides its own-words row and points to no message box; a missing field keeps the row; its text says so for older clients): own words typed in the message box there are an ordinary message, which expires the card and reaches the bot as the user's next message. Number and integer fields, multi-select arrays, several fields, URL mode, and questions in a room's turn, a routine's run, a host-started turn or while another card waits are declined (`{action: "decline"}`) rather than shown unfaithfully; a thread's card takes presses only, so a thread's free-text question is declined too. Declining rather than a JSON-RPC error lets the agent go on (Hermes takes either reply as a skipped question; an error would leave its question waiting).

The card waits with no time limit: the request stays open until the user answers (`{action: "accept", content: {<field>: <value>}}`: the words, the option's value, or `true`/`false`), and is cancelled (`{action: "cancel"}`) when its card stops waiting unanswered: the user stops the turn or sends a message the card can't take (in a thread's question, a message the user writes in that thread counts as for a chat's), the turn ends, or the actor or host goes away (the card expires as above). One card waits at a time, so `request_decision` is refused while a question waits. Analytics: `decision_asked` with `asker: agent`, the card's usual `decision_answered` / `decision_expired`, and `elicitation_replied` with what the agent was told.

## Markdown emphasis

The phone renderers first parse inline Markdown with Foundation (iPhone) or CommonMark
(Android). They then (`MarkdownInline.swift`, `MarkdownStrong.kt`, one pairing rule) recover literal, unescaped `**` pairs on one line when the source
character before the closing `**` is whitespace, punctuation or a symbol (a code span's
closing backtick, `C++`), such as `**狀態：**完成` or `**Status: **ready`. An opening `**`
right after an ASCII letter, digit, `(` or `{` (or `[` outside a link label) stays literal,
so code written outside backticks (`f(**kwargs)`, `{**a, **b}`, `a**(b)**c`) keeps its
asterisks. Known trade-off: `pass **kwargs and **opts` has the same shape as
`**Status: **ready` and renders `kwargs and ` bold.
Only exact double-asterisk runs in unchanged text nodes qualify; code spans, escaped
markers, entities, link destinations and existing emphasis remain owned by the parser.
Nested inline styles and links keep their attributes, and whitespace stays in place.
Unclosed pairs, pairs across lines and pairs split by a link's edge remain literal. Fenced
code bypasses inline parsing. The desktop (`markdown-inline.ts`) reads code spans first and
holds each as one placeholder while it pairs emphasis, so a bold that opens or closes on a
code span (`**`.env` keys**`) renders bold with its code inside; a `**` still shown right
beside a code span sends `markdown_marker_shown` (once per app session). On the desktop and
in the terminal (`host/src/tui/md.rs`) a single `*` opens or closes italics only with no
whitespace just inside it, so `*.js and *.ts` keeps its stars.

## Markdown links

Only a Markdown link to the web or to mail (`http:`, `https:`, `mailto:`, in any case) is a link
in a bot reply; any other destination (a path on the computer, `file:`, `~`, `javascript:`) shows its
label as plain text, since no client can open it and a link that does nothing reads as broken (#779).
Codync never opens or previews a host file from a link: files reach a chat through `send_file`.
The check is `isWebLink` in `apps/desktop/src/shared/links.ts` (also the main process's
`app:openExternal` filter), the scheme check in iOS `MarkdownText.inline`, `isWebLink` in
Android's `MarkdownText.kt` and `is_web_link` in the terminal's `host/src/tui/md.rs`.

Links are underlined on desktop, iPhone and Android so they remain recognizable in both light
and dark themes. Hovering a desktop link shows its destination URL; clicking opens it in the
default browser. The phones open it with the system (`openURL`, `UriHandler`). Opening one
reports `link_opened` with `link: markdown` on all three apps, and `link_open_failed` when no app
took it. The terminal underlines web and mail link labels only; it has no pointer tooltip or
link-opening action.

On the desktop a link's right-click menu has **Open in Codync**, **Open in browser** and **Copy
link**. Open in Codync shows the page in a new Browser tab of the details panel beside the reply's
bot (in a group chat, the member who wrote it: its own chat opens with the panel), or of the
thread's panel in a thread. It goes through `previewAddress`, as an address typed in the tab, so
only `http`/`https` pages open there and never the app's own page (`browserTabFor` in
`BrowserTab.tsx`); it reports `preview_opened` with `from: link`. Where there is no panel (the
trace) the menu has only the other two.

### Bare web addresses

An address written out bare in a reply (`http://localhost:3000`, `https://example.com/docs`) is a
link too, on every client, as long as it starts with `http://` or `https://` (no `www.` guesses,
no mail, no other scheme). Trailing sentence punctuation and closing brackets the address didn't
open stay outside it (the GFM autolink rule): `see https://x.dev/a.` links `https://x.dev/a`, and
`https://en.wikipedia.org/wiki/A_(b)` keeps its balanced `)`. Nothing in code or inside a link's
label becomes a link. Each client uses a ready-made detector inside its inline renderer: linkify-it
in the desktop's `bare-links.ts` (an address touching a code span, or in an unparsed `[..](..)`'s
address, stays text), commonmark's autolink extension on Android (after
`MarkdownBareLinks.protect` escapes the `_` and `*` inside an address, which the extension would
otherwise see split into emphasis: `https://a.dev/_x_/y`, a `__init__.py` path), Foundation's
own GFM autolinks on the iPhone (already there before the other clients had any;
`MarkdownBareLinks.isBare` tells a bare address from a Markdown link for analytics) and the
`linkify` crate in the terminal (underlined, like a link label). One table of cases,
`docs/reference/fixtures/bare-links.json`, is checked by all four. Opening one reports
`link_opened` with `link: bare_url`.

A link reference definition (`[label]: destination`) counts on the phones only when the
parentheses in a bare destination are balanced, as CommonMark has it (commonmark-java 0.32+ on
Android): `[a]: https://x.dev/p(` stays as text, and a valid definition shows nothing. Foundation
on the iPhone accepts unbalanced ones too, so `MarkdownLinkReferences.swift` escapes such a line's
`[` before `MarkdownInline.parse`; Android's `MarkdownText.inline` skips the
`LinkReferenceDefinition` nodes it parses. Known gap: on the iPhone a reply with Windows line
endings (CRLF) has only its first line checked, since Swift reads `\r\n` as one character, so a
later unbalanced line is still hidden there as a definition.

## Web citations from Codex

Codex's models cite a web page with a marker of their own: U+E200 `cite`, each source's id (`turn0search1`) after
U+E202, then U+E201. A person never reads one (`host/crates/agent/src/native/codex/citations.rs`):

- A citation becomes a Markdown link to its page in brackets, ` ([example.com](https://example.com/a))`, when a search
  of the session named that page (`results` of a `webSearch` item, which only Codex's own search tool fills in), and is
  left out when none did. An address is never guessed from an id.
- The Codex adapter does this for what the agent writes, holding a marker that is still streaming back until it is
  whole. `send_message` and a voice note's text come straight from the model over MCP, so the host does it there
  (`Actor::cited`), for any agent, with the pages the adapter passes on each finished search
  (`_meta.codync.sources`).
- `message_citations` reports what became of them; `outcome: raw` is a message that still shows one.

## Messages are sent, not streamed

- Every bot gets the built-in `chat` MCP server (`codync-host mcp chat`,
  `host/src/chat/outbox.rs`) with `send_message {to:"user", text, quote?}` and `send_file {path, name?, text?, reply_to?}` (`text`: the message a voice note plays in, [file attachments](file-attachments.md#a-voice-note-inside-its-message); `reply_to`: a message the bubble quotes, [bots quote too](groups-and-replies.md#bots-quote-too)). In the bot's own chat, each call is one chat bubble, added to the turn's lane at once as an `agent` entry with
  `final: true`. A turn can send several.
- The agent's own reply text (`agent_message_chunk`) stays in the trace when the turn sent
  text through `send_message`. A turn that sent nothing (an agent that ignores the tool, or has no MCP) falls back to
  the old rule: its last text becomes the turn's final message, unless that text is `(pass)`: a message that
  needs neither words nor a reaction gets nothing, as in a group. In a turn a steered message joined, what the agent
  wrote after its last `send_message` or reaction becomes a final message too, since either may have answered only
  what came before that message.
- File cards are separate final entries. Sharing a file preserves an intended final text
  reply; a files-only turn uses its filename for the completion summary. See
  [file attachments](file-attachments.md#files-from-a-bot). Artifact cards (`publish_artifact`) are final entries the
  same way; see [artifacts](artifacts.md).
- Bot requests (`send_message` to `bot:<id>`) and routines reject `send_message` to `user` and `send_file` (`file_shared` with `error: not_here`): their reply is the turn's last text
  (`chat/team.rs`, `routines`). A bot's chat in a group takes `send_message` like its own chat: each message posts in
  the room as the bot, and the room reads the messages sent, or the final reply when none was
  ([groups](groups-and-replies.md)); `send_file` and artifact cards post in the room the same way.
- Between turns, work the agent goes on with in the background (a subagent's result) can still `send_message`
  (`send_between_turns`): a final entry in the bot's main lane, numbered with its latest turn, plus a *done* push;
  refused when the user stopped the last turn. `send_file` and `publish_artifact` need a running turn, and say to
  use `send_message` instead. The host can't tell a background call from the running turn's own (the `chat` MCP
  call names no session), so one that lands during a routine turn is refused like that turn's
  and told to send again once it ends.
- A send either happens or is reported as not done, never both (#1117). The bot's actor may be busy (a host under
  load), so `send_message`, `react`, `send_file`, `publish_artifact`'s card, `request_decision` and a press on a card
  wait for it only so long (10 s, a file 1 min): the actor claims the command before
  acting on it, and a call that stops waiting takes it back, one atomic swap deciding which came first
  (`agent/bot/handover.rs`). Taken back, it never happens, and the agent reads that it is safe to try again; taken
  in time, the call waits for its result. A request that goes away (the agent cancelled it, or its MCP server gave
  up) takes it back the same way (`bot_send_withdrawn`).
- An MCP server that reached the host but got no answer (its own time limit, a host restarting mid-call) can't know
  whether the call was done, so it never says the host couldn't be reached: it says the call may have been done and
  how to check before doing it again (`search_history` for a message, `list_artifacts`, `work_status`, a
  `clientRequestId` for the network tools, …; `mcp/unanswered.rs`, `tool_call_unanswered`). Only a host it never
  connected to is "can't reach the Codync host".
- A bot request is answered in [the two bots' conversation](groups-and-replies.md#two-bots-conversations); nothing of
  it becomes a bubble in the recipient's chat. The reply reaches the sender as a turn of its own where it asked.
- The rules are the Messages paragraph of the frozen instruction snapshot (`chat/context.rs`); the `chat`
  server of the bot's own chat and of its chats in groups only points to it (`outbox::BOT_SERVER`), and a thread's
  server carries its own. In a group chat each `send_message` posts in the group as the bot. A session whose snapshot predates the current paragraph is told it once (`context::Missing`).
- The same server has `set_name {name}` and `set_instructions {instructions}` (`host/src/chat/profile.rs`): the
  bot changes its own name or instructions (its description) when the user asks it to, exactly as an edit in its
  settings would, and a notice ("Renamed to …", "Instructions updated") shows it in the chat. A name set this
  way ends automatic naming. Its `save_skill` writes a skill for the bot, which the user can turn on for others
  ([skills bots write](marketplace.md)).
- Each bot request (`send_message` to `bot:<id>`) leaves one notice in both bots' chats (`data.conversation`); clients draw the ones
  in a row in one conversation as one line, which opens
  [their conversation](bot-collaboration.md#what-the-host-stores).
- Clients never stream text into a bubble: the chat shows user messages, `final` agent entries,
  permission cards and notices (`isChat`). Nothing pops in and out while a turn runs.

## Bot reactions

- The `chat` server's `react {emoji, to?}` (`host/src/chat/reactions.rs`) goes through the bot's actor,
  which puts one emoji on the message the turn answers: in its own chat, the user's message that
  started the turn; in a group, the newest message its prompt showed from `to` ("user" or a participant's
  name), or from anyone else. Routines can't react. Each bot keeps one reaction per
  message; a new emoji replaces it.
- Stored as `data.botReactions: [{bot, emoji}]` beside the user's own `data.reactions`. The first one also
  records `data.contentRev`, the rev before it, which the unread count uses, so a read message stays read.
- Reactions are rare. The instructions allow them only where a person would react (thanks, a plain OK, big
  news, a real joke), never on a question or a request, and the host refuses a bot's reaction while it
  reacted to another of the chat's last 6 messages (`reacted_lately`); a turn whose only answer was that
  refused reaction says nothing and sends no push. A reaction can be the whole reply: a turn that reacted and sent no message
  doesn't fall back to its last text, and its push says "Reacted ❤️ to your message".
- Clients show each bot emoji as a chip with the avatars of the bots that chose it (up to three), after the
  user's own chips; it isn't tappable, and a bot that was deleted drops out. The terminal UI lists
  `❤️ Ann, Ben` after the user's reactions.

## Threads in the chat

A [thread](work.md)'s own transcript never enters the chat. Three things of it do:

- **Its approval cards**: a permission entry in the bot's chat with `data.thread = {id, title}` (the title is its
  task's) and `data.task`, the task's id, shown with the line
  `Work · <title>` and answered like any card (`respondPermission` reaches the thread's actor).
- **Its report**: read by the bot's side session in its (bot, thread) conversation; the conclusion comes to the chat
  as a host-started turn (`HostTurn::Conclusions`) whose reply is the bot's ordinary message, after an info notice
  `Settled with <title>: …`, which clients draw as the conversation's [capsule](conversations.md#capsule). The prompt is
  `from: host`, shows no bubble, and isn't the user's words to memory.
- **A report with no conversation to take it**: the same notice and turn, the report's words as its conclusion
  (`"<title>" finished in the background: …` or `"<title>" did not finish: …`).

The capsule above the composer isn't an entry: it is the bot's `work`.

## Turns the agent begins by itself

Claude Code begins a turn with no message from the host when work it left in the background ends, or when another of
the user's sessions messages it ([its own session messaging](bot-collaboration.md#the-agents-own-session-messaging),
off by default). In the bot's own chat that turn is one of the chat's (`agent/bot/background_tasks.rs`,
`HostTurn::Own`): the bot reads as working, its steps are in the trace, its approvals are cards, Stop ends it, and
its last message is a reply that alerts like any other, unless it is `(pass)`. A message the user sends meanwhile waits
for it. One that begins before the running turn is over goes on as part of that turn.

- The chat's agent is asked only for these turns (`Background::OwnTurns`, `_meta.codync.ownTurns`), not for the list of
  its background work: that is a thread's ([work](work.md#background-work-its-agent-reports)), whose task waits on it.
- When such a turn fails, the chat says why; no fallback agent takes it over, since there is no message to send again.
- `thread_agent_turn` (`chat: bot`) counts them; `own_turn_unshown` is one no chat showed, because it began in another
  of the bot's sessions (a routine's run) or while a turn of another session ran.

## While it works

The working line under the last message shows the bot's activity; composing a `send_message`
reads as **Typing…** (`activity()` in `agent/bot/tool_entry.rs`). The activity indicator shows an
animated orb, a short status and elapsed time, in a pill no wider than an agent bubble whose status
truncates to one line. Replies arrive as complete messages.

**Show thinking details** (Settings › Chat; each device's own choice, off by default) decides whether the pill
unfolds; off, it stays a plain status line. On, the pill ends in a chevron, and a tap (click) unfolds the running
turn's steps inside it:
the turn's thinking text, narration (never a `(pass)`), tool calls (MCP tools included) and plan, in order, with each
tool's output and diffs one more tap away. The pill widens to an agent bubble's width, the steps
scroll inside it past 280 pt and follow new ones until the reader scrolls up, and each turn starts
folded; the pill leaves with the turn. The host sets `bookkeeping` on every tool entry: `true` for
the bot's own bookkeeping (a `send_message` call, a `memory` MCP call, or a call naming a file in a
memory folder the bot sees), which the steps leave out, as the working line does. A host older than
2.25.0 sets none, so its tool calls stay out of the steps too. A turn with no steps yet unfolds to
**Nothing yet.**: some agents send no thinking text, and Claude's arrives only as its thinking ends.
Claude Code leaves an SDK session's thinking text out unless asked, so Claude bots start with
summaries shown (`--thinking-display summarized`, through `claudeCode.options.extraArgs` in
`agent/bot/launch.rs`). Whether Claude thinks stays the user's Claude Code setting; when it does, a
short thought's summary arrives in one piece when the thinking ends, a long one's in parts.

A Claude Code bot's subagents show in the steps (the unfolded pill and a task's thread alike):
each subagent's tool calls sit indented under the call that launched it, and that call carries a quiet second line
with the subagent's type, the tokens it used and how long it ran once it finished
(`general-purpose · 42.3k tokens · 6 s`), or `in background` for one launched in the background, which reports no
totals. The host stores the facts on the tool entries: `parent` (the `toolCallId` of the launching call) on each of
the subagent's calls, and `subagent` (`kind`, `model`, `background`, `tokens`, `toolUses`, `durationMs`, each kept
until an update sends it again) on the launch; other calls carry neither. A step whose launch isn't among the steps
shown stays where it is. The facts come from Claude's adapter only
([Claude Code](../upstream-agents/claude-code.md#subagents)); other agents' steps stay one flat list.

Devin names the subagent that made a call but never says the call ended. The host keeps that subagent's id on the
entry (`subagentId`) and, as the subagent ends, ends the calls it left open with its outcome; a call that comes after
that ends at once (`agent/bot/subagents.rs`, [Devin CLI](../upstream-agents/devin.md)). So all of a subagent's steps
show as running until it ends, and all as failed when it failed, whatever each one did. Those of a subagent whose end
doesn't come within the turn (one in the background, or one Devin never says ended) end with the turn.

### Tool calls

An MCP tool call never shows its raw name (`mcp__chat__add_task`, Codex's `chat.add_task`, an approval's
`chat-add_task: add_task`). The host reads all three (and a server an agent knows by another name, `codync-chat`)
in `agent/bot/tool_label.rs`, with the names other agents make up for Codync's own tools (`agent/bot/own_tool.rs`,
each read on its own agent alone: Copilot's `memory-read_memory`, Kilo's `memory_read_memory`, Goose's `memory: read
memory`, Qwen Code's `read_memory (memory MCP Server): …`, Hermes's `mcp__editor_memory_<hash>__read_memory`,
Antigravity's `MCP Tool read_memory` with its arguments, Gemini CLI's call id, and a line of code of oh-my-pi's or
OpenCode's that is that one call). A command keeps its own title, whatever it says. The host writes the call's `tool`
on its tool and approval entries: `server` (Codync's
name for it), `name`, `title` and `icon`, plus `site` for an outside service it knows. Clients only map `icon`
to a symbol; a call without `tool` (a command, a file, an older host) keeps its own `title`.

- **Title:** one English sentence, which every client translates through its `{token}` phrases. Codync's own tools
  read as what they do, with the argument that names their subject: **Add task: Fix login**, **Message thread:
  Fix login** (the task's title for its id), **Ask Scout for help** (the bot's name), **Run workflow**; a few read
  as their name in words (**List dev servers**). A Codync tool the host has no entry for reads the same way, with
  its server's symbol, and reports `tool_title_fallback`. An outside server's tool reads **GitHub · Create pull
  request**: the connector's name, or the server's, then the tool's name with its underscores as spaces,
  untranslated.
- **Icon:** a Codync tool draws the symbol the app already uses for the feature it acts on: `task` checklist
  (Threads), `thread` branch, `bot` and `workflow` the custom Bots and Workflows marks, `network` the custom
  codync-network mark, `memory` brain, `routine` clock, `connector` the MCP mark, `login` key, `extensions` grid,
  `computer` the "Using the computer" cursor, and so on (desktop `views/chat/tool-labels.ts`, iOS
  `Chat/ToolLabel.swift`, Android `ToolLabels.kt`). An outside tool draws its service's logo when `site` is known,
  else the MCP mark (`point.3.connected.trianglepath.dotted`). The terminal names the source in the label column
  instead.
- **Arguments:** the host keeps a call's arguments as `input` (ACP's `rawInput`), with every value under a key
  that names a credential (`token`, `secret`, `password`, `apiKey`, `authorization`, `cookie` …) replaced by
  `••••`, strings cut at 400 characters, 24 items and 4 levels deep, and at most about 6 KB in all (past it, only
  the top level, briefly) (`agent/bot/tool_input.rs`). Opening a call shows them as name and value rows above its
  output; an approval card shows them instead of the raw request.
- **An approval card shows the whole request** while it waits: the command, each file's patch and the arguments, with
  credentials hidden as above but nothing else shortened (`agent/bot/approval_request.rs`; a part the agent put only on
  the running call is taken from there). The card keeps them as `arguments`, without what its command and changes
  already say; `input` stays the shortened one a step has, for older apps. What the request's own text (`detail`) says
  too shows once, where older apps read it: in the arguments of a call with a label, in the text of any other. The one limit is 64 KB a part (`MAX_CARD`); past it the part ends in how many
  lines or characters are left out, and `approval_cut` is sent. A step's own output and patches stay cut at 6,000 bytes,
  and say so. Clients cut nothing: a part taller than 320 points scrolls inside the card with a note under it, and the
  terminal draws the card in full, with a line over the answers that counts what is above.
- **An answered request is one quiet line** (`requests.ts`, `RequestLine.swift`, `RequestLine.kt`, the terminal's
  `view/requests.rs`): what it did, the lines a change adds and removes, and how it ended only when that isn't "allowed
  once and done": **Failed**, **Denied**, **Never allowed**, **Always allowed**, **Allowed for this conversation**,
  **Cancelled**, **Expired**, **Asked again below**.
  - *What it did* is the tool's title (above), else the card's `summary`, which the host writes when it asks
    (`agent/bot/request_summary.rs`): a sentence from the files a change touches (`phrase`: **Edit notes.md**), the
    agent's own words for the call (`note`: Claude Code's `description`, Antigravity's `toolSummary`), the page or file
    it reads (`phrase`), or the command, shortened (`code`). A card from before `summary` keeps its title.
  - The agent's own words are its claim, not the request: on a waiting card they come last, as **Agent’s note: …**.
  - *Failed*: when the call it allowed fails, the host adds `failed` and the end of its output (`error`) to the card.
  - **Neighbours fold**: requests with nothing between them are one line, **Ran 4 commands** (**Used 4 tools** when any
    wasn't a command), with how many failed, were denied, always allowed, cancelled or expired after it. Only requests
    that ran count as ran. Anything else in the chat, a conversation's capsule too, ends the group, so the chat's order
    is never changed.
  - *Opened*, a request shows the command (with a copy button) or the change once, the error when it failed, then how it
    was answered, when and where; **Details** has its other arguments. A group opens to each one's own line. In the
    terminal a click, or `o` on the picked line, opens everything at once. `requests_opened` counts it.
- **An approval's output:** an approval card carries the id of the call it asks about (`toolCallId`), whose tool entry
  holds what the call returned. On the desktop an answered card's **Details** has that output too (`LivePermission`
  in `ChatRows.tsx`, which looks among the entries of the card's own chat: a [thread](work.md#approvals)'s card shows
  no output, as its calls are in the thread's transcript). The other clients' answered cards show the request, and the
  error of a failed one; there the output is only in the steps, so only while the turn runs. Codex asks about an MCP call without naming it,
  so its adapter puts the card on the running call that fits ([Codex](../upstream-agents/codex.md)). When no running
  call of that tool is still without a card, or several are and none has the request's arguments, the card stands alone
  and never shows the output.
- The same title is the working line (`activity`), the approval's **Needs approval: {tool}** (whose slot the
  clients translate too) and the push.

On the terminal, with thinking details turned on (`^k` › Show thinking details, kept in
`tui-thinking-details`), `>` or a click on the working line unfolds the steps under it (their last
14 lines), and the working line keeps the count of steps so far.

Once a turn is over no client shows its steps, except the terminal on a task's thread page. The host keeps them all the
same, with what the turn wrote but didn't send and each `(pass)`.

On desktop, hovering over a text message or reaching its action row with the keyboard exposes Copy beside the reaction
and reply actions. A clicked button keeps the focus, but the row still goes with the pointer.
More appears for extra actions such as copying an image or its name and deleting a failed message.
Right-click still copies a selection. The phones keep Copy in the long-press menu.

## Motion and scrolling

- A message arriving while the list follows the newest pops in: 0.24 s,
  `cubic-bezier(.23, 1, .32, 1)`, from 12 pt lower at 94 % scale (iPhone: `ConversationLayout` in
  `ConversationList.swift`; Android: `RowIn` in `RowArrivals.kt`; desktop: `.row-in` in `chat.css`;
  reduced motion: a 0.12 s fade on Android and desktop, none on iPhone). The reader's own message
  takes longer, 0.4 s on `cubic-bezier(.33, 1, .68, 1)`, so the rows are seen moving up rather than
  jumping (`Motion.send` on both phones, `--send` on the desktop). On Android the glide down takes
  that time too; on the desktop the new row opens from no height, and the follower moves the earlier
  rows up with it. The terminal has no such motion.
- The reader's own message pops in on every send, wherever the list was: at the end the list moves
  up to it in the same motion; scrolled up, it pops in while the list glides back down. A send is the
  newest message row, the working line under it not counting, whose id is new: the computer's copy of
  an optimistic message keeps its `user-<nonce>` id, so it never goes in twice (iPhone:
  `ConversationUpdate.swift`; Android: `Arrivals`; desktop: `arrivals.ts`).
- The list stays pinned to the bottom while the reader is there; scrolling up releases it and the
  round "Jump to latest" button brings it back. Sending always returns to the bottom.
- On the phones, rows scroll under the glass composer, but while the list is pinned to the bottom
  nothing shows under it: a row going in or growing (a reply streaming, a tool's working line) is
  laid out there before the list moves up to it, so it rises from the composer's top edge instead
  of showing through it (iPhone: `ConversationContainer`'s mask in
  `ConversationCollectionView.swift`; Android: the clip in `ConversationList.kt`). Dragged or scrolled up,
  rows show under the composer again; a jump back clips once it lands. The desktop's follower
  moves to the end in the same frame as the growth (`ChatLog.tsx`'s `ResizeObserver`, before
  paint), and the terminal draws nothing under its composer, so neither needs it.
- Opening or closing the phone keyboard keeps a bottom-following chat on its latest message;
  reading older messages preserves that position. iPhone viewport updates do not count as user
  scrolling and wait for any active touch to finish before applying a deferred bottom follow.
  They move the list inside SwiftUI's update (in step with the keyboard's animation) without
  laying out its rows there: the rows follow in the next layout pass. Laying them out inside the
  update re-entered UIKit's layout, which crashed or froze long chats. `apps/maestro/chat-keyboard.yaml`
  opens and closes the keyboard over a long chat on both phones, at its end and scrolled up.
  Android already follows viewport/padding changes; desktop observes transcript resizing, and
  the terminal renders its bottom-relative scroll position without a software keyboard.
- iOS 26+ uses the native circular Liquid Glass button for "Jump to latest", with a material
  fallback on older iOS. Android and Electron retain their platform controls; neither exposes
  Apple's native Liquid Glass button API. The terminal keeps its keyboard action.
- iPhone: earlier messages load when the top of the chat comes into view, so a short chat never
  shows a lasting spinner. Pulling down past the top sweeps in the `arrow.clockwise` symbol; letting
  go of a full sweep (`PullToRefresh.swift`) reconnects to the computer while the chat waits just
  below the loading orb that takes the arrow's place, then eases back. A pull that isn't full refreshes nothing. The desktop
  reconnects from the computer menu instead.
- Android: the phone stores each chat on disk and holds only a window of it in memory: the newest
  300 messages of the open chat (and of the chat a thread is open over), the newest 30 rows of every
  other chat, the chats with the latest messages first, within 3 million characters for all of
  them together (past it a chat keeps only its newest row). A refresh reuses the rows it already
  holds instead of reading them again. When loading runs out of memory, the chats on screen stay as
  they were and the rows paged back are let go (`chat_out_of_memory`; not yet seen on a device).
  Earlier messages load once the top of the chat is on screen: rows the phone already stored come
  first, then a page from the computer, and the window grows by 200 messages each time. It stops at
  3,000 messages or a per-chat memory budget (tool-heavy chats sooner); the iPhone pages to the
  first message. `apps/maestro/history.yaml` scrolls a long chat back to its first message on both phones.
- The terminal UI lists the same messages; its steps line goes under the turn's last message.

- Electron keeps the activity row mounted during its 0.42 s exit and animates its height,
  opacity and a small scale change together. The transition honors Reduce Motion and reverses
  when work restarts during an exit. iPhone conversation insertion, removal and scrolling
  keep their existing animations.
