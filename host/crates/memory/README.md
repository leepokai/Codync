<div align="center">

<img src="assets/icon.png" width="128" height="128" alt="codync-mem: layered ribbons forming an m">

# codync-mem

**Memory that stays with your agents.**<br>
Layered Markdown memory, clear write rules, and a record of every change.

[Quick start](#use) · [Architecture](#architecture) · [API reference](https://docs.rs/codync-mem) · [Codync](https://github.com/leepokai/Codync) · [Contributing](#status)

[![Crates.io](https://img.shields.io/crates/v/codync-mem?label=crates.io&style=flat&color=30343B&labelColor=202328)](https://crates.io/crates/codync-mem) [![CI](https://img.shields.io/github/actions/workflow/status/leepokai/codync-mem/ci.yml?branch=main&label=CI&style=flat&color=30343B&labelColor=202328)](https://github.com/leepokai/codync-mem/actions/workflows/ci.yml) [![Docs](https://img.shields.io/docsrs/codync-mem?label=docs.rs&style=flat&color=30343B&labelColor=202328)](https://docs.rs/codync-mem) [![License: Apache 2.0](https://img.shields.io/badge/license-Apache_2.0-30343B?label=license&style=flat&color=30343B&labelColor=202328)](LICENSE)

</div>

---

Specially designed for bot-based memory: the memory system the coding-agent bots in
[Codync](https://github.com/leepokai/Codync) run on, as a standalone crate.

- **It records what makes the bot better next time, in the fewest tokens.** How the user wants work done
  (`feedback/`: the rule, why, how to apply), decisions and where the work stands (`decisions.md`), where things
  are (`reference/`), and who the user is, sorted into a folder per topic of work (`codync/feedback/testing.md`). What the code or `AGENTS.md` / `CLAUDE.md` already say stays out; the full
  conversation stays in your transcript.
- **Memory is Markdown files the bot keeps.** Each layer ("yours", shared by every bot, and each bot's own) is a
  folder: `MEMORY.md`, one short fact per line, which a session opens with in full within a token cap, and notes
  on one topic each in folders by kind (`feedback/testing.md`, `health/allergies.md`), read when it comes up, the way a project keeps its
  `CLAUDE.md` short and its `docs/` detailed. The bot edits them like any file; dreaming keeps `MEMORY.md` in order
  (lines under `## <topic>` headings, repeats merged, detail moved into the notes, one line per topic pointing to its
  note: `Allergic to peanuts → health/allergies.md`), so memory is never full.
- **Rules for what a bot may change.** What every change a bot or dreaming makes brings in passes deterministic
  checks: no hidden characters, prompt-carrying links, planted instructions or secrets (values found with gitleaks'
  default rules, MIT, plus a password given in prose and checksummed card and ID numbers); sizes only warn. Outside a turn the user started
  in the bot's own chat, a bot only adds lines; what the user had it forget doesn't come back unless they ask
  again. The crate keeps every version and who wrote each fact.

The crate decides; the caller acts. It starts no processes, opens no network connections, calls no models and
spawns no threads. It keeps its own tables on the caller's SQLite connection and writes inside the caller's
transaction, so a memory change commits together with whatever the caller records alongside it.

## Architecture

The caller owns execution: file reads and writes, model calls, scheduling, and the SQLite connection
and transaction. `codync-mem` validates changes, records their history, and prepares memory context.

![Memory architecture separating caller-owned I/O and model execution from crate rules and records.](assets/architecture.svg)

Markdown files are the live copy on disk. SQLite records versions, authorship and forgotten facts;
it is also where `opening` reads the recorded memory for a session. The caller keeps disk changes
and recorded versions in step. The SQLite transaction covers database records, not filesystem writes.

### From session context to a memory change

![Memory lifecycle: load context, read notes on demand, validate changes and record approved edits.](assets/memory-flow.svg)

A session receives its bot's `MEMORY.md` and, when enabled, the shared “yours” layer. Topic notes
are read as needed. Dreaming follows the same ownership boundary: the crate builds a prompt and
audits the answer; the caller runs the model, checks the files still match the snapshot, applies
accepted edits and records the run. The crate does not run a background model or write files itself.

Diagram sources: [architecture](assets/architecture.mmd) · [memory flow](assets/memory-flow.mmd).
Render the Mermaid sources with the shared [theme](assets/diagram-theme.json) and a white background.

## Status

0.x, developed inside Codync and mirrored here read-only. The API changes with Codync. Report issues here;
send pull requests to [Codync's `dev` branch](https://github.com/leepokai/Codync) (`host/crates/memory`).

## Use

```sh
cargo add codync-mem
```

```rust
use codync_mem::rusqlite::Connection;

let mut conn = Connection::open_in_memory()?;
codync_mem::schema::migrate(&conn)?;
```

The crate re-exports the `rusqlite` it builds against: use that one, because a build can link only one
`rusqlite` to `sqlite3`.

It links the system SQLite. Where there is none (a fresh Ubuntu fails with `cannot find -lsqlite3`), install
`libsqlite3-dev` or build SQLite in with the same `rusqlite`:

```sh
cargo add rusqlite@0.41 --features bundled
```

## Modules

- `files`: the files of a layer. You keep them on disk; the crate keeps every version (content, author, cause),
  who wrote each fact of `MEMORY.md` and what it was learned from, checks what a change brings in
  (`check_change`), decides what a bot may change (`admit`) and what the user had it forget (`settle`), searches
  them, and renders the notes' index (`index`).
- `store`: tombstones of what the user had a bot forget, and the error type.
- `check`: the deterministic checks every change but the user's own passes.
- `opening`: the memory a session opens with (each `MEMORY.md` the bot sees), rendered for the instructions.
- `dream`: between turns, a job for the user's own model (`prompt`), the rules that audit its answer (`audit`,
  quotes of the user's own words only), the files' new content (`edits`, read-only: you write the files and mark
  each review's rewrite with `mark_reviewed` and each line put under a heading with `mark_filed`), and the run's
  log. Every run also keeps `MEMORY.md` in order; when it is nearly full (`full`), the user's lines move into notes
  too.
- `legacy`: the memory entries of codync-mem 0.1, read once to move them into files.
- `evidence`: what counts as the user's own words (not pasted, quoted or forwarded text).
- `compaction`: when to summarize a conversation ahead of time (early, near the limit or at a size the user picks;
  by default never, leaving it to the harness) or while nobody is there, the loop guard, the keep-list and the
  handoff to a fresh conversation.
- `cache_ttl`: how long a conversation's prompt cache lasts, from what its turns say or, before they say anything,
  from `prompt_caches`.
- `prompt_caches`: how long each model provider keeps a cache and what it costs, with a source and a date for every
  entry (`src/prompt_caches.json`), and the idle time and size those facts recommend compacting at.
- `secrets`: secret detection on what memory would keep (gitleaks' rules, `src/secrets/GITLEAKS-LICENSE`).
- `tokens`: the token estimate the recommended sizes count in (one per CJK character, one per four others).

## License

Apache-2.0
