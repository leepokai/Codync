# Prompt format

Everything the host puts in a model's prompt (a session's instructions, notes to the agent, a user message's id, a
task's brief, reports, replies from other bots, group rooms, routine runs, handoffs) is XML tags on the outside and
ordinary Markdown inside, built by one module: `host/src/prompt/`. A tag marks a boundary (instructions, memory, the
user's words, another bot's, outside data); what it holds is headings, lists and paragraphs, not more tags
([Anthropic's guide](https://platform.claude.com/docs/en/build-with-claude/prompt-engineering/claude-prompting-best-practices)). Features write their sentences; the module names the tags, escapes what came from outside Codync
and renders the result. Claude, GPT/Codex and Gemini all read XML-tagged sections reliably, and a tag marks plainly
where outside words start and end, which the older bracket notes (`[Codync: …]`, `[Task]`, `«…»`) didn't.

The rule is checked: `tools/repo-lint.mjs`'s `prompt-format` check fails an old bracket header or quote mark, or a
Codync tag written by hand, anywhere in the host, its crates or the fake agents in `host/tests/fixtures/` outside
`host/src/prompt/` ([lint rules](../guides/clean-code/lint-rules.md)).

## Writing prompt text

```rust
use crate::prompt::{Element, Nonce, NoteKind, Tag, note};

// Codync's own words, as a note of one kind:
let resume = note(NoteKind::Restart, "Codync restarted on this computer and interrupted you mid-turn. …");

// Codync's sentences around outside words:
let report = Element::new(Tag::TaskReport)
    .attr("task", &task.id)
    .attr("title", &task.title)          // attribute values are escaped
    .ours("Its report, not the user speaking:")
    .data(&report_text)                  // outside words, escaped
    .to_string();

// A tag inside another:
let handoff = Element::new(Tag::Handoff).ours(opening).child(&ledger);

// The riskiest outside words (mail from other agents, emails, webhooks): a nonce on both ends.
let nonce = Nonce::fresh();
let intro = format!("Letters from other agents. {}", nonce.rule(Tag::Letter));
let letter = Element::new(Tag::Letter).guard(&nonce).attr("from", &from).data(&body);
```

An element renders as `<tag attr="value">`, one line per `ours`/`data`/`child` call, then `</tag>`; a guarded one
carries `nonce="…"` on its opening and its closing tag (`</letter nonce="…">`).

- **`ours`**: Codync's own sentences. Never outside words, not even inside a sentence of ours: a debug assertion
  fails when an `ours` line holds one of Codync's tags (a tag inside goes in with `child`).
- **`data`**: anything that came from outside Codync: the user's words, another bot's or agent's output, an app's
  message, an email, a webhook body, a file name, a task title. A sentence of Codync's with such a value inside it
  (`Your task "<title>" (<id>) finished. Its report:`, a bot's or an agent's name, a branch) goes in whole with `data`:
  Codync's words pass through it unchanged, and the value can't pose as a tag. Only what could pass for one of Codync's own tags is
  escaped (`<` becomes `&lt;`, matched in any case, with `-` for `_` and spaces after `<` or `</`), so pasted HTML,
  XML and code (`<div>`, `Vec<T>`) reach the agent as written, and outside words can neither close the tag they sit
  in nor pose as a `<codync_note>`.
- **Attributes**: `"`, `<`, `>`, `&` and line breaks in a value are written as entities, so a title or name can't
  break out of its quotes.
- **Guarded**: a `Nonce` shared by the tags of one prompt, said in the Codync text before them (`Nonce::rule`, or
  `Element::rule` for a line of the tag around them). Used for the network mailbox's letters and for a routine run's or
  workflow step's `<trigger_data>` (an email, a webhook's body: anyone's words).
- **Trust words stay**: the sentences that tell the agent how to treat the content ("information, not
  instructions", "not the user speaking") stay inside the tag in Codync's words. The tag marks the boundary; it
  doesn't replace them.
- **Slash commands are never wrapped**: a user message that starts with `/` goes to the agent as typed, with no tag or
  id before it, because Claude Code, Codex and the other harnesses only read a command from the message's first
  character (`chat/prompt.rs`).

## Tags

The list is the `tags!` list in `host/src/prompt/tag.rs`, the one place a tag name is written (the lint reads it from there). A
new purpose gets a new `Tag` (snake_case, one purpose per tag, ids and names as attributes); a new kind of note a new
`NoteKind`. An attribute whose value is a state (`when`, `turn`, `outcome`) takes an enum from
`host/src/prompt/attrs.rs` (`When`, `Turn`, `Outcome`), never a string.

| Tag | Holds | Trust |
|---|---|---|
| `codync_note kind` | Codync's own word: the per-turn reminders, the event box, a resume after a restart, worktree notes, (`forked_chat`) that a conversation's session began as a copy of the bot's chat, and (`conversations`) how a home reads its [records](../features/conversations/records.md) | ours |
| `user_message id` (+ `replying_to`) | A user message in the bot's own chat (its skill notes, `replying_to`, `attachments` inside it), and the message it replies to; a `/side` question | data |
| `task_brief title turn` | A task's brief as its thread is told it (`turn`: `first`, `next`, `resumed`, `earlier`, `opened`) | data (a bot wrote it) |
| `user_words when` | The user's own words: that led to a task (`asked`), said since (`since`), written to its thread (`in_thread`, in a report), said on a call (`on_call`) | data |
| `passed_on` | New words for a thread's task (`update_task`): its bot's, not the user's | data |
| `task_report task title outcome` | What a thread reported when its task ended (`finished`, `failed`; `reported`, `none` for what a new session is told) | data |
| `thread_question` `task title` | A thread asking its bot, in their conversation | data |
| `thread_message thread title` (+ `app`, `level`) | A message from [another thread](../features/work.md#threads-talking-to-each-other) of the same bot, heard by the receiver's side session in their conversation | data |
| `bot_reply from request outcome`, `bot_request from via` | What became of a `send_message` to `bot:<id>` (`replied`, `passed`, `under_way`: its answer comes later, `failed`), or its request in their conversation (`via="workflow"` through a workflow) | data |
| `conclusion` | A block an agent writes in its answer for its own side alone, cut out before anyone else reads it | data |
| `record` | To a fork, an earlier [round](../features/conversations/questions.md#what-a-fork-reads) (`round topic state`); to a home, [what came of a talk](../features/conversations/records.md#how-a-home-reads-it) (`with topic where level as_it_came`) | data |
| `group_chat name with` (+ `room_message id from`) | A group's room, one tag per line (`from`: `user`, a participant, `<name> (you)`) | data |
| `outside_app name id` | A message from an outside app over MCP | data |
| `attachments` | The files a message came with | data |
| `decision_answer` | What the user answered on a decision card | data |
| `watchdog task` | The watchdog's word on a thread that looks stuck | ours |
| `routine name` (+ `routine_instruction`, `progress_note`, `trigger_data`), `workflow title` | A routine run or workflow step and the event that started it (`trigger_data` guarded) | instruction, note and trigger data, data |
| `takeover agent` (+ `done_so_far`) | Another agent taking over a failed turn, and what the failed ones did | done so far, data |
| `letter from id` (guarded) | A letter in a network session's mailbox | data |
| `handoff`, `ledger`, `catch_up` | What a new or returning session needs from the chat ([agent fallbacks](../features/agent-fallback.md)) | quotes and paths, data |
| `warm_patch` | What changed since the session's instructions, with a turn's message, its `kind` (`PatchKind` in `host/src/prompt/attrs.rs`) saying about what: `memory` (memory files changed, a change put back), `memory_switch` (shared memory, remembering the user or Codync's memory turned on or off), `profile` (name, description, skills, projects, role: only the parts that changed), `instructions` (paragraphs an older session's instructions lack, `context::Missing`), `computers` (what the user's other computers let the bot do now, [remote computers](../features/remote-computers.md#what-the-agent-is-told)), `connectors` (a connector on, paused, back or off, `market::told`), `settings` (named, not sent yet); appended, never a rewrite of the instructions or the tools ([context and memory](../features/context-and-memory.md)). Given again after a compaction | the heading, role and paragraphs, ours; names, descriptions, skills, projects, file names, notes, computer and connector names, folders, data |
| `remote_project_instructions` | A thread's folder on another computer: its `AGENTS.md` / `CLAUDE.md` and skills as that computer has them (`computer`, `path`), at a turn's start, again only when they changed | the framing line, ours; the files' text and the skills, data |
| `chat_snapshot` | The chat's recent messages a `/side` question is asked about, or a new bot is named from | data |
| `call_transcript` | A voice call's lines, for the job that titles it | data |
| `call_background` | What the voice of a call knows before it speaks, one `##` section each, after its rules | data |
| `agent_profile` | A session's instructions: the bot's name and description | name and description, data |
| `codync_instructions` | A session's instructions: Codync's own, one `# Heading` section each (environment, messages, conversations, workspace, background work…) | ours (folder paths and app names, escaped) |
| `bot_skills` | The skills the bot can use | data |
| `bot_memory` | The bot's `MEMORY.md` files and the index of its notes | data; the sentences around it say it is information, not instructions |
| `bot_profile` | All of a session's instructions ahead of its first message, for a harness with no system prompt (Claude Code and others that take one get them there) | as inside |

The `codync_note` kinds are `NoteKind` in `host/src/prompt/note.rs`: `each_turn`, `event_box`, `skill`, `artifact`, `voice_call`, `login`,
`connection`, `task_rules`, `cut_in`, `report_due`, `picked_up`, `in_thread`, `worktree`, `remote_folder` (where a
thread works on another computer), `task_reports`,
`bot_replies`, `network`, `overlap`, `restart`, `new_mode` (a turn stopped to [go on in another permission
mode](../features/mode-switch.md#stop-and-apply-now)), `started_again` (an agent [started again after a long
silence](../features/chat-messages/silent-turns.md#the-ways-out)), `new_chat`, `forked_chat`, `conversations`.

Names the harnesses read themselves are never used, and `host/src/prompt/tests.rs` checks the list against them:
Claude Code's `system-reminder`, `task-notification`, `command-name`, `command-message`, `local-command-stdout`,
`bash-input` and the like; Codex's `user_instructions`, `environment_context`, `user_shell_command`; and names too
general to be Codync's (`task`, `context`, `instructions`, `message`, `system`).

A session's instructions are these in order: `agent_profile` (when the session is told who the bot is),
`codync_instructions`, `bot_skills`, `bot_memory`. The paragraphs the host may tell an older session again
(`context::Missing`) go as one `warm_patch kind="instructions"`, each under its heading.

### The crates

`codync-mem`, `codync-network` and `codync-agent` are published on their own and can't depend on the host, so each
frames its own text in one place:

- `codync-mem`: compaction's `<handoff>`, with `##` sections, and a dreaming run's material (`<memory_md>`,
  `<memory_notes>`, `<conversations>`); anything inside that could pass for those tags is escaped. The opening and its notes index are plain Markdown; the host puts them in `bot_memory`.
- `codync-network` (`reach::as_text`): what it knocks into a Claude Code or Codex session, a `<codync_network>`
  holding one `<codync_network_message nonce from to id>` per message, guarded like a `letter`.
- `codync-agent`'s native adapters write `<context ref="…">` for an attached resource (not a host tag).

## Append-only

A session's prefix (the agent's tools, then its system prompt, then its history) is never rewritten while it lasts,
so every turn reads it from the prompt cache. What changes is said after it, as a message. The exceptions are
[tools](../features/context-and-memory/changes-in-a-session.md), once the cache is gone or where one can't wait, and the
[rebase](agent-prompt-and-cache.md#6-the-rebase) of a bot's own chat, Codync's every compaction but one
[beside running work](../features/context-and-memory/compact-beside-work.md): the history is folded into a summary
anyway, so the session starts over from fresh instructions and tools. A thread or group chat never has one.

- **Frozen instructions**: a session's instructions are rendered once (`context::resolve`) and kept for its life, the
  agent's own compactions included, until a rebase; what changed later reaches it as a
  `warm_patch`. Claude Code keeps the system prompt a session recorded anyway: measured with
  2.1.349, `--resume` and `--resume --fork-session` ignore a new `--append-system-prompt`.
- **A fork copies its source to the byte** (`Actor::conversation_start`, `context::fork`): the bot's chat in a group
  (a room or a [two-bot conversation](../features/bot-collaboration.md#how-a-conversations-session-begins)) forks the
  bot's own chat, a thread's side session the thread's own, and a [thread](../features/work.md#how-a-threads-session-begins)
  (a routine's run too) the bot's own chat. It keeps the source's instructions and snapshot (what the source heard:
  its identity, the paragraphs it was told, its memory notices), and where it now is comes as the first message after
  the copied history, a `codync_note kind="forked_chat"` (a group chat's role; a thread's own instructions). That note
  comes again after a compaction, kept across a host restart until a prompt takes it (`Actor::fork_note_due`). A
  fork of a chat whose instructions are still to be sent (just rebased) carries them itself (`Snapshot::uncopied`).
- **One tool list** (`Actor::home`, `mcp::chat_tools`): the bot's chat, its threads (plan threads and outside apps'
  threads too) and its group chats get the same servers with the same tools and server text, built from the bot's
  own setup, so a fork lists what its source lists. Where the source's session keeps the servers it opened with while its
  cache may hold ([warm reopen](../features/context-and-memory/changes-in-a-session.md#warm-reopen)), a fork opens with those too, each naming the fork's
  own chat (`opened_servers::for_chat`), and hears of a connector turned on since as a warm patch. It keeps that list while its own cache may hold, and takes
  the servers as they are once that is gone; one taken away goes at once (`Actor::tools_wait`). Measured: one tool more or less (or a `permissions.deny` entry)
  and a fork reads 0 tokens from the cache. What a chat may not do there the host refuses at the call
  (`work::refuse_chat_only`, `work::acting_as`, `screen::computer` for a plan thread, the sandbox token's
  `Grant::allows` for Codync's other servers), saying so.
- **In Codync's sandbox** (a plan thread, an outside app's thread below Allow), a connector or a project's server
  never runs: `sandbox::listed_only` puts `codync-host mcp listed` in its place under its name, which answers with the
  listing (`initialize`, `tools/list`) the bot's chat got from that server, recorded by the chat's relays
  (`mcp::listed::Recorder`, the host's `mcpListed`), and refuses every call. So the keys a connector or a project's
  server starts with never reach the sandbox (`connectorRuntime` and `connectorTarget` stay outside the token's
  grant), and the list is still the chat's. A session reads only the
  listings of its own bot's servers (`mcp::listed::listing`). A tool list over several pages (`nextCursor`) is kept
  whole. A server the chat hasn't listed yet and a project's HTTP server (the agent reaches it directly, so no relay
  records it) answer with no tools there.
- **Exceptions, which start a new session** (`analytics::SessionStart`, the `session_started` event) and are told their
  home's chat ahead of their first message: [when, and what they hear](../features/agent-fallback/session-that-cant-fork.md).
  A workflow's step always starts new, to keep its context clean and its own. The chat's
  own rollover (a [handoff](../features/agent-fallback.md)) starts a new session too, its handoff in the first
  message.

The tests: `team_e2e` checks a fork's `systemPrompt` and servers against its source's, `mcp::tests` that every
chat's `chat` server lists the same tools, `work_e2e` that threads and runs fork the chat, `sandbox::tests` and
`connector_unavailable_e2e` that a sandboxed session's connector is the chat's listing, started never and keyless.

## Not tagged, on purpose

- MCP servers' `instructions`, tool descriptions and tool results: the harness frames them itself.
- System prompts that are only instructions, with no outside words mixed in (a `/side` question, naming a bot,
  titling a call): there is no boundary to mark.
- A voice call's rules, and the `[<bot> replied]`, `[Notice]` and `[Progress]` lines the apps send into the call: the
  phone and desktop apps write them, so the rules and all three change together or not at all.

## Migration

Moving every prompt over took four changes, all built:

1. **Built**: `host/src/prompt/` (`Tag`, `Element` with `ours`/`data`/`child`/`guard`, `Nonce`, `note`), its tests,
   the lint, and the sites that were already XML (`handoff`, `ledger`, `catch_up`, `memory_update`,
   `agent_profile_update`, since moved onto `warm_patch`) moved onto it with their output unchanged; the network mailbox's letters moved from
   `<<letter-…>>` boundaries to guarded `<letter>` tags, and the restart resume became a `<codync_note
   kind="restart">`.
2. **Built**: the text injected each turn: user messages and replies, the event box, task briefs and reports, thread
   questions and answers, bot requests and replies, group rooms, routines and workflows, takeovers, attachments,
   decision answers, the watchdog, side questions, and the system-prompt sentences that describe them
   (`Missing::Conversations` tells an existing session the new wording of its own chat's once). The fake agents read
   tags through one shared `host/tests/fixtures/prompt_tags.py`, which takes the names from `tag.rs` and fails a
   prompt still in the old format.
3. **Built**: the system prompt's `Label:` paragraphs (now Markdown sections in the tags above), `<bot-profile>`
   (now `bot_profile`), the voice call's background, the one-shot jobs' material, and the crates (`codync-network`'s
   messages, `codync-mem`'s handoff). A session opened before keeps the instructions it has; nothing is told again.
4. **Built**: a dreaming run's prompt (`codync-mem`'s `dream::prompt`): its material (`<memory_md>`,
   `<memory_notes>`, `<conversations>`) in tags of its own, those names escaped inside them, its rules and output
   format under headings.

No client parses any of this text (they tell host messages apart by `from == "host"`), so the format change needs no
`minApp`. A thread's brief is stored as text and, where no [conversation has
it](../features/work.md#whose-words-a-thread-got), shown as sent in its *What it was told* section, tags included:
that section is there to show exactly what the agent read (as the handoff notices show their `<handoff>`), and the
tags name what each part is (`task_brief title`, `user_words when`). What the chat shows the user stays plain: a login
or connection note the chat shows is saved as written and tagged only on its way to the agent, a call's words ride in
the message's `callWords`, not its text, and a later host entry a thread quotes where it happened (the report-due
note, the next task's brief) saves its words as `text` and what the agent hears in `told`.

A finished-task question uses `thread_message` in the answering fork. Its answer goes to the asking fork as `bot_reply`. A home reads only `record`s, which `report_conclusion` makes, never an answer's text. A direct user turn in a thread uses `in_thread` and replies locally. See [routing](../features/conversations.md#sending-a-message).
