# Agent fallbacks

When a bot's agent can't answer (its usage ran out, it's rate limited or overloaded, signed out, or won't start), the
next agent in the bot's list carries the same turn on, in the same chat, with the same memory, workspace and tools.
The bot goes back to its own agent once that one recovers ([#184](https://github.com/leepokai/Codync/issues/184)).

The chain is of **agents** (Claude Code → Codex → Gemini CLI), not of models. Falling back between one agent's models
stays that agent's own setting (Claude Code's `fallbackModel`). Only Codync can move a conversation from one agent to
another. A step can also be the same agent on another of its [login profiles](login-profiles.md) (Claude Code → Claude
Code on a second login profile): the chain has each login once, and steps, parked sessions and rests go by login.

Code: `host/src/agent/fallback/` (the chain, `login`, `reason`, `rest`, `carry`), `host/src/agent/bot/fallback.rs` (the
actor's side; each agent's parked session in `fallback/park.rs`), `host/src/chat/fallbacks.rs` (the bot's own tools).

## What other projects taught

Read from their source on 2026-10-21. They all chain models inside one agent:

| | Chain | Moves on for | Same model first | Next turn |
|---|---|---|---|---|
| OpenCode (v1.19, v2 `dev`) | None built in; plugins add per-agent `fallback_models` | Plugins: 429/5xx, quota, missing key, model not found | 2 s doubling to 10 s, 10 times (~84 s); never a quota error (v2) | Plugin: the primary once its cooldown passed |
| OpenClaw | `model.fallbacks` per agent | Auth, rate limit, overload, timeout, billing, model not found | Up to 10 rate-limit attempts, then other credentials | The primary; cooling credentials skipped |
| Claude Code | `fallbackModel`, up to 3 | Overload and unavailable models only | Up to 10 retries | The primary again |
| pi | None built in ("can be done as an extension", #3213); virtual models and `pi-fallback-provider` | Any error, once pi's own retries and compaction are done | 3 retries, 2 s doubling to 60 s; never quota or billing 429s | Stays on the new model |

What their issues taught, and the answer here:

- **A usage limit isn't a transient 429.** OpenCode once retried "quota exceeded" a week later (#28431). → Usage-limit
  text is checked before rate limits.
- **Shared cooldowns.** Sessions each retried one dead provider: 2,610 errors in seven weeks (#55075). → Rests are the
  computer's, not the bot's.
- **Bound everything.** v1 retried forever (#41848); a malformed entry looped (#34043). → Each agent is tried at most
  once per turn, at most three fallbacks, entries checked when saved.
- **Say who answered.** A plugin moved users to expensive models silently (#46894). → A chat line on every switch and
  on going back, the agent in use in the bot's Settings, a cost note.
- **A full context isn't a reason to switch.** All of them compact instead.
- **Let the agent finish its own recovery.** → Codync acts only on the error the agent returns. The agents retry first
  (Claude Code up to 10 times; Codex 4 requests and 5 streams, not 429s), so Codync never asks the same agent again.
- **Carry the work, not just the prompt.** oh-my-openagent resent only the last message's text. → The next agent hears
  what the turn already did.

## The chain

- Per bot: its agent and model (step 0), then `fallbacks`, up to 3, each `{backend, loginProfile, model, modelOptions}` (a
  custom `command` is accepted on the wire, not offered in the apps). Empty by default.
- Each login appears once, the bot's own included (`fallback::login`: the agent, a custom command's own, or
  `<agent>#profile-<id>` on an [login profile](login-profiles.md)). So an agent comes again only on another of its
  login profiles: Claude Code → Claude Code on a second login profile → Codex. Making a fallback's login the bot's own drops it
  from the list (`fallback::tidy`).
- Everything else is the bot's for every step: folder, approvals, connectors, skills, computer use, memory, fast mode
  where the step's agent has it (`fallback::effective`). Its mode too ([agent modes](marketplace.md#agent-modes)):
  `auto` is each step's own Auto mode. A fallback step whose agent lacks any other mode runs in its stand-in
  (`Modes::stand_in`): the most permissive of its modes that is no more permissive than the bot's, ranked read-only
  and plan < ask, manual and default (Claude's Manual) < auto-edit < Auto < bypass and full access, a mode it can't place counting as
  the most permissive (never a stand-in; a bot mode it can't place gets no stand-in at all), with an info notice
  naming it. Without one, or when the agent refuses the
  switch, the turn moves on (`modeMissing`). The bot's own agent (step 0) without its mode fails the turn instead.

## When the bot moves on (`fallback::reason`)

Read from the ACP answer: the JSON-RPC code, the adapter's category (Claude's `data.errorKind`; codex-acp's
`data.codexErrorInfo`, kept as `usage_limit_exceeded`), the host's own `Failure`:

| Reason | How Codync knows | Rest |
|---|---|---|
| `usageLimit` | Claude: `rate_limit`/`billing_error` with the Agent SDK's usage-limit text ("You've hit your…"). Codex: `usageLimitExceeded` | Until the reset the agent reported (`usage` windows at 100%); unknown: 1 h |
| `outOfCredits` | Claude `billing_error`, `account_on_hold` | 6 h |
| `rateLimited`, `overloaded` | Claude `rate_limit`, `overloaded`, `server_error`; codex-acp `rateLimitExceeded`, `serverOverloaded`; pi's error starting with HTTP 429 or 5xx ([pi-acp](../upstream-agents/pi-acp.md)) | 1, 5, 25, then 60 min for failures in a row |
| `signedOut` | ACP `-32000`, `authentication_failed`, CodeBuddy's `auth` category | Until it's signed in, looking again after 1 h; an agent Codync can't sign in to (no sign-in card): 10 min. The chat of each bot that moves past it gets the agent's sign-in card (holding no message: the fallback answers it), and signing in there brings the bot back |
| `notStarting` | `FailureKind::NotSetUp`, `Timeout`, `Exited` | 5 min |
| `modelMissing` | `model_not_found`, or the agent refusing the step's model (`FailureKind::NoModel`) | None: it's the bot's setup, not the agent's. The bot skips that step until its settings change |
| `modeMissing` | A fallback step lacks the bot's mode and any no more permissive than it, or refuses the switch (`FailureKind::ModeMissing`) | None, the same as `modelMissing` |

Stop, refusal, output or step limits, a routine's time limit, compactions and uncategorized internal errors don't move
on. CodeBuddy's CLI (CodeBuddy Code, WorkBuddy) answers a failed prompt as a refusal with the error in
`_meta["codebuddy.ai/errorMessage"]`: that one counts as the error it holds (`acp::codebuddy::prompt_result`), so a
signed-out WorkBuddy moves on. codex-acp still sends its 429s and overloads as reply text ([codex-acp#647](https://github.com/agentclientprotocol/codex-acp/issues/647)),
so only its usage limit moves a Codex bot on today.

**Rests** (`fallback::rest`, `kv` `rest.<login>`: the agent, a custom command's own, or the agent on a
[login profile](login-profiles.md), `<agent>#profile-<id>`) are the computer's: once one
bot finds Claude Code out of usage, every bot on that login skips it until it resets. Each login rests by itself: a usage
limit or sign-out on a login profile leaves the computer's own login, and the bots on it, alone, and the other way
round. A login's usage limit rests until the reset its own windows give ([usage limits](usage-limits.md#login-profiles)), or for an hour at a time while it has no reading (an API key, an account of an agent whose accounts aren't read). A rest ends at its time, when any turn on that agent ends normally, or with Switch back.
A signed-out rest also ends when the agent is signed in (`agent_sign_in::signed_in`: the card, Extensions, a turn of it
finishing, a re-check), on that login: the computer's own (with the custom commands of the agent), or the one login
profile; a usage rest stays.
Usage windows only time a usage limit's rest; they never skip an agent on their own (extra usage can go past 100%).

## Carrying the turn over

When a turn fails with a reason, the actor (`Actor::fall_back`) records the rest and, if an agent is left, starts the
same turn again on the first step, in order, that this turn hasn't tried and that isn't resting. The
turn keeps its number, messages, routine run, room turn or bot request; permission cards still open expire.

- **Sessions per agent.** `bots.session_id` is always the session of the agent the bot is on. Moving to another agent
  parks it (`kv` `fallback.session.<bot>.<agent>`) and resumes that agent's own parked session, if any. `newSession`
  clears them all, and no agent is told what was said before it (`kv` `fallback.fresh.<bot>`); changing a step's agent
  or model forgets its session.
- **What the next agent hears**, before the turn's messages (`fallback::carry`), decided once its session is up. Only
  the user's messages and the bot's replies count:
  - a new session (also when its parked session won't load): a recap of the chat (the last summary of the session it
    takes over from, the latest messages, the open plan, the ledger below, a `search_history` bookmark), sized to
    the agent's window once that is known;
  - a session it had: a catch-up of what was said since it left, with the ledger of what the other agents did
    meanwhile (an agent that never started keeps its mark);
  - and when agents failed this turn: who stopped last and why, then each failed agent's tool calls, the messages it
    sent and its last note, with "check what's already done before you redo any step". It follows a handoff the user
    approved, which waits for the next turn if this one can't start at all.
- **A switch the user makes** (the bot's agent or login profile changed in its settings, `agent/bot/fallback/handoff.rs`):
  the main session is left as on a move down the chain (`owe_recap`), so the next main-chat message carries a recap.
  A bot with a session posts an `agentSwitch` line in its own chat with `manual: true`, `state: "pending"` and
  `fromName`/`toName` ("Context handoff pending: Claude Code → Codex (Work)"); the apps draw it as a divider with each
  agent's logo, the TUI as a `⇄` line. A second switch before that message moves the same line on (back to where it
  came from, it names the login just left). Once the prompt carrying the recap is out, `state` is `handedOff`
  ("Context handed off", with `carried`); after `newSession`, or with nothing to tell, `switched` ("Switched"). A
  turn that fails before that keeps it owed, and an agent's `/command` first leaves it for the next message. What is owed is kept in `kv`
  `fallback.handoff.<bot>`, so a host restart in between still carries it.
  A move to another folder (the main chat only, not a thread) or a switch of model on the same login, a bot's or a
  thread's, whose actor holds a session (`changed_in_place`), its agent process running or not, owes the same recap
  with no line: the agent starts again in a new session (`restart_agent`). It is told as the same agent moved to the
  folder or model it's on now (`Recap.change`: `Folder`, `Model`) when the login it left takes it; a handoff already
  owed carries it as it is, and a switch of login before the next message adds the line as above. A thread without a
  bot (`plain`) hears that recap before the user's words too, without the `search_history` pointer its agent has no
  tool for. A thread with no actor only saves the new model (`setThreadModel`): its next start reopens the saved
  session on it, so nothing is owed; a switch of its agent or login owes the line and recap as above
  (`owe_switch`, [a thread's model](work.md#a-threads-model)). A row kept by an older host has no `change`: one
  without a line was a folder move.
  Another login of the same agent, where its logins share their sessions (`codync_agent::accounts::Agent::shares_sessions`:
  every agent but OpenCode and Devin, whose slots keep their own), reopens the session instead: the agent process stops
  before the next turn (`restart_before_turn`) and starts on the new login in the same session, so nothing is told,
  and the line ends `switched` with `resumed: true` ("Same session"). The handoff is still owed (`Owed.resume`) for
  when the session doesn't open there: the new session hears the recap and the line says "Context handed off". A
  bot's chat and a thread alike.
- **Every agent failed** (the turn ran out of agents): the failure notice as before, saying how each agent is ("No agent in this bot's list could
  answer: Claude Code reached its usage limit (resets in 2 h); Codex …"). The turn's messages wait on the sign-in card
  of the first agent it left signed out, and go out again once that agent is signed in. A routine run's 1/5/15-minute retries still
  follow. A bot without fallbacks whose agent ran out of usage, was rate limited or overloaded gets `addFallback` on the
  notice.
- **Going back.** Each turn starts on the first step that isn't resting, so the bot goes back on its first turn after
  the reset, never mid-turn; after signing in to a signed-out agent, on its next message. Switch back (`switchBack`)
  clears its own agent's rest and moves an idle bot now. Picking another agent or login in the message box's model
  chip while on a fallback does the same onto that login: a bot's chat saves it as the bot's own, then calls
  `switchBack` (the bot's own login picked: `switchBack` alone); a thread's chip sends `setThreadModel`, which makes it
  the thread's own and ends its rest (`Cmd::SwitchBack` to a running thread).

## The handover ledger

A recap and a catch-up carry a ledger of what the agents before left behind, read by rule from the chat's tool calls:
no model call, so it always runs and costs nothing (`fallback::carry::ledger`). It covers the same stretch of the chat
as the messages read (after the last new session; for a catch-up, since the agent left), without the running turn's
own calls, which the takeover lists, and without the bot's own bookkeeping (a message sent, a memory kept):

- **Files changed**, newest first, each once: `created` or `modified`, from edits that completed. A refused or failed
  edit changed nothing, and a file only read isn't listed.
- **Commands run**, failed ones first, each line once as its newest call ended (`failed`, `didn't finish`); a
  command of several lines is listed on one.
- **Running now**: the [dev servers](dev-servers.md) Codync runs for the bot that run or are starting, with their
  ports. What an agent started through its own shell ends with that agent, so it isn't listed.

It is an **index, not the contents**: paths and command lines only, never a diff or an output, at most 10 files, 6
commands and 6 servers, the rest counted ("and 4 more"). The next agent reads a file before changing it and
`search_history` for what was said.

What the user asked for is not gathered here. Standing rules reach every session through the bot's
[memory](context-and-memory.md), which every new session gets whichever agent runs it, and what was said in this chat
comes from the user's own messages:

- **The latest 12 messages** in full (2,000 bytes each), as before.
- **The user's earlier messages**, theirs only and cut to 900 bytes (about 300 tokens: 300 CJK characters), as far back as they fit. The bot's earlier
  replies stay in the history; a line says when not everything is repeated.

**How much it takes.** A recap may fill a tenth of the next agent's window, and never more than 20,000 tokens: a
model with a wider window reads further back itself. The window is the one that agent last reported when a turn of the
bot's own chat ended (`kv` `fallback.window.<bot>.<agent>`); an agent that never finished one there gets the latest 12
messages alone. A catch-up isn't sized: it repeats at most 20 messages. Tokens are
counted as three bytes each, which holds for CJK text (a character is three bytes and about a token) and errs on the
small side for Latin text. The summary, the plan and the ledger always go; the messages share what they leave, and the
newest message always goes.

## The bot sets its own

The `chat` server's `list_agents` (agents on this computer, signed in, resting; `agent` adds its model ids) and
`set_fallbacks` (replaces the list) let a bot set up its chain, when the user asks or wants it to keep working through
limits. On by default; the user turns it off per bot ("Let the bot change its fallbacks", `selfFallbacks`). A notice
in its chat records each change. A bot that manages the team sets any bot's with `update_bot`'s `fallbacks`, its own
only while `selfFallbacks` is on. Both name agents and models only: an agent already in the list keeps its custom
command, its login profile, and its model options while the model stays. An agent that is in the list again on another
login profile keeps them in order (the n-th step of an agent is the n-th saved one of it), and the notice names each
step's login profile ("Fallbacks set: Claude Code (Work)").

## Threads

A bot's [threads](work.md#fallbacks-and-sign-in) run the same chain (in [Advisor mode](work.md#advisor-mode) their
own, which starts at the threads' agent), and get a change to it at once. Their sign-in cards and offers to add a fallback go to the bot's chat, marked as the task's; a task whose
agents can't take its turn until the user signs in waits for that (needs you) instead of failing, and goes on in
the same thread once they have.

## Apps

iPhone, Android, desktop and terminal show the same things, in the interface language (the banner is a catalog
phrase with `{to}`, `{own}` and `{time}` slots, translated before the names go in so a login profile named "Work while
traveling" stays whole; a rest line holds only a time, so the apps translate the filled line through the catalog's
`{time}` templates, and the terminal fills its phrase the way it fills the banner):

- **Settings → Agent card** (the Settings page of the bot's details): while on a fallback, a first row "Using Codex until Claude Code resets at 3:00 PM"
  (only a usage limit gives a reset time: another rest names its reason as the chat does, "Using Codex while Claude Code
  is signed out", and none says "… can't answer") with **Switch back** (a login on a login profile goes by it, "Claude Code (Work)", and when both are one agent so does the
  computer's own, "Claude Code (Default login profile)"); under Model and Fast mode, **Fallbacks** with an info button and
  **+** (adds a step at the end on the first installed agent with a login the chain doesn't have yet, signed in, and its
  default model, open on its pickers); a row per fallback, edited in place with the same picker as the bot's own agent:
  its number, the "Agent · Model" summary ("Agent (login profile) · Model" on one) that opens on the Agent and Model
  pickers and, for an agent with login profiles, a Login profile picker (the agents and logins the rest of the chain
  doesn't have, so the bot's own agent is offered on its other login profiles and an agent with no login left is left out;
  the step's own login stays offered even when it has signed out since; another agent starts on its first free login and
  default model, and the step's own agent picked again brings back its model, options and login), "Usage resets 3:00 PM" / "Resting until 3:00 PM" while resting, an **In use** chip, and a ⋯ menu (Move
  up, Move down, Remove); "No fallbacks yet."; a caption; and the "Let the bot change its fallbacks" switch. Then, from
  a host that has it, the **Advisor mode** switch; while it's on, **Threads' agent** (the threads' agent, model and
  login, picked in place like the bot's own, with its rest line) and **Threads' fallbacks** (rows as above, with no
  **In use** chip, its caption naming the threads' agent). No sheet opens: every change goes into the form, which saves
  like the rest of it. The bot's own Agent row says when it resets.
- **Chat**: one line where another agent took over ("Claude Code reached its usage limit (resets in 2 h). Codex carried
  on.") or the bot's own came back ("Back on Claude Code."); it unfolds to what the agent was told (past 8,000 bytes,
  its start and its end: the messages in the middle are in the chat). Moving past a
  signed-out agent also posts its sign-in card (`connectionRequest` kind `agent`), whose Sign in opens the agent's
  sign-in sheet. A failure with
  `addFallback` offers **Add a fallback**, which opens the bot's Settings at the Agent card.
- **Message box**: the model chip of the bot's chat (`chatRun`) and of a thread (its row's `model` and `loginProfile`)
  show the fallback in use, its logo and model. A model picked there is that step's (a thread keeps its own in its task,
  over the bot's chain); another agent or login goes back to it, as **Switch back** does. The bot's chat panel leaves
  out Approvals and Fast mode then, which stay with its own agent in Settings. The terminal has no model chip.
- **Terminal**: the bot form's Fallbacks field (←→ pick, space adds the next free agent or cycles a fallback's model,
  `a` changes its agent, `c` changes its login profile, `[`/`]` move, `x` removes) and "Bot edits" (whether the bot may change them),
  then Advisor mode (←→ or space turns it on or off), Threads' agent (←→ its agent, space its model, `c` its login profile) and
  Threads' fallbacks (the Fallbacks field's keys); while the bot is on a fallback the Settings page says which agent is in use ("Using Codex until Claude Code resets at 15:00", "Using Codex while Claude Code is signed out"),
  and `b` on its Agent field switches back; in the chat `↪` lines, and `⇄` for a switch the user made, unfold with `o`, and `A` on a picked failure opens that bot's Fallbacks field
  (in a group, the member whose agent failed).

## Wire

All additive (no `minApp` change):

- Bot: `fallbacks` (each `{backend, loginProfile, model, modelOptions}`), `selfFallbacks` (settings;
  `createBot`/`updateBot`); `agentStep: {step, agent, loginProfile, model, since, reason} | null` and `resting: [{agent,
  loginProfile, until, reason}]` (agent bots only). `loginProfile` is a [login profile](login-profiles.md)'s id,
  `null` for the computer's own login.
- A fallback's `loginProfile` is always sent by the apps, `null` for none. A step that comes without the key (a
  bot's own tools name each step's agent alone) keeps its saved login profile, the n-th step of an agent taking the
  n-th saved one's (`hub::patch`), so such a list never clears one.
- Method: `switchBack {botId}`.
- Notices: `agentSwitch: {from, to, back, reason, resetsAt, carried}`; failure notices' `addFallback: true`.
- Analytics: `agent_fell_back {agent, reason}`; `handoff_carried {agent, kind, bytes, window_known}` for each recap (`kind: move` after a move to another folder, `model` after a switch of model)
  or catch-up (`window_known`: a recap sized to the agent's window); `turn_finished` once per agent the turn ran on.
  Both carry `loginProfile: true` when a login profile is involved (the step left or the one taking over; never
  which), which tells a move to another login profile of the same agent from one to another agent.
