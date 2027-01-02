# Context and memory

How a bot keeps its instructions, context and long-term memory. Codync owns memory; the ACP harness owns the
conversation and compaction. The design, including what is still to come, is in
[bot memory and compaction](../design/bot-memory.md).

## Transcript, context and memory

| | Where | Owner | Lifetime |
|---|---|---|---|
| Transcript | SQLite `entries`, and [a step's whole texts](context-and-memory/whole-step-texts.md) | Codync | One persistent chat per bot; replies quote the message they answer |
| Model context | ACP session (`bots.session_id`) | The harness | Until *New session* (the bot's menu, or `/new`), a rollover (Fresh conversations), a failed resume, an agent/model/command/folder change, or a sign-in the agent can't carry over; each [fallback agent](agent-fallback.md) keeps its own, parked while another answers |
| Long-term memory | Markdown files per layer (`MEMORY.md` and notes); versions and who wrote what in SQLite `memory_*` tables | Codync: the bots, through their tools or their own file tools, and dreaming | Forever, across sessions |

Codync never replays the transcript into a session. Each turn sends only the new message(s); the harness keeps
its own context and compacts it itself.

## Instruction snapshot (`host/src/chat/context.rs`)

- The bot's instructions are rendered once, in English and kept general: profile (name, description), how to
  message the user, where the user is (Codync's apps, not the engine's own CLI; one conversation that goes on, with New session in the bot's menu or `/new` to start over),
  that Codync's instructions are defaults (`PRECEDENCE`, in every session and thread: they apply where the user's own
  instruction files, engine settings, skills, hooks and memory rules say nothing; where those conflict with them or
  a task's brief, the user's win, and the steps they require are part of the work; it covers how the work is done, never where the
  bot may work, its permissions or its Codync settings; a session whose snapshot predates it hears it with each
  message instead, in its own chat, groups and threads alike: `context::precedence_reminder`), other conversations, workspace, skills, plus the memory section. The bot's chat in a group gets the same instructions (`context::render_bot`) with the `GROUP` paragraph in place of "Other conversations" (`OWN_CHAT`): what that chat is, what it sees, and what to keep in memory there (**From a group chat** below). How to use each tool
  lives with the tool (MCP server instructions, tool descriptions), not here. They're stored as a snapshot in `kv` under `context.<bot>`, one per **session**,
  and don't change for as long as it lasts, the agent's own compactions included, until a rebase. This keeps the prompt byte-identical so the prompt
  cache stays warm. They're written as XML tags around Markdown: `<agent_profile>`, `<codync_instructions>` (one
  `# Heading` section per paragraph), `<bot_skills>`, `<bot_memory>`, with names, descriptions, skills and memory
  escaped so they can't close a tag ([prompt format](../architecture/prompt-format.md)).
- How the snapshot reaches the agent (`Instructions` in `agent/bot`):
  - **Claude** (`agentCapabilities._meta.claudeCode` present) receives it as a real system prompt:
    `_meta.systemPrompt.append` on `session/new` and `session/load`. It survives compaction.
  - **An agent advertising ACP `sessionCapabilities.systemPrompt`** receives it as `systemPrompt`
    (`append`) on `session/new` and `session/load`, and keeps it across compaction.
  - **Every other harness** receives it in the first message of each session (`<bot_profile>…</bot_profile>`; repeated with each message until one carrying it succeeds, the snapshot's `unprompted`, kept across a host restart),
    and once more, marked as replacing the earlier one, on the first message after a compaction.
- A [thread](work.md#how-a-threads-session-begins) begins as a fork of the bot's chat, keeping that chat's snapshot
  ([append-only](../architecture/prompt-format.md#append-only)), and hears its own instructions as a note after the
  copied history; one that [can't be a fork](agent-fallback/session-that-cant-fork.md) is told the chat so far and gets a fresh snapshot
  rendered for where its task came from (`render_thread`): a task the bot handed out is told the task
  alone (no name, description or memory, so no memory-change notice or profile update either); a thread the user
  started, a routine's run is told who the bot is, without the chat's own paragraphs. Its
  snapshots are kept with its bot's (`context.<bot>` under `BotConfig::owner`).
- **Compaction** summarizes the conversation and nothing else: the instructions aren't rendered again, and a session
  the agent holds is never loaded again for them (loading it would stop Claude Code and whatever it runs in the
  background, [work](work.md#background-work-its-agent-reports)). Codync advertises
  `clientCapabilities.session.compaction`. Each completed `compaction_update` (deduplicated by `compactionId`)
  increments `context.epoch.<bot>`; for an agent that has never sent one, so does its `usage_update.used` falling
  below half of a previous value of at least 20k (a stream's start reports zero use before the model has answered,
  which is not a reading, issue #496). The summary may drop what the conversation was told since the instructions, so
  that goes with the next message again: profile updates, the paragraphs the instructions predate, the memory files
  changed since, and memory switches. A harness that got its instructions in a message gets them again too.
- [**Warm patches.**](context-and-memory/changes-in-a-session.md) Whatever changed since a session opened that it hasn't heard reaches it with its next message as
  `<warm_patch kind="…">` elements, one per kind (`PatchKind`: `memory`, `memory_switch`, `profile`, `instructions`,
  `computers`, `connectors`), never by rewriting its instructions or its tools, so the prompt cache holds. Each kind
  keeps its own ledger, is said once once its turn went through, and again after a compaction; each patch that went
  out is a `warm_patch` event (`agent`, `kind`), and `turn_finished` counts them in `patches`. Folding them back into
  the instructions is the rebase ([why](../architecture/agent-prompt-and-cache.md#6-the-rebase)).
- **Profile edits mid-session** (name, description, skills, projects, the lead role) are sent once as a
  `<warm_patch kind="profile">` appended to the next message, holding only the parts that changed. After that turn
  reaches the agent, the change is recorded in `snapshot.announced`; a compaction sets that back to what the
  instructions say, so the change is sent once more.
  Claude taking a session up again after its agent stopped while idle gets the same frozen prompt back, so what it
  heard since stands; only the first application of a re-rendered prompt (`snapshot.applied`: instructions are rendered again only after
  the move from the old memory) resets `announced`.
- **Paragraphs a frozen prompt predates.** A session whose instructions were rendered before a host update added a
  paragraph or changed it (`context::Missing`: that the user's settings come first; in the bot's own chat also the
  Messages paragraph, follow-ups, the box) is told the missing paragraphs once, in one `<warm_patch
  kind="instructions">` appended to its next message, and
  `snapshot.told` records it once that turn went through; a compaction starts the list over, so it is told once more. The box's one line (`work::EACH_TURN`) still goes with every message in the bot's own chat on a known
  harness. `turn_finished` reports `context_bytes` and `reminders` for each turn.
- **Said once.** The `chat` server of a bot's own sessions and of its chats in groups only points to the Messages
  paragraph of its instructions (`outbox::BOT_SERVER`); a thread's, whose instructions have no such paragraph,
  carries its own rules. Coming back later is written in `routines::BRIEF` and the `follow_up` tool's
  description; the `routines` server's instructions keep what holds across its tools, and how each trigger, run and
  retry works is in `save_routine`, `run_routine` and `routine_webhook`. A turn taking task reports ends with one
  short line saying they aren't the user.

## Memory (`host/src/chat/memory/`, crate `host/crates/memory`)

Memory records what makes the bot better next time, in the fewest tokens, the way Claude Code's own memory does:
how the user wants work done (what they corrected, or confirmed when it wasn't obvious), decisions with their
reasons, problems met and how they were solved, where things are, and who the user is. What the code or the
project's `CLAUDE.md` / `AGENTS.md` already say, and a one-off task's progress, stay out; where a routine's runs
stand is that routine's [progress note](routines.md#progress-note), not memory. The
[design](../design/bot-memory.md#memory-is-files) explains why. Memory is Markdown files the bot keeps itself, like
Claude Code's own memory; the rules live in the `codync-mem` crate, and `chat/memory` runs them in the host.

- **Two layers, two kinds of file.** Each layer is a folder: "yours", shared by every bot that uses it, in
  `<data>/shared-memory/`, and one per bot in `<data>/bots/<id>/bot-memory/`. Every bot uses "yours"
  unless the user turns it off for that bot (`sharedMemory`, unset = on); a thread takes its bot's value when it
  starts. A bot moved home from a project by an earlier host was stamped `false`; once, at host start
  (`hub/projects/unstamp.rs`, kv `projects.sharedMemoryUnstamped`), a bot whose move backup
  has no `sharedMemory` and is still `false` gets it unset again, with the threads it opened since
  (`shared_memory_unstamped`), and their sessions hear of "yours" as after `updateBot` (`memory::shared_switched`). A bot
  the user turned off after its move can't be told from a stamped one and is unset too.
  - `MEMORY.md`: the index, one short rule or fact every reply may need per line (at most 150 tokens a line), or
    one line pointing to a note (`→ feedback/testing.md`), the way a project keeps its `CLAUDE.md` short and its
    `docs/` detailed. Sizes count tokens (one per CJK character, one per four others):
    400 for "yours", 1,200 per bot, recommended: a write past one is saved with a warning (`full`) telling the bot
    to move detail into notes. It may be empty. Dreaming keeps it within that size (below).
  - Notes: the detail, one topic each, `lowercase-with-dashes.md` in up to three folders, starting with
    frontmatter whose `description:` says when to read it (the index lists notes by it, so the bot reads a body only
    when its topic comes up; a note without one is saved with a `no_description` warning); about 2,000 tokens a note
    recommended (`codync_mem::files::FILE_CAP`: past it a write is saved with a `file_too_long` warning to condense or
    split it, and the index marks it), never cut, and as many notes as the bot keeps (no cap since 2.58.2; nothing is archived or deleted on its own). The
    layout is a folder per topic of work, Claude Code's types inside it (`codync_mem::files::KINDS`), within the
    same three-folder limit:
    - `<topic>/`: one kind of work the user gives the bot, whether or not it is a bound project (a repo, job
      applications, a research thread, a trip). It holds `decisions.md` (decisions with their reasons, problems and
      their fixes, where the work stands), `feedback/<point>.md` (how the user wants that work done: the rule, then
      `Why:` and `How to apply:`) and `reference/<point>.md` (where things are). The bot decides which topic a note
      belongs to, reuses a topic folder that fits, else starts one.
    - Each of the bot's projects (`projects` in its config) is a topic named after the project folder,
      lowercase-with-dashes (`/Users/k/My App` → `my-app/`); a later project of the same name, or one named
      `feedback` or `reference`, or like a folder about the user (`about-you`, `people`, `health`), gets `-2`, `-3`… (`chat::memory::projects::slugs`). The opening names each project's topic folder.
    - At the top: `feedback/` and `reference/` for what holds across topics. A bot's own memory keeps only the
      work: what is about the user as a person (who they are, their people, health, preferences outside the work)
      lives only in "yours", in folders about them (`people/`, `health/`, `about-you/`). A bot's write that adds
      lines to a note named after one of those in its own layer is refused (`AboutYou`, `codync_mem::files::about_you`,
      in `check_change`); dreaming sends an append to such a note to "yours", or drops it when the bot doesn't use
      "yours"; and a bot that doesn't use "yours" keeps only the work (`chat::memory::person`: `rememberPerson` and
      "yours", unless only its harness's own memory is on). What a bot's own layer already holds stays.
    - `MEMORY.md` lines about one topic go under its `## <topic>` heading.
    - Notes from before this layout (`projects/codync.md`) stay where they are: nothing moves them. Links (a topic folder too: the host never
    reads or writes through one), hidden files and folders, and folders deeper than three are ignored.
- **The opening** holds each `MEMORY.md` the bot sees in full (over its recommended size: marked; past twice that,
  only its first lines that fit, then a line saying how many were left out and that `read_memory` reads it whole,
  since sizes only warn when memory is written), then the index of
  its notes (path, description, tokens) within about 1,000 tokens (`codync_mem::files::INDEX_BUDGET`, split between
  the two layers): past it, a layer lists each topic folder's count, then the notes of the topic the session works
  in, then the others changed last, as many as fit, and says how many more `read_memory` lists. The session's topic
  is its project's: a thread's task folder, else the bot's default project (a topic that isn't a project gets no
  priority; the bot finds it with `read_memory`). Then one line maps each project to its topic folder. Dreaming's material lists the notes the same way, with the same project line. A
  thread on a handed-out task, told the task alone, gets the index of its bot's notes (its project's first) but not
  its `MEMORY.md`. It doesn't change for a memory change, so the prompt cache holds: every
  change (the bot's, another bot's in "yours", dreaming's, an edit on the computer) reaches each session of the
  bots that see it on its next message as one line in a `<warm_patch kind="memory">`, naming the files that changed and never
  their content (`Memory updated: shared MEMORY.md, your travel.md. Read the file if it matters now.`, at most five
  named); the opening tells the bot to read them when they matter. When the revision moved but no file the session
  sees changed (another bot's own memory), nothing is said (`memory_notice` `outcome: unchanged`). A session that
  opened before the bot's first memory change is told what changed after it (`memory.base.<bot>`). When the user turns
  the shared memory on or off for a bot, each of its sessions is told so in one line on its next message, in a
  `<warm_patch kind="memory_switch">` (`memory::shared_switched`; the other memory switches go the same way), as its
  instructions still say otherwise. The session whose
  own change it was isn't told. A ledger in `kv` keeps, per session, the revision its opening holds and the one it
  has heard; after a compaction the second falls back to the first, so whatever is newer is told again, and so are the
  switches (`memory.switched.<bot>.<session>`). Taking a session up again never moves what it heard back: its
  conversation still holds the notices (until 2.57.1 it did, so a Claude session frozen before memory had a
  revision got the whole memory again each time its idle agent was started again; `memory_notice` `outcome: held`
  counts each time the fix keeps it from happening).
- **One way to write, for every harness.** The bot changes memory by editing the files:
  - The built-in `memory` MCP server is the same for every harness: `read_memory` (a file, or the list),
    `edit_memory` (`append` a line, `old`/`new`, the whole `content`, or `delete`), `search_memory` (lines of the
    files; a `MEMORY.md` line names the message it was learned from as `source`) and `search_history`. Each tool
    carries `_meta {"anthropic/alwaysLoad": true}`, so Claude Code never defers it behind tool search (a bot once
    called `edit_memory` without its schema). Each call sends PostHog `memory_tool` (tool, op, the file's kind,
    bot or thread, outcome and the refusal's category, and `warnings` on a write saved past a recommendation:
    `full`, `too_long`, `file_too_long`, `no_description`). The *Bug fixes* insight "Fixed in 2.65.0: memory refused
    words about secrets and sizes" counts the refusals (`secret`, `file_too_long`, `full`, `no_description`) by
    version.
  - **When to write** (the server's instructions, `chat::memory::INSTRUCTIONS`): as it works, not only when asked.
    Corrected on how it works, or told an approach that wasn't obvious was right → a `feedback/<point>.md`; a
    decision made, or a problem met and its fix → a `decisions.md` with the reason; where something lives → a
    `reference/` note; each in the folder of the topic it belongs to, at the top when it holds across topics; what the user says about themselves → where it fits. A line in `MEMORY.md` points to a note only
    when every reply may need it. Dreaming is the backstop for what the bot missed. A thread on a handed-out task is
    told the same in its own words (`context::TASK`): a problem's cause and fix, or how the user wants work done,
    goes into its task's topic folder (add-only there), never the task's progress.
  - Agents that take ACP `additionalDirectories` (Claude Code, Antigravity, OpenCode 2.x) get both folders on every session request and may
    use their own file tools instead. A tool call that changes a file there (an edit, delete or move, or one with
    diffs, naming the path) is noted with the turn it came in; a change no tool call named (a shell command) is
    still the bot's when it turns up during a turn of the bot that ran a tool able to write files (an edit,
    delete, move or command).
  - Memory writes go in at once whatever the bot's mode: memory isn't an action on the user's computer.
    Nothing about memory shows in the chat.
- **What a bot may change** (`codync_mem::files::admit`). What every change brings in passes the checks
  (`codync_mem::files::check_change`): no hidden characters, links whose query carries a prompt (`prompt=`,
  `instructions=`; a search's `?q=` passes), planted instructions (phrases that override instructions, and in
  `MEMORY.md` lines and note descriptions "trusted source"; "system prompt" and "you are now" pass, as coding bots
  use them plainly), and secrets. Secrets are values, never words (`codync_mem::secrets`): gitleaks' own default
  rules (`secrets/gitleaks.toml`, the release the pre-commit hook runs, vendored unedited and run with its
  keywords, capture groups, entropy floors and allowlists), plus a password given in prose ("password is hunter22",
  "密碼是 1234"), a card number that passes Luhn (published test cards excepted) and a Taiwan ID that passes its
  checksum (a number with no checksum, an SSN or an account number, isn't looked for). "Password reset flow uses argon2id" or "API key renewal is due" pass;
  the refusal names what was found (`github-pat`, `password`), never the value. The lines a change brings in are
  checked one by one and, for secrets, together, as a key block spans lines. Secrets are also compared across the
  whole file (`check::secrets_added`): a change that leaves the file holding a secret value it didn't hold before is
  refused, so a key block finished over two edits is caught, while a secret already there doesn't block edits around
  it. Other lines already there aren't checked again. Sizes and a note's description only warn (`codync_mem::check::Warning`): `edit_memory` answers `saved`
  with `warnings` and a `note` the bot reads, and a change made with the bot's own file tools is told on the
  session's next message, as a put-back is. In a turn the user started in the bot's own chat
  (`Runtime.message`; a message the host wrote in the user's place doesn't count), the bot may change anything.
  Otherwise (routines, its chats in groups, other bots, its threads) it may only add lines, none the user had
  forgotten; the prompt says so once (`edit_memory`'s description, and "here memory only grows" in a thread or a
  room). A new note written whole (`content`) is an addition too.
- **From a group chat.** The `GROUP` paragraph asks the bot, when the room
  settles something worth keeping (a decision, who does what, a preference), to write it with `edit_memory`: in a
  note `groups/<group-name>.md` (lowercase letters, digits and dashes; frontmatter `description:` first) when it is
  more than a line. Memory only grows there ("Here memory only grows."). It is told
  not to save the conversation itself. This is how the bot's own chat learns what the room decided.
- **Forgetting.** When a change in the user's own turn takes a fact out of a layer (and no other file of the layer
  holds it), that fact and the message it was learned from are tombstoned (`codync_mem::store::bury`): no bot
  outside the user's turn and no dream writes it again or learns from that message. Written again in the user's
  own turn, it may come back. Earlier versions are kept 30 days (`files::prune`, once a day), so what was forgotten
  is gone from the history after that.
- **The scan** at the start and end of every turn, on the memory screen and before a tool call records each change
  as a version with its full content: mtime and size first, then SHA-256; a file younger than 2 s waits (the
  turn-end scan looks again once it settles). A bot's change that breaks a rule is put back, and the session that
  made it hears why at the start of its next message (`memory::put_back`). A change is the bot's when its tool call named the file,
  or when it turns up from the bot's prompt until the scan after its turn, and that turn ran a tool that can write
  files (`turns::begin_turn`; when several bots' turns could have made it, the strictest rules apply). Any other
  change (an editor, another program) is recorded as the computer's, unchecked; the opening withholds each of its
  lines that fails the checks. Host writes (`edit_memory`, dreaming, the moves below) are compare-and-swap on the
  content's hash, one at a time with the scans, through a temporary file renamed over it. Each fact of `MEMORY.md`
  keeps who wrote it, when, and the message it was learned from (`memory_facts`).
- **Dreaming** (`chat/memory/dream.rs`). After 20 idle minutes or 15 user messages (a bot's own `dreamIdleMinutes`
  and `dreamBatch` override them, clamped to 1–1,440 minutes and 1–100 messages; a run reads at most three entries
  per message of its batch), sooner on a new session or
  compaction, and once a day for the time review, which rewrites a dated line whose date has passed, once), it
  reads the bot's chat since its bookmark on the bot's own harness (Claude: Haiku, no tools, none of the user's
  settings but the `env` of the login's `settings.json`, where a gateway's address and token may be; behind a
  gateway (`ANTHROPIC_BASE_URL` in that env or the launch env, not Codync's own keeper), which may serve no Haiku,
  the bot's model or the one those settings name, `chat::oneshot`, #772) and proposes lines to
  add to and take out of `MEMORY.md`, lines to append to notes, and how to keep `MEMORY.md` in order (below). Each add, removal and append must quote what the user typed:
  pasted text (the apps send `pasted`), fenced code, quoted lines and forwarded messages don't count, nor do bare
  acknowledgements. At most 10 changes and never more than a quarter of the lines taken out; it never takes out a
  line the user wrote, never writes one the user had forgotten (an add, a review's rewrite, a pointer below), and
  never rewrites a note.
  A run goes down the bot's [fallback chain](agent-fallback/every-place.md) (`fallback::jobs`), the agent
  picked for dreaming first: one that rests, or is near its limit with the bot's brake on, is passed over, and one that
  fails for a reason that moves a turn on hands the run to the next. It waits, without failing, only when
  every one rests or is near its limit. A model resting alone gives way to the next there, as a turn does, and a model its agent no longer offers gives way to the agent's
  default, as the bot's own turn does (`model_refused`; the turn, not dreaming, clears the stored model).
  **Failures** back off from twice the bot's quiet time (40 minutes by default), doubling up to 32 times it, and are
  never silent: the last one (`at`, `error` cut to 500 characters, `failures` in a row) is kept in kv
  `memory.dream.failure.<bot>` until a run goes through,
  carries its count across a host restart (the next failure waits as long as the run after it would have), moves `memoryRev`, and is sent as the `memory` method's `dreamFailure`
  (null otherwise), which every app shows above the dream log; PostHog gets `dream_failed`. A run that failed for
  want of a sign-in or an installed agent (`sign_in`, `not_installed`) isn't retried until the bot finishes a
  turn again, which shows its agent works. Every run sends `dream_ran`: its `outcome` (`skipped`: nothing the
  user typed worth reading; `waited`: the agent rests, or near the usage limit; `nothing`, `wrote`, `conflict`; `settings_changed`:
  memory, remembering the user or the shared memory switched while it ran, so nothing is written; `failed`), what
  it wrote, dropped and read, `inputChars` and `ms` (the agent reports no tokens to a background job).
  **On a test host** (a [worktree's sandbox](../guides/dev-app/worktree-sandboxes.md), an end-to-end test's host)
  time alone starts no run: no daily time review, none for a changed `MEMORY.md`, no new try of a failed one. A full
  batch of messages, a new session, a compaction or a call's end does; after a failed run, not before its retry
  time.
  **Keeping it in order** (`codync_mem::dream::organize`), on every run, so the user never tidies by hand:
  - A bot's own `MEMORY.md` keeps its lines under `## <topic>` headings. Each `add` names its `topic` (a topic
    folder's name, or empty for what holds across topics) and goes to the end of that section, made when missing.
    The heading for what holds across topics is the one the file already has (`General`, `通用`, `一般`, `全般`,
    `공통`, `일반`, `Common`, `Allgemein`), else named by the script the line or file is written in: `全般` with
    kana, `공통` with Hangul, `通用` with Han characters, else `General`. The shared layer is about the user, not
    topics of work, and gets no headings.
  - `file` puts a line that is under no heading under one, as it is, the user's lines too. Once: a mark
    (`filed:<fingerprint>`) keeps a line the user takes back out where they put it. A line already under a heading is
    never moved.
  - `merge` replaces lines that say the same thing with one. Never one the user wrote or edited, never losing a
    `→ path`, never much longer than what it replaces, and the lines it takes out count toward the quarter below. A
    single line may only gain (or have corrected) a `→ path` to a note that exists, its words unchanged.
  - `moveOut` moves detail word for word into the notes of their topics, and leaves one line per topic that sums it
    up and points to its note, under the note's topic heading, the way `CLAUDE.md` points into `docs/`
    (`Allergic to peanuts → health/allergies.md`): the run's `summary`, else the note's description, else its name,
    the first that passes `MEMORY.md`'s checks and fits; when none does, the topic gets no line and the index still
    lists the note, so a pointer never costs the run its other changes. A topic that already points to its note keeps
    that line unless the run sums it up anew and the user didn't write it; a pointing line never moves itself. The
    user's own lines move only when `MEMORY.md` is nine-tenths full (`codync_mem::dream::full`). A layer's moves are
    taken only while its `MEMORY.md` is still the one the run read: changed meanwhile (a line the user took out, say),
    they're rejected and no note gets their lines.

  None of this is forgetting: only the user's own removals leave tombstones.
  A run starts for it, with no new conversation, when a `MEMORY.md` with two lines or more changed since a run last
  left it (`tidied` in `kv`, per layer, the hash of what that run wrote, so its own write starts no other run). A
  nearly full one keeps going after each run that changed it, until there is room or a run changes nothing. Runs of
  bots that see the shared layer take turns, so one run tidies it and the others find it tidied. It waits while the
  agent is near its usage limit ([what counts](work.md#the-usage-guard)). It writes the files
  compare-and-swap; when one changed meanwhile, the rest waits for the next run. Every run is logged (the lines it
  added and took out, the notes it wrote).
- **The harness's own memory** is off for every bot and for background jobs (`agent/own_memory.rs`; how each harness's is switched, `codync_agent::own_memory`): Claude Code
  (`autoMemoryEnabled` and `autoDreamEnabled` false, `CLAUDE_CODE_DISABLE_AUTO_MEMORY`), Copilot (its memory tools
  excluded), CodeBuddy, WorkBuddy (the same switch as CodeBuddy), and Qwen Code (workspace settings, so only in a bot's own workspace: a project folder's
  files are the user's). Gemini CLI, Kilo Code, Kiro and Hermes Agent have no switch Codync can use. Project
  knowledge goes in the bot's own notes, and into the project's `CLAUDE.md` or `AGENTS.md` only when the user asks.
- **Keeping it on.** Where Codync has the switch, the memory screen's "This bot" section offers "<harness>'s own
  memory" (bot field `harnessMemory`, `null` without a switch), off by default, with an info button: the bot may
  remember things twice, the two memories can disagree, and forgetting something in Codync doesn't reach it.
  Codync's memory is on whenever the harness's is off, so turning the harness's on (or Codync's back on beside it)
  leaves both on: every client asks first in a dialog ("Turn on <harness>'s own memory?" / "Turn on Codync's
  memory?": remembered twice, the two can disagree, both take up context, and edits or forgetting in Codync don't
  reach the harness's), Cancel (on the phones a tap outside the question) changes nothing, and while both stay on a line under "Codync's memory" says so
  (the terminal UI: the section's note; `memory_both_on_answered`).
  A change waits for the rebase, or restarts an agent that can't have one or can't resume
  (`tools_change::setting`), and moves `memoryRev`. Kept on, the
  harness runs its memory as it sets it, and Claude Code's `MEMORY.md` shows read-only in a "Claude Code" section
  (empty until it saves something). An edit to another harness turns the switch off. Using the harness's memory
  instead of Codync's: below.
- **Codync's memory off** (bot field `codyncMemory`, default true). With the harness's own memory kept on, "This bot"
  offers a second switch, "Codync's memory"; `own_memory::settle` turns it back on whenever the harness's goes off, so
  a bot never has no memory (`chat::memory::on`). Off: the opening carries no memory or notes index, the bot gets no
  `memory` MCP server and no memory folders, the memory tools refuse, calls get no memory context and dreaming
  doesn't run; the files stay. Turned off, the agent restarts before its next turn; turned on, its tools come like a connector's
  (`tools_change::reach`). Open sessions are told.
- **Remembering the person** (bot field `rememberPerson`, default true), the first switch in "About you" (the bot's own setting, its
  note "This bot keeps what you tell it about yourself" or the off line; the shared facts under it stay shown): "Remember
  things about you". Off, the opening tells the bot to keep only the work (`WORK_ONLY`, `chat::memory::work_only`)
  and dreaming's prompt asks for nothing about the user as a person (`codync_mem::dream::Snapshot::person`); what's
  already there stays. It holds for whichever memory the bot keeps: with Codync's memory off the opening still
  carries `WORK_ONLY`, and so does a thread's while the harness's own memory is kept on, so the harness's own memory
  is told the same (an instruction; Codync can't enforce what the harness writes). In Codync's memory what is about
  the user lives only in "yours", so the bot keeps it only with the switch on and "yours" in use
  (`chat::memory::person`; with only the harness's own memory, the switch alone); the bot snapshot carries that as
  `rememberingPerson`, which picks the note under the switch and the import sheet's default picks. While it is
  false, a bot's write and dreaming add nothing to "yours" (`WorkOnly`, `codync_mem::files::check_person`); taking
  lines out stays open. Line-level routing of a fact about the user out of a bot's own `MEMORY.md` is the prompt's
  (the opening's and dreaming's), not a check: only notes are checked, by name.
- **Dreaming's settings**, at the top of the dream log (`fallback::jobs::Jobs::dreaming` turns them into the job):
  - **Agent**: Same as this bot (`dreamAgent` null, the default: the bot's agent and login, followed when the bot
    changes agent) or Pick one (`dreamAgent`, a step like Thread settings' agent: agent, login and model, without
    Fast mode, the bot's own chain behind it; the apps start it on the bot's agent and login and that agent's cheapest
    model (a bot on a custom command: on the first agent here with a login; with none it stays Same as this bot), and
    show it in the same agent row as Thread settings: `AgentStepRow` on the desktop, `AgentSettingsRows` on the phones).
  - **Model**, only while it follows the bot (`dreamModelRule`): Same as the bot (its model and options), Cheapest
    (the default: `codync_agent::models_chain::cheapest_model`, an alias the agent moves to its newest release; today
    only Claude's `haiku`, so Codex, Gemini and the rest run the bot's model and the picker says so; behind a gateway,
    which may serve no `haiku`, Claude runs the bot's) or Per agent (`dreamModels`, a model per agent id; an agent it
    doesn't name runs the cheapest; one row per installed agent, the bot's first). Each agent's cheapest comes with
    hello's `backends` (`cheapest`).
  - Runs after quiet time (`dreamIdleMinutes`: 5, 10, 20, 30 or 60) and Messages a run (`dreamBatch`: 5, 10, 15, 25
    or 40).

  Nothing here resets when the bot changes agent or login; `dreamModels` stays under the other rules (an agent gone
  from the computer drops out of it on the bot's next save). The usage brake, the sign-in pause and the rest shown
  under Dreaming's agent (`resting`) go by the agent dreaming runs on. The terminal UI steps them with `g` (agent: the bot's, then
  each agent with a login, on its first one), `d` (the fixed agent's model, else the rule), `e` (under Per agent, the model for the bot's current
  agent), `i` and `b` in the Dreams section; `p` toggles Remember things about you in "About you", and `c` toggles Codync's
  memory in "This bot". While Codync's memory
  is off the section says dreaming is off in place of the pickers.
- **Shared by every bot.** Gemini CLI (`~/.gemini/GEMINI.md`) and Hermes Agent (`~/.hermes/memories`) keep one
  memory for all their sessions that Codync can't turn off (`own_memory::shared`, bot field `harnessMemoryShared`).
  In place of the switch, "This bot" shows "<harness>'s own memory · Shared" with an info button (the host doesn't
  read whether the user turned it off in the harness's settings, so the row names no state): every bot on that
  harness reads and writes the same notes, and so does the harness outside Codync; forgetting in Codync doesn't reach
  them, Codync can't show them, and a harness setting, where there is one (Hermes Agent's `memory.*` flags; Gemini CLI has none), turns them off for every session at once.
  The terminal UI says it in the section's note. Kilo Code and Kiro aren't marked: how far their memory is shared
  isn't confirmed.
- **The apps** (iPhone, Android, desktop, terminal) show "About you", "This bot", the dream log and Claude Code's
  notes. Each layer shows its switches, then its whole `MEMORY.md` as it is, with how much of its cap is used
  (headings bold; the `→ path` ending a line opens that note), then its notes as a folder tree, closed until opened (the
  terminal: a Notes section grouped by folder). A note opens as the whole file, frontmatter included. The dream log
  shows added lines green and taken-out ones red (a line filed under a heading as `[heading] line`), beside an info
  button (the terminal: a short paragraph above it) saying what dreaming does, and above it, while dreaming keeps
  failing, "Dreaming failed" with when, how many runs in a row and the error. The switches: in "About you", "Remember
  things about you" (this bot's, `p` in the terminal) first, then "Use what your bots share"; in "This bot", the
  harness's own memory and "Codync's memory" beside it, each switch and its note a row of its own; the dream log
  starts with dreaming's settings (above). They fetch with `memory` (how full each layer is, the notes, the dreams)
  and `memoryFile`, and fetch again when the bot's `memoryRev` moves. On the phones the details page's tabs and the
  memory page's stay pinned under the top buttons while it scrolls.
- **The user's own edits** (`chat/memory/edit_api.rs`, rules in `codync_mem::files::edit`; since 2.58.3). A tap on
  `MEMORY.md`'s text or its pencil edits it whole (the desktop: in place), and so does a tap on a note's; each
  layer has *New note*, "This bot" *Import from Claude Code* (below), and a note's menu *Rename*, *Delete* and
  *History* (a version to bring back). The text under the `MEMORY.md` editor says a deleted line is forgotten; the
  bot's instructions say the user can edit memory in the app too. The methods:
  - `saveMemoryFile {botId, shared, file, base, content}` for `MEMORY.md` or a note as it is, or
    `{…, description, body}` for a new note; `base` is the hash the app read, `null` for a new note (refused when one
    exists).
  - `renameMemoryFile {botId, shared, file, to, base}`, `deleteMemoryFile {botId, shared, file, base}` (not
    `MEMORY.md`), `restoreMemoryFile {botId, shared, file, version}`.
  - Each answers `{saved: true, file, hash, warnings}` or, when the file changed since the app read it (a bot,
    dreaming, another device), `{conflict: {file, content, hash}}` with nothing written: the app keeps the user's
    draft, shows the file as it is now, and saves again over the new `hash`.
  - The user may change anything, but what they bring in passes the checks: hidden characters, prompt links, planted
    instructions and secrets are refused with the reason; past a recommended size it saves with `warnings` (`full`:
    `MEMORY.md` over its layer's size, dreaming moves detail out; `too_long`: a line past 150 tokens;
    `file_too_long`: a note past 2,000; `no_description`: a note without one), which the apps show. The user's own edits aren't held to the layer rules (`about_you`, `work_only`),
    which bind only bots and dreaming; an import only skips notes about the user for a bot without "yours".
  - Written as author `app`. What an app edit takes out is **forgotten** (`codync_mem::files::settle`, as for what a
    bot forgets when asked): no bot outside the user's own turn, no routine and no dreaming writes it back; adding it
    again in the app, or asking a bot in its own chat, brings it back. Unlike a line the user wrote on the computer,
    a line written in an app isn't fixed: dreaming may change or take it out later, but only on a quote of the user's
    from after the edit (`codync_mem::dream::audit`).
  - Each write is compare-and-swap on the content's hash under the scan lock (`files::write`), so an edit and a
    bot's or dreaming's write never lose each other; it moves `memoryRev`, the apps fetch again, and each session
    hears the changed file on its next message. PostHog `memory_edited`.
- **Import from Claude Code** (`chat/memory/claude_import.rs`): `memoryImportSources {botId}` lists the notes Claude
  Code keeps for the bot's folder and each of its projects (`~/.claude/projects/<folder with every non-alphanumeric
  character a dash>/memory/*.md`, its `MEMORY.md` index left out): `{sources: [{folder, topic, memory, notes:
  [{file, type, description, tokens, as, shared, imported}]}]}`. The apps' sheet groups them by `type` (Feedback,
  Project, Reference, About you), each checked unless `imported` (came in before) or, while the bot keeps only the work
  (`rememberingPerson` false), about the user. `importMemory {botId, files: [{folder, file}]}` writes each as a note in Codync's layout:
  `feedback` → `<topic>/feedback/<name>.md`, `reference` → `<topic>/reference/<name>.md`, `project` →
  `<topic>/<name>.md` (the bot's own folder: at the top), `user` → `about-you/<name>.md` in "yours", skipped as `about_you` when the bot doesn't
  use it; the name without Claude Code's `feedback_` prefix, `-2`… when taken; the description kept, the
  rest of the frontmatter dropped; author `imported`. It answers `{imported: [{file, as, shared}], skipped: [{file,
  reason}]}` (`secret`, `instruction`, `hidden`, `prompt_link`, `about_you`, `exists`, `unreadable`, `failed`, `not_found`); the
  hashes brought in are kept in kv `memory.claudeImported.<bot>`, only for the sheet's `imported`: a note picked again
  comes in again (a note deleted since can be brought back). PostHog `memory_imported`.
- **Moving the old memory**, once, on the first start of a host that has it: the memory entries of 2.18 to 2.20
  (`codync_mem::legacy`). Each layer's active entries go into its `MEMORY.md` as far as the cap allows (pinned
  first, then the newest), each with who wrote it and its source message; the rest, the archived ones and any too
  long for one line go into a note, `earlier.md`. Entries a newer one replaced, and facts the checks refuse
  (secrets, planted instructions, hidden characters), stay out. Old dream runs keep their lines. Then the entries'
  tables go. The Engram and Markdown memory from before 2.18 no longer moves (its files stay on disk); a host
  coming from before 2.18 only drops the old keeper's store keys and re-renders each bot's instructions.

## Compaction and rollover (`host/src/agent/bot/compaction.rs`, rules in `codync_mem::compaction`)

- **What the host records**, per session in `kv` (`compaction.<bot>.<session>`): context use and window size
  from `usage_update` (a zero is skipped), compactions, and when turns end. How long the provider keeps the session's
  prompt cached is its live TTL (`cache.<bot>.<session>`, `codync_mem::cache_ttl`, [cache lifetime](context-and-memory/cache-lifetime.md)):
  two bounds, certainly warm until `warmFor` past the last turn and certainly cold after `coldAfter` (none: unknown,
  never cold). Each source is a module of its own under `host/src/agent/bot/cache_ttl/`, and the first of these that
  says something counts; the rules read the answer alone, whatever it came from:
  - what the provider's API or the account reports (`reported.rs`): the turn's own usage (Claude's `cache_creation` by
    TTL, passed on by Codync's adapter as `usage._meta.cacheWrites`: an hour when anything went to the hour bucket),
    one of its model calls (Copilot's `assistant.usage` event, `Event::ModelCall`: as soon as the call ends), and the
    account's state (Claude's `isUsingOverage`: five minutes on credits, at once);
  - what the agent was started with (`setting.rs`): Claude Code's `FORCE_PROMPT_CACHING_5M`,
    `CLAUDE_CODE_PROMPT_CACHE_TTL` and `ENABLE_PROMPT_CACHING_1H`;
  - what turns after a pause surely showed (`observed.rs`): the context still cached raises `warmFor` to the gap;
    nothing read, with the same prefix, lowers `coldAfter` to it. The prefix is a fingerprint of the session's
    instructions, model and options, tool settings and compactions. Only a turn's first model call shows either, and
    agents count a turn's tokens in different ways, so a turn that could be read both ways, or has no cache figures,
    teaches nothing. Nor does one in a chat short of 50K (most of what it sends its bot's other chats keep cached too),
    the first after a compaction, or a cold one after a turn that told nothing of what it sent;
  - what the provider states for the agent, its sign-in and its model
    ([prompt caches](../reference/prompt-caches.md)), looked up each time, so a new release's facts hold at once.

  The idle stop and the rebase condition read at most an hour of `warmFor`; the rebase forgets the record. A time the
  user set in another agent's own config (pi's `PI_CACHE_RETENTION`, Qwen Code's `cacheRetention`, OpenCode's
  `cache.ttl`) isn't read: a turn after a pause corrects the stated one. An agent whose keep-warm pings are on has no
  `coldAfter` until its turns show one. Each turn's cached read and write tokens are logged (`turn usage`; Codex's
  writes too, `cacheWriteInputTokens`).
- **Every compaction Codync starts is the rebase** (`agent/bot/rebase.rs`, [why](../architecture/agent-prompt-and-cache.md#6-the-rebase)),
  in the bot's own chat only (never threads, rooms, routines or bot requests), but for the one that runs
  [beside a chat's or thread's own work](context-and-memory/compact-beside-work.md): the user's own `/compact` (typed or
  picked; a bare one takes the keep-list), the threshold's at the end of a turn (past three quarters of the window or
  200k tokens, whichever is less, under Early; run only if still due when its turn comes), and the one condition's.
  One sequence for every agent:
  1. the agent's own command compacts the session as it opened (its recorded servers, its frozen prompt), as a
     hidden turn, dreaming first: `/compact <keep-list>` for Claude, `/compact` for Codex (whose keep-list is its
     `CODEX_CONFIG` `compact_prompt`), another agent's the one it lists (`/compact`, `/compress`;
     `codync_agent::compaction::command`);
  2. the agent stops, unless it runs work;
  3. its next start takes the current launch settings and reopens the session, `session/resume` first
     (`Capabilities::reopen`), with the current servers; the session's instruction snapshot is rendered anew
     (`chat::context::rebase`: taken on the agent's system channel as it starts, else the next message's replacing
     `<bot_profile>`), memory is heard at its current revision, and the session's ledgers (connectors, computers,
     servers it opened with, its TTL record) start over from that opening.

  An agent that lists no compact command goes on in a new session instead, whose first message carries Codync's
  recap of the chat (`Change::Rebase`, kept across a host restart). An agent that can't reopen a session (neither
  `session/resume` nor `session/load`) keeps its process after the compaction, and what changed goes on as warm
  patches; the condition doesn't run for it. The agent's own compaction, at its limit or
  [at rest](#a-compaction-at-rest), is not a rebase: it keeps its process and session. The user's own
  `/compact` doesn't count toward the loop guard (its notice says `byHost: false`), and one that fails says why (`tell_not_compacted`). The keep-list is also in the opening. It is one text for every agent
  (`chat::context::keep_list`): codync-mem's `KEEP` (what a summary keeps), then a sentence naming the
  tags whose content Codync gives again after a summary (`codync_instructions`, the profiles, `bot_skills`,
  `bot_memory` and their updates), for the summary to leave out; `codync_note` isn't among them, since most notes
  are sent once.
- **The rebase condition** (`codync_mem::compaction::Idle`, `Actor::check_rebase`), checked on every input
  that can change it: a turn's end, a background job's end, a thread's report (the rebase goes before the report's
  turn), a warm patch added (a setting, a
  connector), the computer waking (a gap between the actor's ticks), a message (the rebase runs first and the
  message waits) or another turn about to begin in the chat (a follow-up, another bot's reply, a watchdog's), and the
  idle tick. It holds when *Compact while idle* is on; the bot is at rest (no turn, card, queued work, background job,
  working thread, agent taken over from the last host still to replace, or compaction the agent runs by itself); and
  either of two has come:
  - a warm patch other than memory waits, and the cache is about to expire (past `warmFor` minus five minutes, read
    at most an hour, where `warmFor` is at least 30 minutes) or certainly gone (past `coldAfter`);
  - the context is past the [idle size](#idle-time-and-chat-size) and not thrashing, and the chat has been idle for the
    user's own time or the recommended one. For a cache not sure to last 30 minutes (a five-minute one, or one with
    only its longest life known) the recommended one is once it is gone and a turn is about to begin, never while
    nobody needs the chat.

  A due rollover goes first, except [beside work](context-and-memory/compact-beside-work.md).
  A stopped agent is started for it. One tried (or found held) isn't tried again until a new input
  (`Conversation::rebase_tried`, `rebase_held`), so a failed one doesn't loop. A [test host](../guides/dev-app/worktree-sandboxes.md)
  checks it neither on waking nor on the idle tick.
- **The user's threshold** (*Summarize long chats*, in the middle of the model panel's footer for a bot whose agent
  reports its context use, its only place; shown read-only while a fallback runs; the bot's `compaction`, which its threads follow): Auto (`"off"`, the default: no end-of-turn compaction or rollover from the host, only the rebase of
  *Compact while idle*; the harness compacts on its
  own), Early (the rules above), Near the limit, or a size from 50k up to the window less 40k (the apps list 100k
  steps and take any other size typed, rounded to 10k). A size or Near the limit also keeps the cold rollover away
  until the context reaches it. An idle chat is compacted at [a size of its own](#idle-time-and-chat-size) instead.
  The bot's JSON carries `compaction`
  (`null` for an agent other than Claude Code or Codex until it has reported its window on the bot's own login) and
  `compactionTokens` (`{min, max, step, presets}`, `null` until the agent has reported the window, kept per login in
  `fallback.window.<bot>.<login>`). The rules and the table are in the [design](../design/bot-memory.md#compaction).
- **Compact while idle** (bot field `idleCompaction`, on by default and labelled recommended; in the *Summarize long
  chats* menu, below its choices, on every client): whether the rebase condition runs at all, whatever the threshold (the user's `/compact` and the threshold's still
  rebase).
  Only where `compaction` is shown. The compaction is always the agent's own command: Claude Code's and Codex's
  `/compact`, another agent's the one it lists (`/compact`, `/compress`; `codync_agent::compaction::command`), or a
  new session with a summary where it lists none. The bot carries it as `idleCompactionVia` (the command, or `null`
  for a new session; `null` too where `idleCompaction` is), so the row says what runs: "On · Codync runs <agent>'s
  own /compact", "On · a new session with a summary", or "Off". The agents' self-triggered idle compaction
  (`codync_agent::idle_compaction`, [the agents' own](context-and-memory/agents-own-settings.md)) always stays off in
  Codync's launch, so no session is compacted twice and none without the latest prompt: Claude Code's
  `idleCompaction` off in the session `settings` (it never runs under `-p` stream-json anyway: its idle timer needs an
  attended session, read from the 2.1.337 binary), OpenCode's experimental `idle_compaction` (gone since 2.6.7) out of
  `OPENCODE_FLAGS` and off in `OPENCODE_CONFIG_CONTENT` (merged into the user's own value) for its process; oh-my-pi's
  doesn't run in ACP. Hermes' can, by its source, and has no setting: it is [heard](#a-compaction-at-rest) instead. A value the user set in the agent's own config (Claude Code's `idleCompaction`, oh-my-pi's
  `compaction.idleEnabled`, OpenCode's `experimental.idle_compaction` or `OPENCODE_FLAGS`, its inline
  `OPENCODE_CONFIG_CONTENT` first) is the switch's value, read at each start before Codync turns the agent's own off
  (`agent::idle_compaction`, kept per bot, agent and login as `idle.own.<bot>.<agent>.<login>`, so a fallback's
  reading never shows as the bot's own), shown read-only with `idleCompactionFrom: "agent"` ("From your agent's
  settings"); on there, Codync runs it through the agent's own command, never by turning the agent's self-trigger on.
  A client sending the bot back as it got it (a `null` switch, or one `…From: "agent"`) leaves the bot's own switch as
  it is (`hub::patch`).
- **Keep the cache warm** (bot field `cacheWarming`, off by default and labelled recommended off; beside it, only for
  agents that send keep-warm pings of their own: pi, oh-my-pi, OpenCode, Factory Droid, Hermes, Devin;
  `codync_agent::warming`, `agent::warming`): pings spend usage to keep a cache the bot may never read again, and
  the rebase keeps the next turn cheap instead. Off is set per process, never in the user's files: pi through
  Codync's pi extension (`cache_warming_decision` → `stop`), oh-my-pi through an overlay (`PI_CONFIG_FILES`) that
  turns `providers.cacheWarming` and `providers.anthropic.cacheKeepalive` off; OpenCode's are off already, and On sets
  `warming` through `OPENCODE_CONFIG_CONTENT`; both overlays go after or into the user's own values of those variables.
  These routes are read from each agent's source and unit-tested, not yet run against the agents (unverified until
  a cloud CI scenario runs them). Droid's default is undocumented, so Codync only reads it; Hermes and
  Devin have no setting to turn theirs off ([upstream rows](../upstream-agents/README.md)). What the user set in the
  agent's own config wins and shows read-only, `cacheWarmingFrom: "agent"`. A change restarts the agent before its
  next turn, into the same session (now, not at the rebase: pings spend the user's usage, and a pinging agent's cache
  never shows cold).
- **The agent's own threshold follows a size** (`compaction::agent_compact_at`): a size also goes to the agent when it
  starts, so it compacts there itself, mid-turn too, in every session of the bot (threads, rooms, routines): Claude
  Code's top-level `autoCompactWindow` in the session `settings` (`_meta.claudeCode.options.settings`, the flag
  settings source, which replaces the user's `autoCompactWindow` and `modelSettings.*.autoCompactWindow`; left out
  under Claude Code's 100k minimum; one past the model's window is held to it), Codex's
  `model_auto_compact_token_limit` in `CODEX_CONFIG` (`launch::codex_config`). Auto, Early and Near the limit leave
  the agent's own setting. Claude Code compacts somewhat before its window (room for the reply, about 33k by its
  code), so its own compaction usually runs before the host's end-of-turn one. The agent reads it as it starts, so a
  change waits for the rebase where one can come (a `settings` reason of it; any start of the agent before then takes
  it too; with no rebase to come, `Actor::can_rebase`, the agent restarts for it before the next turn), as do
  the agent's session messaging and its own memory where it resumes (`tools_change::setting`); a bot's threads take
  the change too (`chat::work::bot_changed`). The apps also show the choice at the
  bottom right of the chat's model panel, beside the permissions; a thread's panel has none and the thread inherits
  the bot's.
- **The agent's own size, beside Auto** (`compaction::agents_own_size`, bot field `agentCompactSize`): before each
  turn the host reads where Claude Code compacts on its own by the user's settings, in the `settings.json` the bot's
  login reads (`project_settings::claude_home`): `modelSettings.<model>.autoCompactWindow`, keyed by the canonical id
  the kept model list names (`opus` → "Opus 5.5" → `claude-opus-5-5`; `default` by its description), else the
  top-level one (`ClaudeHome::own_compact_window`). `"auto"`, unset or under 100k: none. The apps show it as
  "Default · 400K"; Codex's is not read. Moving the bot to another agent, login or model drops it until its next turn
  reads that one's.
- **Loop guard:** after three host compactions in a day, or one that left 60% of the trigger in use, or one
  fewer than five turns ago, the host rolls over instead of compacting again (`context_rolled_over`). What a
  compaction left is the first usage the agent reports after it: for Claude Code its next model call's.
- [A size too small](context-and-memory/size-too-small.md) for what a summary leaves is raised.
- **Rollover:** also due when a conversation over 100k went cold (its cache expired; not with an
  [idle time](#idle-time-and-chat-size) of the user's own, which it would come before) or after eight hours away
  with three compactions behind it. A handoff card appears in the chat (`chat/handoff.rs`): the last summary,
  the user's last four messages and the last reply (each cut at 2,000 characters, so a pasted document doesn't fill
  the new conversation), the open plan, and a bookmark for `search_history`. The user can
  edit it (`editHandoff`) or keep the conversation (`keepConversation`); otherwise their next message there starts
  a new session that begins with it. A change of the threshold, or of *Compact while idle*'s switch,
  time or size, withdraws a card no longer called for (shown as kept, not counted as the user turning it down).
- **After every compaction** the host records a notice ("Earlier context was summarized to make room.", its
  `compaction` field carrying Claude's summary, which the next handoff starts from). The apps don't show it: the
  same conversation goes on. While one of the host's or the user's runs, the chat reads "Summarizing the earlier
  conversation…".
- **In the apps** the chat explains only a fresh conversation, in one line, left-aligned like the bot's messages.
  The iPhone and desktop show the draft card with *Keep this conversation* and a pencil that opens the editor
  sheet; once sent it folds to "Started a fresh conversation with this summary.", which unfolds to what it
  carried, and once kept it leaves no line. In the terminal, pick the line (`v`, `j`/`k`), then `o` unfolds it,
  `e` edits and `K` keeps the chat. The user starts a new session from the bot's menu (terminal: ^k *New session for this bot…*), or with `/new`.

### Idle time and chat size

Two rows below *Compact while idle* say when it compacts a chat for its size. They show while it is on, also where the
agent's own config turned it on.

- `idleCompactionAfter` is the time in minutes (5 to 1,440), `idleCompactionSize` the size in tokens (the sizes
  *Summarize long chats* takes). `null`, the default, is the recommended one, and a bot's template leaves it out.
- **The recommended ones** follow from the chat's cache and its provider's prices ([the formulas and their
  sources](../reference/prompt-caches.md)). The host sends them ready to show as `idleCompactionAdvice`, in English
  sentences the apps translate: `time` (`text`, `reason`, and `past`: from which minute on a time costs more, and why),
  `size` (`tokens`, `reason`, and `under`: what a smaller one costs) and `minutes` (the bounds and the listed times). No
  client repeats a rule, and a value not saved yet shows its cost too. It is `null` where the bot shows no switch.
  Android decodes it as part of the bot: without one of its fields other than `past` and `presets` the whole bot fails
  to decode there, where the iPhone only leaves out the two rows.
- **The size that counts** is the user's own idle size, else the recommended one. *Summarize long chats* has no say:
  its size is for a chat in use, and waiting for a large one would have a chat below it paid for whole again each time
  its cache goes.
- **A time of the user's own** moves the compactions for size only. It works for an agent whose cache Codync can't
  time, and no cold rollover comes before it. Changes waiting to be folded in keep the cache's clock and bring a
  compaction at any chat size: a new *Summarize long chats* size, which a running Claude Code or Codex reads as it
  starts, has even a small chat compacted then.
- **The loop guard holds for the size too**, not for waiting changes, and leaves the chat as it is. With a size of the
  user's own it goes by what the chat holds now, since that size can be less than a compaction leaves.
- **Later than the cache lasts**, the summary reads the whole chat at full price. The menu says so before it is picked.
- **No process waits for it.** The agent stops when idle as always and is started again for the compaction. A computer
  that slept past the moment catches up as it wakes, once.
- **A thread goes by its bot's** only while it waits for work of its own in the background
  ([beside its work](context-and-memory/compact-beside-work.md)): few finished threads are opened again
  ([measured](../reference/prompt-caches.md#held-against-real-use)). A group chat has neither.
- PostHog: `bot_updated` says which value was picked (or `recommended`), `rebase` whose time and size a compaction ran
  by and how it ended.

### A compaction at rest

An agent can compact a chat by itself with no turn running: Hermes can, a while after its last reply, and no setting
stops it (read in its source, 1.0.8; not yet seen in a run). `Actor::on_update_at_rest` therefore takes the agent's
compaction and context reports between turns too:

- a compaction it says it began holds Codync's own, and the idle stop, for ten minutes at most;
- one it says it finished is recorded like any other: the notice (which the apps don't show), the new size, and what
  the next message has to tell again. From an agent that reports no compactions, a context that fell by more than half
  from 20K or more counts as one.

So the same chat isn't compacted twice. PostHog `context_compacted` with `idle: true` names the agent.

## Turns

- Messages sent while the agent works wait above the composer and are folded into one next turn, joined by blank
  lines. *Send now* (`steer`) hands one to the agent at once: an agent with `_session/steering` (Claude, Codex, omp)
  takes it into the running turn of the user's own chat, and the message joins that turn (its `turn`, its reply,
  memory, a fallback's retry). An agent that then ends that turn `cancelled` on its own, before writing anything
  after the message, has dropped it (Codex, on a refused card): it goes back to `queued`, first in line
  (`requeue_unheard`, [Codex's row](../upstream-agents/codex.md)). The turn's end waits for the agent's answer,
  at most 15 seconds, so a late `injected` still counts as joined and the bot stays working until then. Until the agent answers, the entry carries `steering`, and
  the clients grey that message's Edit, Send now and Remove. Another agent's turn in the user's chat stops for it,
  with no `Stopped.` line (drawn under the message it would read as the message's), and behind a routine it goes first in line. The answer to a
  choice card is handed over by itself, and no turn stops for it ([choice cards](chat-messages.md#choice-cards)). *Remove* (`unqueue`) takes a message back: it
  never goes out, its files are deleted and the chat hides it (`removed`). *Edit* (`recallQueued {botId, entryId,
  taskId?}`) takes it out the same way for the user's message box but keeps its files for the message sent again: the
  bot's actor decides (a message in `steers_in_flight` answers `refused: sending`, one already sent `sent`, one not
  there `gone`), so a message is never both sent and recalled. It answers the text the user wrote (not the
  `/skill`-expanded prompt), `attachments`, `replyTo` and `pasted`, and marks the entry `recalled` (when); asked again it
  answers `gone`, so no client replays it after reconnecting. Every hour
  the host deletes the files of messages recalled over a day ago that no message still shown, nor one recalled since,
  names (`agent::bot::recall::sweep`). *New session* leaves a message Send now handed to the agent where it is. The box: [composer](../guides/composer.md#queued-messages).
- Bot-to-bot requests and the replies to them occupy separate turns in the same queue (replies waiting together are one turn); user messages are only folded together up to the next request or reply. Neither feeds dreaming. See [bot collaboration](bot-collaboration.md).
- A request's turn (the recipient's, in [their conversation](bot-collaboration.md#how-a-message-runs)) isn't resumed after a restart: the request fails or, if it hadn't started, is sent again. A reply turn is the sender's own chat turn and sets it, so it resumes like a user turn.
- Stop sends `session/cancel`; an agent still running 15 seconds later, one that hangs and reads nothing too, is
  stopped (it resumes its session on the next turn). A Stop that Kilo obeys but doesn't answer ends after about a
  second instead ([Kilo](../upstream-agents/kilo.md)). An agent that holds up [a turn's start](chat-messages/turn-start.md)
  has three minutes, and a Stop ends that start at once. Computer changes, and a connector turned off, restart an agent that can resume sessions before its next
  turn; one that can't keeps its session, and its next new session gets them. A connector turned on (or back after a
  pause) restarts it the same way on an agent that defers its MCP tools behind tool search (Claude Code: it tells the
  model of the new tools itself, and the cached prefix stays), or once the session's cache is gone; on an agent that
  loads its tools upfront while the cache is warm, there is no restart: a `<warm_patch kind="connectors">` says the
  connector is on and its tools arrive at the next rebase, where one can come (`Actor::can_rebase`: *Compact while
  idle* on, a TTL that can hold its condition, an agent that can reopen its session), or in a thread or group chat once
  its cache is gone (`Actor::tools_wait`); else it restarts now as well
  (`agent::bot::tools_change`,
  `market::told`). A Composio app turned on restarts it at once on every agent: no warm patch lists apps. A connection the bot asked for (`request_connection`, `request_app`) comes at once on every agent. An edit to a
  connector the bot has on restarts that one too, once its turn ends, told the conversation so far ([connector
  credentials](connector-credentials.md)).
- **Warm reopen.** An agent stopped while its session's cache still holds (its idle stop, a crash, a host restart)
  reopens the session with the MCP servers it opened with (`context.servers.<bot>.<session>`: each server's name and
  Codync's own arguments, never a port or token; ports and tokens filled in fresh, a project server's own command as
  its `.mcp.json` says now), not the set as it is now: a server added since waits, and one taken away never comes
  back. One whose tool list changes anyway, a server it opened with gone by then (a connector paused), opens with
  the current set and records it. A session whose cache is gone (its TTL's upper bound passed, [cache lifetime](context-and-memory/cache-lifetime.md)),
  a bot's own chat no rebase can come to (`Actor::can_rebase`), or a restart it is due for, opens with the current set; an
  unknown TTL counts as warm (`agent::bot::opened_servers`).
- *New session* (`newSession`, from the bot's menu after a confirm, or `/new` sent alone in its chat with none,
  `via: "command"`; never a group's) cancels the running turn as Stop does (tasks that
  turn added to the event box are dropped) but keeps the queue: waiting messages and follow-ups run in the new
  session, and running threads report into it. A handoff card still in draft is
  withdrawn, so no summary of the old conversation is carried in. The chat gets a notice `{"text": "New session",
  "newSession": true}` (`Actor::new_session_line`), which every client draws as a divider (a hairline either side of
  the label; the terminal a `─` rule): the messages above it stay in sight, but the new start is marked at it
  (`park::fresh_key`), so no recap, catch-up or ledger an agent is told later reaches back past it; messages still
  waiting in the queue move below it (`requeue_below`), since they run in the new session. A group member's
  chat in the group starting over after its most turns (`StartedBy::Rollover`) draws none; neither do a compaction's
  rollover (its handoff card says so), a rewind, or a change of agent, model or folder.
- The running turn's row (`Inflight`, `Durable` kind `turn`) records when the running turn in the bot's chat started. If the host stops mid-turn (update, crash, restart), the next
  start resumes that session with a hidden "you were interrupted, don't repeat finished steps" prompt. If the
  session can't be resumed, or the turn started over an hour ago, it does nothing. One no agent had heard
  [starts again](chat-messages/turn-start.md#across-a-host-restart).

## Limits

- An agent without ACP `systemPrompt` gets the instructions as a user message, which models follow less firmly
  than system text.
- The harness writes every summary. Codync chooses when a bot's chat or waiting thread compacts and what it asks the
  summary to keep, and re-applies the instructions afterwards; it can't make a harness keep anything.
- A session a harness has deleted (for example, one cleaned up after a month) can't be resumed. The bot
  starts fresh, but its memory remains.
- An idle compaction that failed isn't tried again until a new message, turn or change. With an
  [idle time](#idle-time-and-chat-size) longer than the cache, one that failed for a waiting change, at the cache's
  time, therefore also takes away the one for the chat's size at the user's time.
- In the terminal UI, deleting every digit typed for *Idle time* or *Chat size* keeps the last number (←/→ goes back to
  the recommended one), and a 0 is saved as the least allowed. The apps refuse a 0.
- Memory search is a substring scan, not semantic vectors. A voice call's transcript feeds dreaming from the call's
  line: what the user said counts as their own words (spoken, not typed), the voice's lines and what it relayed to
  the bot (`from: voice`) are context only ([voice call](voice-call.md#the-call-on-the-host)). In a group room, the
  user's words feed each member's dreaming (add-only, as from any turn outside its own chat; `Store::conversation_since`
  reads the member's groups), with the member's own replies there as context; teammates' replies don't.
- `search_history` covers the bot's own chat, or with `where` (a record's address, `group:<id>`) a conversation or group
  it is in ([records](conversations/records.md)); a thread's covers its own messages too,
  never another thread's ([work](work.md#memory)). It finds messages by words, or
  reads back from a message id (`from`, then each page's `next`), and says who wrote each: `you`, `user`, `host` for
  what Codync wrote in the user's place (a thread's brief among it), `app` for an [outside app's](mcp-access.md)
  message or choice, or `voice` for a call's voice. `search_memory` gives each `MEMORY.md` line's
  source message, so a bot can check where a memory came from.
- A bot told by something it read in the user's own turn (a web page, a file) can still change or take out
  memory; routines, its chats in groups and other bots can't.

A reply stays in its chat's session, and its quote stays out of what memory takes as the user's words; see [groups and replies](groups-and-replies.md). The user's words in a group feed each member's dreaming (add-only); delegated requests don't feed it.
- Secret detection finds values with a known shape (gitleaks' rules: key prefixes, PEM blocks, JWTs, high-entropy
  assignments) and a person's (a password given after its label, a card number that passes Luhn, a Taiwan ID with
  a valid checksum). A password's closing sentence punctuation isn't part of it ("Password is required." passes),
  but a quoted one keeps it (`password: "sunshine!"` is refused). A password of letters alone ("password is sunshine") or a secret
  in a shape no rule knows passes, and an order number that happens to pass Luhn, or a ticket number shaped and
  checksummed like a Taiwan ID, is refused. gitleaks' rules scoped to a file path (`.tf`, `.php`) don't apply.
