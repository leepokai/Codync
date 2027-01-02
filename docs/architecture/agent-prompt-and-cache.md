# Agent prompt and cache

How what Codync tells an agent reaches the model, why the prompt cache decides where it goes, and the design the
maintainer approved on 2026-12-20 for keeping a long-lived bot both current and cheap: the warm patch, the rebase and
the one condition that runs it. Each decision comes with its reason and a worked example. How each change to a bot
reaches its session is in [changes in a session](../features/context-and-memory/changes-in-a-session.md), why it was decided in
[warm patch and rebase](../archive/cold-rebase.md); the idle stop and the measurements behind it in [idle stop and the prompt cache](../plans/idle-and-prompt-cache.md).

## 1. How a turn reaches the model

Every model call an agent makes sends three things, in this order:

1. **tools**: the definitions of every tool the model may call (the agent's own, and those of the MCP servers it runs);
2. **system**: the system prompt (the agent's own, plus whatever it was asked to add);
3. **messages**: the conversation so far, ending with the newest message.

The provider's prompt cache is a **prefix match** read from the front: tools, then system, then messages. A request
whose first N tokens match what an earlier request wrote reads those N tokens from the cache; everything after the
first difference is written again.

**Why a change to tools or system breaks it:** they sit in front of the whole conversation. Change one tool
description or one sentence of the system prompt and nothing after it matches, so the entire conversation behind it
is written again. A change at the end of messages (a new message) costs only itself.

**What the cache costs** on Anthropic, as multiples of a model's normal input price
([pricing](https://platform.claude.com/docs/en/about-claude/pricing#prompt-caching), checked 2026-12-23). A write
costs 1.25× on a five-minute cache and 2× on a one-hour one, on every model; what a read costs depends on the model:

| Models | Cache read |
|---|---|
| Claude Opus and Sonnet 5.5 and 5.6 | 0.05× |
| Claude Fable and Mythos 5.1 and 5.2 | 0.025× |
| Every other Claude model, Haiku 5.5 included | 0.1× |

The examples on this page use 0.05× and the five-minute 1.25×.

**Example.** A bot's conversation is 100k tokens.

| What changed before the next turn | Read from cache | Written | Cost in input-token units |
|---|---|---|---|
| Nothing; the user sends a short message | 100k × 0.05 | ~0.5k × 1.25 | ≈ 5.6k |
| One line appended to the new message (a [warm patch](#5-warm-patch)) | 100k × 0.05 | ~0.6k × 1.25 | ≈ 5.8k |
| One tool added upfront, or one sentence of the system prompt changed | ~0 | 100k × 1.25 | ≈ 125k |

So a change in front costs about twenty times a normal turn (about forty where a read is 0.025×, twelve where it is
0.1×). Everything below follows from keeping tools and system byte for byte the same while the cache is warm.

## 2. Where Codync's instructions live, per agent

Codync's instructions (who the bot is, how to work in Codync, its skills and memory index: `<agent_profile>`,
`<codync_instructions>`, `<bot_skills>`, `<bot_memory>`, [prompt format](prompt-format.md)) are rendered once per
session and frozen ([context and memory](../features/context-and-memory.md)). Where they land depends on the agent
(`Instructions` in `host/src/agent/bot/mod.rs`):

- **Claude Code**: appended to its own system prompt (`--append-system-prompt-file`, through Codync's
  adapter's `_meta.systemPrompt.append`). *Why append, not `--system-prompt`:* `--system-prompt` replaces Claude Code's own
  prompt (its tool rules, its environment), which the agent needs. A resumed Claude Code session keeps the system
  prompt it recorded on its first request until a compaction or a new conversation
  ([prompt caching](https://code.claude.com/docs/en/prompt-caching)); that is why a new prompt reaches it only through
  a compaction, which the [rebase](#6-the-rebase) runs.
- **Codex**: Codex's app-server takes `developerInstructions` when a thread starts or resumes, and on a resume sends
  the model only what differs. Codync's Codex adapter doesn't pass them, so Codex bots get the first-message route
  below. The rebase keeps it so: moving every live Codex session onto `developerInstructions` would change where
  their instructions live mid-conversation, and the replacing `<bot_profile>` after each rebase already carries the
  latest ones.
- **An ACP agent advertising `sessionCapabilities.systemPrompt`**: `systemPrompt` on `session/new` and `session/load`.
- **Every other ACP agent**: ACP has no standard system-prompt field (`session/new` takes only `cwd` and
  `mcpServers`), so the instructions go in as the first user message, inside `<bot_profile>`, and again after any
  compaction, marked as replacing the earlier one. A few agents have private extensions for a system prompt (goose,
  Junie, Qwen Code, pi, as the maintainer noted); Codync uses one only where the agent advertises it.

**Example.** A Claude bot named Reporter: its 6k of Codync instructions sit at the end of Claude Code's system
prompt, cached with it. A Gemini bot named Reporter: the same 6k open its first user message, `<bot_profile>…`,
cached as the start of messages.

## 3. ACP, as Codync uses it

Codync talks to every agent over the [Agent Client Protocol](https://agentclientprotocol.com) (Claude Code and Codex
through Codync's own adapters on their native protocols, [native adapters](native-adapters.md)):

- `initialize`: what the agent can do (load, resume, system prompt, its name and version).
- `session/new`: a new session in a folder with a set of MCP servers.
- `session/prompt`, answered by a stream of `session/update` (text, tool calls, plans, usage) until the turn ends.
- `session/request_permission`: the agent asks before a tool runs; Codync shows the card or answers by the bot's
  permission level.
- `session/cancel`: stop the turn.
- **Reopening** a session the agent isn't holding (after the idle stop, a restart): `session/load` replays the whole
  history to the client as updates; `session/resume` reopens it without the replay. For the model and the cache they
  are the same: the agent's own stored history is what the next request sends. Codync keeps its own transcript and
  drops the replay anyway (`drop_replay`), so it **prefers `session/resume`** where an agent has both.

**Who remembers what.** Codync sends the agent only the next prompt, never the transcript. The agent's own history
is the model's memory; Codync's transcript (SQLite `entries`) is what the apps display. The two can differ (the
agent compacted, Codync didn't), and that is fine.

**Example.** The user's third message reaches a Gemini bot as one `session/prompt` with that message alone; Gemini
sends the model its stored history of the first two turns plus the new message.

## 4. Tools: upfront or deferred

- **Upfront** agents send every tool definition in every request. A tool added or removed changes the front of the
  request and breaks the cache ([section 1](#1-how-a-turn-reaches-the-model)).
- **Deferred** agents (Claude Code always, Codex where its model supports `tool_search`) send a tool-search tool and
  load an MCP tool's definition only when the model searches for it. Adding a server leaves the front alone.
- **`alwaysLoad`**: a few Codync tools the bot needs on every turn (the memory tools, the team tools) carry
  `_meta {"anthropic/alwaysLoad": true}`, so Claude Code sends them upfront instead of behind search.
- **Deferred agents announce new tools themselves.** After a restart with a new `--mcp-config`, Claude Code appends
  its own notice that new deferred tools are available, at the end, keeping the prefix. **Decision:** that notice is
  the agent's own warm patch, so Codync sends no warm patch for a change that only adds or removes tools on such an
  agent. *Why:* the same news twice wastes tokens and can read as two different changes. Codync's warm patch still
  carries every text change (grants, a computer online, the bot's profile or instructions, settings), which no agent
  announces.
- **MCP server instructions** (the `instructions` a server returns at `initialize`) may go into the agent's system
  prompt, so a server's own text is part of the front too: a host update that changes Codync's servers' instructions
  costs a write once ([every change](../features/context-and-memory/changes-in-a-session.md)).

**Example.** The user turns a GitHub connector on for a Claude bot in the middle of a conversation: the agent restarts
into the same session with the new server, Claude Code tells the model the GitHub tools are available, the cache is
read as before, and Codync adds nothing. The same on an upfront agent: no restart while warm; a warm patch says the
connector is on, and its tools come with the first turn after the cache has gone. Where that can't be waited for (*Compact
while idle* off, a TTL that never says when the cache goes, an agent that can't reopen its session), the change restarts
the agent before the next turn instead (`Actor::changes_wait`, read by `agent::bot::tools_change`;
[how each waits](../features/context-and-memory/changes-in-a-session.md#later)).

## 5. Warm patch

**Definition.** While a session's prompt cache is warm, a change to what Codync put in its context reaches the agent
only as a note with its next message (memory, memory switches, computers and connectors before the message, the profile and the instructions after it), one `<warm_patch kind="…">` element per kind (`memory`,
`memory_switch`, `profile`, `instructions`, `computers`, `connectors`, `settings`). Tools and system stay as the cache
holds them.

**Built** (phase 4): `PatchKind` in `host/src/prompt/attrs.rs`; every kind but `settings` is sent (that one only
waits). Memory, memory switches, computers and connectors go in front of
the message, the profile and the instructions after it, where they were before they moved onto `warm_patch`. Each
kind keeps its ledger (memory's revisions and switches, `snapshot.announced` and `snapshot.told`, the computers told,
`market::told` for connectors), is said once its turn went through and again after a compaction. An agent stopped
while the cache holds reopens with the servers its session opened with (`agent::bot::opened_servers`), where changes
wait; a connector turned on while warm comes once it has gone ([section 7](#7-when-the-rebase-runs-one-condition)). Codync counts
only Claude Code as deferring MCP tools (`Adapter::defers_mcp_tools`): nothing Codex reports says whether its model
supports `tool_search`, so Codex counts as upfront.

**Example.** The user's MacBook comes online while a bot's cache is warm. The bot's next message starts with:

```xml
<warm_patch kind="computers">macbook is now on (files)</warm_patch>
```

**Why tell it, instead of letting the model find out through a tool:** a note of a few tokens costs almost nothing
and the model reads it every time. Leaving it to discovery costs a tool call (a round trip, its output in the
history forever) and fails silently when the model doesn't think to look: it says "your MacBook is offline" from an
old picture. Why not rewrite the instructions: that is the turn that writes everything again, of [section 1](#1-how-a-turn-reaches-the-model).

## 6. The rebase

**The rebase** makes a long session small again, and folds the warm patches that piled up back into its opening.
It is **one action, the same for every agent**, always the same sequence, with no "only if something changed" branch:

1. **Compact, with everything old unchanged**: the agent's own compact command (`/compact`, `/compress`, …,
   `codync_agent::compaction::command`) in the session as it opened. The keep-list sent with it, and also in the
   opening for agents whose command takes no text, tells the summary to leave out what Codync's own tags hold
   (`codync_instructions`, `agent_profile`, `bot_profile`, `bot_skills`, `bot_memory`, `warm_patch`;
   `chat::context::keep_list`), since Codync gives them again. `codync_note` is not in the
   list: most notes are said once and aren't sent again.
2. **Stop the agent process.**
3. **Start it with the current launch settings** (the current MCP server set, the latest instructions on the agent's
   system channel) and **resume** the session (`session/resume`, else `session/load`).
4. **The next message carries the latest instructions**, marked as replacing earlier ones, for agents whose
   instructions live in the first message. The marker stays even though the summary was told to leave the old ones
   out: the keep-list is guidance, not a guarantee.

An agent with **no compact command** gets a new session seeded with Codync's summary instead (`agent::fallback::carry`).
An agent that can **reopen no session** (neither `session/resume` nor `session/load`) keeps its process after the
compaction: stopping it would lose the session, so its changes stay warm patches and the condition doesn't run for it.

Built in `host/src/agent/bot/rebase.rs` (the sequence, the condition's inputs, analytics `rebase`), with the rules in
`codync_mem::compaction` (`Idle`) and the re-render in `chat::context::rebase`. The agent stops right after the
compaction; it starts again lazily, on the next turn, which is when its current servers and instructions are read.

**Why the order matters.** Compacting first, with tools and system unchanged, means the summary request matches the
cache and reads the whole history at 0.05×. Reloading first would change the front, and the summary would write the
whole history at 1.25×.

**Example.** A 100k session. Compact first: the summary request reads ~100k × 0.05 ≈ 5k; the restarted session then
writes its new front (tools + instructions + a ~5k summary) once. Reload first: the summary request writes ~100k ×
1.25 ≈ 125k before it even starts, and the new front is written anyway.

### Every compaction is a rebase

Compaction and rebase are one operation: every compaction Codync triggers runs the sequence above, whoever starts it:
the user's manual one (`/compact`, typed or picked from the commands), the *Summarize long chats* threshold at a turn's end, and the idle
one ([section 7](#7-when-the-rebase-runs-one-condition)). Only a chat or thread whose agent still runs work is compacted
without rebuilding, [beside it](../features/context-and-memory/compact-beside-work.md): the stop would end that work.

*Why*: the extra over a plain compaction is writing tools and system once more, a few thousand tokens, small next to
the compaction, and it folds every pending warm patch. *Example*: the user compacts a 100k chat by hand. The summary
costs ~5k of cache reads; the restarted session writes ~3k of tools and instructions plus the ~5k summary once;
the two warm patches that waited (a connector, a profile change) are in the new opening instead of trailing in the
history.

The compactions Codync can't make a rebase are the agent's own: the automatic one **mid-turn at its context limit**,
inside an agent that can't be restarted mid-turn, and one an agent runs by itself between turns
([section 8](#8-idle-compaction-is-the-rebase)). Codync sends the warm patches again after either, and then the normal
condition applies.

**Why one sequence for all:** a per-agent menu of routes (reopen losslessly here, rebuild there, skip the restart when
nothing changed) is more code, more tests and more ways to be wrong, for a saving only on the rare session where
nothing changed. The compaction is lossy, but every agent has one (or the carry), and timed before expiry it is cheap.

## 7. When the rebase runs: one condition

There is no separate idle rebase and cold fallback: **one condition, checked whenever its inputs change** (a turn
ends, background work ends, a thread ends, a warm patch is added, the host or computer wakes, a message arrives,
another turn is about to begin in the chat, the idle tick passes `warm_for` or the user's own time). The rebase runs at
the first moment all three hold, and before the turn when a message or another turn is what made it hold:

1. **At rest**: no turn running, nothing queued, no open approval or question card, no background work in the agent,
   none of the bot's threads working, no agent taken over from the last host still to replace, no compaction the agent
   runs by itself. Held, it is reported once (`rebase`, `outcome: skipped`, `held`), or
   [only compacts, beside the work](#every-compaction-is-a-rebase). A stopped agent is started for it.
2. **Enough to gain**: a context past the idle-compaction size ([section 8](#8-idle-compaction-is-the-rebase)). By the
   recommended one, a chat compacted before, by anyone, also needs 100k more than that left. One the user chose is
   followed as it is, within the loop guard.
3. **Its time has come**: the user's own *Idle time*, else the recommended one: past `warm_for` minus five minutes where
   `warm_for` is at least 30 minutes (read at most up to an hour), until `cold_after` ([section 9](#9-live-ttl)). For a
   cache not sure to last 30 minutes (a five-minute one, or one with only its longest life known), once it is cold and a
   turn is about to begin in the chat. *Why not earlier:* a short one expires before compacting ahead would pay off, and
   once it's cold a summary saves nothing until someone needs the chat again.

**A change brings none** (decided 2027-01-02). A tool or setting that waits [comes with the first turn after the cache
has gone](../features/context-and-memory/changes-in-a-session.md#later), in the same session. *Why:* reopening it is all
that takes, and the whole chat is read again then anyway. A summary made only for a change cost tokens and lost detail.

**Why one condition covers every case:**

- *A sleeping computer*: it missed the moment before expiry. Surely cold by then, the chat is left as it is: a summary
  would read all of it at full price. Where the cache may still be there, it runs on wake or before the next message.
- *A busy bot*: not at rest until after expiry; the same once its thread ends.
- *A chat compacted before*: another summary so soon frees little, and boils the last one down again.
- *An agent whose TTL is unknown*: it is never "about to expire" or "cold", so none runs until a turn teaches its TTL. An
  *Idle time* the user picks needs no TTL.

**Worked timeline** (a Claude bot, one-hour cache, 120k context):

| Time | Event | Condition |
|---|---|---|
| 10:00 | Turn ends; the last model call was 10:00 | at rest, context large, cache warm until 11:00: not yet |
| 10:20 | The user turns a connector on (upfront agent) | its tools wait for the cache to go; still warm: not yet |
| 10:55 | Idle tick: `warm_for` − 5 min | all three hold: the rebase runs, reading the cache |
| 10:56 | Rebase done: a ~6k session with the connector's tools | nothing to gain |
| 14:00 | The user writes | the next turn writes the small new front once |
| 14:55 | Idle tick | short of 100k more than the summary left: not again |

The same bot with the Mac asleep from 10:30 to 14:00: at 14:00 the cache is cold, so no summary comes first. The
message's turn reopens the session with the connector's tools and writes the chat to a new cache once.

## 8. Idle compaction is the rebase

- *Compact while idle*, a per-bot setting, **on by default**: switches the idle trigger. Off, nothing rebases on its
  own; the user's manual compaction and the *Summarize long chats* threshold still rebase.
- **When, and from what size on, is the user's to choose**: *Idle time* and *Chat size*, two rows below the switch, on
  the recommended ones until they pick or type their own. The recommended ones are worked out from what each provider
  says of its cache ([prompt caches](../reference/prompt-caches.md)), and the menu says the number, the reason, and
  what another choice costs.
- **Beside *Summarize long chats*, not a copy of it**: that one is for a chat in use, when it grows too large; these
  are for one left alone. Neither reads the other: a chat left alone is compacted from the user's own *Chat size* on,
  else from the recommended one. *Why:* a long chat is cheap to carry on with while its cache lasts, so a large size
  is a sound choice there; left until the cache goes, it is paid for whole again. *Example:* with *Summarize long
  chats* at 400K, a 180K chat left for two hours is compacted at 55 minutes. If it waited for 400K, every such return
  would write 180K again ([what was measured](../reference/prompt-caches.md#held-against-real-use)).
- **A time of the user's own is kept to**, also once the cache is gone. With one, a cold chat isn't started over with a
  summary card either: that would come before the moment they chose.
- **No agent waits in memory for it.** The idle stop goes on as before, and the agent is started again for the
  compaction when its time comes, or as the computer wakes past it.
- **The compaction is always the agent's official command**, and the settings row says which truthfully: "On · Codync
  runs <agent>'s own /compact", or "On · a new session with a summary".
- **Agents' own self-triggered idle compaction stays off in Codync's launch.** *Why:* it can't swap in the new prompt
  or servers, and it would compact a session Codync is about to rebase (twice the cost, two summaries deep). Claude
  Code's never runs under Codync's `-p` stream-json anyway (its idle timer needs an attended session, read from the
  2.1.337 binary); OpenCode had an experimental one up to 2.6.6, which Codync keeps off for its process.
- **An agent that compacts an idle chat all the same is heard.** Hermes can, with no setting against it (read in its
  source, not yet seen in a run). Its report, or a context that is suddenly less than half as large, is taken with no
  turn running too: the compaction and the new size are recorded, and Codync's own holds off, so the chat is compacted
  once ([details](../features/context-and-memory.md#a-compaction-at-rest)).
- **The user's own agent config wins**: a value the user set for the agent's own idle compaction is the switch's
  value, shown read-only as "From your agent's settings".
- **Keep-warm pings, off by default.** Some agents (pi, oh-my-pi, Hermes, Devin, Droid) can ping the provider while
  idle to keep the cache alive. *Why off:* each ping re-reads the whole prefix. On a 100k context a ping costs ~5k
  (100k × 0.05), so about eight of them already cost what one idle compaction does: ~40k once (~5k read, a ~5k summary
  at the 5× output price, ~8k of new opening at 1.25×), which leaves a small session. About twenty-five cost as much
  as one cold restart (~125k). Where the agent has no off switch (Hermes, Devin), the row says so.

## 9. Live TTL

The condition needs to know when a session's cache expires, per session (a thread, a group chat and the chat each
have their own prefix). No provider has an API to ask, but some say with each answer how long they keep what it wrote.
Codync goes by whoever says it best, and keeps two bounds:

- `warm_for`: the cache is certainly still there until the last model call + `warm_for`;
- `cold_after`: it is certainly gone after the last model call + `cold_after`.

**Each source is a module of its own, and all answer with the same type**: `CacheTtl`, the two bounds and who says so.
The condition, the recommended time, the idle stop and the apps read that one answer, never which agent it is or where
it came from. The first source that says something counts
([who says what](../reference/prompt-caches.md#what-decides-a-chats-values)):

1. **Reported**: the provider's API says it and the agent passes it on, so both bounds are the same. Claude Code does,
   with each turn (`cache_creation.ephemeral_5m_input_tokens`, `ephemeral_1h_input_tokens`), and its rate-limit event
   marks the five minutes of usage credits (`isUsingOverage`). GitHub Copilot does with each model call, to a client
   that asks for its events (`assistant.usage`).
2. **Set**: a time the agent was started with (Claude Code's environment variables).
3. **Observed**: a turn after a pause surely still read the chat from the cache, which raises `warm_for`, or surely
   read none of it on the same prefix, which lowers `cold_after`. Agents count a turn's tokens in different ways, so
   only what holds in each of them counts ([the rule](../features/context-and-memory/cache-lifetime.md#what-a-turn-after-a-pause-shows)).
4. **Stated**: what the provider's own pages say, for the agent, its sign-in and its model, from one file with its
   sources and dates. For Codex that is at least 30 minutes, with 24 hours as the bound: OpenAI documents it for
   GPT-5.6+ with a key and nothing for a ChatGPT sign-in, whose Codex logs show the same (505 of 507 requests within an
   hour read the cache, one computer, October to December 2026).
5. **Unknown**, which is never treated as cold.

An agent whose own keep-warm pings are on has no `cold_after` until its turns show one: its cache outlives what the
provider states.

*Why this order:* a number the API gives for this very chat needs no guess, while a documented one can miss what the
account or the model gets. *Example:* a new chat on Claude Code starts on the documented hour, and is due for its
compaction after 55 minutes. Its first turn reports a five-minute write, as the account ran on usage credits. From then
on the recommended time is "when you come back", and the settings row says that Claude Code reported it.

**Considered and not chosen: pinning the TTL** (asking every Claude request for a one-hour cache). An hour's write
costs 2× instead of 1.25×, on every turn, to save a write only after idle gaps that the rebase already handles.

## 10. Decisions, as finally made

1. **A tool given while the cache is warm**: deferring agents take it now (a restart into the same session, the
   agent's own notice tells the model; no Codync warm patch for a tool-only change); upfront agents get a warm patch,
   and the tool once the cache has gone. A connection the bot itself asked for applies now on every agent. Taking a tool
   away is a safety boundary and always applies now.
2. **One action, one condition**: the rebase above, run by the condition above, the same for every agent, for the chat's
   size alone.
3. *Dropped.* It separated a rebase from a compaction that keeps the old prompt. Now every compaction Codync
   triggers is a rebase, but for one [beside running work](#every-compaction-is-a-rebase).
4. **Two per-bot switches**: *Compact while idle* on by default, with its time and size recommended until the user
   picks their own; keep-warm pings off by default; the user's own agent config wins.

**Remote computers.** The `<computers>` block (which of the user's computers the bot may use, and their state) lives
in Codync's instructions; while warm, a change to it is a `computers` warm patch, and the rebase renders the block
anew ([remote computers](../features/remote-computers.md)).

## Conversation submissions

Chat tools include `report_conclusion` for the whole session family. The host authorizes calls at runtime. Only the conversation turn guidance describes submission. No warm patch registers a tool.
