---
description: Read to find the page on how a part of Codync is built and which part owns what.
---
# Architecture

| When you | Read |
|---|---|
| Want the whole picture: clients, host, cloud, who owns which data | [Overview](overview.md) |
| Decide whether to separate a Rust feature | [Rust crate boundaries](rust-crates.md) |
| Look for a module, or for where a file belongs | [File structure](file-structure.md) |
| Need how a bot's chat, threads, event box, seats, locks and reports fit together | [Conversation runtime](conversation-runtime.md#bots-threads-and-work), then [work](../features/work.md) |
| Add or change text the host puts in an agent's prompt (notes, briefs, reports, tags) | [Prompt format](prompt-format.md) |
| Need where Codync's instructions and tools reach the model: prompt cache, warm patches, rebase | [Agent prompt and cache](agent-prompt-and-cache.md) |
| Change how Claude Code or Codex is driven (stream-json, app-server, Codync's own ACP adapter) | [Native adapters](native-adapters.md) |
| Change how an agent process survives a host restart | [Agent shim](agent-shim.md) |
| Add state that must survive a host restart, or change an approval card of Codync's own | [State a new host restores](agent-shim/handoff-state.md), [stored actions](agent-shim/stored-actions.md) |
| Change what an outside app, a thread or another bot may make a bot do, and at which level | [Permissions](permissions.md), [message fields](permissions/message-fields.md) |
| Change who may reach a computer (sign-in, accounts, pairing) | [Connections and accounts](connections.md), [sign-in and pairing](connections/sign-in-and-pairing.md) |
| Call the host from a program on its own computer | [On one computer](connections/on-one-computer.md) |
| Work on the desktop app (Electron: macOS, Linux, Windows) | [Desktop app](desktop-app.md), [desktop styles](../guides/desktop-styles.md) |
