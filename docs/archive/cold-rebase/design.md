---
description: Read when you ask why the warm patch, the one rebase condition and its fixed sequence were designed as they were.
---
# The design of the warm patch and the rebase

As designed from 2026-12-19 to 2026-12-24. How it works now: [agent prompt and cache](../../architecture/agent-prompt-and-cache.md#5-warm-patch), with [each change to a bot](../../features/context-and-memory/changes-in-a-session.md).

## Contents

- [Words](#words)
- [The rule](#the-rule)
- [Warm patch](#warm-patch)
- [The rebase](#the-rebase)

## Words

| Term | Meaning |
|---|---|
| **warm patch** | While a session's prompt cache is warm, a change to what Codync put in its context (instructions, memory index, profile, computers, connectors, settings) reaches the agent only as a note with its next message: memory, memory switches, computers and connectors before the message, the profile and the instructions after it. A note is one `<warm_patch kind="…">` element built by `host/src/prompt`. The system prompt and tool list stay byte for byte as the cache holds them. |
| **rebase** | The one action that rebuilds what was fixed at session start: always the same sequence: the agent's own compaction (its compact command, `codync_agent::compaction::command`) with everything old unchanged, then the agent stopped and started with the latest system prompt, Codync instructions and MCP server set, resuming the session, and the next message carrying the latest instructions marked as replacing; for an agent with no compact command, a new session seeded with a summary (Codync's carry). The warm patches since are folded in, and the session's ledgers are reset to the new opening. The same for every agent. |
| **rebase condition** | When the rebase runs: the bot at rest, something to fold (a warm patch other than memory, or a context past the idle-compaction size), and its time come: the cache about to expire (past `warm_for` minus five minutes) or already gone (past `cold_after`), or for the size the bot's own [idle time](settings.md#compact-while-idle). Checked whenever its inputs change, and run at the first moment it holds: before the cache expires where the bot sits idle, else before the next turn. It replaced idle compaction. |
| **cache expiry** | When the provider drops the cached prefix: the session's last model call plus the TTL of what that call wrote ([live TTL](live-ttl.md)). A hit refreshes the TTL on every provider that documents one, so the last call counts, not the first. |

These go into the shared names table ([file structure](../../architecture/file-structure.md#names)).

## The rule

Every change to what a session opened with goes one way: appended while the cache is warm, folded in by the rebase
when one condition holds. One check, one code path.

1. **Warm patch, always first.** Every change since the session's opening that it hasn't heard goes with the next
   message as `<warm_patch>` elements, one per kind: memory, memory switches, computers and connectors before the message, the profile and the instructions after it. The prompt and tool list stay as the session opened with
   them.
2. **Rebase when all three hold:**
   - the bot is [at rest](#at-rest);
   - there is something to fold: a warm patch other than memory waits, or the context is past the
     [idle-compaction size](settings.md#compact-while-idle);
   - its time has come. A warm patch's is by the cache: about to expire or already gone, past `warm_for` minus five
     minutes, or past `cold_after` ([live TTL](live-ttl.md)). The size's is the user's own idle time, else the
     recommended one: the same moment before the cache expires, or, for a cache not sure to last 30 minutes, the first
     turn to begin in the chat once it is gone.

   The host checks it whenever its inputs change: a turn ends, background work ends, a thread ends, a warm patch is
   added, the host or the computer wakes, a message arrives, another turn is about to begin in the chat, and on the
   bot's idle tick as the clock passes `warm_for` or the user's own time. It runs the [rebase](#the-rebase) at the first moment the condition holds; when a message is what made
   it hold, before that message's turn (`ensure_session`), and the message waits for it.

Held at the right moment, the cache is still warm, so the summary reads it and the user finds a small, current
session on their return. The same check covers what that moment can miss, with nothing extra: a computer asleep
through the expiry, a bot busy until after it, a change made while the cache was already cold, and a host restart
all find the condition true at the next change or message. An agent whose TTL is only a documented bound rebases
once a message arrives past that bound. An agent whose `cold_after` is unknown and whose `warm_for` is not known
never finds its cache expiring, so it stays on warm patches until a turn teaches its TTL ([live TTL](live-ttl.md)).

Bounds on the moment, not extra rules: the warm side needs a `warm_for` of at least 30 minutes (a five-minute cache
expires before it pays off: there a waiting patch goes once it is cold, and a large context as a turn comes back, since
a summary written into a cold cache saves nothing until someone needs the chat) and reads at most an hour of it (a
longer bound never holds a process). An agent stopped by its idle stop is started for it, since the rebase starts a new process anyway, and
stops again at its next idle stop. A rollover due (`rollover_due`: a large conversation long gone cold, its handoff
card) goes first, since its new session is rendered fresh. Once a rebase ran, its session is new: nothing waits, so
the condition can't hold again until something changes. A rebase that failed (the agent didn't start, its compact
command errored) is not tried again on the same inputs: the attempt is recorded before it starts with what it saw
(the pending patches and the last turn), as `idle_compacted` does today, and only a new input (another patch, a turn,
a message) lets the check run it again. The unit tests cover that path.

Memory alone never triggers it: a memory patch is a line pointing at the files, and the bot reads memory when it
matters. *Compact while idle* switches this condition ([settings](settings.md#compact-while-idle)); off, nothing rebases on its own,
and the session is rebased only when the user compacts by hand or the *Summarize long chats* threshold compacts it
([every compaction](#every-compaction-is-a-rebase)).

A warm reopen (the agent stopped by its idle stop while the cache still holds, which Claude does after 10 minutes)
sends the server set the session opened with, not the current one: names, commands and arguments as recorded, with
ports and tokens filled in fresh. Today it sends `mcp_servers()` as it is now, so any drift (a connector, `.mcp.json`
edited on disk, a renamed clash) lands on the first warm reopen and costs a cache write on agents that load tools
upfront. A server the session opened with that is gone by the reopen (a connector paused or turned off) changes its
tool list whatever is sent, so that reopen sends the current set, which becomes its record.

**Cold** means the [cache expiry](live-ttl.md) has passed: now ≥ the session's last model call + `cold_after`. A cache
already lost another way also counts as cold: a model switch, fast mode on or off, an agent upgrade. An unknown
`cold_after` is never cold.

### At rest

The existing hold set, and a compaction of the agent's own:

- the bot's `at_rest()` (minus the turn a message is about to start): no other turn running, nothing queued
  ahead of it, no open approval or question, no group or workflow turn active, no cancel pending;
- no background work in its agent (`background_work`, `runs_in_background`, the check
  `restart_when_free` already does; a large context is then
  [compacted beside it](../../features/context-and-memory/compact-beside-work.md)). On Windows, which has no sessions, the job's processes are judged by what they
  are: the process Codync started and the agent its `cmd.exe` runs never count, anything else that starts nothing
  does (a dev server, alive or orphaned), so the rebase never stops a user's dev server (#1343). What Codex runs under
  Codync's adapter, that [reports](../../architecture/native-adapters.md#commands-codex-leaves-running). An agent behind a
  launcher of its own (an npm shim) whose MCP servers have all gone still counts as busy and waits
  until it starts again;
- none of the bot's threads working (`work` tasks in `working` or `needsYou`). Their sessions
  are their own; a rebuilt chat would describe them anew while they still report into the old picture.
- no adopted agent waiting to be replaced while it holds work (`restart_when_free`);
- no compaction the agent began by itself with no turn running (`agent_compacts`; waited for ten minutes at most).

What a rebase resets, per session (`context::rebase`, a per-session form of `invalidate`):

- the snapshot: `system` re-rendered, `system_identity` and `announced` set to the identity now, `told` emptied (the
  new opening has every paragraph), `applied` cleared until the agent confirms the new prompt;
- the memory ledger: opened and heard both at the current revision (`memory::opened`), and the shared-memory switch
  recorded as heard;
- the server set it opened with (a new `context.servers.<bot>.<session>` fingerprint: names and arguments, never
  tokens);
- the computers it was told of (the remote thread's state, by the same ledger shape).

## Warm patch

- One new tag, `warm_patch` (`Tag::WarmPatch`), with `kind` from a new `PatchKind` enum in `host/src/prompt/attrs.rs`:
  `memory`, `memory_switch`, `profile`, `instructions`, `computers`, `connectors`, `settings`. It replaces
  `memory_update` and `agent_profile_update`, and the `codync_note kind="instructions"` resend. The words inside stay
  as they are, so what an agent reads changes only in the tag around it. Trust is unchanged: heading and role are
  ours, names and descriptions are data.
- Each kind keeps the ledger it has today (`announced`, `told`, the memory ledger, the switch ledger). Computers and
  connectors get one of the same shape: what the session opened with, and what it has heard since. A patch is said
  once, once its turn went through, and again after a compaction, as today.
- `turn_finished` keeps `context_bytes` and `reminders`, and adds `patches` (how many warm patches the turn carried).

## The rebase

### Every compaction is a rebase

Compaction and rebase are one operation (2026-12-20). Every compaction Codync triggers runs the
[sequence below](#the-rebase), whoever starts it:

- the user's manual compaction (the button, or `/compact` typed in the chat);
- the *Summarize long chats* threshold at a turn's end (`codync_mem::compaction::at_turn_end`);
- the idle one, by [the rule](#the-rule), [at rest](#at-rest).

*Cost*: the extra over a plain compaction is writing tools and system once more (a few thousand tokens), small next
to the compaction itself, and it folds every pending warm patch. The compactions Codync can't make a rebase are the
agent's own: the automatic one mid-turn at its context limit, inside an agent that can't be restarted mid-turn, and
one it runs by itself [between turns](../../features/context-and-memory.md#a-compaction-at-rest). After either, the normal
[condition](#the-rule) applies; the warm patches are sent again, and they wait to be folded in.

### The sequence

One action, the same sequence for all 31 agents, every time: no step is skipped because nothing changed (no "restart
only if the servers or instructions changed"). The order keeps the summary on the warm cache: compact with everything
old, and only then start with the new. A restart with new servers before the compaction would break the cache on
agents that load tools upfront, and the compaction would pay full price for the whole history; after it, the new
prefix (tools, instructions, summary) is written once.

1. **Compact, with everything old unchanged**, by the agent's own command (`codync_agent::compaction::command`), in
   the session as it opened: the prompt and server set it recorded (an agent stopped by its idle stop is reopened warm
   with that set, [the rule](#the-rule)), so the summary request sends the cached prefix and reads the history from
   the cache. As idle compaction does today: a hidden turn, dreaming first, then the command with Codync's keep-list
   where it takes one. The agent's summary replaces the history, and with it the old first-message `<bot_profile>`.
2. **Stop the agent process** (`kill_agent`), always.
3. **Start it with the current launch settings and resume the session**: the latest server set (`mcp_servers()`,
   rendered fresh) and the latest render of Codync's instructions on the agent's own system channel where it has one
   (Claude Code's `--append-system-prompt`, Codex's `developerInstructions`, which Codync's Codex adapter starts
   passing in this phase, an agent's own equivalent). Reopen the
   session with that server set by `session/resume` where the agent offers it, else `session/load`: Codync keeps its
   own transcript and drops the replay (`drop_replay`), so the replay `session/load` sends is wasted work
   (`acp::Capabilities::reopen` today prefers load except on `agy acp`; it changes to resume first). Almost every
   agent takes `mcpServers` on a reopen in a new process (ACP: "Agents SHOULD connect to all MCP servers specified" on
   `session/load`, [session setup](https://agentclientprotocol.com/protocol/v1/draft/session-setup.md)); several only
   add servers inside a process they already run, so the restart is what makes the set current. Only the summary is
   behind the new prefix now, so the next turn writes little. Claude Code records the system prompt again on the
   first request after a compaction ([prompt caching](https://code.claude.com/docs/en/prompt-caching)), so it takes
   the new one there (the `rebase` scenario shows it).
4. **The next message starts with the latest instructions**: the fresh `<bot_profile>`, marked as replacing earlier
   ones, for agents whose Codync instructions live in the first message, as after any compaction today
   (`Instructions`).

**No compact command**: a new session (`session/new`) on a started agent with the current launch settings, seeded
with Codync's carry (`agent::fallback::carry`, the summary, as after a move to another agent) in place of steps 1 and
3's resume; the old session closes. Either way, the ledgers ([above](#at-rest)) and the TTL record reset (the new
prefix is written in full on the next turn).

No other path: no lossless reopen with a new system prompt, no `--system-prompt-snapshot off`, no exception for a short
conversation. The compaction is lossy by nature; that is the price of one action that works on every agent, and the
moment before expiry keeps it cheap. Where an agent keeps parts of its own prompt that a compaction re-bases (oh-my-pi's head,
OpenCode's instructions, Hermes after `/compress`), those come along for free.
