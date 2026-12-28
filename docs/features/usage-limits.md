# Usage limits

What the apps show about plan limits, read on the host from the agents on the computer. Each agent's reader is in the `codync-agent` crate (`host/crates/agent/src/usage/`, its `usage` feature); which agents are read, when, and what the apps get is the host's (`host/src/usage/`). A reading never starts a model turn, and the host calls no provider API with an agent's login (Cursor's dashboard is the one exception, see [Cursor usage](marketplace.md#cursor-usage)).

## In a bot's chat

The desktop thread shows the limits of the login its bot runs on above the message box (`PlanLimits`, `views/thread/plan-limits.ts`), from the same `usage` the Usage screen has: the agent's provider row for the bot's `backend`, then the login profile's windows when the bot has one (`loginProfile`), else the default login's. It lists the plan windows (not notes such as today's tokens), at most three. The 5-hour window is *Session*. On *Weekly* the day of the week is read from `resetsAt` (the week ends 7 days after it starts) and the share a steady pace allows by then is day × 100/7; the bar turns amber from 70% and red from 90%, and the week amber within a quarter of the pace and red past it. A bot whose login has no reading shows nothing.

## Which agents show

Every Usage screen can list the agents that can report on this computer, each with a switch, behind the button beside the computer's name: the desktop's **Usage** page, the phones' **Settings > Usage limits** (the card under Show status on the Settings tab, which shows each agent's tightest limit before it's opened), and the terminal UI's `U` then `s`. The choice is per computer and lives on its host, so every app, widget, the menu bar and the notch island follow it.

- **Default:** an agent shows when a bot on this computer runs it, as its own agent or a fallback. Being installed or signed in isn't enough: a Cursor app that's signed in stays off until a bot uses Cursor or the user turns it on.
- **A choice wins over the default:** `setUsageShown {id, shown}` saves `usage.shown.<id>` in the host's kv and answers with the new `usage`.
- **One order per computer:** `setUsageOrder {ids}` saves `usage.order`, and the host sorts `services` and `providers` by it, so every Usage screen, the menu bar and the terminal UI follow. The notch island's list and the widgets' headline stay tightest first, and the widgets' other rows follow the order. An agent the order doesn't name follows the others in `READERS` order. The switches and the order live behind one button on each Usage screen; in the terminal, `J` and `K` move a row in the chooser.
- **Reading follows the list:** an agent nobody runs or asked for is never started, and its saved login is never read. One that becomes wanted (a new bot's, one just turned on) is read right away instead of at the next five-minute poll, through `Hub::usage_wake`.
- **Hidden isn't unread:** an agent a bot still runs keeps being read while hidden, because work (`usage::above`, `usage::background_waits`) and fallbacks (`rest::reset_time`) go by its limits. `hub.usage` holds every reading; the apps get `Usage::visible()`, and a thread's header ring ([a thread's header](work.md#a-threads-header)) none of a hidden agent either.
- **Listed:** wanted, holding a reading, its CLI installed (`backends::installed`), or something to read without the CLI (`Reader::found_without_cli`: Cursor's saved login, a JetBrains IDE's quota file).

On the wire, `usage` gains `services: [{id, name, shown, registry?}]` next to `providers`, which leaves out the hidden agents. A host older than the chooser sends no `services`, and the apps then show no switches. A shown agent with no reading says **No reading yet**: signed out, or nothing to report. Providers and services carry the agent's ACP `registry` id when it has one, and clients draw its logo by `registry ?? id`.

### A check that fails

A check that fails (a reader's `None`, a login profile's `Reading::Unknown`) keeps the login's windows and its `updatedAt`, and sets `failedAt`, the first failure since the last reading, on the provider (the default login) or its `loginProfiles` row (`Usage::land`, `Checked`). A probe doesn't mark default-login windows another source wrote (Claude's rate-limit event or status line, which a `/usage` with no plan limits can't read). The next reading clears it; a check that keeps failing changes nothing, so it sends no event. A failed check counts as asked, so it isn't read again before the poll (`services::unread_readers`). Every Usage screen (phones, desktop Settings, the terminal UI) puts a quiet **Out of date** under a login with windows and a `failedAt`; one with no windows still says **No reading yet**. The widgets, the menu bar and the notch island don't mark it. An older app ignores the field. A reading skipped because the same agent is already being read lands nothing: that reading lands instead (`codync_agent::usage::busy`); so does one Copilot's reader skips on purpose between its reads, every 30 minutes (`Outcome::Skipped`). A status-line or rate-limit reading, which brings only some windows, clears the mark too, and on a marked login drops the windows it didn't bring: they date from before the failure and nothing would mark them any more (`Checked::land`).

`usage` with `refresh: true` answers within a minute with what has landed by then; a slower reader (a first download) carries on and lands through `usage` events. Every change goes through `Hub::update_usage`, under the lock, so a reading landing during a sync isn't written over.

Readings are in memory only, and after a host restart the poll leaves the [credential vault](connector-credentials.md#storage) closed (`Asked::ByTimer`). So an agent whose reading starts it on variables saved for it (Grok Build, and Antigravity on its registry build) says **No reading yet** until something else has opened the vault and the next poll reads it. `refresh: true` opens it first (`Asked::ByPerson`). Only the phones send that, when Usage is pulled down (read in their code; not walked on a phone with the vault closed); the desktop and the terminal UI wait. Each such restart reports one `usage_read_failed` per agent, with stage `start`.

Adding an agent is its reader in the crate (`codync_agent::usage::<agent>`) and one row in `READERS` (`host/src/usage/services.rs`). The reader's `id` is the harness id, so a bot's `backend` finds it (`backends::harness_of`, which also answers to the registry id).

## Login profiles

An agent with signed-in [account login profiles](login-profiles.md) lists every login under its name, the default one
first, each with its own windows. An agent on one login looks as it always did.

- **On the wire:** a provider's `windows` stay the default login's. `loginProfiles: [{id, name, windows, updatedAt, failedAt?}]`
  holds the accounts, and `defaultLoginProfile` what the default login is called beside them (the user's name for it,
  or who it signs in). Both are absent while the agent has one login, so an older app shows the default login as before.
- **Which rows:** `services::sync` lists the signed-in accounts of each agent that gets read
  (`login_profiles::usage_rows`). An API key has no plan, and a signed-out account nothing to ask. A profile
  renamed, removed, signed in or signed out (a turn refused for auth too) changes its row right away
  (`usage::login_profiles_changed`), and a new row is read without waiting for the poll; so is a default login that
  has no reading yet. The default logins' names follow each sign-in refresh.
- **How they're read:** the same local reading as the default login, with the agent's own variable pointing its CLI at
  the profile's folder (`Reader::read_profile`): `claude -p /usage` under `CLAUDE_CONFIG_DIR`, `codex app-server` under
  `CODEX_HOME`, and for Antigravity `agy usage --json` on a copy of the profile's CLI token, or the registry build's
  `/usage` under `GEMINI_HOME` for a login only that build signed in ([Antigravity](#an-agents-own-slash-command)). The profile can't be removed while that check runs (`login_profiles::hold`). Claude's status line and rate-limit events land on the row of the login their session runs on (the
  status line hook sends `CODYNC_AGENT_ACCOUNT` as `?loginProfile=`). No provider API is called. The other agents'
  accounts list with **No reading yet**.
- **A row with nothing read** says **No reading yet**; so does the default login when only an account has numbers,
  and the agent's row in the chooser while none of its logins has any.
- **What goes by them:** the bot's [usage brakes](#usage-brakes) (`usage::above` past the bot's percent: a stale
  reading or a window that reset since doesn't count), background work held by its brake (`usage::background_waits`)
  and a fallback's rest (`rest::reset_time`) go by the windows of the login the bot runs on (`Usage::windows`).
- **One agent, one line:** the notch island, the widgets and the mascot's "nearly used up" show the login nearest a
  limit (`tightestLogin`), without its name. The Usage screens and the terminal UI's sheet show all.
- **The menu bar, a level at a time** (`shared/tray-usage.ts`): an agent on one login lists its limits under its name,
  and one with several is a single row that opens every login's, a login with nothing read saying **No reading yet**.
  With more than one computer in the app, a **Usage limits** title leads a row per connected computer that has limits
  to show (a paused or offline one is left out rather than shown with old numbers), and each opens its own agents.

## Usage brakes

A **brake** is anything Codync does on its own to keep usage from running away or work from running out of control:
slowing down, pausing, refusing. The design rule for every brake (#617):

- **Off by default.** A brake the user didn't ask for reads as Codync being stuck or broken. The user who wants the
  last headroom kept, or a runaway stopped, turns it on.
- **In the bot's Settings, in its Limits section** (per bot, like Threads at once: two bots on the same agent may
  want it differently). Two brakes belong to no bot and sit at their own owner's settings instead: a group's round
  and reply limits on the group's **Limits** card (the room turn is the group's, not a member's), and the session
  wake-up limit on the Network page's **Limits** card (it holds coding-agent sessions on the computer, which are no
  bot's). Never a hidden constant.
- **Adjustable:** a switch, and the number it acts at (a percent of a plan window, a count, minutes), each with one
  line saying what it does.
- **Seen and counted:** what the brake held shows where the user looks (a notice, a refusal the bot passes on that
  names "the limit the user set in your settings", a Continue button) and the brake sends a PostHog event when it
  acts; `bot_updated` (or `setting_changed`) reports the switch and the number when the user changes them.

A new brake follows this in the same change (host field, every client's section, the user manual, this list). A limit
that protects the protocol or the computer rather than the user's usage (a message size, the network's hop count, a
queue a peer could flood) isn't a brake: it stays a constant, documented where it lives (see
[Not brakes](#not-brakes)).

### The Limits section

Every client's bot Settings has a **Limits** card after Workspace (iOS `Bots/Limits.swift`, Android `Limits.kt`,
desktop `views/bots/Limits.tsx`; the terminal UI's bot form has the fields after Worktree per thread, space
turning one on or off and ←→ moving its number). It has two groups: **Near usage limit** (the usage brakes) and
**Work without you** (the runaway brakes). Each brake is a switch with its line, and while it's on a stepper (Starts
at, At most, Every) unfolds under it. A host without a brake sends no field for it, and the card shows only the
brakes the host has. Last in Work without you, **Allow the agent's own session messaging** (`agentMessaging`, a flat
field, off by default) is a switch with no number, shown only for an agent that has its own messaging between
sessions Codync can close (`null` otherwise): [bot
collaboration](bot-collaboration.md#the-agents-own-session-messaging). The group editor has the same card with the group's two limits; the Network page (phones: the
Network sheet) has one with the session wake-up limit.

Usage brakes (flat fields on the bot's row; percents 50 to 95 in steps of 5, `store::BRAKE_PERCENTS`, `BRAKE_STEP`):

| Brake | Wire | Default | What it does |
| --- | --- | --- | --- |
| **Slow down near usage limit** | `slowNearLimit`, `slowNearLimitPercent` | off, 75% | Past the percent of the agent a new thread starts on, the bot runs one thread at a time ([the usage guard](work.md#the-usage-guard)). Event `usage_guard`. |
| **Pause bot-to-bot work near usage limit** | `pauseNearLimit`, `pauseNearLimitPercent` | off, 90% | Past the percent of an agent of a bot that has it on, work bots hand each other without the user (a reply turn messaging a bot, a report's `add_task`, `send_message` to `thread:<taskId>`) pauses with a Continue notice ([bot collaboration](bot-collaboration.md#limits)). Event `chain_paused`. |

Every other brake is one entry of the row's `limits` map, `{<key>: {on, at}}` (`host/src/store/limits.rs`:
`LimitKey`, its `Scale`, `Limits`). A row carries every key the host has, off at its default until set; a key from a
newer app is ignored; `updateBot` merges the keys it sends into the saved ones (`hub::patch`), so a client may send
only what changed; `hub::validate` refuses a number off its scale (min to max in steps of step).

| Brake (key) | Lives on | Default, range | What it prevents | Code | Event when it acts |
| --- | --- | --- | --- | --- | --- |
| **Hold background work near usage limit** (`backgroundNearLimit`) | bot | off, 75%; 50–95% by 5 | Dreaming, the lead's scheduled check-ins and the watchdog's wake-ups spending the last of the plan: past the percent they wait for a later turn, dreaming once no agent of [its list](agent-fallback/every-place.md) has room | `usage::background_waits`: `memory::dream`, `lead::check_in_waits`, `work::watch` (`Skip::NearLimit`) | `background_waited` (`work`: `dream`, `check_in`); `watchdog_flagged` `reason: near_limit` |
| **Limit waiting requests to bots** (`waitingRequests`) | bot | off, 16; 4–100 by 4 | A bot queuing requests to other bots without end: `send_message` to `bot:<id>` is refused while this many of its requests wait to start (a running one no longer counts) | `rounds::ask` (`team::Full`) | `bot_message_queue_full` |
| **Limit conversation rounds** (`conversationRounds`) | bot | off, 8; 2–50 by 2 | A chain of messages going on without end, in any conversation: bot ⇄ bot here and with other computers, bot ⇄ thread (`add_task`, an ended thread told to go on, what either asks the other) and thread ⇄ thread. A message that would reach the bot (or one of its threads) past this many handoffs without the user is refused; the setting of the bot a chain reaches holds, on its own computer (a letter from elsewhere is refused there, and its sender hears why); to an agent that is no bot, the sender's | `team::limit::rounds`: `team::hops`, `team::tell_thread`, `work::{next_hop, ask_chat}`, `team::remote::{requested, hops_to_agent}` | `conversation_rounds_limited` (`limit`) |
| **Limit waiting tasks** (`waitingTasks`) | bot | off, 20; 5–100 by 5 | A box filling without end: `add_task` is refused while this many tasks wait (routine runs are always added) | `work::tools::place_task` | `work_added` `outcome: full` |
| **Limit follow-ups in a row** (`followUpChain`) | bot | off, 24; 4–100 by 4 | A watch that never ends: the next follow-up set from a follow-up's turn, past this many in a row with no word from the user, is refused and the bot asks the user | `routines::follow_up` | `follow_up_set` `outcome: chain` |
| **Limit waiting follow-ups** (`waitingFollowUps`) | bot | off, 10; 2–50 by 2 | `follow_up` is refused while this many of the bot's wait | `routines::follow_up` | `follow_up_set` `outcome: limit` |
| **Limit queued routine runs** (`routineQueue`) | bot | off, 16; 4–100 by 4 | A routine piling up runs: a delivery or retry is refused (`409`, the cloud queue retries) while this many of its runs wait to start | `routines::queue_cap`, `busy` | `routine_webhook_refused` `reason: busy` |
| **Limit bots it creates** (`createdBots`) | bot | off, 20; 5–50 by 5 | A manager multiplying bots: `create_bot` is refused while this many bots under it are still there: the bots it made (`createdBy` is this bot), the bots those made, and so on (each bot it makes manages the team too, so the limit bounds the whole tree; a limit on a bot higher up the line counts too) | `chat::manage::check_created` | `team_managed` `error: limit` |
| **Limit routines per change** (`createdRoutines`) | bot | off, 20; 5–50 by 5 | One `create_bot` / `update_bot` saving routines without end | `chat::manage::routines` | `team_managed` `error: limit` |
| **Space out watchdog wake-ups** (`watchdogWakes`) | bot | off, 60 min; 15–240 by 15 | A stuck thread waking its bot again and again: at most once in this many minutes. Off, a stuck thread can wake it at every look, every 5 minutes | `work::watch::held` (`Skip::Cooldown`) | `watchdog_flagged` `reason: cooldown` |
| **Limit rounds** (`groupRounds`) | group | off, 3; 1–10 by 1 | Members answering each other in a room without end: the room turn stops after this many rounds, with a notice | `chat::group::run`, `limited` | `group_turn_limited` (`limit`, `at`) |
| **Limit replies** (`groupReplies`) | group | off, 10; 2–50 by 2 | The same, counted in replies across all rounds | `chat::group::run`, `limited` | `group_turn_limited` |
| **Limit session wake-ups** (`sessionWakes`) | computer (Network) | off, 12 an hour; 2–60 by 2 | Two coding-agent sessions on this computer answering each other's letters unattended: a push wakes one session at most this many times an hour | `network::sessions::{wake_limit, may_wake}` | `network_session` `action: wake_limited` |

The group's limits are on the group's own row (`limits` of a `BotKind::Group`), so its notice ("The room stopped
after {count} rounds, its limit in the group's settings.", or replies) goes in the room. The session wake-up limit is
the computer's: kv `network_session_wakes`, read in `networkStatus` / the `network` event as `sessionWakes: {on, at}`,
set with `setSessionWakes {on, at}` (phones may call it: a brake, not access).

Analytics: `bot_updated` carries `slowNearLimit` / `pauseNearLimit` when a switch changes and
`slowNearLimitPercent` / `pauseNearLimitPercent` when a percent does; for a `limits` key it sent, `<key>` when its
switch changes and `<key>At` when its number does. `setSessionWakes` sends `setting_changed` with `setting:
session_wakes`, `on` and `at`. Refusals go to the bot as tool errors that name the user's limit, so it tells the user;
dreaming and check-ins waiting are background work and only counted.

### Not brakes

These protect the computer or a protocol, not the user's usage, so they stay constants:

| Limit | Where | Why it stays |
| --- | --- | --- |
| Runs queued per routine, 1000 | `routines::HARD_QUEUED` | Anyone with a routine's public webhook URL can deliver: with **Limit queued routine runs** off, this keeps a flood from filling the disk. No app shows it; normal use never reaches it. |
| Letters kept per session, 100 | `network::sessions::MAIL_MAX` | Mail from other computers is outside input; the oldest is dropped. |
| Cloud assistant requests and threads, 16 and 8 | `team::assistant::MAX_RUNNING`, `control::threads::MAX_LIVE` | Server-side resources. |

How many times agents talk is otherwise prompt guidance, not a limit: a side session's prompt asks it to ask only what
it can't go on without, answer in one message, send no thanks, acknowledgements or progress notes, and stop once it
has what it needs (`rounds::opening` `TALK`; [round limits](conversations.md#round-limits)). The network's 8
handoffs between computers (`guard::MAX_HOPS`) and the cap on a thread's messages to its siblings (`threadMessages`)
are gone: **Limit conversation rounds** covers both, opt-in. A computer from before 2.65.0 still refuses a letter past
8 handoffs until it updates.

Other input from outside this computer doesn't reach the brakes' queues: a bot working on another computer's text is
under its network rule's ceiling (`team::ceilings`), which refuses `add_task` and `follow_up`; its `send_message` to `bot:<id>`
carries the level on ([ceilings](codync-network.md#ceilings-auto-and-ask)). The
host-wide cap of 64 waiting bot requests is gone: only this computer's own bots fill that queue, and each one's
**Limit waiting requests to bots** covers it. A thread's header ring still turns amber past 75% (`usage::ring`'s
`NEAR_PERCENT`): a look, not a brake.

## Readers

| Agent | How it reads | Checked against |
|---|---|---|
| Claude | `claude -p /usage`, the status line, ACP rate-limit events | a real login |
| Codex | the CLI's `account/rateLimits/read` ([Codex usage](marketplace.md#codex-usage)) | a real login |
| Google Antigravity | `agy usage --json` (agy 1.5.22 or later) for a login `agy` signed in: a CLI token file, or the default login's OS keychain; the registry build's (`antigravity-acp`) `/usage` for a login only that build signed in, once it is downloaded (not asked of the installed `agy acp`, which has one again only since 1.5.31); else, for the default login, the running app's language server. Login profiles read the same way from their own folder, never from the app | a real login (default login: `agy usage` and ACP) |
| Cursor | the saved login, then its dashboard service ([Cursor usage](marketplace.md#cursor-usage)) | a real login |
| GitHub Copilot | `account.getQuota` on `copilot --headless --stdio` | a real login |
| Hermes Agent | `hermes usage --json` | source only: this provider had no account reading |
| Grok Build | the `x.ai/billing` ACP extension (`_x.ai/billing` on 1.0.117) | the 1.0.75 binary's strings; 1.0.117's sign-in refusal on an API key in the [upstream check](../guides/test-stack/upstream-agents.md); no login |
| Auggie | `auggie account status --json` | the 0.36.0 source; no login |
| Kilo | `kilo profile --json`, the dollar balance as a note | the 7.8.18 source; no login |
| Amp, Junie, Kimi Code, Kiro CLI, Mistral Vibe, oh-my-pi, OpenCode | their own commands, logs or files (each reader's header) | as each says |

The readers checked only against source fail closed: anything unexpected is no reading, never a wrong number. Check one against a real login when a computer has it.

### Claude's rate-limit event

The Claude adapter passes the Agent SDK's `rate_limit_info` through whole, in `usage_update._meta["_claude/rateLimit"]`. Its own `utilization` comes only with a warning or a refusal. A limit that is merely `allowed` has it in `unifiedWindows` (`five_hour`, `seven_day`, `seven_day_overage_included`), which the host reads too; the limit the event is about wins over its entry there. Claude Code marks that field internal and the SDK's types leave it out, so it can go away: an event without it reads as before. `seven_day_overage_included` reads into the `/usage` report's **Weekly · Fable** row (`seven_day_fable`): Claude Code's own name for that kind is "Fable limit", and the event names no model, so the name is fixed in the reader.

On a computer where Claude runs on a `claude setup-token` token (`CLAUDE_CODE_OAUTH_TOKEN`), this is the only reading: that token only runs models, so `claude -p /usage` reports no plan limits. The limits then show after a bot's first turn, and only the windows the event lists.

`claude -p /usage` itself always asks for the subscription's limits: Claude Code routed off it (a gateway's `ANTHROPIC_BASE_URL` with `ANTHROPIC_AUTH_TOKEN` or `ANTHROPIC_API_KEY`, or `CLAUDE_CODE_USE_BEDROCK` / `VERTEX` / `FOUNDRY`, in the environment or in its settings' `env`) answers it with token costs and no limits ([#372](https://github.com/leepokai/Codync/issues/372)). So the check passes `--settings` with those six variables blank (`host/crates/agent/src/usage/claude.rs`), which overrides both the environment and the user, project and local settings; the rest of the settings' `env`, a proxy for one, still applies, and a login profile keeps its `CLAUDE_CONFIG_DIR`. When the check still fails, the login keeps its last windows and time and is marked **Out of date** (see [A check that fails](#a-check-that-fails)).

### An agent's own slash command

`host/crates/agent/src/usage/acp_read.rs` runs an ACP slash command that the adapter answers itself. Antigravity's `/usage` is one: its ACP server handles it with no LLM and asks Google with its own login, so the host never touches that login. With `agy` 1.5.22 or later installed, a login `agy` signed in reads `agy usage --json` instead (`agy acp` got its `/usage` back only in 1.5.31, and the host doesn't ask the installed one for it), and a login only the registry build signed in (`acp_token.json`) keeps that build's report, so installing `agy` doesn't take its reading away. The default login with no token file is in the OS keychain: `agy usage` runs with the real home, on Windows too (not when a `GEMINI_HOME` is set for the agent); signed out, it says so and exits without opening a browser. A login profile keeps its tokens in files in its own folder, but `agy usage` has no `--gemini-dir` and with `GEMINI_HOME` alone answers for the keychain's default login ([upstream bug](../upstream-agents/antigravity.md)). So the host copies only that profile's CLI token files into a private folder under its data folder (`agy-usage/`, owner-only) and runs `agy usage` with `HOME` there and file token storage forced; the folder is deleted when the reading ends, and the first reading after a start sweeps any a killed host left. The token is copied, never read, logged or sent anywhere by the host: `agy` asks Google with it. Each profile reads under its own guard and failure key (`<agent>:<profile>`, `usage::profile_key`) and keeps its own `/usage` session (`usage.session.<backend>.<profile>`), so one busy or failing profile doesn't hold up or misreport another.

- **Only when advertised.** The command is sent only after the session lists it in `available_commands_update`. Sent to an agent that doesn't know it, it would reach the model and spend the plan it was meant to read.
- **One session per agent,** resumed for every reading (`usage.session.<id>` in the host's kv): each new Antigravity session leaves a conversation database behind, about 400 KB.
- **Never a browser.** A signed-out Antigravity starts its browser sign-in as soon as a session opens, and it would do so at every poll. The reading runs with `BROWSER=true`, which its Python honors, then gives up after 30 seconds. Windows has no such command, so there it needs a saved login file first.
- **One install at a time.** A reading and a sign-in check can start the same registry agent at once: its installs run one at a time and check again once they get their turn.
- **A download isn't cut short.** No timeout wraps a reader's start, or a slow connection would start over at every poll. The handshake has its own.

The report is Markdown meant for people, so an update can change it; `parse` is how that surfaces.

### Failures

`usage_read_failed` reports once per failing run, with the stage, for the readers that start the agent's server (Antigravity's `/usage`, Grok Build, Copilot) or read a CLI's JSON report (Antigravity's `agy usage --json`, Hermes, Auggie, Kilo), and for each Antigravity login profile on its own (`ProfileApp` reports under the profile's key, as the same `agent`): a format change shows up as `parse`, which is the only way to learn of one in a reader never run against a login. Nothing printed, or a CLI's words for being signed out, isn't a failure. Nor is a reading that stops where it was expected to: a session that doesn't offer the usage command (`no_command`), or an agent that refuses with its sign-in error, signed out or on an API key with no plan (`signed_out`: Antigravity's session, Grok Build's billing request, Copilot's quota). Those go out as `usage_read_skipped`, once per run and reason. `agy usage --json` gets 45 s, as it asks Google twice. A document that says there's nothing to read is an empty reading, which removes the row, as Kilo's balance of 0 does: the CLI prints that when its own balance request fails, so it's neither a claim that the account is empty nor a reason to keep an old balance.

### Copilot's log files

Each start of Copilot's headless server leaves an empty file in `~/.copilot/logs`, even with `--log-level none`, so it's read every 30 minutes rather than every five, and 10 minutes after a failure, such as being signed out. Turned off and on within that time, it gets its last reading back without a new start.

## Agents not read

Only what's been looked at, as of 2026-11-06. None of these were run against a login.

| Agent | Why not |
|---|---|
| Factory Droid, MiniMax Code, Gemini CLI | Plan limits exist, but only in the TUI. A PTY reader would type into it, where a command it doesn't know goes to the model. Never `gemini -p "/stats"`: that's a real turn. |
| Qoder | `get_usage_info` is in a newer SDK than the registry's CLI, and starting it outside the SDK's daemon is unverified. |
| Cline, Devin | Plan numbers only through their HTTP APIs. |
| CodeBuddy Code, WorkBuddy, Cortex Code | Nothing found outside their websites. Their bundles weren't searched in full. |
| Qwen Code, Poolside, Pi, DeepSeek Harness, goose | Session tokens only, or bring-your-own-key with no plan. |
| Doubao | No usage command in `doubao --help`. Plan numbers weren't searched beyond that. |
