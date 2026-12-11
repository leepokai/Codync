# Prompt format

Everything the host adds to an agent's prompt (notes to the agent, a user message's id, a task's brief, reports,
replies from other bots, group rooms, routine runs, handoffs) is written as XML tags, built by one module:
`host/src/prompt/`. Features write their sentences; the module names the tags, escapes what came from outside Codync
and renders the result. Claude, GPT/Codex and Gemini all read XML-tagged sections reliably, and a tag marks plainly
where outside words start and end, which the older bracket notes (`[Codync: …]`, `[Task]`, `«…»`) didn't.

The rule is checked: `tools/repo-lint.mjs`'s `prompt-format` check fails an old bracket header or quote mark, or a
Codync tag written by hand, anywhere in the host, its crates or the fake agents in `host/tests/fixtures/` outside
`host/src/prompt/` ([lint rules](../guides/clean-code.md#lint-rules)).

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
| `codync_note kind` | Codync's own word: the per-turn reminders, the event box, a resume after a restart, worktree notes, (`forked_chat`) that a conversation's session began as a copy of the bot's chat, and (`conversations`) what other bots asked it in [their conversations](../features/bot-collaboration.md) since its chat last heard, the requests' own words as data | ours |
| `user_message id` (+ `replying_to`) | A user message in the bot's own chat (its skill notes, `replying_to`, `attachments` inside it), and the message it replies to; a `/side` question | data |
| `task_brief title turn` | A task's brief as its thread is told it (`turn`: `first`, `next`, `resumed`, `earlier`, `opened`) | data (a bot wrote it) |
| `skills_update` | The complete skill list for a handed-out task, replacing every earlier list for that task. `Skills: none.` replaces the earlier list with an empty one. | replacement instruction, ours; skill list, data |
| `user_words when` | The user's own words: that led to a task (`asked`), said since (`since`), written to its thread (`in_thread`, in a report), said on a call (`on_call`) | data |
| `passed_on` (`ask="true"`) | What the bot's chat passed on to a thread (the bot's words, not the user's), or asks it | data |
| `task_report task title outcome` | What a thread reported when its task ended (`finished`, `failed`; `reported`, `none` for what a new session is told) | data |
| `thread_question`, `thread_answer` `task title` | A thread asking its chat, or answering it | data |
| `thread_message thread title` | A message from [another thread](../features/work.md#threads-talking-to-each-other) of the same bot | data |
| `bot_reply from request outcome`, `bot_request from via` | Another bot's reply to `message_bot` (`replied`, `failed`), or its request in their conversation (`via="workflow"` through a workflow) | data |
| `group_chat name with` (+ `room_message id from`) | A group's room, one tag per line (`from`: `user`, a participant, `<name> (you)`) | data |
| `outside_app name id` | A message from an outside app over MCP | data |
| `attachments` | The files a message came with | data |
| `decision_answer` | What the user answered on a decision card | data |
| `watchdog task` | The watchdog's word on a thread that looks stuck | ours |
| `routine name` (+ `routine_instruction`, `progress_note`, `trigger_data`), `workflow title` | A routine run or workflow step and the event that started it (`trigger_data` guarded) | instruction, note and trigger data, data |
| `takeover agent` (+ `done_so_far`) | Another agent taking over a failed turn, and what the failed ones did | done so far, data |
| `letter from id` (guarded) | A letter in a network session's mailbox | data |
| `handoff`, `ledger`, `catch_up` | What a new or returning session needs from the chat ([agent fallbacks](../features/agent-fallback.md)) | quotes and paths, data |
| `memory_update`, `agent_profile_update` | The bot's memory files or profile changed ([context and memory](../features/context-and-memory.md)) | heading and role, ours; names, descriptions, skills, projects, file names and notes, data |
| `chat_snapshot` | The chat's recent messages a `/side` question is asked about | data |

The `codync_note` kinds are `NoteKind` in `host/src/prompt/note.rs`: `each_turn`, `event_box`, `instructions` (a
paragraph an older session's instructions lack, `context::Missing`), `skill`, `artifact`, `voice_call`, `login`,
`connection`, `task_rules`, `cut_in`, `report_due`, `picked_up`, `in_thread`, `worktree`, `task_reports`,
`bot_replies`, `network`, `restart`.

Names the harnesses read themselves are never used, and `host/src/prompt/tests.rs` checks the list against them:
Claude Code's `system-reminder`, `task-notification`, `command-name`, `command-message`, `local-command-stdout`,
`bash-input` and the like; Codex's `user_instructions`, `environment_context`, `user_shell_command`; and names too
general to be Codync's (`task`, `context`, `instructions`, `message`, `system`).

### The crates

`codync-mem`, `codync-network` and `codync-agent` are published on their own and can't depend on the host, so each
frames its own text in one place: `codync-mem`'s compaction writes its `<handoff>` (the lint allows that file), and
`codync-agent`'s native adapters write `<context ref="…">` for an attached resource (not a host tag).

## Migration

Moving every prompt over is three changes:

1. **Built**: `host/src/prompt/` (`Tag`, `Element` with `ours`/`data`/`child`/`guard`, `Nonce`, `note`), its tests,
   the lint, and the sites that were already XML (`handoff`, `ledger`, `catch_up`, `memory_update`,
   `agent_profile_update`) moved onto it with their output unchanged; the network mailbox's letters moved from
   `<<letter-…>>` boundaries to guarded `<letter>` tags, and the restart resume became a `<codync_note
   kind="restart">`.
2. **Built**: the text injected each turn: user messages and replies, the event box, task briefs and reports, thread
   questions and answers, bot requests and replies, group rooms, routines and workflows, takeovers, attachments,
   decision answers, the watchdog, side questions, and the system-prompt sentences that describe them
   (`Missing::Conversations` tells an existing session the new wording of its own chat's once). The fake agents read
   tags through one shared `host/tests/fixtures/prompt_tags.py`, which takes the names from `tag.rs` and fails a
   prompt still in the old format.
3. The system prompt's `Label:` sections and the crates (`codync-network`'s messages, `codync-mem`'s dreaming).

Until then the lint's `PROMPT_PENDING` table in `tools/repo-lint.mjs` lists each file that still holds old-format
lines and how many: a count may only go down, so no file adds another, and the table is empty once step 3 lands.

No client parses any of this text (they tell host messages apart by `from == "host"`), so the format change needs no
`minApp`. A thread's brief is stored as text and shown as sent in its *What it was told* section, tags included: that
section is there to show exactly what the agent read (as the handoff notices show their `<handoff>`), and the tags
name what each part is (`task_brief title`, `user_words when`). What the chat shows the user stays plain: a login or
connection note the chat shows is saved as written and tagged only on its way to the agent, a call's words ride
in the message's `callWords`, not its text, and a later host entry a thread quotes where it happened (the
report-due note, the next task's brief) saves its words as `text` and what the agent hears in `told`.
