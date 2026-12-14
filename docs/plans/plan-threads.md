# Plan threads

**Status: built** (2026-12-05): host, iPhone, Android, desktop and terminal. The owner asked for a place to plan work
before doing it, away from the chat and from other threads, that keeps the plan and the thinking, and turns into
work when the plan is ready ("plan thread 會開啟一個真實的 thread ui", "唯讀的指令可以放行", "唯一只能寫計劃").

Code: `host/src/chat/work/plan/` (`mod.rs` opening and rows, `tools.rs`, `start.rs`, `gate.rs`, `classify.rs`,
`copy.rs`, `prompts.rs`), `host/src/store/plans.rs`, `codync_agent::readonly` (`host/crates/agent/src/readonly.rs`),
`Ceiling::ReadOnly` (`crates/agent/src/modes.rs`); e2e in `host/tests/work_e2e.rs` (`PLAN_TOPIC`).

Sources of truth this builds on (read them first; this page only says what changes):
[work: tasks and threads](../features/work.md) (the box, the dispatcher and seats, [other sources](../features/work.md#other-sources),
[approvals](../features/work.md#approvals), [asking and sharing from a thread](../features/work.md#asking-and-sharing-from-a-thread),
[notifications](../features/work.md#notifications), [older threads](../features/work.md#older-threads), [wire](../features/work.md#wire)),
[bots, threads and work](../architecture/conversation-runtime.md#bots-threads-and-work),
[commands](../features/marketplace.md#commands) (`/side`), [agent modes](../features/marketplace.md#agent-modes),
[ceilings](../features/codync-network.md#ceilings-auto-and-ask), [upstream agents](../upstream-agents/README.md),
[analytics](../features/analytics.md#adding-a-feature), [compatibility](../reference/compatibility.md).

## Decided by the owner

1. Codync's own plan mode, for every agent: not Claude Code's or Codex's plan mode as the feature. **Every agent
   can plan** (「agent 全部都支援」): one that can't be held read only works on a throwaway copy of the folder
   ([what each agent gets](#what-each-agent-gets)).
2. `/side` stays as it is (one answer, a notice in the chat). A plan thread is a real thread with the thread page.
3. Read-only in layers: the agent's own read-only mode and config where it has them, and the host gating what the
   plan thread's agent asks to do (edits, deletes and moves denied; only read-only commands run). It fails closed.
4. The plan is not a file the agent writes: a `save_plan` tool on the `chat` MCP server keeps it in the host, and the
   thread page shows the latest one. Only plan threads have the tool. The plan is free Markdown.
5. The user opens one (`/plan <topic>` in the bot's chat, or the + menu that fills it in). The bot
   can't open one by itself: the **lead bot** asks with `open_plan`, a card in the chat, and only the user's yes
   opens it.
6. It opens with the chat's last 24 messages as context, as `/side`'s snapshot does. The chat isn't interrupted; it
   hears of the plan only when the plan becomes work.
7. **No Start working button**, not in the ⋯ menu either. The agent calls `propose_start_work` when it judges the
   plan ready: a choice card in the plan thread, and only the user's yes makes a working thread from the saved plan.
   `/start` typed in the plan thread starts it too. The agent can't start work itself.
8. The working thread is **the bot's work**: it takes a seat under **Threads at once** and reports to the bot's chat.
9. Plan threads take no seat, list in a section of their own, and can be gone back to at any time. They are kept like
   threads (30 days after they last ended), and kept while a working thread started from them still exists.
10. A command outside the read-only list is denied with no card. Web fetches are allowed. Memory is read only.
11. Browsing works (2026-12-07, 「plan thread 好像開啟不了 ego browser 這些 browser use tools」): ego-browser's guide and
    its browser scripts run once [the script check](#browser-scripts) passes them, and the `computer` server is given
    (when the bot's `computer` is on) with only the tools that look.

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
  notice under it says `Planning · <topic>` and opens the plan thread. A bare `/plan` from the slash list fills in
  `/plan `; sent bare, a notice says to write what to plan.
- **The + menu** (iPhone and Android composer: Photos, Files, Paste, then **Plan**, `list.bullet.clipboard`) fills in
  `/plan ` in the box. The desktop composer has no menu: its slash list has it, and so does its new-thread page.
- **The new-thread page** (iPhone `NewThreadView`, Android `NewThreadPage`, desktop `ThreadStart`) has a **Plan
  first** chip beside the bot, folder and model chips. On, the thread starts as a plan thread (no snapshot: it is not
  started from the chat). The terminal has no new-thread page; `/plan` is its way in.
- **The lead bot asks**: when it judges a piece of work needs a plan first, `open_plan` posts a card in its chat
  (**Open plan thread** / **Not now**). Only the yes opens the plan thread, with the same `Planning · <title>` notice;
  Not now ends the card and nothing opens. The card alerts as one that needs the user. Only the lead bot lists the tool.

A plan thread opened from the chat starts with the chat's last messages (the `/side` snapshot, and the message a
`/plan` replies to), shown in the thread as one folded **From the chat** block (the first user message's
`data.planContext`). The agent's first turn starts at once: it reads, then writes a first plan with `save_plan` and
asks what it needs.

### The plan thread

The thread page as it is, with:

- **The plan** in the header: a `doc.text` button with the version (`v3`). It opens the latest plan as rendered
  Markdown (iPhone `.codyncSheet`, Android sheet, a tab of the desktop's side panel, an overlay on the terminal's
  `P`), with the earlier versions in a version menu. Each save also leaves one compact row in the thread,
  `Plan saved · v3 · <title>`, which opens that version.
- **A read-only line** under the title: `Planning · read only`; a tap says what holds it (its agent's read-only mode
  and Codync's check, Codync's check alone, or a throwaway copy of the folder).
- **Cards stay in the plan thread.** Its choice cards (`request_decision`, the start card) are entries of the plan
  thread's own transcript, never posted in the bot's chat (`BotConfig::cards_in_chat` is false for a plan thread). A
  card is drawn after the other entries of the turn that posted it (the agent may go on after `request_decision`),
  so the card to answer is at the bottom, by the message box: every client's thread transcript builder does it
  (`cardsLast`; the TUI sorts by the turn's end). A
  typed message in the thread answers or ends the open one. The plan thread raises no permission cards at all: the
  host answers every request itself.
- **Its links**: once work started from it, a `Working · <title>` line per working thread, which opens it. The working
  thread's page shows `From plan · <title> · v3`, which opens the plan thread. On the phones a link opens its thread
  over the one it is on, so Back returns there.

### Turning it into work

1. The agent judges the plan ready and calls `propose_start_work` (the prompt says when: the plan is saved, the user's
   questions are answered, or the user said to start). It must have saved a plan first.
2. A card in the plan thread: **Start working on this plan?** with the plan's title and version and **Start working**
   / **Not yet**; with parts, **Start N threads** / **Start as one thread** / **Not yet**. While it is open the plan
   row reads `needsYou` and the user is notified.
3. **Start working**: the host makes the working thread from the plan as saved at that version (below). The plan
   thread gets `Working · <title> started`, the chat gets `Working from plan · <title>`, and the card reads answered.
4. **Not yet**: the card ends and nothing starts. The agent hears nothing until the user writes again (the card's
   answer is in the transcript it reads back).
5. **The user asks for changes instead**: their typed message ends the card and is the agent's next message; it
   revises, saves a new version, and proposes again. A `save_plan` while a card is open also ends it: the card names a
   version, and a yes never starts an older plan than the one shown.
6. **`/start`** typed in a plan thread is a host command: it ends an open card and starts work from the latest saved
   version right away (nothing saved: a notice says so). A word in a message never starts work by itself.

The agent never makes a working thread: `propose_start_work` only shows a card, and the only paths that create work are
the card's press (`respondDecision`, or the option typed) and `/start`, both the user's.

## Host design

### Data model

- **`Task::kind`**: `work` (default, every stored task) or `plan`. A plan is a task of the bot's box, always
  `Source::User` (also one the bot asked for: the user's yes opened it); its thread bot carries `BotConfig::plan`, which
  every actor-side check reads (`ChatOf::of_config`, the mode, the gate, the session's servers).
- **The plan itself**: table `plans (thread, version, title, text, saved_at)`, one row per save, keyed by the plan
  thread's bot id; deleted with it (`delete_bot`). Text at most 64 KB. `title` is the `title` argument, else the first
  heading.
- **Links**: the working task carries `fromPlan: {task, version}`; the plan task carries `started: [task id]`.
- **Snapshot**: kept on the plan task as `context`, given in the thread's instructions every session, so a session that
  starts over is told it again.
- **Copy**: `copy_of` holds the user's folder when the agent works on a copy (`setup.cwd` is the copy).
- **Start card**: `start_card` holds the last start card's entry id. Whether it is still open is read from the card
  itself (`plan::open_start_card`): a host restart expires an unanswered card without the plan hearing of it
  (`plan_work_answered` `restart`), and the plan then reads open, not Needs you, and may propose again. Saved typed
  choices settle before expiry. A failed settlement write leaves that receipt and card for another startup;
  other choices and chats still recover.

### Seats, dispatch and status

- A plan task never takes a seat and never waits for one, whoever opened it (`seat: false` on the wire, which lists it
  under **Threads**, apart from the seated ones with an info button, on the bot's Details in every app, [work](../features/work.md#in-the-apps)), as a thread
  the user started.
- At most **3 plan threads working at once per bot** (`PLAN_LIMIT`): a further one the user opens waits
  (`plan::held` in `dispatch::standings`), and `open_plan` past it is refused.
- Its status is the task's as today, with `needsYou` while its start card or a `request_decision` card is open (`tasks::asks_user` counts a plan resting between turns). **It stays open until work starts
  from it**: a turn that ends with no working thread started from it (`started` empty) ends as `done` in the box but
  the plan is open (`plan::is_open`): it lists with the live tasks (`tasks::shown`), never leaves the box by age
  (`age`), and its row carries `planOpen: true`, so every client keeps it in the upper Threads block with a
  `Planning` line, never under Recent or Done. Once work started from it, or it failed or was stopped, it ends like
  any thread. It never reports to the bot's chat
  (`work::mark` is none for it).
- It never gets a worktree (`place: here`, forced): the working thread gets the bot's worktree choice.
- Kept like threads (`threadKeepDays`); the archive's cleanup skips a plan while a task it started still exists, and
  deleting a plan removes its copy.

### Tools

On the `chat` server, by `ChatOf::Plan` (`codync-host mcp chat --plan`): a plan thread's server lists `IN_PLAN` and
refuses the rest, so anything added later is refused until listed.

| Tool | Plan thread | Elsewhere |
| --- | --- | --- |
| `save_plan {text, title?}` → `{version}` | Saves a new version and posts the `Plan saved` row; ends an open start card | Refused: "works only in a plan thread" |
| `propose_start_work {note?, parts?: [{title, brief, after?}]}` → `{proposed, version}` | Posts the start card for the latest version and returns at once; refused with no plan saved, or while a card is open; 2 to 6 parts, whose `after` may not go round in a loop | Refused |
| `request_decision` | Yes, its card in the plan thread | as today |
| `list_artifacts`, `dev_server_logs`, `list_dev_servers` | Yes (reads) | as today |
| everything else of `chat` | Refused: "isn't available in a plan thread: it reads and plans" | as today |
| `open_plan {title, brief, folder?}` → `{asked}` | Not listed | The lead bot's own chat only (`--lead`); refused under a ceiling and past `PLAN_LIMIT` |

`memory`: reads only; `edit_memory` is refused in a plan thread. `computer` (when the bot's `computer` is on) lists only
the tools that look (`list_apps`, `list_windows`, `get_window_state`, `get_desktop_state`, `zoom`; on a Linux helper
`screenshot`, `ui_tree`): `computerTools` filters them for a plan bot and `screen::computer` refuses it the rest.
`routines`, `team`, `manage`, workflows, connectors and project MCP servers aren't given to a plan thread's session.

The plan thread is told (`plan::instructions`, in place of a thread's user line): it plans and doesn't do; the folder
is read only and commands that change anything are refused; the plan lives only in `save_plan` (never a file); save
early and again after each change; ask what it can't find out; when to call `propose_start_work`; that the working
thread is told the plan alone, so it must stand on its own.

### Read-only enforcement

Every layer follows from `BotConfig::plan`, never from the bot's mode, so the bot's approvals never loosen a plan
thread.

**On a computer with the OS sandbox** (macOS Seatbelt; Windows MXC, with the host in the signed-in session and the
folder outside Codync's data folder; Linux bubblewrap, else Landlock from ABI 3, Linux 6.2, which
stops read-only files being truncated: stock Ubuntu 24.04 refuses bubblewrap, so Landlock is its sandbox; never for a
home or project inside a temporary folder, which stays writable: `crate::sandbox::usable_in`),
every agent but Hermes and Cline (whose tools run in their shared gateway or hub, outside the sandbox:
`footprint::sandbox_gap`) plans in
the user's folder under `PlanReadOnly` ([codync-sandbox](codync-sandbox.md)): the kernel refuses
every write outside temp folders and the agent's own state, and nothing else holds it. The agent starts and works as
its bot's does, in the bot's mode (never its read-only or `plan` mode; a bot in Antigravity's Turbo plans in its
Default stand-in, as the launch flag is never given to a plan thread: `turbo_process_allowed`), without the layers below: no read-only config
(1), no mode switch (2), and its permission requests reach the user as any thread's do, never answered by the gate (3)
(`plan::sandboxed`; the owner's rule that Codync never answers an agent's requests for it). The hold is `sandbox` on
the wire. A project inside a temporary folder can't be held there, so its plan works on a throwaway copy (4) in the
cache folder, under `PlanReadOnly` too, with the user's folder hidden from the agent (`plan::copied_from`); under Linux
Landlock, which can't hide a folder inside a writable temporary one, and on Windows, whose MXC refuses to, that copy
runs unsandboxed with the layers below.
The layers below are what holds it where the sandbox can't run (older Windows, a Windows host without a signed-in
desktop, Linux with neither), and there the plan's row carries `sandboxReason`, which every client shows under the read-only line.

**1. The agent's config at session start** (`codync_agent::readonly`):

- Claude Code: the session's `_meta.settings` add `permissions.deny` for `Edit`, `Write`, `MultiEdit`, `NotebookEdit`
  (the tools disappear) and `permissions.ask` for `Bash`, so every command, the user's allowed ones too, comes to the
  gate (tested: an `ask` rule beats an `allow` from the same settings).
- Codex: `CODEX_CONFIG` sets `sandbox_mode = "read-only"`: its sandbox stops writes at the OS level.
- OpenCode: `OPENCODE_CONFIG_CONTENT` sets `permission: {edit: deny, bash: ask, webfetch: ask}`, so every command asks.

**2. The agent's read-only mode** (`Modes::under(None, Ceiling::ReadOnly)`, rank 0; else the agent's ask mode): set
before every turn (`sync_plan_mode`). A `plan` mode may refuse more than writes: Antigravity's refuses MCP tools, so
its plan threads can't `save_plan` here (they can in the sandbox). A `current_mode_update` that leaves it mid-turn is noted, counted as
`plan_mode_restored`, and set back at the next permission request or turn. Claude's ExitPlanMode is a `switch_mode`
permission request, which the gate denies.

**3. Codync's gate** (`plan::gate`) answers every permission request from a plan thread's session, with no card:

| Request | Answer |
| --- | --- |
| kind `read`, `search`, `think`, `fetch` | allow once |
| kind `execute` with a command the classifier passes | allow once |
| kind `execute` with any other command, or no command text | deny |
| Codync's own `chat`/`memory` tools a plan thread may use | allow once (the server itself refuses the rest) |
| a `computer` tool that only looks | allow once (the host refuses a plan thread the rest too) |
| kind `edit`, `delete`, `move`, `switch_mode`, `other`, none, an MCP tool of the user's own | deny |
| outside a turn (a background subagent) | deny |

Deny picks the agent's `reject_once` option (else `reject_always`, else `cancelled`). The command is read from
`rawInput.command`, or Antigravity's `rawInput.CommandLine`.

**4. A throwaway copy** for an agent nothing above can hold (`Hold::Copy`): the plan thread's folder is a copy of the
user's (`plan::copy`, under the cache folder's `codync-plan-copies`, or `CODYNC_PLAN_COPIES`, which test hosts point
into their own folder): a git folder with commits gets a clone of its
own (`--no-hardlinks`, its remote removed, so its refs, stash, config and objects aren't the user's: the sandbox hides the user's folder) checked out at `git stash create`
(its uncommitted tracked changes included, untracked files not; run on a copy of the user's index that keeps its
time, so another git command holding `index.lock` there, such as the bot's folder being saved, doesn't stop it), any other folder a
plain copy without `node_modules`, `target`, `build`, `.build` (at most 20,000 files and 500 MB). The agent is told
the folder is a copy and names the user's. The working thread runs in the user's folder. The copy is removed with the
plan. A copy that can't be made refuses the plan thread (`plan_open_refused` `reason: copy`). Its git commands drop inherited `GIT_*` variables (`git::blocking_command`), as every host git call does.

**The command classifier** (`plan::classify::readonly_command`, pure, unit-tested; fails closed): shell words, a pipe
only when every stage passes; refused: `;`, `&`, `&&`, `||`, newlines, redirection, substitution (`$(`, backticks),
subshells, any word that names `.codync` or may once the shell expands it (a glob in a hidden part, `~/.cod*`, or a
brace, `~/{.cod,}ync`), and a recursive `rg`, `find`, `fd`, `tree`, `du`, `grep -r` or `ls -R` over the home folder or
one above it (`~`, `/Users`, `/`), which would reach the data folder unnamed. An agent held in place (`mode`, `gate`)
can't open a plan in a folder inside the data folder: the gate would deny its own files. Allowed commands and their
refused flags:

| Command | Allowed | Refused flags / subcommands |
| --- | --- | --- |
| `git` | `log`, `show`, `diff`, `status`, `blame`, `grep`, `ls-files`, `ls-tree`, `rev-parse`, `describe`, `shortlog`, `cat-file`, `branch` (listing flags only), `tag` (`-l`/`--list` only), `remote` (`-v` only), `reflog` (no subcommand) | `-c`, `-C`, `--output`, `--ext-diff`, `--textconv`, `--filters`, `--exec`; every other subcommand |
| `rg` | any search | `--pre`, `--pre-glob`, `--search-zip`, `--hostname-bin` |
| `grep`, `egrep`, `fgrep`, `ls`, `pwd`, `cat`, `head`, `wc`, `stat`, `du`, `df`, `which`, `type`, `realpath`, `basename`, `dirname`, `cut`, `tr`, `diff`, `cmp`, `jq`, `echo` | as typed | none |
| `sort`, `tree`, `file`, `uniq` | as typed | `sort -o`, `tree -o`, `tree -R`, `file -C`, `uniq` with an output file (`uniq - out` too) |
| `tail` | as typed | `-f`, `-F` |
| `find` | as typed | `-delete`, `-exec`, `-execdir`, `-ok`, `-okdir`, `-fprint`, `-fprint0`, `-fprintf`, `-fls` |
| `fd` | as typed | `-x`, `-X`, `--exec`, `--exec-batch` |

The `git` row refuses only flags written out: a textconv driver, external diff or filter from the user's own git
config still runs on a plain `git show`, `diff`, `log -p` or `blame` (the host doesn't add `--no-textconv` /
`--no-ext-diff`).

#### Browser scripts

`plan::browser` takes `ego-browser` before the list above: `ego-browser`, `skill`, `help [topic]`, `--help`,
`--version` run; `nodejs -e '<script>'` (no `$`, backtick or operator outside single quotes) and
`nodejs <<'TAG'` … `TAG` (a quoted tag, nothing after it, and no line of the script that is the tag, where the shell
would end the heredoc and run the rest) run once `plan::script::only_browses` passes the script;
`upgrade`, `import`, `nodejs < file` and the rest are refused. The script runs in a full Node.js (`require`, `this` the
global object, the file system), so the check fails closed: it lexes the script (`plan::script::lex`: no `\` outside
strings, no `\x`/`\u`/octal escapes or line continuations in strings, no `\r`, U+2028 or U+2029, no HTML comment `<!--`
/ `-->`, no `/` right after `)`, `}` or a word that is a keyword in one place and a name in another, `of`, `let`,
`yield`, `await`, which JavaScript may read either way; numbers read the way JavaScript reads them, so the property in
`0..constructor` or `0x1.constructor` is its own token, and no number with a leading zero, `01`, or with a name
character straight after it, `1constructor`) and refuses:

- names that reach Node, the global object or code from a string (`import`, `require`, `module`, `process`, `global`,
  `globalThis`, `this`, `arguments`, `caller`, `eval`, `Function`, `constructor`, `prototype`, `Reflect`, `Proxy`,
  `with`, `class`, every name starting `__`, the runtime's `ego`…), that build an object's keys at run time
  (`parse`, `fromEntries`, `assign`, `entries`, `values`, `groups`, `json`, `Response`, `defineProperty`…), take a
  method off its object (`bind`, `call`, `apply`), or reach a server past the page (`WebSocket`, `EventSource`,
  `XMLHttpRequest`, `Worker`), as a name or a string, and Node's own `fetch` (only `page.fetch`);
- a property read by a computed name (`x[k]`, also after `of`/`let`/`yield`/`await`, so `let [a] = x` is refused; only
  a number, `rows[0]`) and a computed key (`{[k]: v}`);
- the browser API's file writes and raw protocol: `path`, `saveAs`, `setFiles`, `setInputFiles`, `waitForFileChooser`,
  `cdp`; `screenshot`, `fetch`, `goto` and `newPage` only called right where they are named (no `?.(`, alias or
  `(page.goto)(…)`), `screenshot` and `fetch` options only as one object written in the call and nothing else (its
  first `{` closes on the argument's last token, so `{} && …`, `{} || opts` and `{}.constructor(opts)` are refused),
  never spread (so a screenshot goes to the temporary folder);
- an address in `goto`/`newPage` that isn't a plain `http:`/`https:` string, and any string naming `file:` or `.codync`
  once its control characters (which an address parser drops) are out.

Known limit: a lexical check, not a sandbox. It is meant to keep a planning agent (and a page it reads) from writing
through the browser runtime; it was checked against the ways listed in `script.rs`'s tests, not proven complete.

Not on the list on purpose: `sed`, `awk`, `xargs`, interpreters, package managers, build and test tools, `curl`,
`wget`, `gh`, `make`. A plan that needs a test run says so; the working thread runs it.

### What each agent gets

`codync_agent::readonly::hold` (wire `hold`), from a spike on 2026-12-05 against the real agents, where the OS sandbox
can't run; with it, every agent is `sandbox` (`plan::hold_of`). The upstream check's `plan` scenario allows every card
a real agent raises and finds its write refused and its `save_plan` landed (`tools/agent-upstream/scenarios.mjs`):

| Agent | Hold | What holds it | What the spike found |
| --- | --- | --- | --- |
| Claude Code (adapter 0.114.0) | `mode` | `plan` mode + deny/ask settings + gate | Plan mode stops writes, but runs `ls`, `git status` and allow-listed commands without asking; `ask: ["Bash"]` makes every command ask; ExitPlanMode asks as `switch_mode`; refusing it ends the turn as `cancelled` |
| Codex | `mode` | `read-only` mode + `sandbox_mode = "read-only"` + gate | `codex sandbox` with read-only blocked writes at the OS level; a full turn wasn't run (no login on the test computer) |
| Copilot CLI 1.0.120 | `mode` | its `plan` mode + gate | Plan mode blocks writes to the repo itself; asks for unclear commands |
| OpenCode 2.4.4 | `gate` | config + gate (its `plan` mode alone ran `touch` without asking) | With the config every command asks; refusing one also fails a parallel one |
| Antigravity (antigravity-acp 1.5.2; 1.5.29) | `gate` | gate | No read-only mode at first; its default asks for everything, `ls` too; the command is in `rawInput.CommandLine`. Its `plan` mode (1.5.28 on) refuses MCP tools and its `call_mcp_tool` asks as `execute` with no command, so without the sandbox its plan threads can't save their plan |
| Gemini CLI, Qwen Code, Kimi, Cursor, Goose, DeepSeek, Grok, Kilo, Hermes, pi, custom commands and any other | `copy` | a throwaway copy + gate | Not tested (no login on the test computer); none is trusted to ask before every write |

An agent moves from `copy` to `gate` or `mode` only once tested. A plan thread's fallbacks are only agents that can
hold it where it works (on a copy, any); a turn on an agent that can't (a fallback, or one switched to) fails with
`ModeMissing` instead of running in the user's folder, and the model panel refuses switching an in-place plan to a
`copy` agent.

### Making the working thread

`plan::start::start_work` (from the card's yes or `/start`) queues work under the box lock, after checking the card's
thread or the command's `expectedThreadId`, if supplied. A stale `/start` leaves no receipt.

- A task of the bot's box, `Source::Bot`, `title` the plan's title, `brief` the version on the card or the latest on `/start`
  (`prompts::work_brief`: "carry it out; where what you find differs, do what the plan means and say so"),
  `fromPlan {task, version}`, folder: the plan's (the user's, not a copy).
- **It is the bot's work**: it waits for a seat and reports to the bot's chat, so the bot can follow up. The press
  counts as the user's start: it is first in line.
- Its session is new and told only the plan, nothing of the plan thread's talk.
- **The chat is told** with a notice (`Working from plan · <title>`, `data.planThread`); the bot sees the task in its
  box's lines.
- **Parts**: each part is a task whose brief is the whole plan plus "Your part"; a part may name the one it follows
  (`after`). A plan can start work again later, each start adding to `started`.

### The bot's chat and its plan threads

Added 2026-12-07, at the owner's word: 「plan thread 也是我的一個 thread 啊你為什麼沒有辦法溝通這也是在這個 chat 開啟的啊」.
A plan thread opens from the bot's chat (`/plan`, or the bot's `open_plan`), so it is that chat's thread as well as
the user's: `Task::seen_by_bot` lets the bot's work tools reach it, where every other thread the user started stays
theirs (`users`).

- `work_status` lists it, with `kind: "plan"`, `planVersion` and `workStarted` on its row; an open plan
  (`plan::is_open`: its turn ended, no work started from it) reads `status: "open"`, not done. `recall_task` finds
  it. The box summary in the bot's instructions counts only seated work and names the open plan threads on a line of
  their own (`plan::summary_line`).
- `tell_thread` passes words on to it as to any thread: a message in its transcript marked `from: host`, `relay`
  (every client quotes it as what the thread was told). The plan thread hears them with its own line
  (`prompts::relayed(text, Kind::Plan)`): take them into account, go on planning, save again if the plan changes; never
  "your report". With `reply`, it answers in one short message that goes back to the chat; since a plan thread's
  turn ends with no report, a question to one whose turn ended reopens it and is asked as to a working thread
  (`Told::Reopened { kind: Kind::Plan }`; the call's note says it plans on and never reports), never only kept for a report that doesn't come; a question to one that hasn't started is refused (`not_started`). A text that starts with
  `/<skill>` reaches its agent as a message the host wrote does (`market::Words::Written`): the skill is picked.
- `steer_task` may only `stop` it (no seat to move to, no brief to replace); anything else is refused with that
  reason. Stop, the bot's or the user's `stopWork` naming it, ends an open plan too, though it reads done between
  turns, and closes its open start card (`plan_work_answered` `stopped`), so nothing starts from it; one the bot
  stops stays news to the user (unread). Stopping everything (a call's stop, `stopWork` with no task) leaves open
  plans alone. Only the user starts work from its plan.
- Analytics: `work_told` and `work_steered` (`by: bot`) carry `kind` (`work`, `plan`); a refused steer of a plan
  thread is `work_steered` with `refused`. An open plan stopped later sends no second `work_finished`.

### Commands and cards in the host

- `/plan` in `messages::save` (a bot's own chat): `data.plan`, `sent`, and `hand_on` hands it to `plan::handle_command`.
  `plan` is in `BUILT_IN` (`agent/bot/commands.rs`).
- `/start` in a plan thread: `plan::on_message`, first in `work::thread::message`; anywhere else it reaches the agent.
- The start and open cards are decision cards (`data.planStart`, `data.planOpen`) answered through `respondDecision`,
  which hands them to `plan::start::answer`.
- A typed option is saved with the exact Start Work card, plan version, owner and work target. One transaction
  settles the receipt, answers the card, and saves any linked work and both chat notices. Only a live choice
  that applied is queued for the agent. A nonce retry that settles the choice first releases the original
  live handoff, without queuing it again. When no live handoff exists, a restart or retry can settle an
  untouched choice for that same valid card without sending the saved text to the agent.
  An already recorded answer is kept. An expired card, changed target, or uncertain settlement leaves a failed
  receipt and a notice, not new work. Older entries without a choice receipt keep their existing behavior.
- Feedback that ends a start card saves the message, expires that exact card, and clears the plan's pointer in one
  SQLite transaction. The host records its plan task and thread with the message. Retrying the same nonce offers the
  original entry again only while it is still waiting for delivery, and host startup offers those entries again
  even when the client has gone. The actor queues each entry once; an in-memory queue or mailbox send does not
  settle the durable record. Neither retry path reinterprets the text as an answer to a newer card.
- If startup cuts off a stale plan turn but that thread has both older queued messages and later saved feedback,
  it reopens the same plan before handing on the older message. The actor receives both in their saved order.
- The host records an attempt before writing the feedback's prompt (or sending it into a running turn). A restart
  at that boundary cannot prove whether the agent received it. The original entry is marked failed and is not
  automatically replayed or resent by the same nonce; an interrupted turn can still resume in its original session.
  A successful prompt write means the transport sent it, not that the agent finished applying the feedback.

### Wire

Additive; `hello.planThreads: true` on a host that has it.

- `work[]` and `olderThreads` rows: `kind: "plan"` (absent for work), `planDoc: {version, title, savedAt}` (absent
  until saved), `fromPlan: {task, version}` on a working task, `started: [task id]`,
  `hold: "sandbox" | "mode" | "gate" | "copy"`, optional `sandboxReason` when OS isolation is unavailable,
  `folder` (the user's, on a copy), `startCard: true` (while its card is open) and `planOpen: true` (its turn ended
  and no work started from it yet, with no card open: a row reads `needsYou` or `planOpen`, never both; `plan::row_fields` leaves `planOpen` out when the row's status is `needsYou`) on a plan.
- `readPlan {botId, taskId, version?}` → `{version, title, text, savedAt, versions: [{version, title, savedAt}]}`.
- Entries: `Plan saved` (`notice`, `data.planDoc: {version, title}`), the start card (`data.planStart: {version,
  parts}`), `Working · … started` (`data.planWork: [task id]`), the chat's notices (`data.planThread: {id, title}`),
  the lead's ask (`data.planOpen`), and the first message's `data.planContext`.

## In the apps

Every client gets the same pieces; layout follows each platform.

| | iPhone | Android | Desktop | Terminal |
| --- | --- | --- | --- | --- |
| Open from the chat | `/plan` slash row; **Plan** in the composer's + menu | slash row; + menu | slash list | `/plan` |
| Where plans list | in their group of the thread list, under a small **Plans** label above its other threads | same | same, in the sidebar thread list | no Threads list: live and open plans (`Planning`) with their bot's threads on the `E` page, which lists a bot whose only work is an open plan |
| The plan | header button → sheet with a version menu | header action → sheet | side panel tab | `P` overlay |
| Start card | the decision card, in the thread | same | same | the thread's card keys |
| Links, read-only line | under the title, tap opens / explains | same | same | in the heading |

A plan lists where the list's grouping puts it, with no section of its own: grouped by bot under its bot, by folder
under the folder it works in (in its bot's own folder, under Recent), by computer under its computer. Inside a group
its plans come first, above the group's other threads, under a small **Plans** label (none in a group without plans) that folds on a tap, a chevron, kept per group on the device with the group's own fold (`plans/<group key>`); in a
flat part (Recent, a status group, no grouping) a plan keeps its normal place and its row carries a clipboard
(`list.bullet.clipboard`) that says it is a plan. A plan whose start card or question card is open lists under Needs you until it is
answered. On a bot's Details an open plan (working, or ended with no work started from it: `planOpen`)
lists under **Threads**, apart from the seated ones with an info button (`seat: false`), on every client, the terminal's included. Every entry point shows only with `hello.planThreads`. The chat's `Planning · …` and `Working from plan · …` notices
open the plan thread on every client, without leaving the chat: the desktop opens it as a tab of the panel beside the
conversation (Threads only once it has left the bot's work), the iPhone pushes its thread page over the chat, Android
opens it in the bot's details sheet and the terminal opens its thread sheet. On the desktop that thread's tab opens its
plan (its `v<n>` button, a `Plan saved` row) as one more tab of the same panel, named by the thread with the plan's
symbol: the bot's panel has no Plan view of its own.

## Notifications

A plan thread notifies like a thread the user started (`origin: "user"`, its dot, `needsYou` while its start card is
open). Starting work notifies nothing extra; the working thread's report alerts through the bot's reply.

## Analytics

Host events (no content), listed in [analytics events](../reference/analytics-events.md):

| Event | Properties |
| --- | --- |
| `plan_opened` | `via` (`command`, `bot`), `agent`, `hold` (`mode`, `gate`, `copy`), `snapshot` (lines carried) |
| `plan_open_refused` | `reason` (`group`, `not_a_bot`, `limit`, `ceiling`, `not_lead`, `invalid`, `copy`: the throwaway copy of its folder couldn't be made) |
| `plan_saved` | `version`, `size` (`small`, `medium`, `large`) |
| `plan_request_gated` | `kind`, `verdict` (`allowed`, `denied`), `reason` (`kind`, `no_command`, `not_listed`, `operator`, `flag`, `data_folder`, `script`, `background`), `browser` (an ego-browser command) |
| `plan_mode_restored` | `agent` (it left its read-only mode mid-session) |
| `plan_work_proposed` | `version`, `parts` |
| `plan_work_proposal_refused` | `reason` (`card_open`: ordinary or unclassified refusal; `stale_card_after_feedback`: the pending Start Work card predates this active turn's sent, marked feedback for the plan) |
| `plan_work_answered` | `outcome` (`started`, `not_yet`, `changes`, `superseded`, `stopped`, `restart`) |
| `plan_start_choice_unapplied` | `reason` (`card_expired`, `target_changed`, `ambiguous`, `handoff_failed`); no text or IDs |
| `plan_start_choice_handoff` | `outcome` (`retry_released`, `actor_closed`); no text or IDs |
| `plan_work_started` | `via` (`card`, `command`), `threads`, `version` |
| `plan_work_thread_changed` | `via` (`card`, `command`): the plan task moved to another thread before the host accepted the start |
| `plan_viewed` (iOS, Android, desktop) | `version` |
| `plan_link_opened` (iOS, Android) | `to` (`working`, `plan`), `stacked` |
| `plan_notice_opened` (desktop) | `panel` (`false`: the plan thread had left the bot's work, so Threads opened) |
| `plan_tab_opened` (desktop) | `outcome` (`shown`, `no_tab`: the panel had no tab for it) |

For #606, filter on `stale_card_after_feedback`, not the total refusals. The host compares the card and the
marked feedback locally; no text or IDs are added to the event. A tool call names the thread, not the agent's
turn, and `sent` records dispatch starting, not a receipt from the agent. The diagnostic needs a running user
turn anchored to its persisted turn number; feedback batched under an earlier number or missing that context
can still fall under `card_open`.

`work_added` and `work_finished` gain `kind` (`plan` / `work`) and `fromPlan`; a plan's `work_finished` carries
`planOpen: true` when no work started from it (it stays open). `kind: plan`, `outcome: done` without `planOpen` from
versions before the fix is the bug of a plan thread moving to Done before it was started.

## Compatibility

All additions; `minApp` doesn't move.

- An app from before sees a plan thread as a thread the user started; its start card is an ordinary decision card it
  can answer. It doesn't show the plan, the links, the Plans label or the clipboard on a plan's row. A typed `/plan …` still works.
- A new app on an older host: no `hello.planThreads`, so no `/plan` row or + menu item.
- `Task::kind` defaults to `work`, so stored boxes read as before.

## Known limits

- A denied request's reason isn't sent to the agent (ACP has no field for it); the prompt tells it what is refused.
- A mode the agent leaves mid-turn is set back at its next permission request or turn, not at once.
- A user's own Claude Code settings that allow an MCP tool of theirs let it run without the gate seeing it; plan
  threads get no user MCP servers, so only Codync's own are there.
- A git copy has no untracked files.
