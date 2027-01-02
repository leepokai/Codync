# Host

Rules for `host/`, on top of the root [AGENTS.md](../AGENTS.md). The terminal UI (`src/tui/`) is one of the apps: a change to what it shows also follows [apps/AGENTS.md](../apps/AGENTS.md).

## Structure

- **codync-host** is the Rust daemon (macOS + Linux + Windows; platform differences in `service/` and `crates/agent/src/shell.rs`): ACP integration, SQLite storage, HTTP/SSE API, terminal UI (`codync-host tui`, `src/tui/`, ratatui; layout and state vocabulary modeled on herdr). Unit tests live beside the modules in `src/`.
- The agents themselves (finding, installing and starting them, ACP, their process trees, more than one login) are the `codync-agent` crate in `crates/agent/`, with no Codync logic in it; it turns what an agent says into typed events (`crates/agent/src/events.rs`, an unknown kind kept as `Event::Other`) and drives Claude Code and Codex through Codync's own adapter on their native protocols ([native adapters](../docs/architecture/native-adapters.md)). One actor per bot (`src/agent/bot/`) owns the agent process + session; agent facts (capabilities, adapter quirks) belong in the crate, bot policy in the host.
- Every upstream agent bug, patched around or not, has a row on that agent's page in [upstream agent bugs](../docs/upstream-agents/README.md), added or removed in the same change.

## Rust

- Rust 2024 edition following the `rust-skills` rules (`~/.agents/skills/rust-skills`), four-space indentation, `snake_case.rs` files; lints in `Cargo.toml` (`[workspace.lints]`: default groups + pedantic, `unwrap_used`), no `unwrap()` outside tests. `expect("why this can't fail")` for true invariants.
- Enums, not strings, for states and modes (`BotStatus`, `Permission`, `EntryKind`, `AlertKind`). `tracing` with structured fields (`error = format!("{e:#}")`, checked by `tools/repo-lint.mjs`). Blocking fs/process work goes through `spawn_blocking`. Registry JSON is untrusted (paths are validated).

## Architecture

- Bot management, sessions, agent processes, MCP servers/connectors, routing, routines, memory, validation and anything heavy or needed by more than one client run here ([ownership rules](../docs/architecture/overview.md#host-owns-the-logic)).
- **Guide agents, don't fence them** (The Bitter Lesson: as models improve, extra human-written rules get in the way): no turn caps, forced steps or hard blocks, except safety boundaries ([guide, don't fence](../docs/architecture/overview.md#guide-agents-dont-fence-them)).
- An agent starts only on the bot's fallback chain: a turn through the bot's actor, a one-shot job through `chat::oneshot::one_shot` with `fallback::jobs::Jobs`. A new kind of session adds its row and its "first out of usage, second takes over" test ([every place an agent runs](../docs/features/agent-fallback/every-place.md)).
- Chat/session ownership, groups, collaboration, memory and visible-message rules: [conversation runtime](../docs/architecture/conversation-runtime.md); text the host adds to a prompt is XML tags built by `src/prompt`, never ad-hoc brackets: [prompt format](../docs/architecture/prompt-format.md).
- **Sync**: every mutation stamps a global `rev`. Clients call `GET /events?since=<rev>` (catch-up in rev order, then live); emission happens under `Hub::emit_lock` so events leave in rev order. Clients upsert by id; never skip undecodable events (the iOS app rewinds to rev 0). `POST /api/<method>` + SSE with the bearer token is **for its own user's programs on this computer only** ([on one computer](../docs/architecture/connections/on-one-computer.md)); phones and other remote clients use the E2E channel (direct, or the Cloudflare relay).
- Usage is read from the agents on the computer, for the agents a bot runs or the user turned on ([usage limits](../docs/features/usage-limits.md)).
- Bots on the user's other computers reach each other through [codync-network](../docs/features/codync-network.md) (`crates/network`, peer to peer over iroh; `codync-host network`).
- PostHog events from the host come from `api::dispatch`: [analytics](../docs/features/analytics.md).

## Build, test and version

- `cd host && cargo build` (`cargo run -- serve` runs it in the foreground). CI checks `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings`, then every test (`--workspace`: the crates in `crates/` too).
- A change to `crates/memory`, `crates/network`, `crates/agent` or `crates/sandbox` also raises that crate's own 0.x version (`codync-mem`, `codync-network`, `codync-agent`, `codync-sandbox`) once per release; leave it if it's already ahead of `main`'s. CI blocks a PR into `main` that forgets ([crate releases](../docs/guides/development.md#codync-mem-releases)). The host's own version: [versioning](../docs/guides/versioning.md).
