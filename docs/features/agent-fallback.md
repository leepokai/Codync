# Agent fallbacks

When a bot's agent can't answer (its usage ran out, it's rate limited or overloaded, signed out, or won't start), the
next agent in the bot's list carries the same turn on, in the same chat, with the same memory, workspace and tools.
The bot goes back to its own agent once that one recovers ([#184](https://github.com/leepokai/Codync/issues/184)).
A failure while the computer is offline moves nothing: every agent would fail the same way, so the turn waits for the
network and goes out again from the top of the chain ([the network](#the-network)).

The chain is of **agents** (Claude Code → Codex → Gemini CLI). Within one login, a model whose own limit is used up
gives way to the next model of that agent (Claude Code: Fable → Opus → Sonnet, Opus → Sonnet;
[model limits](#a-models-own-limit)). Only Codync can move a conversation from one agent to another. A step can also be the same agent on another of its [login profiles](login-profiles.md) (Claude Code → Claude
Code on a second login profile), or the same login on another model (Claude Code on Opus → Claude Code on Sonnet, for a
plan that counts each model's usage apart; [one login, several models](#one-login-several-models)). A step is a login and
a model: the chain has each once. Parked sessions and a login's rest go by login, a model's rest by login and model.

Who owns what: a login's **rest** is the computer's (every bot, chat, thread and routine on it); the **chain** is the
bot's setting; where a conversation **is** on it (its head, the step it runs on, each login's parked session) is that
conversation's own, the bot's chat or one thread.

Code: `host/src/agent/fallback/` (the chain, `failed` (what rests), `jobs` (a one-shot job's way down it), `chain` (a head and the chain behind it), `login`, `reason`, `rest`,
`resend`, `network`, `carry`), `host/src/agent/bot/fallback.rs` (the actor's side; each agent's parked session in
`fallback/park.rs`), `host/src/chat/chat_model.rs` (a pick in the bot's chat), `host/src/chat/work/thread_model.rs` (a
pick in a thread), `host/src/chat/fallbacks.rs` (the bot's own tools), `codync_agent::models_chain` (each agent's
models, in the order they stand in for each other).

## Every place an agent runs

**Wherever Codync runs a bot or an agent, it runs on this chain, and the next agent gets what it needs to go on.**
There is one chain and two ways down it; nothing else starts an agent (`tools/repo-lint.mjs`, `agent-outside-fallback`).

| Where | Whose list | What the next agent gets |
|---|---|---|
| The bot's own chat: the user's messages, a report, another bot's answer, a follow-up, the watchdog's look, a call's opening | the bot's | a recap or a catch-up of the chat, and what the failed agents did in this turn ([carrying the turn over](#carrying-the-turn-over)) |
| A turn the agent began by itself, in the chat or a thread | the same | the same, asked to check what was left and report |
| A turn cut off by a host restart | the same | the same turn, past the agents it already failed on |
| A thread, a plan thread, an outside app's thread, a routine's run | the bot's, or Thread settings' ([threads](#threads)) | the task, the thread's own work and what the failed agents did |
| A side session: a conversation with another bot or thread, a member in a group chat | the bot's | a fork on the same agent, else [the handover](#a-session-that-cant-be-a-fork) |
| A workflow's step | the bot's | the step; asked again for a schema it missed, also the reply and what was wrong |
| Naming a bot, titling a call | the bot's, each agent on its cheapest model | the whole request |
| Dreaming | the agent picked for it first, then the bot's, each on the model its rule picks | the whole request |
| `/side` | the bot's | the whole question with the chat's snapshot |

The first six run through the bot's actor (`agent/bot/fallback.rs`), the last three through `fallback::jobs`
(`chat::oneshot`): a job is one prompt that already holds all there is to know, so another agent starts it from the
beginning. Both skip an agent that rests, rest one that fails by the same rule (`fallback::failed`), and leave the
others alone while the computer is offline. A job's agents:

- **Dreaming** waits only when every agent rests or, with the bot's brake for background work on, is near its limit:
  the brake is read for the agent about to run, not the first in the list.
- **No agent is freer than the first.** A background job has no tools, keeps no session and runs in the bot's sandbox
  on each of them. A side question keeps the read-only sandbox, the bot's permission mode and the ceiling its chat had
  when it was asked; an agent that can't be held so is passed over (`Unfit`), without a rest.
- **`/side` says who answered** when it wasn't the bot's own agent, on a line above the answer.
- `job_fell_back` counts them ([analytics](../reference/analytics-events.md)).

**Exceptions**, each for a reason; a new one needs its own here:

- **Compacting a chat** (the user's `/compact`, the threshold's, while idle) stays on its agent: it shortens that agent's own
  session, which no other agent has.
- **A live voice call's voice** is a provider's realtime model on a key of its own, not a bot's agent. What it hands
  to the bot is a turn like any other.
- **Reading an agent's usage, sign-in and models** asks about that one agent; another's answer would be wrong.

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
  once per turn (each model of a login once), so a list of any length ends; entries checked when saved.
- **Say who answered.** A plugin moved users to expensive models silently (#46894). → A chat line on every switch and
  on going back, the agent in use in the bot's Settings, a cost note.
- **A full context isn't a reason to switch.** All of them compact instead.
- **Let the agent finish its own recovery.** → Codync acts only on the error the agent returns. The agents retry first
  (Claude Code up to 10 times; Codex 4 requests and 5 streams, not 429s), so Codync never asks the same agent again
  in that turn. Offline is the exception ([the network](#the-network)): the turn goes to the same agent again once the
  network is back.
- **Carry the work, not just the prompt.** oh-my-openagent resent only the last message's text. → The next agent hears
  what the turn already did.

## The chain

- Per bot: its agent and model (step 0), then `fallbacks`, as many as the user likes (no limit since 2.64.3), each `{backend, loginProfile, model, modelOptions}` (a
  custom `command` is accepted on the wire, not offered in the apps). Empty by default.
- Each step appears once, the bot's own included: a login (`fallback::login`: the agent, a custom command's own, or
  `<agent>#profile-<id>` on an [login profile](login-profiles.md)) and a model (`fallback::step_key`; none, empty and
  `default` are one, the agent's default). So an agent comes again on another of its login profiles (Claude Code →
  Claude Code on a second login profile → Codex), or on the same login with another model (Claude Code on Opus →
  Claude Code on Sonnet → Codex). Making a fallback's step the bot's own drops it from the list (`fallback::tidy`; the
  apps drop a fallback on the new login unless the chain has that login more than once, then only the one on the same
  model, as `chain::behind` does).
- **Adding one** (the apps' `addChoices` and `freeStep`, the TUI's `next_step`): the editor's + offers the chain's own
  agent on its other signed-in logins first (Suggested, on the head's model), then every login there is of an
  installed agent (one without a [login](login-profiles.md) isn't offered), the ones the chain doesn't have first; a login the chain has comes with the first model of its list it
  doesn't run yet (the default last), and one that runs them all isn't offered. What counts is the chain the editor
  shows: the bot's own agent and fallbacks, or Thread settings' threads' agent and theirs. A login whose list hasn't
  come (the rows and the head's picker load their logins' lists) and that runs its default model already is shown but
  can't be picked ("Model list not loaded"), so no step is added twice for the host to drop. In a row, the models other
  steps run on its login can't be picked: the desktop dims them (tooltip *Already in this list*; one still takes the
  highlight under the pointer), the phones say so beside them, and the terminal skips them. The row's agent list
  leaves out a login whose models all run elsewhere. A host
  from before 2.64.3 refuses a fourth fallback ("a bot has at most 3 fallbacks"); the apps show that error by the form
  and keep the draft ([compatibility](../reference/compatibility.md)).
- Everything else is the bot's for every step: folder, approvals, connectors, skills, computer use, memory, fast mode
  where the step's agent has it (`fallback::effective`). Its mode too ([agent modes](marketplace.md#agent-modes)):
  the picked mode carries as is to every agent (a change of the bot's agent keeps it too), with one ranking everywhere. `auto` is each step's own Auto mode (on an
  agent without one, the mode it's in, but never one ranked freer than Auto where it has one that isn't: Gemini's
  YOLO gives way to Auto Edit), and `ask` and `approveAll` keep each step's opening mode. Any agent, the bot's own or a
  step's, that lacks any other mode runs in its stand-in
  (`Modes::stand_in`): the most permissive of its modes that is no more permissive than the bot's, the same rank
  included (Claude's `bypassPermissions` runs as Codex's Full access, Plan as its Read-only, never Auto review),
  ranked read-only and plan < ask, manual and default (Claude's Manual) < auto-edit < Auto < bypass and full access, a
  mode it can't place counting as the most permissive (never a stand-in; a bot mode it can't place gets no stand-in at
  all), with an info notice naming it. Without one, or when the agent refuses the switch, a fallback step's turn
  moves on (`modeMissing`); the bot's own agent (step 0) fails the turn instead.

- **A conversation's chain** (`fallback::chain`): its **head**, then the bot's chain behind it (its own agent first,
  then its fallbacks; with Thread settings on the threads' chain), the steps on the head's login left out, but for a login
  the chain has more than once (the user's steps from one model to another), whose steps on other models than the head's
  stay behind it. A pick of another model on a login the chain has once replaces that step. The bot's chat is
  headed by the bot's own agent. A thread is headed by what the user picked in it (`setThreadModel`, kept in its task's
  setup across restarts, a model alone being a pick of the login it runs on), else by the bot's own; **Follow the bot**
  (`setThreadModel` with `follow`) drops the pick. A thread whose head the chain doesn't have carries the whole chain
  behind it. The bot's changes, its own login, model and command included, reach every thread at once, its head kept
  (`work::bot_changed`): a thread with no pick stays on the login it runs on, the bot's new one behind it. A thread back
  from the archive takes the chain as it is then, and every thread does at host start (`work::follow`). A thread no
  actor runs whose main session is on a fallback the new chain dropped goes back to its head as a switch does: that
  agent's session isn't reopened on the head's, and its next message carries the conversation (`work::hand_off_lost`).

## When the bot moves on (`fallback::reason`)

Read from the ACP answer: the JSON-RPC code, the adapter's category (Claude's `data.errorKind`; Codync's Codex
adapter passes the turn's `codexErrorInfo` on as `data.errorKind`, in snake case: `usage_limit_exceeded`; Mistral Vibe's exhausted allowance, read as the same), the
host's own `Failure`:

| Reason | How Codync knows | Rest |
|---|---|---|
| `usageLimit` | Claude: `rate_limit`/`billing_error` with the Agent SDK's usage-limit text ("You've hit your…"). Codex: `usageLimitExceeded`. Antigravity: a `.par` refusal opening with a quota notice, or an `agy acp` `end_turn`/`refusal` right after its `"\n⚠ <quota>\n"` chunk (`acp::refusal`). Mistral Vibe: the message "Vibe budget exhausted.", or code -31001 with `data.reason: "usage_limit"` (a plain -31001 rate limit doesn't move the bot on; [mistral-vibe](../upstream-agents/mistral-vibe.md)) | Until the `Resets in …` duration on the error (`fallback::reason::resets_at`) or the reset the agent's `usage` windows report at 100%; unknown: 1 h |
| `outOfCredits` | Claude `billing_error`, `account_on_hold` | 6 h |
| `rateLimited`, `overloaded` | Claude `rate_limit`, `overloaded`, `server_error`; Codex `rateLimitExceeded`, `serverOverloaded` (its `codexErrorInfo`, as `rate_limit_exceeded` and `server_overloaded`); pi's error starting with HTTP 429 or 5xx ([pi-acp](../upstream-agents/pi-acp.md)) | 1, 5, 25, then 60 min for failures in a row |
| `signedOut` | ACP `-32000`, `authentication_failed`, CodeBuddy's `auth` category | Until it's signed in, looking again after 1 h; an agent Codync can't sign in to (no sign-in card): 10 min. The chat of each bot that moves past it gets the agent's sign-in card (holding no message: the fallback answers it), and signing in there brings the bot back |
| `providerAuth` | On OpenCode, ACP `-32000` to a prompt while the session's model is another provider's (`gateway/glm`, not `opencode/…` or `opencode-go/…`): that provider refused its key or the model ([opencode](../upstream-agents/opencode.md), `acp::provider_auth`) | The model alone, 10 min, or until the user gives the agent a key or signs in to it again (`fallback::given_keys`; a check that finds it signed in doesn't count). No sign-in card: signing in to OpenCode doesn't change another provider's key. With no other agent to try, the failure names the provider and the model |
| `notStarting` | `FailureKind::NotSetUp`, `Timeout`, `Exited` | 5 min |
| `modelMissing` | `model_not_found`, the agent refusing the step's model with an error answer (`FailureKind::NoModel`; a request that timed out or whose agent quit is `notStarting`), or one of that model's options (`StartKind::OptionRefused`) | None: it's the bot's setup, not the agent's. The bot skips that step until its settings change. On the bot's own agent and model, a model the agent refuses and no longer lists gives way to the agent's default instead, the bot's stored model cleared and the chat told (`agent/bot/model_refused.rs`, 2.65.0) |
| `modeMissing` | A fallback step lacks the bot's mode and any no more permissive than it, or refuses the switch (`FailureKind::ModeMissing`) | None, the same as `modelMissing` |

Stop, refusal, output or step limits, a routine's time limit, compactions and uncategorized internal errors don't move
on, and neither does any failure while the computer is offline ([the network](#the-network)).

CodeBuddy's CLI (CodeBuddy Code, WorkBuddy) answers a failed prompt as a refusal with the error in
`_meta["codebuddy.ai/errorMessage"]`: that one counts as the error it holds (`acp::codebuddy::prompt_result`), so a
signed-out WorkBuddy moves on. A refusal whose streamed text opens with a quota notice (Antigravity's
`Usage Limit Reached`, or another phrase in `acp::refusal`) counts as `usageLimit` in a bot's turn, and one that
opens with a rate-limit notice (`Too many requests`) as `rateLimited`: the agent rests and the next one carries on. On
`agy acp`, which ends quota stops with `stopReason: end_turn` after streaming a single `"\n⚠ <limit>\n"` chunk (at turn
start or mid-turn), the actor holds that chunk in `pending_limit_notice` (also persisted in `Kept` across host
handovers) until either further content arrives—when it is flushed verbatim as ordinary reply text—or the turn ends on
`end_turn`/`refusal`, when `acp::refusal::end_turn_limit_result` turns it into `usageLimit` or `rateLimited` without
leaking the warning into the chat or takeover notes, and `fallback::reason::resets_at` reads any `Resets in …` wait from
the message. A one-shot job (`chat::oneshot`: naming, titles, dreaming, side questions) reads the notice the same way and
goes to its next agent instead of returning it as its reply. A refusal or reply that only mentions or quotes a limit in ordinary text
stays as is.

### The network

No agent says "offline": Claude's adapter answers a refused or unreachable API as `-32603` "API Error: Connection
refused … (ECONNREFUSED)" with `errorKind: server_error` (an overload), and an agent that can't reach its sign-in
server may say it's signed out. So before a failure moves on, the actor checks the network (`fallback::network`,
`went_offline`): a TCP connection to `api.anthropic.com`, `chatgpt.com` or `1.1.1.1` on 443 (or to the proxy the agents go through, as `codync_agent::proxy::addresses` reads it:
`HTTPS_PROXY`/`ALL_PROXY`, else the system proxy of macOS or Windows; a proxy set only in a bot's command or login profile isn't seen), 3 s each, any one answering being online; `CODYNC_NET_PROBE` (`host:port,…`) replaces them
(the test hosts point it at their own port, `fallback_network_e2e` at a closed one). It's skipped for what only the
agent's account explains (a usage limit, credits, a rate limit, a missing model or mode) and for a failure that doesn't
move on (no `Reason`): only an overload, a sign-in or a start failure may be the network's (`Reason::may_be_network`). Offline:

- The chain stays where it is, nothing rests and no agent is marked tried, and no sign-in card is posted.
- The failure notice says "This computer is offline, so no other agent was tried. Your messages go out again once it's
  back online." with no `resend` (there is no time to show), and the turn waits (`fallback::resend::for_network`, `kv`
  `fallback.resend.<bot>` with `since`, when the outage was found; armed again after a host restart).
  A thread's task waits with it, reading working, not needs you (`Held::Network`, activity "Waiting for the network to come back", no push); stopping the task
  lets the wait go. *Resend when the limit resets* doesn't govern it: a turn that failed offline always waits.
- Every 5 s it looks again; once online, the rests the outage caused end (`rest::end_outage`: an overload or a start
  failure from 30 min before it was found on), and the messages go out again from the top of the chain, so the
  conversation is back on its head. `network_wait {outcome: waiting | resent | cancelled}`.

**Rests** (`fallback::rest`, `kv` `rest.<login>`: the agent, a custom command's own, or the agent on a
[login profile](login-profiles.md), `<agent>#profile-<id>`) are the computer's: once one
bot finds Claude Code out of usage, every bot on that login skips it until it resets. Each login rests by itself: a usage
limit or sign-out on a login profile leaves the computer's own login, and the bots on it, alone, and the other way
round. A login's usage limit rests until any `Resets in …` wait the error itself named (`fallback::reason::resets_at`), else the reset its own windows give ([usage limits](usage-limits.md#login-profiles)), or for an hour at a time while it has no reading (an API key, an account of an agent whose accounts aren't read). A rest ends at its time, when any turn on that agent ends normally, or with Switch back.
A signed-out rest also ends when the agent is signed in (`agent_sign_in::signed_in`: the card, Extensions, a turn of it
finishing, a re-check), on that login: the computer's own (with the custom commands of the agent), or the one login
profile; a usage rest stays.
Usage windows time a usage limit's rest. They never skip an agent on their own (extra usage can go past 100%), with
one exception: going **back** to a login whose rest has ended (`rest::returning`), its windows are read first, and one
still used up rests until its reset instead. Going back is noted (`kv` `back.<login>`): failing again within 10 minutes
of it rests twice as long as the rest before (at most 7 days, `rest.flapped`, `fallback_flapped`), so a conversation
doesn't swing between two agents. A minute's tick tells the apps when a rest ended (`fallback::watch_rests`), which marks
a conversation on a fallback whose head is back (`headBack`): it doesn't move until its next turn.

### A model's own limit

Claude Code's plans have a weekly limit per model on top of the login's (`seven_day_fable`, `seven_day_opus`,
`seven_day_sonnet`). When a turn hits its usage limit and its model's own window is the one used up (the login's other
windows aren't, `models_chain::model_limited`), that model rests on that login (`kv` `rest_model.<login>.<model>`, until
that window resets) and the same login goes on with the agent's next model that isn't resting (`Family::next`:
Fable → Opus → Sonnet, Opus → Sonnet; `default` counts as Opus; other agents' limits aren't per model). The chat says
"Fable reached its weekly limit; Opus carries on (resets in 2 d)." (`modelFallback` on the notice), the agent starts
again on that model, and `agentStep` names it, also on the bot's own login. Its own model comes back once that rest
ends, at a turn's start; Switch back ends it now. A settings change that leaves the step's own model as it was keeps
the model it moved to. `resting` lists such a rest with its `model`. Only the login's own windows, and the window of the
model a step would run, time the login's rest (`rest::reset_time`): another model's weekly limit never holds the whole
login back, nor stretches its rest when the usage is read again. With another step of the chain on that login, the
chain says what comes next instead of `Family::next` (`fallback::model_for`).

### One login, several models

The user can put one login in the chain more than once, each on another model (Claude Code on Opus, then on Sonnet,
on the same account). Which failure moves to the next model on that login, and which past the whole login
(`Actor::model_scoped`):

| Failure | Scope |
|---|---|
| `signedOut`, `outOfCredits`, `notStarting`, `modeMissing` | The login: every step on it is passed over, and the login rests |
| `modelMissing` | That step alone, skipped without a rest |
| `providerAuth` | The model: the login stays signed in, and bots on its other providers go on |
| `usageLimit`, `rateLimited`, `overloaded` | The model, when the login's usage reading says so (Claude Code: that model's own window used up, the login's not); the login, when the login's own window is used up. When the reading says neither (no reading, or an agent that counts no window per model), the model while the chain has another step on this login that isn't resting or tried this turn, as some providers count usage per model; a limit of the whole login then fails there too and rests the login |

A model's rest is kept as `rest_model.<login>.<model>` (`rest::record_model`, the same waits as a login's: until the
reset, a backoff for a rate limit; `rest::model_key`: Claude Code's family, else the model's id), and a step rests
while its login or the model it runs does (`fallback::step_rest`): `first_step`, the earliest-back step, the failure
note, the resend and the thread rows all read it. A turn passes over a model-scoped failure by its step key
(`relay.tried` holds `login` or `login\nmodel`), so the next step on the same login is still free. When a limit rests the whole login while the chain has another step on it (the login's own window and the model's both used up), the login rests until its own windows reset and the model's own used-up window rests that model apart (`Actor::rest_failed`), so the next model there comes back as soon as the login does.

Moving between two steps on the same login is a change of model, not of agent: the session stays. The agent is
stopped and reopens the same session (`session/load` or `session/resume`) on the new model (`select_model` sets it with
`session/set_config_option` or `session/set_model`); the handoff owed is a `Change::Model` with `resume`, told as a
recap only when the agent can't reopen it (`Actor::change_model`). The divider names both models on that login
("Claude Code · Opus → Claude Code · Sonnet (Usage limit)"), and `agentStep` names the step by its place (`step`) and model. Going back up the chain
is the same move the other way. Rests, `headBack` and the network rules are unchanged: a turn starts from the top,
and the head is back once neither its login nor its own model rests (`fallback::head_rest`, on the wire as
`agentStep.headRest`).

## Carrying the turn over

When a turn fails with a reason, the actor (`Actor::fall_back`) records the rest and, if an agent is left, starts the
same turn again on the first step, in order, that this turn hasn't tried and that isn't resting. The
turn keeps its number, messages, routine run, room turn or bot request; permission cards still open expire.

- **Across a host restart.** The running turn is kept (`kv` `fallback.tried.<bot>`: its messages, their words and the
  agents it failed on) until it ends, so a turn the next host takes over, or resumes after a crash, moves on as before.
  What the agents before the restart had done is not kept: the takeover summary of a resumed turn covers what happened
  since. A turn that waits to go out again (for a limit's reset or the network) is not resumed too: the write that keeps
  it also clears its running turn's row (`Inflight`), before its notice shows, so a host killed there sends it once.
- **A turn the agent began by itself** (about work it left in the background) has no prompt of its own: when it
  fails with a reason, in a thread or in the bot's chat, the next agent is asked to check what was left and report (in
  the chat it may answer `(pass)`). It stays the same turn, held to what held it. Codync's Claude adapter puts the reason on
  that turn's end (`error` on `async_task_state_update`, as a prompt's error answer).
- **Sessions per agent.** `bots.session_id` is always the session of the agent the bot is on. Moving to another agent
  parks it (`kv` `fallback.session.<bot>.<agent>`) and resumes that agent's own parked session, if any. `newSession`
  clears them all, and no agent is told what was said before it (`kv` `fallback.fresh.<bot>`); changing a step's agent
  or model forgets its login's parked session, unless another step on that login is still in the chain as it was (one
  login's steps share its session, `Actor::forget_changed`).
- **What the next agent hears**, before the turn's messages (`fallback::carry`), decided once its session is up. Only
  the user's messages and the bot's replies count:
  - a new session (also when its parked session won't load): a recap of the chat (the last summary of the session it
    takes over from, the latest messages, the open plan, the ledger below, a `search_history` bookmark), sized to
    the agent's window once that is known; also on a thread's first turn, with no messages yet, when there is a
    summary, an open plan or a ledger to tell;
  - a session it had: a catch-up of what was said since it left, with the ledger of what the other agents did
    meanwhile (an agent that never started keeps its mark);
  - and when agents failed this turn: who stopped last and why, then what each failed agent did, as a summary read by
    rule from its calls (`carry::turn_work`): the files it changed, its commands each on one line (cut at 160 bytes,
    repeats counted "(×3)", failed and unfinished first, with Claude Code's own description of a command), its other
    actions (the files it only read just when it did nothing else, never its bookkeeping), the messages it sent, and
    its last three progress notes (never a usage-limit notice the agent streamed as text), with "check what's
    already done before you redo any step". It follows a handoff the user approved, which waits for the next turn if
    this one can't start at all.
  - In a thread, a recap that carried the conversation stands for the thread's own picked-up work (`work::picked_up`,
    `work::went_on`), so the task, its report and the message aren't told twice; a retried turn doesn't note the
    user's message in its task again.
- **A switch the user makes** (the bot's agent or login profile changed in its settings, `agent/bot/fallback/handoff.rs`):
  the main session is left as on a move down the chain (`owe_recap`), so the next main-chat message carries a recap.
  A bot with a session posts an `agentSwitch` line in its own chat with `manual: true`, `state: "pending"` and
  `fromName`/`toName` ("Context handoff pending: Claude Code → Codex (Work)"); the apps draw it as a divider with each
  agent's logo, the TUI as a `⇄` line. A second switch before that message moves the same line on (back to where it
  came from, it names the login just left). Once the prompt carrying the recap is out, `state` is `handedOff`
  ("Context handed off", with `carried`); after `newSession`, or with nothing to tell, `switched` ("Switched"). A
  turn that fails before that keeps it owed, and an agent's `/command` first leaves it for the next message. What is owed is kept in `kv`
  `fallback.handoff.<bot>`, so a host restart in between still carries it.
  A move to another folder (the chat only, not a thread) or a switch of model on the same login, a bot's or a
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
  answer: Claude Code reached its usage limit (resets in 2 h); Codex …"). When every agent that rests, but for a
  sign-in, does so for a limit (usage, rate, overload) and **Resend when the limit resets** is on (the computer's setting,
  `setAutoResend`, on by default), they wait for the earliest of those rests to end and go out again by themselves
  (`fallback::resend`, `kv` `fallback.resend.<bot>`, armed again after a host restart): the notice carries `resend:
  {at, state}` ("Will resend at 3:00 PM", with Cancel → `cancelResend`; `sent`, `cancelled` after), and a thread's task
  waits, needing the user (its row's `wait: {kind: "limitReset", at}`), until then or until Cancel or Stop ends it
  (stopping the task lets the resend go; one whose task ended by then doesn't go out). A turn a thread's agent
  began by itself waits too, the host's request to go on with it in place of messages (`Turn::own_turn`); one the host
  started in the bot's chat (a report, a follow-up), or its agent began there, doesn't: those move down the chain, but
  with no agent left they end as failed. A later turn of the same chat that waits too takes in the
  earlier one's messages, sent first, and every notice of them follows the one resend. A
  rewind withdraws the messages it takes back (`resend::withdraw`): the resend is let go when none of its messages (or,
  for a wait for a time, none of its notices) remain, and goes out without the removed ones otherwise. No push.
  Only otherwise do the turn's messages wait on the sign-in card of the first agent it left signed out (the last one's
  when none), going out again once that agent is signed in: credits or an agent that won't start need the user too.
  The same goes for a turn that moved down the chain and stopped on an agent that needs a sign-in with no category to
  move on for (an agent that won't start signed out): when an agent above it rests for a limit, the card holds nothing
  (`back_to_top`, `go_back_to_top_when_ready`) and the turn waits for that agent instead, so a fallback the user never signed
  in to is never the end of the road while the head comes back by itself. A routine run's 1/5/15-minute
  retries still follow. A bot without fallbacks whose agent ran out of usage, was rate limited or overloaded gets
  `addFallback` on the notice. A turn that starts with every agent resting starts on the one that recovers first, not
  the bot's own. The agents a turn failed on are kept with the running turn (`kv` `fallback.tried.<bot>`, see
  *Across a host restart* above) only while it runs, so the same messages sent again after a host restart cut the turn
  off don't try them again; any end of the turn lets them go, so a
  resend or a sign-in that sends them again starts from the top of the chain.
- **Going back.** Each turn starts from the top of the conversation's chain on the first step that isn't resting, so it
  goes back to its head on its first turn after the reset (its usage read again first), never mid-turn and never while
  idle (the apps only mark the head as back); after signing in to a signed-out agent, on its next message. **Switch
  back** (`switchBack {botId}`, or `{botId, taskId}` for a thread) ends the head's rest (its model's too) and moves an
  idle conversation now. A **pick** in the message box heads the chain: in a thread, `setThreadModel` (that thread
  only); in the bot's chat, `setChatModel`, which makes it the bot's own agent, login and model with the agent it ran on
  first among its fallbacks (nothing the user set up is dropped). A picked agent that the chain runs on a command of the
  user's runs on that command, in either place, not on the computer's own CLI of it. Either way a picked login that rests stops resting and
  an idle conversation moves to it now (`agent_returned {trigger: manual}`; a return at a turn's start is `auto`).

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

## A session that can't be a fork

A thread, a side session and a bot's chat in a group open as a fork of their home's session (the bot's chat, or the
thread's own), on any step of the chain as long as both run the same agent on the same login (a thread also the same
model). When that can't be (another agent or login, an agent without `session/fork`, a refused fork), the new session
is told its home's chat the way a bot's next agent is: the same recap (`fallback/home.rs`, `Change::Chat`), read from the
home's chat as it is then, with

- the last summary, the latest messages, the open plan and the ledger, the calls of a turn that still runs there
  included, and that turn's last progress note;
- a `search_history` bookmark when its home is the bot's chat (a thread's side session can't read the thread's chat);
- the words that this is its own chat, which goes on elsewhere, and is its to answer from.

**What it costs.** The same as any recap: a tenth of the agent's window and at most 20,000 tokens, once for each such
session; the latest 12 messages when no window is known. Half of that when the chat's own recap goes too (a thread that
moved down the chain in the middle of its work). A fork reads the chat's whole context, most of it from the prompt cache.
`handoff_carried` counts them as `kind: chat`.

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

A bot's [threads](work.md#fallbacks-and-sign-in) run the same chain (with [Thread settings](work.md#thread-settings) on, their
own, which starts at the threads' agent) behind their own head ([the chain](#the-chain)), and get a change to it at
once. Each thread is on the chain by itself: the bot's chat on a fallback leaves a thread alone, and each looks at the
rests when its own turn starts. Their sign-in cards and offers to add a fallback go to the bot's chat, marked as the task's; a task whose
agents can't take its turn until the user signs in waits for that (needs you) instead of failing, and goes on in
the same thread once they have.

## Apps

iPhone, Android, desktop and terminal show the same things, in the interface language (the banner is a catalog
phrase with `{to}`, `{own}` and `{time}` slots, translated before the names go in so a login profile named "Work while
traveling" stays whole; a rest line holds only a time, so the apps translate the filled line through the catalog's
`{time}` templates, and the terminal fills its phrase the way it fills the banner):

- **Settings → Agent card** (the Settings page of the bot's details): while on a fallback, a first row worded as the
  whole sentence the message box's status row reads on hover, "Using Codex: Claude Code reached its usage limit, resets 3:00 PM" (only a usage limit gives
  a reset time: another rest names its reason as the chat does, "Using Codex while Claude Code is signed out", none says
  "… can't answer", and once its own agent rests no more, "Claude Code has recovered; your next message goes back to
  it") with **Switch back** (a login on a login profile goes by it, "Claude Code (Work)", and when both are one agent so does the
  computer's own, "Claude Code (Default login profile)"); under Model and Fast mode, **Fallbacks** with an info button and
  **+** (adds a step at the end on another installed agent, on a login the chain doesn't have yet where it has one,
  signed in, and its default model, open on its pickers; when the bot's own agent has other signed-in logins, **+**
  offers them first, labelled **Suggested**, with an ⓘ: another login of the same agent picks up the same session, so
  nothing of the conversation is lost; on the desktop and iPhone **+** also offers the bot's own login again, on its
  default model and open on its pickers, for another model on it, unless the chain has that login on that model already
  (**+** never offers a step the chain has); on Android and in the terminal that step comes from
  the row's agent picker or `a`/`c`); a row per fallback, edited in place with the same picker as the bot's own agent:
  its number, the "Agent · Model" summary ("Agent (login profile) · Model" on one) that opens on the Agent and Model
  pickers and, for an agent with login profiles, a Login profile picker (every agent and signed-in login, the bot's own
  included: a login the chain has comes again on another model, and saving drops a step that repeats another's login
  and model; the step's own login stays offered even when it has signed out since; another agent starts on its first
  login the chain doesn't have, else its first, on its default model, and the step's own agent picked again brings back
  its model, options and login), "Usage resets 3:00 PM" / "Resting until 3:00 PM" while resting, an **In use** chip (by
  the step's login and model, `agentStep.agent`/`loginProfile`/`model` against the row's, so it goes with the step
  when the rows move and two models of one login aren't both in use), and a trash button (Remove). With two or more,
  a row is dragged into another place: touched and held (0.35 s on the iPhone, a `UILongPressGestureRecognizer` that
  runs beside the row's buttons, which are turned off while it holds so the release taps none of them, and the sheet
  doesn't swipe away while a row is held; the system long-press time on Android, after which the drag
  takes every touch), or pressed and moved 4 px on the desktop (`pointerDrag`, Escape puts it back), where the focused
  row also moves with Alt+↑/↓; VoiceOver and TalkBack offer Move up / Move down, and the caption ends with "Touch and
  hold to reorder." ("Drag to reorder." on the desktop). Each row keeps an id of its own in the form while it moves (a
  step has none); when the number of fallbacks changes elsewhere (another device's save) while a row is held, the rows
  start afresh and that drag ends without reordering (Android cancels it the same way); a trash, drag or Move up / Move
  down that lands before the rows have caught up with the changed steps does nothing (`FallbackRowOrder`). `fallback_reordered` (`via`) reports each new order; "No fallbacks yet."; a caption; and the "Let the bot change its fallbacks" switch. Then, from
  a host that has it, the **Thread settings** switch; while it's on, **Threads' agent** (the threads' agent, model and
  login, picked in place like the bot's own, with its rest line, and the chat agent card's footer: the threads' own
  Permissions, Standard / Fast and Summarize long chats, [Thread settings](work.md#thread-settings)) and **Threads' fallbacks** (rows as above, with no
  **In use** chip, its caption naming the threads' agent). No sheet opens: every change goes into the form, which saves
  like the rest of it. The bot's own Agent row says when it resets.
- **Chat**: the same divider as a manual handoff, with each agent's logo and name ("Claude Code → Codex
  (Usage limit · Resets Tue 3:00 PM)"). A return reads "Switched back". The terminal uses ↪ and the names.
  Each phone keeps the logo with its name and wraps long labels. Older notices without display names keep the
  host sentence so the login and model survive. The divider appears only once that agent has its session
  (`tell_moved` in `start_turn`): a start that fails posts none and moves on again, or ends in the failure notice, and
  the next line names the agent the turn first left; why it left that agent is read as the step is picked (its rest,
  `Actor::resting`), so a rest that ends while the next agent starts still gives the line its reason and reset time; it unfolds to what the agent was told (past 8,000 bytes,
  its start and its end: the messages in the middle are in the chat). Moving past a
  signed-out agent also posts its sign-in card (`connectionRequest` kind `agent`), whose Sign in opens the agent's
  sign-in sheet. A failure with
  `addFallback` offers **Add a fallback**, which opens the bot's Settings at the Agent card.
- **Message box**: the model chip of the bot's chat (`agentStep`) and of a thread (its row's `model`, `loginProfile`,
  `fallback`) shows the agent actually running, its logo, login and model, with ↪ while on a fallback and a small
  **Recovered** dot when its head is back (`headBack`). Its panel opens, on a fallback or a thread's own pick, with a
  one-line status row: the login it stands in for as the rail draws it (its agent's logo and login
  badge, dimmed until it is back), why in a word or two and its reset ("Usage limit · Resets 3:00 PM", "Signed out",
  "Can't answer", "Recovered · Your next message goes back to it"; on another model of the same login led by the
  head's model, "opus · Usage limit · …"; the head's rest read from `agentStep.headRest`; the text gives way, its time
  first), and **Switch back**, plus **Follow the bot** on a thread with a pick of its own and **Use the bot's settings**
  on one with settings of its own; buttons that don't fit beside a few words of the text move under it, never cut off. The whole sentence ("Using
  Codex: Claude Code reached its usage limit, resets 3:00 PM") is the row's tooltip and accessibility label, so the
  login's name and email are never spelled out in the row. The terminal UI keeps the sentence: it has no rail or logos
  to stand for the login; its logins show "Resets 3:00 PM" while resting. A pick heads the chain ([going back](#carrying-the-turn-over)).
  On a fallback the bot's chat panel shows its Permissions, Fast mode and Summarize long chats as they are, not as
  choices, with "The bot's own settings, which its fallbacks follow. Change them in Settings." under them: they are
  the bot's, which every step follows (the mode as each step's closest, Fast mode where the step's agent has it), so
  the panel and terminal header name the mode on the running agent. The host reports it as `runningMode`
  (a thread's `permissions.mode`), separate from the saved `mode`. A matching session takes precedence over
  a cached list. Codync's Approve automatically remains visible while the host auto-approves the agent's
  requests. An unrecognized id in a native catalog selects no preset and shows “Not available”.
- **Threads list**: ↪ on a row whose thread runs on a fallback, and **Switch back** in its menu.
- **Resend when the limit resets**: a switch per computer (Settings → Computers on the desktop, Manage computers on
  the phones, the command palette in the terminal), on by default.
- **Terminal**: the bot form's Fallbacks field (←→ pick, space adds the next step (the bot's own agent on a login the
  chain doesn't have, then another agent on one, else the bot's own login again) or cycles a fallback's model,
  `a` changes its agent, `c` changes its login (the bot's own included: another model on it), `[`/`]` move, `x` removes) and "Bot edits" (whether the bot may change them),
  then Thread settings (←→ or space turns it on or off), Threads' agent (←→ its agent, space its model, `c` its login profile), Threads' Fast mode, Threads' summarize and Threads' permissions (the chat's fields' keys, from a host with `hello.threadOptions`) and
  Threads' fallbacks (the Fallbacks field's keys); while the bot is on a fallback the Settings page says which agent is in use, in the Agent card's words ("Using Codex: Claude Code reached its usage limit, resets 15:00", "Using Codex while Claude Code is signed out", "Claude Code has recovered; your next message goes back to it"),
  and `b` on its Agent field switches back; the chat and thread page headers say the same after ↪ ("↪ Using Codex: Claude
  Code reached its usage limit, resets 15:00", the recovered line as it is), a thread on a fallback has ↪ after its title
  in the work lists, and `b` there switches back, `F` on a thread page follows the bot, `s` (chat) or `X` (thread) cancels a waiting
  resend; in the chat `↪` lines, and `⇄` for a switch the user made, unfold with `o`, and `A` on a picked failure opens that bot's Fallbacks field
  (in a group, the member whose agent failed).

## Wire

All additive (no `minApp` change):

- Bot: `fallbacks` (each `{backend, loginProfile, model, modelOptions}`), `selfFallbacks` (settings;
  `createBot`/`updateBot`); `agentStep: {step, agent, loginProfile, model, since, reason, headRest?: {until, reason} |
  null} | null` and `resting: [{agent, loginProfile, until, reason, model?}]` (agent bots only; a model rest's `model` is
  Claude Code's family or the model's id). A thread's `fallback.head` has its `model` too. `loginProfile` is a [login profile](login-profiles.md)'s id,
  `null` for the computer's own login.
- A fallback's `loginProfile` is always sent by the apps, `null` for none. A step that comes without the key (a
  bot's own tools name each step's agent alone) keeps its saved login profile, the n-th step of an agent taking the
  n-th saved one's (`hub::patch`), so such a list never clears one.
- Bot `agentStep` also has `modelOptions` and `headBack`; `resting[]` entries a `model` for a model's own rest.
- Work row: `pinned` (a pick of its own heads its chain), `fallback: {step, agent, loginProfile, model, head: {agent,
  loginProfile}, headRest: {until, reason} | null, headBack}` while on a fallback step, `wait: {kind: "limitReset", at}`.
- Methods: `switchBack {botId, taskId?}`, `setChatModel {botId, backend, loginProfile?, model}` (`hello.chatModel`),
  `setThreadModel {botId, taskId, follow: true}` (`hello.threadFollow`), `cancelResend {botId, taskId?}`,
  `setAutoResend {enabled}` (`hello.autoResend`, event `autoResend`).
- Notices: `agentSwitch: {from, to, fromName, toName, label, back, reason, resetsAt, carried}`; failure notices' `addFallback: true` and
  `resend: {at, state}`; `modelFallback: {agent, from, to, resetsAt}` (a weekly limit only).
  Automatic moves include the short translation key in `label`, including moves between models on one login.
  Only usage limits show the reset time. Manual moves use `state` instead.
- Analytics: `agent_fell_back {agent, reason, done_bytes}`; `chat_model_picked {agent, onFallback, onCommand}`; `agent_returned {agent,
  trigger}`; `fallback_flapped {agent, reason}`; `fallback_reason_missing {agent}`; `thread_fallbacks_stale {agent}`; `model_fell_back {agent, from, to}`; `network_wait {outcome: waiting | resent | cancelled, agent, reason, restsEnded}`; `resend {outcome: scheduled | sent |
  cancelled | resumed_too, pastSignIn}`; `setting_changed {setting: auto_resend}`; `thread_model_switched` with `onFallback` and `follow`; `handoff_carried {agent, kind, bytes, window_known}` for each recap (`kind: move` after a move to another folder, `model` after a switch of model)
  or catch-up (`window_known`: a recap sized to the agent's window); `turn_finished` once per agent the turn ran on.
  Both carry `loginProfile: true` when a login profile is involved (the step left or the one taking over; never
  which), which tells a move to another login profile of the same agent from one to another agent.
