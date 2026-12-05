# Plan threads

**Status: proposed** (2026-12-05), nothing built. The owner asked for a place to plan work before doing it, away from
the chat and from other threads, that keeps the plan and the thinking, and turns into work when the plan is ready
("plan thread 會開啟一個真實的 thread ui", "唯讀的指令可以放行", "唯一只能寫計劃"). Decisions still waiting for the owner
are under [open questions](#open-questions).

Sources of truth this builds on (read them first; this page only says what changes):
[work: tasks and threads](../features/work.md) (the box, the dispatcher and seats, [other sources](../features/work.md#other-sources),
[approvals](../features/work.md#approvals), [asking and sharing from a thread](../features/work.md#asking-and-sharing-from-a-thread),
[notifications](../features/work.md#notifications), [older threads](../features/work.md#older-threads), [wire](../features/work.md#wire)),
[bots, threads and work](../architecture/conversation-runtime.md#bots-threads-and-work),
[commands](../features/marketplace.md#commands) (`/side`), [agent modes](../features/marketplace.md#agent-modes),
[ceilings](../features/codync-network.md#ceilings-auto-and-ask), [upstream agents](../upstream-agents/README.md),
[analytics](../features/analytics.md#adding-a-feature), [compatibility](../reference/compatibility.md),
[thread lifecycle and mailbox](thread-lifecycle-and-mailbox.md) (proposed; nothing here depends on it).

## Decided by the owner

1. Codync's own plan mode, for every agent: not Claude Code's or Codex's plan mode as the feature.
2. `/side` stays as it is (one answer, a notice in the chat). A plan thread is a real thread with the thread page.
3. Read-only in two layers: the agent's own read-only mode where it has one, and the host gating what the plan
   thread's agent asks to do (edits, deletes and moves denied; only read-only commands run). It fails closed.
4. The plan is not a file the agent writes: a `save_plan` tool on the `chat` MCP server keeps it in the host, and the
   thread page shows the latest one. Only plan threads have the tool.
5. The user opens one (`/plan <topic>` in the bot's chat, the + menu, the new-thread page), and so can the bot, with a
   tool, when it judges the work needs planning first.
6. It opens with the chat's last messages as context, as `/side`'s snapshot does. The chat isn't interrupted; it hears
   of the plan only when the plan becomes work.
7. **No Start working button** (changed 2026-12-05). The plan thread's agent has a second plan-only tool,
   `propose_start_work`, which it calls when it judges the plan ready. That puts a choice card in the plan thread,
   and only the user's yes makes a working thread from the saved plan: a new session whose brief is the plan, linked
   both ways, with the chat told. The agent can't start work itself.
8. Plan threads take no seat under **Threads at once**, list in a section of their own, and can be gone back to and
   continued at any time. They are kept like threads (30 days after they last ended, unless the user chose otherwise);
   see the open questions.

## What the research found

What exists and is reused (file refs are the starting points, not the whole change):

| Need | Already there | Gap |
| --- | --- | --- |
| A thread with its own session that the user talks to | A thread the user starts (`startThread`, `Source::User`, `sources::add_thread`): takes no seat, its result stays in the thread, notifies with a dot | A kind of task that says "plan" |
| A special thread kind with its own page beside a document | The workflow thread (`Setup::workflow`, desktop `WorkflowChat.tsx`) | Its document is a canvas, not text; copy the pattern, not the code |
| Snapshot of the chat | `chat::side::snapshot` (24 messages, each cut at 2,000 chars) | Move it to a shared helper |
| Host-parsed command at save time | `/side` in `chat::messages::save` and `hand_on`; `BUILT_IN` in `agent/bot/commands.rs` | `/plan` beside it |
| A turn held below the bot's mode, and a tool allowlist that fails closed | `Ceilings` (`chat/team/ceilings.rs`, `UNDER_CEILING`), `Modes::under` (`crates/agent/src/modes.rs`), `sync_mode_under` (`agent/bot/modes.rs`) | A read-only level: `Modes::under` knows `Ask` and `Auto`, while `rank` already puts `readonly` and `plan` at 0 |
| Which tools a thread's `chat` server lists | `ChatOf::{Bot, Thread, Room}` and `work::thread_may` (`mcp.rs`, `chat/work/tools.rs`) | `ChatOf::Plan` |
| Choice cards | `request_decision`, `respondDecision`, `work::card_actor` | A thread's card today goes to the bot's chat (`work::mark`); a plan thread's must stay in the plan thread |
| Permission requests | `Actor::on_permission` (`agent/bot/updates.rs`), `request.rs` (kind, title, `rawInput.command`, locations, options) | No gating by kind, no command classifier; the only deny is `cancelled` |
| Agent-level config at session start | Claude's session `_meta.settings` (`launch.rs::claude_options`), Codex's `CODEX_CONFIG` (`codex_config`) | Plan-thread settings |
| Latest-version document | Artifacts (`chat/artifacts.rs`); ACP `plan` entries (the agent's todo list, `EntryKind::Plan`, shown in the trace) | The todo list is not the plan: it is the agent's own steps, rewritten every turn |

Two traps the research turned up:

- **The host doesn't hold a mode once set.** `sync_mode` sets it once per session; an agent that leaves it (Claude
  leaves Plan when ExitPlanMode is approved) stays out until the next session. Only a ceiling re-checks, and only
  before each turn.
- **`plan` is already a wire name.** `work[].plan` is the usage ring (`PlanRing`, `plan_ring.rs`: the account's
  subscription plan). Everything here uses `planDoc` / `planThread` on the wire to avoid the clash.

## What the user sees

### Opening one

- **`/plan <topic>`** in a bot's own chat (not a group, not a thread). Like `/side`, the host reads it as it saves the
  message: the message is `sent` at once, never queued behind the bot's turn, and never reaches the bot's agent. A
  notice under it says `Planning · <topic>` and opens the plan thread. A bare `/plan` fills in `/plan ` (as `/side`
  does); the host's hint for it reaches only API callers.
- **The + menu** (iPhone and Android composer: Photos, Files, Paste, then **Plan**, `list.bullet.clipboard`) fills in
  `/plan ` in the box. The desktop composer has no menu: its slash list has it, and so does its new-thread page.
- **The new-thread page** (iPhone `NewThreadView`, Android `NewThreadPage`, desktop `ThreadStart`) gets a **Plan
  first** chip beside the bot, folder and model chips. On, the thread starts as a plan thread (no snapshot: it is not
  started from the chat). The terminal has no new-thread page; `/plan` is its way in.
- **The bot** opens one with `open_plan` when it judges the work needs a plan first (below). The chat shows its
  message as usual, and the same `Planning · <title>` notice.

A plan thread opened from the chat starts with the chat's last messages (the `/side` snapshot, and the message a
`/plan` replies to), shown in the thread as one folded **From the chat** block, the way a thread's "told" block folds.
The agent's first turn starts at once: it reads, then writes a first plan with `save_plan` and asks what it needs.

### The plan thread

The thread page as it is (`ThreadChatView`, `ThreadChat.kt`, desktop `ThreadChat`, terminal `view/thread.rs`), with:

- **The plan** in the header capsule: a `doc.text` button with the version (`v3`). It opens the latest plan as
  rendered Markdown in a sheet (iPhone `.codyncSheet`, Android sheet), a tab of the side panel on the desktop
  (`DetailsPanel`, opened beside the thread by default once a plan exists), and an overlay on the terminal (`P`).
  Each save also leaves one compact row in the thread, `Plan saved · v3 · <its first heading>`, which opens that
  version. Earlier versions open from the sheet's version menu.
- **A read-only line** under the title: `Planning · read only`. Where the agent is held only by Codync's gate (below),
  it says so on tap.
- **Cards stay in the plan thread.** Its choice cards (`request_decision`, `propose_start_work`) are entries of the
  plan thread's own transcript, never posted in the bot's chat. They behave as a chat's own cards do: a typed message
  in the thread answers or ends the open one. The plan thread raises no permission cards at all (the host answers
  every request itself).
- **Its links**: once work started from it, a `Working · <title>` line per working thread under the header, which opens
  it. The working thread's page shows `From plan · <title> · v3`, which opens the plan thread.

### Turning it into work

1. The agent judges the plan ready and calls `propose_start_work`. The prompt says when: the plan is saved, the
   user's questions are answered, nothing it flagged as open is left, or the user said to start ("start", "go",
   "開始", "可以了"). It must have saved a plan first.
2. A card in the plan thread: **Start working on this plan?** with the plan's title and version, the folder it will
   work in, and **Start working** / **Not yet**. With parts (below): **Start N threads** / **Start as one thread** /
   **Not yet**.
3. **Start working**: the host makes the working thread from the plan as saved at that version (below). The plan
   thread gets a host line (`Working · <title> started`), the chat gets a notice, and the card reads as answered.
4. **Not yet**: the card ends as `notYet`, the agent hears it as a host message ("The user isn't ready to start.
   Ask what's missing, or wait for them") in its next turn, and nothing starts. It may propose again later.
5. **The user asks for changes instead**: their typed message ends the card (`changes`) and is the agent's next
   message; it revises, saves a new version, and proposes again. A `save_plan` while a card is open also ends it
   (`superseded`): the card names a version, and a yes never starts an older plan than the one shown.
6. **The user says "start" in the thread**: the agent proposes at once (the prompt says so), and one tap starts it.
   For a start without a card, `/start` in a plan thread is a host command, parsed like `/plan`: it starts work from
   the latest saved version right away (nothing saved: a notice says so). A word in a message never starts work by
   itself; a command the host reads, or a press, does.

The agent never makes a working thread: `propose_start_work` only shows a card, and the only paths that create work are
the card's press (`respondDecision`) and `/start`, both the user's.

## Host design

### Data model

- **`Task::kind`**: `work` (unset, every task today) or `plan`. A plan is a task of the bot's box, `Source::User`
  (opened by the user) or `Source::Bot` (opened by the bot with `open_plan`); its thread bot is a thread bot as today,
  with `BotConfig::plan = true` copied from the task so every actor-side check reads the config (`ChatOf::of`, the
  mode, the gate).
- **The plan itself**: a new table `plans` (`task, version, text, title, savedAt, savedBy`), one row per save, kept
  with the task: archived with it, brought back with it, deleted with it (`Hub::delete_bot`, `threadKeepDays`). Text
  at most 64 KB. `title` is the plan's first heading, for rows and cards. Not kv: versions are listed, and a task's
  box JSON is written whole on every change.
- **Links**: the working task carries `fromPlan: {task, version}`; the plan task carries `started: [task id]`.
- **Snapshot**: kept on the plan task as `context` (the text the first prompt got), so a session that has to start
  over (a restart that can't resume, another agent) is told it again.

### Seats, dispatch and status

- A plan task never takes a seat and never waits for one, whoever opened it: `dispatch::standings` skips `kind: plan`
  as it skips a thread the user started (`seat: false` on the wire, which lists it under **Outside the limit** on the
  bot's Details in every app, [work](../features/work.md#in-the-apps)). Near the usage limit it waits one at a time, as
  a user's thread does.
- At most **3 plan threads working at once per bot** (`PLAN_LIMIT`), so a bot can't open many: a fourth waits
  (`wait: next`), and `open_plan` past it is refused. Ended plans don't count.
- Its status is the task's as today: `working` while a turn runs, `needsYou` while its card is open, `done` when its
  turn ended (it waits for the user). A message reopens it as any ended thread is reopened, without the seat rule
  (it has no seat). It never reports to the bot's chat: like a user's thread, its result stays in the thread.
- It never gets a worktree (`place: here`, forced): it changes nothing, and the working thread gets the worktree.

### Tools

On the `chat` server, by a new `ChatOf::Plan` (a plan thread's `chat` server lists these and refuses the rest, as
`UNDER_CEILING` refuses: anything added later is refused until listed):

| Tool | Plan thread | Elsewhere |
| --- | --- | --- |
| `save_plan {text, title?}` → `{version}` | Saves a new version (Markdown, at most 64 KB) and posts the `Plan saved` row | Not listed; refused (`plan_only`) |
| `propose_start_work {note?, parts?: [{title, brief}]}` → `{proposed: true, version}` | Posts the start card for the latest version and returns at once (it doesn't wait for the press); refused with no plan saved, or while a card is open | Not listed; refused |
| `request_decision` | Yes, in the plan thread | as today |
| `list_artifacts`, `dev_server_logs`, `list_dev_servers` | Yes (reads) | as today |
| `send_message`, `send_file`, `publish_artifact`, `ask_chat`, dev servers, the box's, profile's and fallbacks' tools | Refused: its words go to the user in the thread, and its one writing is the plan | as today |
| `open_plan {title, brief, folder?}` → `{taskId}` | Refused | The bot's own chat with the user only (refused in a thread, a room, a routine's run, another bot's request, under a ceiling, past `PLAN_LIMIT`, and in the `add_task` in-a-row limit) |

`memory`: reads only (`read_memory`, `search_memory`, `search_history`); `edit_memory` is refused, and a memory file the
agent's own tools change is put back at the turn's end, as a thread's line removal is today. `routines`, `team`,
`manage` and `computer` aren't given to a plan thread.

The plan thread is told (`chat::context::render_thread` with a plan prompt beside `context::TASK`): it plans and
doesn't do; the folder is read only and commands that change anything are refused; the plan lives only in
`save_plan` (never a file: not `PLAN.md`, not Claude's `~/.claude/plans`); save early and again after each change;
ask the user what it can't find out; when to call `propose_start_work`; that the brief of the working thread will be
the plan alone, so the plan must stand on its own (goal, decisions with reasons, steps, files, tests, what is out of
scope).

### Read-only enforcement

Three layers, each enough to stop what the others miss. All of them follow from `BotConfig::plan`, never from the
bot's mode, so changing the bot's approvals never loosens a plan thread, and a plan thread's own approval setting
can't be picked (the model panel's Permissions shows **Read only**, not a choice).

**1. The agent's config at session start** (where it has one; agent facts, so in `codync-agent`):

- Claude Code: the session's `_meta.settings` add `permissions.deny` for `Edit`, `Write`, `MultiEdit`,
  `NotebookEdit`, and `permissions.ask` for `Bash` and every MCP tool that isn't Codync's (`mcp__chat`,
  `mcp__memory`). In Claude Code a deny or ask rule outranks an allow rule from the user's own settings, so a
  `Bash(npm run *)` the user allowed still comes to the host's gate instead of running. (Spike: confirm the
  precedence with claude-agent-acp, and that Plan mode doesn't run a Bash command without asking.)
- Codex: `CODEX_CONFIG` sets `sandbox_mode = "read-only"`. Its sandbox stops writes at the OS level, whatever is
  asked.
- Others: none known; the spike fills in this row per agent.

**2. The agent's read-only mode** (`Modes::under(wanted, Ceiling::ReadOnly)`, a new level ranked 0, beside `Ask` and
`Auto`): `plan` on Claude Code and OpenCode, `read-only` on Codex. Plan threads put their id in `Ceilings` for the
thread's whole life, so `sync_mode_under` sets the mode before every turn, and two changes hold it:

- **Held mid-turn**: a `current_mode_update` or `config_option_update` that leaves rank 0 in a plan thread's session
  is set back at once (`Actor::mode_changed` path), with `plan_mode_restored` counted.
- **ExitPlanMode is refused**: Claude asks to leave Plan with a permission request (`switch_mode` kind, or the
  ExitPlanMode tool); the gate denies it, and the agent hears in the prompt that the plan goes to `save_plan` and
  the start to `propose_start_work`.

**3. Codync's gate** on every permission request from a plan thread's session (`plan::gate`, before
`on_permission` would show a card; the host answers, no card ever shows):

| Request | Answer |
| --- | --- |
| kind `read`, `search`, `think` | allow once |
| kind `fetch` (a web page) | allow once (it changes nothing on the computer; see open questions) |
| kind `edit`, `delete`, `move`, `switch_mode` | deny |
| kind `execute` with a command the classifier passes | allow once |
| kind `execute` with any other command, or no command text (DeepSeek sends only `bash`) | deny |
| kind `other`, no kind, an MCP tool of the user's own | deny |
| outside a turn (a background subagent) | deny, as today for anything but `approveAll` |

Deny picks the agent's `reject_once` option when it lists one (else `cancelled`). ACP has no reason field, so the
reason reaches the agent as a host line steered into its turn where it can take one (`_session/steering`), else
with its next message: `Refused in a plan thread: <command> changes files or isn't on the read-only list. Plan it
instead.`

**The command classifier** (`plan::readonly_command`, pure, unit-tested; fails closed):

- Parse with a shell-words parser. Refuse anything the parser doesn't fully understand, and any of: `;`, `&&`,
  `||`, `&`, newlines, redirection (`>`, `>>`, `<`, `2>`, `>|`, here-docs), command or process substitution
  (`$(`, backticks, `<(`, `>(`), variable assignments before the command (`FOO=1 cmd`), `sudo`, `env`, `xargs`,
  `exec`, `eval`, `sh -c`/`bash -c`, and a leading path (`./x`, `/usr/bin/x`) or glob in the command name.
- A pipe `|` passes only when every stage passes on its own (`git log | head`).
- A command passes only when it is on the list and none of its flags is on that command's refused list:

| Command | Allowed | Refused flags / subcommands |
| --- | --- | --- |
| `git` | `log`, `show`, `diff`, `status`, `blame`, `grep`, `ls-files`, `ls-tree`, `rev-parse`, `describe`, `shortlog`, `cat-file`, `branch` (listing only: no other argument than `-a`, `-r`, `-v`, `--list`, `--show-current`, `--contains`), `tag` (`-l`/`--list` only), `remote` (`-v` only), `reflog` (no subcommand) | `-c`, `--output`, `--ext-diff`, `--textconv`, `--exec`, `-C` outside the folder; every other subcommand (`fetch`, `pull`, `checkout`, `switch`, `stash`, `config`…) |
| `rg` | any search | `--pre`, `--pre-glob`, `--search-zip` |
| `grep`, `egrep`, `fgrep` | any search | none |
| `ls`, `tree`, `pwd`, `cat`, `head`, `wc`, `file`, `stat`, `du`, `df`, `which`, `type`, `realpath`, `basename`, `dirname`, `sort`, `uniq`, `cut`, `tr`, `diff`, `cmp`, `jq`, `echo` | as typed | `sort -o`, `tree -o` |
| `tail` | as typed | `-f`, `-F` (it never ends) |
| `find` | as typed | `-delete`, `-exec`, `-execdir`, `-ok`, `-okdir`, `-fprint`, `-fprint0`, `-fprintf`, `-fls` |
| `fd` | as typed | `-x`, `-X`, `--exec`, `--exec-batch` |

Not on the list on purpose: `sed` (`-i`, the `w` command), `awk` (`system()`), `xargs`, interpreters (`python`,
`node`), package managers and build or test tools (`npm test` writes caches and runs arbitrary scripts), `curl` and
`wget` (`-o`), `gh` (the API can write), `make`. A plan that needs a test run says so in the plan; the working thread
runs it. Paths outside the folder are allowed for reading (a sibling repo, the home folder's config), except the
host's own data folder (`~/.codync`), which is refused for every command.

**What each agent gets** (to be confirmed by the spike, then written into the agent's upstream page and a crate
table, `codync_agent::readonly::Hold`):

| Agent | Layer 1 | Layer 2 (mode) | What holds it | Plan thread |
| --- | --- | --- | --- | --- |
| Claude Code | deny/ask settings | `plan` | all three | Yes |
| Codex | `sandbox_mode = "read-only"` | `read-only` | all three; the sandbox alone stops writes | Yes |
| OpenCode | none known | `plan` | mode + gate | Yes, after the spike checks that `plan` asks before shell commands |
| Gemini CLI, Qwen Code | none known | none read-only; `default` asks before every edit and shell command | gate only | Yes as **gated** (`hold: gate`), after the spike checks that `default` asks for every write and command |
| Agents whose ask mode asks for every write and command (Kimi `ask`, others the spike confirms) | none | the ask mode | gate only | Yes as **gated** |
| Goose (its modes don't rank), agents with no modes, Cursor, Copilot, Grok, Kilo, Hermes, pi, DeepSeek, custom commands | none | none known | nothing Codync can check | **No**, until the spike puts it in the table |

**An agent that can't be held**: the host refuses to start a plan thread on it, as a ceiling refuses an agent with no
mode that careful. The new-thread page and the model panel in a plan thread list only agents that can hold it (each
with a `gated` note where only the gate holds it); `/plan` and `open_plan` on a bot whose agent can't hold one start the plan thread on the
first agent of the bot's chain that can (its fallbacks, then Claude Code or Codex if installed), with a notice that
says which, and refuse with the reason when there is none (`plan_open_refused`, `unsupported_agent`). A fallback
that can't hold it ends the turn instead of falling back to it (the fallback chain filters by `Hold`). A user who
switches a plan thread's agent can pick only those.

### Making the working thread

`plan::start_work` (from the card's press or `/start`), under the box's lock:

- A task of the bot's box, `source: plan` (`Source::Plan {task}`), `title` the plan's title, `brief` the plan text of
  the version on the card, `fromPlan {task, version}`; folder: the plan thread's; place: the bot's worktree mode.
- **It is the bot's work**: it waits for a seat under `maxThreads` and its report comes back to the bot's chat as a
  turn, as `add_task`'s do, so the bot tells the user what came of it and can steer it (`tell_thread`, `ask_thread`).
  The press counts as the user's start: it is first in line (`order` as a user's own thread would be).
- Its session is new and told only the plan: `prompts::plan_work` ("This plan was agreed with the user in a planning
  thread. Carry it out; where what you find differs from it, do what the plan means and say so in your report"),
  nothing of the plan thread's discussion and nothing of the chat.
- **The chat is told**: a notice in the bot's chat (`Working from plan · <title>`, `data.planThread`, opening the
  plan thread), and the bot hears it with its next message, a `[Codync: …]` line naming the task id (it isn't a turn
  of its own: the chat isn't interrupted). The box's lines name it as `from plan`.
- **Several working threads**: `propose_start_work` with `parts` offers **Start N threads**: each part is a task whose
  brief is the whole plan followed by "Your part: <part brief>", each linked to the plan; a part may name the one it
  follows (`after`), so dependent parts run in order in one session. A plan can also start work again later (a
  second proposal after more planning), each start adding to `started`.

### Commands and cards in the host

- `chat::plan::parse` beside `chat::side::parse`, in `messages::save` (a typed message, a bot's own chat): sets
  `data.plan = true`, `sent`, the chat's live turn, and `hand_on` hands it to `plan::open` instead of the agent.
  `plan` joins `BUILT_IN` in `agent/bot/commands.rs` (an agent command named `plan` is hidden, as `side` is).
- `/start` in a plan thread's own transcript: parsed in the same place for `cfg.plan`; anywhere else it reaches the
  agent unchanged.
- `work::mark` returns none for a plan thread, so `Actor::add_for_user` posts its cards in its own transcript (the
  thread bot's lane), and `card_actor` already finds the thread from the card's `bot_id`. The plan thread's cards
  take the chat card rules (a typed message ends them; the start card has no time limit, since the press is the
  host's, not a waiting call's).

### Wire

Additive; `hello.planThreads: true` on a host that has it.

- `work[]` row: `kind: "plan"` (absent for work), `planDoc: {version, title, savedAt}` (absent until saved),
  `fromPlan: {task, version}` on a working task, `started: [task id]` on a plan, `hold: "mode" | "gate"` on a plan.
- `startThread {…, plan: true}` starts a plan thread from the new-thread page (no snapshot).
- `readPlan {botId, taskId, version?}` → `{version, title, text, savedAt, versions: [{version, title, savedAt}]}`.
- `planStart {botId, taskId}`: what `/start` does, for a client that offers it elsewhere (none at first; see open
  questions).
- Entries: the `Plan saved` row (`kind: notice`, `data.planDoc: {version, title}`), the start card (`decision`,
  `data.planStart: {version, parts?}`), and the chat's notices with `data.planThread: {id, title}`.
- `olderThreads` rows carry `kind` too, so the Plans section lists ended plans.

## In the apps

Every client gets the same pieces; layout follows each platform.

| | iPhone | Android | Desktop | Terminal |
| --- | --- | --- | --- | --- |
| Open from the chat | `/plan` row in `SlashCommands.swift`; **Plan** in the composer's + menu | `SlashCommands.kt`; `MessageComposer.kt` + menu | `slash-commands.ts` (`plan` beside `side`) | `app/slash.rs` |
| New-thread page | **Plan first** chip in `NewThreadView` | `NewThread.kt` | `ThreadStart.tsx` | none (no page); `/plan` |
| Where plans list | A **Plans** section at the top of `ThreadList` (under Needs you), whatever the grouping (`ThreadSections.swift`) | `threadSections` in `Work.kt` | **Plans** heading in the sidebar `ThreadList` (`shared/work.ts` `threadSections`) | **Plans** block on a bot's Details page (`manage/work.rs`) and in the all-work page (`manage/all_work.rs`) |
| The plan | Header capsule button → `.codyncSheet` with the rendered plan and a version menu | Header action → sheet | Side panel tab (`DetailsPanel`), opened by default | `P` overlay on the thread sheet (`manage/threads.rs`) |
| Start card | The chat's decision card (`ChatRows`), in the thread | `DecisionCard` | `DecisionCard.tsx` | the thread sheet's card keys (`1`–`9`) |
| Links | `Working · …` / `From plan · …` lines, tap opens | same | same, click opens | lines in the thread heading, `↵` opens |
| Read-only line | under the title | same | under the title | in the heading |

The chat's `Planning · <topic>` and `Working from plan · <title>` notices open the plan thread on every client. The
website's pictures of the Threads list and thread page (`web/app/components/`, `web/public/screens/`) and the user
manual's threads page (`web/content/docs/`) gain plans in the same change as the clients.

## Notifications

A plan thread notifies like a thread the user started, also one the bot opened: it is a conversation with the user.
`origin: "user"` and a `dot` (`unread` when its turn ended with something new to read, `needsYou` while its card is
open), the Threads tab counts it, and its alert names the thread (`threadId`). Its agent's turns ending don't alert
the bot's chat. Starting work from it notifies nothing extra: the user pressed it; the working thread's report alerts
through the bot's reply, as any task's does.

## Analytics

Host events (no content, ever), listed in [analytics events](../reference/analytics-events.md) in the build:

| Event | Properties |
| --- | --- |
| `plan_opened` | `via` (`command`, `menu`, `new_thread`, `bot`), `agent`, `hold` (`mode`, `gate`), `snapshot` (messages carried) |
| `plan_open_refused` | `reason` (`unsupported_agent`, `group`, `limit`, `ceiling`, `in_a_row`) |
| `plan_saved` | `version`, `size` (bucket) |
| `plan_request_gated` | `kind`, `verdict` (`allowed`, `denied`), `reason` (`kind`, `not_listed`, `operator`, `flag`, `no_command`, `background`, `data_folder`) |
| `plan_mode_restored` | `agent` (the agent left its read-only mode mid-session; a spike target, and a bug signal) |
| `plan_work_proposed` | `version`, `parts` |
| `plan_work_answered` | `outcome` (`started`, `not_yet`, `changes`, `superseded`, `ended`) |
| `plan_work_started` | `via` (`card`, `command`), `threads`, `version` |

`work_added` and `work_finished` gain `kind` (`plan` / `work`) and `fromPlan` (bool). `plan_mode_restored` and the
`denied` verdicts get a panel on the PostHog dashboard, since they show where an agent tried to write.

## Compatibility

All additions; `minApp` doesn't move.

- An app from before sees a plan thread as a thread the user started: listed among threads, opened, written to; its
  start card is an ordinary decision card it can answer. It doesn't show the plan, the links or the Plans section,
  and sends no `/plan` from its slash list (a typed `/plan …` still works: the host reads it).
- A new app on an older host: no `hello.planThreads`, so no `/plan` row, no + menu item, no Plan first chip. A typed
  `/plan …` there reaches the agent as an ordinary message.
- `Task::kind` defaults to `work`, so stored boxes read as before.

## Phased build order

1. **Spike** (no code kept): each agent's read-only mode, what it asks for in it, Claude's settings precedence (an
   allowed Bash still asks under `ask`), ExitPlanMode's request, Codex's sandbox under `read-only`, OpenCode's
   `plan`, Gemini and Qwen in `default`. Fills the agent table and each agent's upstream page.
2. **Host core**: `Task::kind`, the `plans` table, `ChatOf::Plan` and its tool list, `save_plan`, the plan prompt,
   `Ceiling::ReadOnly` and the mode held mid-turn, the gate and the classifier (unit tests: every row above, both
   ways), cards in the plan thread's lane, `/plan` and the snapshot, `startThread {plan}`, `readPlan`, no seat,
   `PLAN_LIMIT`. `host/tests/work_e2e.rs` cases with `tests/fixtures/work_agent.py`: a plan thread's write denied, a
   read-only command run, a refused command, mode restored, `save_plan` only in a plan thread.
3. **Start work**: `propose_start_work`, the card, `/start`, `plan::start_work`, links, the chat notice and line,
   `planStart`. e2e: yes, not yet, changes, superseded, `/start`, the agent unable to start work itself.
4. **Clients**: desktop, iPhone and Android together (Plans section, plan sheet/panel, chip, + menu, slash row,
   links), then the terminal; Playwright and Maestro flows; the website and the manual.
5. **`open_plan`** for the bot, with its limits and the `BRIEF` line that says when to plan first.
6. **Parts**: several working threads from one plan.

Each phase ships as its own release (minor bump at phase 2, the protocol addition).

## Open questions

1. **Retention.** Plans are deleted like threads (30 days after they last ended, `threadKeepDays`), but kept while a
   working thread started from them still exists. Should plans be kept longer or forever, or should a plan be
   pinnable?
2. **A fallback way to start without the agent.** By default there's no button: the agent proposes, the user taps, or
   the user types `/start`. Should a small **Start working** item still sit in the plan thread's ⋯ menu (calls
   `planStart`), for an agent that never proposes? Recommended: no button, only the `/start` command.
3. **Who owns the working thread.** Proposed: it's the bot's work (it waits for a seat and reports to the chat, so the
   bot can follow up). The other option is the user's own thread (no seat, result stays in the thread, the chat only
   gets a notice). Which one?
4. **Commands outside the list.** A command the classifier refuses is denied with no card. Should a plan thread
   instead ask the user on a card for commands outside the list (`npm test`, `cargo check`), which would let the user
   allow writes they can see?
5. **Web fetches.** `fetch` is allowed (it reads only). Should plan threads stay offline instead?
6. **The bot opening plans.** Should `open_plan` open the thread at once (proposed; it changes nothing and takes no
   seat), or post a card in the chat asking the user first? The brief also said "the lead bot": proposed for every
   bot's own chat, not just the lead's. Is that right?
7. **Snapshot size.** The same 24 messages as `/side`, or fewer ("the last few")?
8. **Agents that can't be held.** Proposed: refuse them and run the plan thread on another agent of the bot's chain
   that can be held (Claude Code or Codex if installed). Or should gate-only agents (`hold: gate`) be refused too, so
   only agents with a real read-only mode plan?
9. **Memory.** Proposed: a plan thread reads memory and never writes it. Should it be allowed to add lines?
10. **The plan's format.** Free Markdown (proposed), or fixed sections the UI can show (goal, steps, files, risks,
    open questions)?
