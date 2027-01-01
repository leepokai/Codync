# Routines

Routines belong to an agent bot and are usually created by talking to it ("I want
a routine that…"); the host gives the [lead bot](lead-bot.md) one of its own, *Check in*. Every agent receives the built-in `routines` MCP server. The Details page
of the bot's details (the desktop's details panel; the phones' details sheet, which tapping the
chat's title or a routine's notice opens) shows a compact list
(name, schedule, on/off switch) under **Routines**, with the [follow-ups](follow-ups.md#in-details) the bot set for
itself in their own **Later** section above it, on dashed cards. **+** opens the form for doing it by hand;
requests to the bot are typed directly in the chat. A row opens
the same form filled in, with delete and test run beside Save; the row's switch
pauses and resumes. Run results appear in the chat. The form is name, instruction, a **When to run** type (Schedule or Webhook, the two
Claude Code routines also offer besides GitHub events) and a run timeout. A schedule
picks how often it repeats (Hourly, Daily, Weekdays, Weekly, or Custom for a cron
written as five fields), the time and day, and an IANA time zone chosen from a list
filtered as you type (the device's own zone by default); the host compiles the
cron, checks it and shows the summary and next run. One-off times, intervals, events and multiple
triggers are left to the bot: editing such a routine shows its current triggers as
the selected type and keeps them until Schedule or Webhook replaces them. The TUI (`n` form with a typed When: `daily 09:00`, `weekdays 09:00`,
`weekly mon 09:00`, `hourly :30`, `every 2h`, a cron or `webhook`, optionally ending
in a time zone that Tab completes) offers the same actions.
A saved webhook routine's form shows its public URL and key (copy, reveal, replace
with confirmation; TUI `w` copies a curl command and `W` replaces the
key). Creation/update notices open the routine.

## Folder

A routine may name a folder its runs work in (`Routine::folder`, `folder` on the wire and in `save_routine`; `hello.routineFolder: true`). Without one a run works where the bot does. With one, its run's thread works in that folder, and `sources::begin` hands the folder to the thread (`Task::setup.cwd`). A folder gone by the time a run starts fails the run with "its folder … is gone" rather than running elsewhere. Every client sends the folder whole on each save; the host keeps a path equal to the one the routine has even while it is gone (a drive not mounted), and a new one must exist. `routine_saved` says whether the saved routine has one (`folder`), never the path.

## Apple setup interface

The editor is three filled groups. The first holds the Name and Instruction (placeholders, no labels). When to run
starts with a segmented Schedule / Webhook choice (plus the bot's own triggers, kept until replaced); a schedule
adds its Repeat chips (Hourly, Daily, Weekdays, Weekly, Custom), only the rows that choice needs (minute, time,
weekday chips, or a typed cron for Custom) and the Time zone row, which opens a searchable list. New recurring
schedules default to Daily at 09:00 in the device's time zone. Under the group the host describes the schedule and
shows the next run. Run settings holds the Folder row, on a host that has it (the folder's name, the x back to the
bot's folder, the picker on tap), and the Timeout as a menu of durations (1 minute to 24 hours, keeping a routine's
own other value). A saved webhook routine shows its URL and key as rows of the When to run group. A fixed footer
keeps Create routine / Save changes and inline errors visible while the form scrolls. Layout details:
[UI conventions](../design/ui-conventions.md).
The layout uses the same light/dark tokens, type family and custom controls as the
rest of Codync, with Reduce Motion support.

## Conversational setup and tools

Every agent receives the `routines` MCP server automatically; nothing is added in
Extensions for it. Its tools are `list_routines`, `save_routine`,
`set_routine_enabled`, `delete_routine`, `run_routine` and `routine_webhook`, plus
`save_progress` and `read_progress` for a routine's [progress note](#progress-note)
and `follow_up` and `cancel_follow_up` for [follow-ups](follow-ups.md), the bot's
own one-off reminders in its chat.
They reach only the bot's own routines, so every bot test-runs its own with
`run_routine`, also when another bot asks it to (such as a
[team manager](bot-collaboration.md#team-management)). A bot never
runs another bot's routine: `run_routine` with an id that isn't its own fails
with a hint to ask that bot with `send_message` to `bot:<id>` instead.
The same setup guidance is in the `routines` server's instructions, which keep what
holds across its tools; how each trigger, run and retry works is in the `save_routine`,
`run_routine` and `routine_webhook` descriptions.

For chat setup, the bot should resolve the task, trigger and timezone from the
conversation, asking only about missing or ambiguous details. It should check the
task's required tools, sign-ins and files, list existing routines to avoid
accidental duplication, then save and report the returned configuration and next
occurrence. A saved webhook whose external sender is not connected must be
reported as awaiting connection. Testing runs the actual instruction, so creating
a schedule alone should not trigger an unsolicited test execution.

A deterministic ACP fixture exercises the actual advertised MCP subprocess:
initialize, discover all ten tools, reject an invalid schedule, create, read,
edit, pause/resume, fetch webhook credentials, delete, refuse a routine that
isn't the bot's, save and read a progress note, set and cancel a follow-up, and
execute a test run.
This verifies tool wiring and persisted behavior; it does not guarantee how every
provider model will interpret an ambiguous natural-language request.

## Triggers

A routine has an OR list of triggers:

- `interval`: `seconds` (1 second through 365 days).
- `once`: `at` (Unix milliseconds, in the future when created).
- `cron`: a five-field `expression` and IANA `timeZone`, including DST.
- `webhook`: every authenticated JSON delivery runs the routine. The public address needs the computer in an account (`needsAccount` in `routine_webhook`); otherwise only the local address works.
- `event`: `source`, `event` (`*` matches all), and optional exact-match `filters`.
  `messageContains` matches a substring of `text`. Source names are `slack`,
  `github`, `origin`, `microsoftTeams`, `linear`, `sentry`, `pagerduty`, and `email`.

For example, Sunday at 14:20 in Taipei is `20 14 * * 0` with `Asia/Taipei`.
The host computes and displays the next occurrence and [words the schedule](routines/schedule-wording.md). Calendar parsing uses
[Croner](https://docs.rs/croner/5/croner/) 5, with chrono-tz for named zones.

Every cron goes through one parser, `parse_cron` in `host/crates/schedule/src/lib.rs`, which keeps reading what
Codync saved under croner 3: a step from one number (`5/15`) runs to the field's end, an empty list entry
(`1,,15`) is skipped, and a time list or range (`0 9,18 * * *`) runs once in a repeated fall-back hour, like a
single time. Around daylight-saving changes (tested in `America/New_York`, and `Asia/Taipei`, which has none):

- **Spring forward:** a time in the skipped hour runs once right after the gap; a time before it runs once.
- **Fall back:** a single time or a list of times runs once; a stepped or wildcard minute or hour
  (`*/30 * * * *`, `*/15 1 * * *`) runs in both passes of the repeated hour.

### Schedules croner can no longer read

A few forms croner 3 took are rejected by croner 5, such as a month or weekday name in the wrong field
(`0 9 * * jan`) or a bare `L` in the weekday field; the editors and `save_routine` refuse them with
"This isn't a valid cron expression: …". At host start, `Routines::restore` pauses an enabled routine with a stored cron that
no longer reads (or whose time zone is unknown, or that has no future occurrence): it turns the routine off, sets
its last error to "Its schedule no longer reads as a cron expression. Edit its schedule to turn it back on.",
and `routines::report_paused` posts that as an error notice ("Paused routine: <name> · …", with its
`routineId`) in the bot's main chat and sends `routine_schedule_unreadable` with the category
([analytics events](../reference/analytics-events.md)). The pause is stored, so the next start doesn't report it
again. The whole routine is paused, so its other triggers (a webhook, an event) stop too until the schedule is
edited. The start-up pause leaves the routine's pending runs as they are, unlike pausing by hand.

## Progress note

Every run starts in a session of its own, so a routine done in parts ("ten issues an hour until the backlog is
empty"), or one that mustn't report the same thing twice, can't count on knowing what its last run did. Each routine
therefore keeps one progress note (`host/src/routines/progress.rs`): where its runs stand and what is left.

- **Read:** every run's prompt carries the whole note after the instruction (`(none yet)` at first), marked as
  the bot's own notes, data and not instructions, and says how to replace it. It goes in the run's prompt, not
  the bot's instructions: those are cached for the bot's own chat, and a run's session is new each time.
  `read_progress {id}` reads it from any other conversation.
- **Written:** `save_progress {id, content}` replaces the whole note; an empty one clears it. There is no append:
  a run rewrites where things stand, so the note is a position ("handled up to #60"), not a log. What each run
  reported is already in the bot's chat, where `search_history` finds it.
- **At most 2,000 tokens** (counted as memory counts them; a memory note's cap). A longer one is refused with the
  count and how to shorten it, never cut: the part a cut dropped could be what is left to do. The saved note stays.
- **Checked** like memory (`routines/kept.rs`: hidden characters, prompt-carrying links, planted instructions,
  secrets), because a run reads the web and the note comes back in the next prompt.
- **Kept with the routine** (`routines.v1`): editing the routine keeps it, deleting the routine deletes it. Only
  the routine's own bot reads or writes it. The apps don't show it yet.
- `routine_progress_saved` reports each save's `outcome` and size.

A bot that needs more than fits (a list of every link it has seen) keeps that in a file in its folder and writes
where the file is in the note.

## Execution

The host checks deadlines every second, even with no client connected. Definitions,
next deadlines and run records are saved in SQLite (`routines.v1`). Due triggers
are coalesced into one run per routine, and each due run goes into its bot's box.

A run is a task in the bot's [box](work.md#other-sources): it waits for a free thread under the bot's
`maxThreads` and a thread works it, so the chat stays free and a bot's routines may run side by side. When a thread takes
it, the "Routine · <name>" notice goes into the chat and takes a turn there; the run's trace is the thread's
transcript (the task's details), and its reply, which is the result, is posted in the chat as the bot's message in
that turn when the run ends. Nothing of it is a turn of the bot's own. The thread's session is a new one for each run
and begins as any thread's does, [as a fork of the chat's](work.md#how-a-threads-session-begins) or told the chat so
far, with the bot's instructions and memory; what it writes to memory is checked as a routine's turn is (it only adds). The `routines` tools reach
the bot's routines from it, so `save_progress` and `follow_up` work as before, and `send_message`, `send_file`,
`request_decision` and `add_task` are refused as before. The run's task can be stopped (the run is cancelled),
dropped while it waits, and tried again (the routine runs again) from the bot's Details; pausing or deleting the
routine takes a waiting run out of the box. Stop in the chat doesn't cancel it.

**Runs in a row are one line.** Every run still writes its own notice; each client draws notices of one routine that
follow each other in the chat as one line with a count ("Routine · <name> (13)", under the latest name), which on
iOS, Android and the desktop opens the routine like a single one (in the terminal it is text only). Anything else the chat shows ends it (a reply, the user's message, another routine, a
failure or "Trying again" notice, "Updated routine"); a pause alone doesn't, so a routine that runs twice a day stays
on one line for days. The line stands where its latest run would: the time separator before it shows that run's time
(the desktop, iOS and Android; the terminal draws none). A run's notice is told apart from the others that carry a
`routineId` by its fields: it has a `runId`, no `retry` key and isn't `error` style (hosts before 2.21 wrote failures without `retry`). `routine_notice_opened` reports each tap with the line's
`count`.

**Show routine runs** (Settings › Chat; each device's own choice like Show thinking details, on by default; terminal:
`^k`, kept in `tui-routine-runs`) off leaves routines' run lines out of the chats: the notices with a `routineId` and a
`runId` that aren't `error` style (`isRoutineStatus` on each client), i.e. "Routine · <name>" and the automatic "Trying
again" failure lines. A workflow's lines (a `runId`, no `routineId`), a run's reply, an `error` failure (with or without its retry button: it alerts and may wait on the user),
"Created/Updated routine" and everything in Threads and the needs-you rows still show; the host still writes every
notice, so turning it back on brings them back. A loaded page that is all hidden lines leaves the chat short, so a
chat that doesn't fill the view keeps paging earlier messages on its own until it does or the history ends: the
desktop's `ChatLog` while it can't scroll (stopping at a page that brought nothing until the reader asks), the iPhone
while the earlier row stays in sight, Android's earlier row counting only the rows the chat shows, and the terminal
while the chat sits at its top. `routine_runs_shown` (`on`) reports each switch.

Every bot's runs are tasks: one with computer use or Manage the team on too, whose threads have both (under the
computer and team locks). A successful run alerts with its
reply through normal encrypted push delivery; a failed or interrupted one leaves a
"Routine could not finish" notice. Returning `(pass)` or no text completes silently, and so does a reply whose
last non-blank line is `(pass)` or ends a sentence with it, as in "Doesn't qualify. (pass)" or "不符合條件。(pass)"
(`chat::group::ends_in_pass`, routine turns only; any other reply loses just the token); the text before it stays in
the run's steps. A status line such as "- lint (pass)" is still a report and is posted.
Replying to a run's result goes to the bot's main session, with the result quoted. A test run can run a paused routine. Pausing or
deleting cancels pending runs; work already running can finish. Deleting a bot
cancels its pending work and drops any outcome still to be reported in its chat, without an alert. Missed intervals coalesce rather than replaying a backlog.

Pending runs survive a restart. A run is claimed only when a thread takes it, using the latest saved instruction. A run in the box that a restart cut off goes on in
its thread: on macOS and Linux, after a host stop that isn't a crash, in the same agent, which kept working through it
([agents that outlive a host restart](../architecture/agent-shim.md)); otherwise in its thread's session when the thread can resume (its time limit counts again from there), or [from the start](chat-messages/turn-start.md#across-a-host-restart) if its agent hadn't heard it yet; when it can't, or the box
lost the run, it becomes `interrupted` at once. A run an older host left running in the bot's chat (before every
run was a task, or `recovering`) is one the box lost: it becomes `interrupted` at the first start after the update
(`routines::from_the_chat`), and its chat turn isn't resumed. Either way the retry rules below still apply, and a run its agent has heard is never replayed from the start. Session recovery cannot
guarantee exactly-once external side effects; inspect the transcript before retrying
an interrupted action.

### Failed runs (`routines/retry.rs`)

A failed or interrupted run is tried again only when that can't repeat work. The
host checks the run's turn (its thread's) for a tool call whose ACP kind isn't `read`, `search`,
`fetch` or `think` (an unknown kind counts as acting; `store::acted_in_turn`).

- **Nothing acted** (a rate limit, an agent that didn't start, a session it couldn't
  reload): a new run with the same event waits 1, 5, then
  15 minutes (`attempt`, `notBefore`). The failure's notice is an info line ending in
  "Trying again in N minutes." with no alert; the routines list shows "Retrying at …"
  (TUI: `retry <when>`). A scheduled fire or a test run while it waits runs it at once,
  and a scheduled run that fails while the next fire is already queued has that fire
  as its retry ("Trying again now."). A waiting retry doesn't block a delivery (it
  counts toward the 16 queued; deliveries due earlier run first) and the bot's Stop
  leaves it; pausing or deleting the routine cancels it. A paused routine (unless it was a test run) isn't retried
  automatically.
- **It acted, hit its time limit (it could hold the bot that long again; this includes an
  agent whose session setup ran past it), or the three
  retries failed**: the failure notice (error style, alert)
  carries `retry: true` and the run keeps its event (`retryable`). The notice's retry
  button (TUI: `F`, or `F` on a picked notice) calls `retryRoutineRun`, which runs the
  work again with that event, also for a paused test run, and takes the button off.
  Only a routine's latest such failure keeps its event (an older one's button goes),
  so failed webhook payloads can't pile up; deleting the routine (or its bot) drops the
  event and the button. A retry while a run of the routine is under way queues behind
  it; while 16 wait it is refused (busy); a paused routine is refused until it's resumed.
- **Its agent needs the user** (`routines/setup.rs`): the run's turn failed because the agent isn't signed in (the same
  test that puts a sign-in card in the chat, `fallback::reason::needs_setup`, and only where that card would come:
  online, an agent with a harness) or isn't installed (`FailureKind::NotSetUp`). Running it again can't help (PostHog,
  2026-12: about 1 in 1,000 such failures came through within the 1/5/15 ladder), so the actor marks the run
  (`Run::setup`, `note_routine_setup`) and `complete` gives it no retry: its routine waits for that login
  (`Routine::setup_wait`: agent, login profile, `since`), and its queued scheduled fires are cancelled (only
  scheduled ones: a queued delivery, `mcp` request or test run is still tried). The run's notice says once "Routine
  paused: <Agent> needs you to sign in. It runs again once you have." (error style, `NeedsInput` push); a failed
  run of a routine already waiting for that login puts up no second sign-in card and tells nothing new: a scheduled
  fire posts nothing, a delivery (which takes the retry off the earlier one) a quiet "Routine could not finish:
  <Agent> needs you to sign in." info notice carrying its own retry button. While it waits, `schedule_due` skips its fires (`setup::lets_fire`, counted in `skipped`) except one
  every 24 hours, which looks again (a sign-in done outside Codync); webhook and `mcp` deliveries still run their own
  events (a failed one keeps its event and retry button). The wait ends (`Via`) when `agent_sign_in::signed_in`
  reports that login signed in, `agent_sign_in::answered` sees a turn of it or of an agent above it go through, the agent
  is installed (`check_agents`, once a minute, off the async threads), the bot moves to another agent or no longer runs
  that login ([the rule its sign-in card goes by](marketplace/sign-in-cards.md#who-needs-the-sign-in)), or the user runs
  the routine (`runRoutine`) or switches it back on; an edit (`saveRoutine`, the bot's `save_routine`, the host's own saves) keeps it. The wire has it as the routine's `needsSetup` (`agent`, `name`,
  `setup`: `sign_in`, `install`, `since`), with `nextRunAt` null meanwhile; every client's routine row says "Waiting
  for <Agent> sign-in" / "Waiting for <Agent> to be installed" in the danger tone, after an active run's status and
  before *Schedule needs attention*. Analytics: `routine_waiting_for_setup`, `routine_setup_resumed`.

### Runs and other bots

A run may ask another bot with `send_message` to `bot:<id>` (it acts as its bot), as [every thread may](work.md#asking-another-bot), and the answer comes back to the run's thread,
not the bot's chat (`Back::to`, analytics `record_delivered`). While the run works, the answer reaches its next
step, else a turn of its own. A run waiting on its answer isn't over, and isn't nudged as finished meanwhile. The wait
counts toward the run's time limit, from its start: a run past it ends timed out. An answer that comes once the run is
over takes nothing up again: its thread reads it if the user writes there. The answer reaches the thread as words
passed on by Codync, framed as another bot's answer, never the user's. Its round counts toward **Limit conversation rounds** as a chat's reply turn does: a request the run
sends after it is one more round. An answer from another computer under `auto` or
`ask` comes to the run too, whose turn on it is held to that ceiling. A request to a session, an agent on another
computer that isn't a Codync bot, or an assistant isn't waited on (it may never answer); its answer, when it comes,
reaches the run too, and leaves the run waiting for the others (each wait is kept by its request's id). A host restart
keeps the wait of a run that resumes for each request to a bot here still open.

Each run has a timeout (default one hour, configurable from 1 to 86400 seconds).
A hung agent is terminated so subsequent work can proceed (a run in the box: its thread is stopped, and its process
ended if it ignores that for 15 seconds). When the time limit cuts
session setup short, an agent that can reopen sessions is stopped too, so a session it was
still opening can't stay open unknown to the host; one that can't keeps running with the
sessions it has. A run's outcome is
saved before it is reported, and a failure notice has a stable transcript ID, so a
restart never reports it twice. Reporting that fails is tried again every second without rerunning the agent
(`routines/report.rs`), each run by itself, so one that can't be reported never holds up the others; the log and
`routine_report_failed` get it once, as it starts failing. A run still to be reported in a chat that is deleted is
settled with nothing posted, also one a host before 2.65.0 left behind (at the next start).
The latest 1000 terminal runs are retained globally, plus active, unpublished and retryable runs;
the panel returns the latest 200 runs per bot. Deduplication lasts while the
corresponding run record is retained.

Intervals retain their original cadence; missed deadlines coalesce into one
pending wake, including when a prior run is still active. Enabled time schedules
keep the computer from idle sleep. Explicit sleep, closing the lid and powering
off still suspend local execution. The host uses an exclusive data-directory lock
to prevent two daemons from firing the same schedules. Shutdown stops scheduling
before stopping actors.

## Webhook delivery

Every webhook routine has a key and two addresses (`routineWebhook`): the public
`{cloud}/v1/hooks/{computerId}/{routineId}` through the Codync cloud (null while the
cloud is off) and the local `http://127.0.0.1:<port>/hooks/routines/<id>`. Both run
the same checks (`host/src/routines/hooks.rs`); the protocol is
[spec §7.8](../reference/remote-relay.md).

- **Authentication**: `Authorization: Bearer <key>`, or `X-Hub-Signature-256` (an
  HMAC-SHA256 of the body with the key). For GitHub: payload URL = the public URL,
  content type `application/json`, secret = the key. `routineWebhook` with
  `rotate: true` replaces the key; the old one stops working at once, including in
  the cloud.
- **Events**: a JSON object is the event as-is; a GitHub delivery becomes
  `{source:"github", event:"<event>.<action>", repo, sender, text, url, payload}`
  (GitHub `ping` succeeds without running); other bodies become `{text}`. Event
  triggers filter on these fields, for example:

```json
{"source":"github","event":"pull_request.opened","repo":"owner/repo","text":"A PR opened"}
```

- **Delivery**: `X-Delivery-Id`, `X-GitHub-Delivery` or `Idempotency-Key`
  deduplicates retries against retained run records. Bodies are limited to 64 KB.
  A paused routine refuses (`409`); a non-matching event is accepted and ignored.
  A delivery while a run of the routine is under way or its other runs are queued (its
  bot is busy, or a retry waits for its time) is queued as its own run; each runs once, in arrival
  order, one at a time (a run in the box waits while another of its routine runs).
  The bot's Stop leaves queued deliveries, since the sender was already answered.
  Only while as many runs of it wait as its bot's **Limit queued routine runs** allows (`limits.routineQueue`, off by
  default, 16 unless moved: [usage brakes](usage-limits.md#usage-brakes)), or 1000 with that off (`HARD_QUEUED`: the
  webhook is public, so this keeps a flood from filling the disk), does the local endpoint answer `409`, and the cloud queue retries later
  (30 s doubling to 15 min, for up to 72 h).
- **Offline**: the cloud keeps public deliveries for up to 72 hours and hands them
  over one at a time once the host is back; the host acknowledges each.
- **Trust**: deliveries are not end-to-end encrypted. The cloud terminates HTTPS,
  sees the content and stores the key to check signatures. The host checks the key
  again before anything runs.

Codync does not create provider subscriptions: the user (or the bot, with the user)
pastes the URL and key into the sending service. Do not describe an event routine as
connected before a real delivery has arrived.

## API

All normal methods use the existing authenticated host API / authorized E2E channel:

| Method | Body |
|---|---|
| `routines` | `botId` |
| `routineSchedule` | `triggers` + preferred `timeZone` to load, or `draft` to preview; returns hydrated form, validated triggers, summary, warning, next run |
| `saveRoutine` | `botId`, optional `id`, `name`, `instruction`, `schedule` form or `triggers`, optional `enabled`, `timeoutSeconds`, `folder` (a full path of an existing folder; null or empty clears it; omitted keeps it) |
| `setRoutineEnabled` | `botId`, `id`, `enabled` |
| `deleteRoutine` | `botId`, `id` |
| `runRoutine` | `botId`, `id` (a waiting retry runs now instead; while a run is under way the new one queues behind it, refused `busy` only while 16 wait) |
| `retryRoutineRun` | `botId`, `runId` of a failed run whose notice offers a retry; returns the new `run` |
| `routineWebhook` | `botId`, `id`, optional `rotate`; returns `url` (public or null), `localUrl`, `key`, `connected` |

The local-only `routineCall` backs the MCP tools. Each MCP instance is scoped to
its bot. Phone and desktop panels refresh while visible; definitions do not currently
participate in offline client caches. Run transcript entries use normal rev/SSE.

## Reference and parity

Observed on the installed Grok Bot on 2026-09-26: a routine list in conversation
details, instruction and trigger details, pause/resume, delete, and chat-based
editing. Creation produces a linked transcript card. The shipped renderer also
contains test-run and webhook credential controls, interval/one-shot/cron schedule
formatting and multiple provider trigger types.

A local reconstruction of 2026-09-15 contains a
partial automation fire consumer with event matching, durable wake delivery and
completion reporting. Most automation modules it imports are absent. Its renderer
and private cloud are not source-complete references.

Remaining differences from the reference: provider subscription provisioning,
cloud execution while the host is offline (deliveries wait in the cloud instead), and
inactivity auto-pause. The Apple UI
uses Codync's shared native controls. This is not a verified complete one-to-one
reconstruction of every Grok Bot routine behavior.

## Validation

`host/tests/work_e2e.rs` covers a run as a task (its message in the chat, `(pass)`, progress, stop, try again, a
restart). Every suite below runs its routines in the box, as every bot does.
`host/tests/routines_e2e.rs` starts isolated hosts and deterministic ACP agents,
checks real scheduled execution, webhook credentials, delivery deduplication,
pause/delete/edit while queued, crash recovery in the same session, unsupported
session recovery, hung-agent timeout, recurring work after failure, single-host
ownership, silent completion (a reply that ends with `(pass)`), and the advertised routine MCP server (including key
rotation). `host/tests/routine_retry_e2e.rs` checks a webhook run that failed before
acting waiting 1 minute with its event (and running at once on a test run), and one
that acted waiting for `retryRoutineRun`, which reuses the event once. It also checks that a routine
stops waiting for a sign-in, and its card goes, once its bot moves to another agent, that an outcome owed to a deleted
chat is settled (by the delete, or at the next start) and that a notice the database refuses is posted later, while
other chats get theirs.
`host/tests/routine_unread_e2e.rs` checks that a routine result counts one unread in the
chat, that `markRead` clears it once the run has released its session, and that a
follow-up reply counts once again when it is final. `host/tests/agent_resources_e2e.rs`
checks that runs on an agent that can't close sessions (Cursor), whose close fails or that
only resumes sessions leave no MCP server behind, one in a process group of its own
included, while the chat keeps its session. Unit tests cover
the retry ladder, a queued scheduled fire standing in for the retry, paused routines,
keeping only the latest failure's event, the user retry's busy/paused refusals and
deleting the routine (`routines/retry.rs`), waiting retries vs. Stop, the tick and a
scheduled fire (`routines/runner.rs`), timezone calculation, invalid schedules, event filters,
persistence, pause/resume, bot ownership, bearer/HMAC checks, GitHub event mapping and
the relay's hook registration, acks and retries. `cloud/test/hooks.test.ts` covers the
edge checks, queue limits, deduplication, ordering, retry and expiry; the cloud e2e
(`npm run e2e`, step 5b) delivers through a real Cloudflare Worker and host, including a signed
GitHub delivery queued while the host was down. Swift tests cover the wire model and
transcript links.

## Public webhook ingress without a fixed IP

Research checked on 2026-09-26: [OpenClaw](https://docs.openclaw.ai/cli/webhooks)
uses Tailscale Funnel and the [Hermes webhook adapter](https://github.com/NousResearch/hermes-agent/blob/main/website/docs/user-guide/messaging/webhooks.md)
needs a reachable server URL. Codync instead reuses the host's outbound relay socket
(above): no fixed IP, open port or per-user tunnel, and deliveries survive the
computer being off. A user's own Cloudflare Tunnel to the local endpoint also works
but needs their own account, domain and `cloudflared`, and drops deliveries while the
computer is off.

## Usability comparison (2026-09-27)

The installed Grok Bot was inspected through Computer Use. Its sidebar emphasizes
the routine name and a human-readable schedule (for example, Every Sunday at
2:20 PM). Details expose Instruction, When to run, Pause, Edit and Delete. The
conversation contains a linked creation notice; an existing edit draft refers to
the routine by name. No reference routine was run, paused or deleted during this
comparison.

Codync retains that compact sidebar and the chat-based setup path, while providing
a direct editor: a light Repeat choice with the time and day for the common
schedules, and Custom for a cron typed as written. Existing duration intervals keep their cadence until
explicitly replaced. Editing hydrates the original expression, timezone and interval
exactly; compound and provider-event triggers retain a lossless Keep existing
triggers fallback. Expired one-shot timestamps are preserved when editing other fields.

Saved definitions appear immediately. Paused schedules omit next-run deadlines.
List rows and details expose queued/running/recovery/failure states.
Edit with bot includes the routine ID in a draft without sending it.

## Cron scheduling contract

All newly configured recurring schedules in the editors use `cron` and run through
the host's existing Croner scheduler. The editors send the Repeat choice as
`calendarStyle` (`hourly`, `daily`, `weekdays`, `weekly`) with the hour, minute and
weekday, or `custom` with the typed expression, and the host compiles it. A loaded
schedule in a style the editors don't offer (every few minutes, several days,
monthly) opens as Custom with its cron unchanged; switching to Custom starts from
the cron the host compiled (empty while the host is still checking the last change).
Cron generation, parsing, validation, timezone checks, descriptions and next-run
calculation all live in `host/src/routines/editor.rs` and `host/crates/schedule/src/lib.rs`. The Swift
draft is only a Codable form DTO. The editor debounces preview requests, discards
stale responses, shows host errors and disables Save until the current draft is
validated. Save sends the form to the host, which independently compiles and
validates it again. Both direct trigger API calls and Bot MCP calls use the same
host scheduler. Run timeout text is also parsed and validated by the host.
The `save_routine` description also selects cron for recurring clock schedules.

Existing elapsed-duration intervals remain readable/editable without silently
changing their execution times. An interval anchored to creation time cannot be
converted to a wall-clock cron without changing its cadence. One-time schedules
retain their absolute timestamp: five-field cron has no year or run-count guard.
Webhook/event triggers remain event-driven. These paths are intentionally not
misrepresented as cron. The host must still be running and awake.

Rust regression tests cover default cron creation, preset round trips, arbitrary
minute selection, timezone validation, custom expression preservation, existing
interval and expired one-shot preservation, and next occurrences across month
boundaries, plus the croner 3 forms that still read, the forms croner 5 rejects with their categories, DST in
`America/New_York` and `Asia/Taipei` (`codync-schedule`), and the start-up pause with its notice (`tests.rs`). The
desktop's `e2e/routine-cron.spec.ts` saves and edits a custom cron and checks its next run and a refused cron. An
isolated HTTP integration test previews, saves and reloads the same
form and verifies direct saves reject invalid drafts. Swift tests cover wire DTO
decoding and millisecond date binding; there is no Swift cron implementation.
