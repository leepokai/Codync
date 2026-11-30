# oh-my-pi

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| Its first session where it never ran creates its settings database (`~/.omp/agent/agent.db`) by check-then-create, so two `omp acp` processes opening sessions at once (a bot's start and its sign-in or model check) can crash one with `SQLiteError: table settings already exists`: the bot fails with "Couldn't start the agent: at F (/$bunfs/root/omp-darwin-arm64:408:12): agent process exited" (seen on 18.14.0) | Until that file exists, omp's starts take turns, each until its session request is answered (`host/crates/agent/src/acp/first_session.rs`) | none opened yet (we haven't filed one) | omp creates its schema idempotently (`CREATE TABLE IF NOT EXISTS` or a lock) |
| Tool call titles are prose ("Creating probe bot"), not the tool's name, so Codync's own calls aren't recognized as its bookkeeping | **Not patched** (`host/src/agent/bot/tool_entry.rs` matches names only) | none | Titles or `_meta` carry the tool's name |

## Fork

Checked 2026-11-15 for threads ([spikes](../archive/background-tasks-plan-2026-11-15.md#spikes)). omp 18.14.0 (`omp acp`, model `deepseek/deepseek-v4-pro`) advertises `sessionCapabilities.fork: {}`, which the host reads (`host/crates/agent/src/acp/capabilities.rs`). `session/fork` from a second process, right after the first one's turn and while it still held the session, returned a new session that knew the chat; the original never saw what the fork was told after. No history is replayed. The fork's first turn read 12,416 of 12,482 input tokens from the cache.
