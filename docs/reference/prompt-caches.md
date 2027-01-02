---
description: Read before you change `prompt_caches.json`, or when you check again what a provider says of its prompt cache.
---

# Prompt caches

`host/crates/memory/src/prompt_caches.json` holds what each model provider says of its prompt cache: how long it keeps
one, what it costs, on which page that stands and the day it was read. The host compiles it in and works out from it
when [*Compact while idle*](../features/context-and-memory.md#idle-time-and-chat-size) recommends compacting a chat, and from what
size on. It ships with the host; nothing is fetched while the host runs.

**Only facts go in.** A recommended time or size is never written down: it is computed (`codync_mem::compaction::When`,
`codync_mem::prompt_caches::Price::pays_from`), so a new fact moves it by itself. What a provider doesn't say is `null`,
never a guess, and what it says stands beside its words. No provider's API is called with anyone's credentials, and
nothing is measured for money.

## Contents

- [What decides a chat's values](#what-decides-a-chats-values)
- [The file](#the-file)
- [Checking the facts again](#checking-the-facts-again)

## What decides a chat's values

The time and size the user chose for the bot (`idleCompactionAfter`, `idleCompactionSize`) always win. Else the size
comes from this file's prices, and the time from how long the chat's cache lasts, by the first of these that says it:

| Who says how long the cache lasts | Read in | The reason the apps show |
|---|---|---|
| The provider's API, as the agent passes it on with each turn (Claude Code) or model call (GitHub Copilot), or the state of its account | `cache_ttl/reported.rs` | "Claude Code reports that this chat's cache lasts 1 hour." |
| What the agent was started with: Claude Code's environment variables | `cache_ttl/setting.rs` | "The cache lasts 5 minutes, as set for Claude Code." |
| The chat's own turns: one after a pause surely still read the chat from the cache, or surely read none of it ([how](../features/context-and-memory/cache-lifetime.md#what-a-turn-after-a-pause-shows)) | `cache_ttl/observed.rs` | "The cache has lasted at least 2 hours in this chat." |
| This file, by the agent, how it signs in, and its model | `prompt_caches.rs` | "OpenAI's docs (2026-12-23) say the cache lasts at least 30 minutes." |
| Nobody yet: the chat isn't compacted for its size until its turns tell, or the user picks a time | | "Unknown cache time: an idle chat isn't compacted unless you pick a time." |

Each is a module of its own (the first three in `host/src/agent/bot/cache_ttl/`), and all answer with the same type:
`codync_mem::cache_ttl::CacheTtl`, at least how long, at most how long, and who says so (`Source`). Whatever goes by it
(the recommended time, when a chat is compacted, the idle stop) reads that one answer and never asks where it came
from; only the reason in the apps names it. So a chat starts on this file's time and moves to the reported one with
its first turn, and its recommended time and its compaction move with it. What a chat's turns said is kept in `kv` as
`cache.<bot>.<session>` ([cache lifetime](../features/context-and-memory/cache-lifetime.md)).

*Summarize long chats* is not among them: its size is for a chat in use, which is cheap to carry on with at any length
while its cache lasts.

### The recommended time

| The cache | Recommended | Why |
|---|---|---|
| Surely kept 30 minutes or longer | Five minutes before it may expire, after an hour's wait at most | The summary still reads the chat from the cache |
| Gone sooner, or only its longest life is stated | When the user comes back, once it is surely gone | Compacting ahead would cost a summary nobody may need. Coming back, a summary is cheaper than writing the whole chat to a new cache |
| Nothing stated | None yet | A guess could throw a warm cache away |

A computer that slept past the moment catches up as it wakes, but not once the cache is surely gone: the summary would
then read the whole chat at full price.

### The recommended size

The smallest size, in steps of 10K from 100K up, from which compacting costs no more than writing the whole chat to a
new cache on the next message:

```
size × read + 8K × output + 50K × write ≤ size × write
```

8K is a long summary. 50K is what is left after one (the agent's own opening and the summary: Codex goes on with
about 30K, Claude Code with about 70K). Below 100K a chat is quick and cheap to read again whatever the prices, so
that is the least. For example, GPT-5.5 reads at 0.1×, writes at 1× and answers at 6× its input price:
`110K × 0.1 + 48K + 50K = 109K`, just under the 110K of writing it again, so its size is 110K. Where no price is known,
or nothing says whose cache it is, the size is 100K.

A chat compacted before, whoever ran it, waits until it holds 100K more than that left. The formula counts what a
summary frees: right after one, another frees next to nothing, and each loses some of what the last one kept.

### Held against real use

The formula assumes the user comes back. Whether that holds shows only in use, so `measured` keeps what one person's
Claude Code logs on one computer said from 2026-11-28 to 2026-12-22. It is one person's use, priced at the API's list
prices, and no provider's figure: it backs the numbers above and no rule reads it.

- They came back to a bot's own chat after more than an hour 109 times, and each time about 180K tokens were written
  again.
- Compacting those chats from 100K on would have saved about $35 a week, more than from any other size: about $33 from
  75K, as more of the summaries are for chats nobody comes back to, and $23 from 200K. From 400K, a size people set
  for *Summarize long chats*, it would have saved nothing.
- For threads it pays only while they wait for their own work in the background, most of their idle time: they are
  compacted [beside it](../features/context-and-memory/compact-beside-work.md). The rest would have saved about $6.50 a
  week for some 300 summaries, nine in ten of them for a thread nobody opened again.
- From the same logs, not in `measured`: a wait for background work past an hour had the conversation written again,
  $51.52 a week. Compacted from 100K on, those waits cost $25.27, and the calls after them $34.54 less, as they carry
  less. From 200K: $29.82 and $27.73. A keep-warm request every 55 minutes would have cost $4.35, with no later call
  cheaper.

## The file

`caches`: one entry per cache that differs in time or price, so the same model has one for each way to reach it that
matters (Claude on a plan and Claude with a key are two).

| Field | What it holds |
|---|---|
| `id`, `provider` | Its key, and who serves the model and keeps the cache (Amazon Bedrock, for Claude there), by the shortest name people know it by: the reason in the apps names it, and the iPhone's menu shows three lines of that. A host test measures it in every language |
| `reached` | How: `subscription`, `credits`, `api`, `bedrock`, `vertex`, `foundry`, `azure`, `gateway` |
| `atLeastMinutes`, `atMostMinutes` | Kept at least, and at most, this long after its last use. Equal where the provider says when it expires |
| `readExtends` | Whether a read starts the time again |
| `minTokens` | The shortest prompt it keeps |
| `price` | A token's price as a multiple of an uncached input token's: `read`, `write`, `output`. `model` is its id on [models.dev](https://models.dev), where the script reads them; `documentedWrite` marks a write price from the provider's own page, as models.dev lists only the default time's |
| `evidence` | `documented`; `unstated`: its pages were read and say neither bound; `measured`: read off an agent's own local session logs, with how in `note` |
| `reports` | The field of its API's answers that says how long what a request wrote is kept, with the page and its words; `null` where the reference names none |
| `sources`, `checked` | The pages, each with the words quoted from it (none where it says nothing), and the day they were last read |
| `note` | What a reader has to know: which models, what can be asked for, what changes when |

`routes`: which of them an agent's requests get, by its sign-in (`access`) and its model ids (`models`, `*` for any
text). The first that fits wins. An agent and model have a route only where the agent's own docs or source make it
certain; the others stay unknown, and Codync learns their time from their turns.

`measured`: what people's own use of a cache showed ([above](#held-against-real-use)), with whose use it was
(`source`) and from which day to which. `compacted` says for each size what compacting from there on would have saved
a week, how many summaries it takes, and how many of those for a chat nobody came back to.

`agents`: what each agent with a route asks for by itself (`asks`: a longer time, no cache), which is why its routes
lead where they do. `signIns` is there where the sign-in decides the cache: the environment variables that have the
agent sign in other than on its provider's own plan, in the order it goes by, each with the `access` it leads to.
Codync looks only at whether one is set, never at a key, so one set to turn a cloud off (`CLAUDE_CODE_USE_BEDROCK=0`)
counts as that cloud until the chat's own turns say otherwise. An agent that gets the same cache either way (Codex) has
none. `reports` is, as for a cache, the field that says how long one lasts, here of what the agent sends a client:
`null` for one that knows nothing of it, or keeps it to itself (`note` says what it keeps). An agent that has one is
read in `cache_ttl/reported.rs`, and a test fails until it is.

The tests in `prompt_caches.rs` hold the file to this: every field spelled right, every entry with a source and a
date, `null` where nothing is stated, each time, shortest prompt and documented price in the words quoted for it, the
words behind every reported field, a time and a size worked out for every cache, no route that hides another, none for a
sign-in no variable leads to, and a recommended size that is the one that saved most where that was measured.

## Checking the facts again

Once a month, and when a provider announces a change. Google has announced one: from 2027-01-12 Gemini 4 keeps its
cache at least five minutes after each read.

1. `node tools/prompt-caches.mjs` reads every quoted page and the prices again and lists what needs a person or an
   agent:
   - a quote that is no longer on its page: find what the page says now;
   - a page that can't be read: open it in a browser;
   - new prices: step 4 saves them;
   - a model that left models.dev: name another of the same maker;
   - entries whose pages stated no time, and the measured one: read them, as only that shows whether they do by now;
   - pages that named no field for the time, of a provider's API or an agent: read them for one. An agent that has one
     by now is also read by the host from then on (`cache_ttl/reported.rs`);
   - what was measured in use, with its days: measure it again once Claude Code or its prices change.
2. Look for what is new, which the script can't see: old words that still stand say nothing of it. Say in the report
   what you looked for and found, also when that is nothing.
   - **Models.** Read each maker's caching page and its models on models.dev for one that came out since `checked`.
     Is its cache kept as long, from as short a prompt, at the same multiples? Do its agents' ids still fit a route?
   - **Providers, gateways and ways to sign in** that an agent Codync supports can be used with by now, and that have no
     entry or route here.
   - **Agents that tell what a turn used in ACP's new way.** ACP's unstable schema 1.39.0
     ([#3129](https://github.com/agentclientprotocol/agent-client-protocol/pull/3129), 2026-12-16) took `usage` out of a
     prompt's answer and sends it as a `token_usage` update, to a client that lists `tokenUsage` among its session
     capabilities. Codync reads the answer's (`cache_ttl/observed.rs`, `compaction.rs`), so of an agent that moved over
     it learns no cache time and goes by this file. On 2026-12-24 no ACP source named under `agents` had. Name one that
     has in the report: asking for the update and reading it is a change of its own.
3. Correct `prompt_caches.json` by hand: the value, the quote and `checked`. For a new agent, provider or way to sign
   in, add a cache and its route, and the agent or its variable under `agents`.
4. `node tools/prompt-caches.mjs --write` saves the new prices, dates every entry that still holds and lays the file
   out.
5. `cargo test -p codync-mem prompt_caches -- --nocapture` checks the file and prints what it now leads to for each
   cache. Compare it with the last release's before opening the pull request.
6. The pull request names every time and size that moved, as they move for everyone who left the settings on
   recommended. For each fact that changed it has the old and the new words side by side, with their page: whoever
   reviews it goes by the words, not by the number.

A new agent that sends its own requests to keep its cache warm also needs its switch in `codync_agent::warming`: its
cache outlives what the provider states, so the longest time isn't taken for it.
