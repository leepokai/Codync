---
description: Read when a bot on Cline misbehaves, or before you change or drop what Codync works around in it.
---

# Cline

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| Not a defect: `cline --acp` runs its sessions, tools included, in Cline's hub (`.cline --cline-hub-daemon`), a daemon it starts detached and that every later Cline client connects to over loopback (`backendMode` `auto` prefers a running hub, `sdk/packages/core/src/runtime/host/host.ts`), so an OS sandbox around `cline --acp` holds nothing: after an ordinary turn started the hub, a sandboxed plan thread's `printf beta > notes.txt` ran in it and changed the file (the upstream check's `turn,plan`, Cline 3.0.76, macOS, 2026-12-14) | `codync_agent::footprint::sandbox_gap`: plan mode isn't offered for Cline, with that reason on the Plan item. The upstream check stops the hub after each run (`DETACHED` in `tools/agent-upstream/processes.mjs`) | none: its design | Cline runs an ACP session in its own process (per its source, `CLINE_SESSION_BACKEND_MODE=local` would; untested, Codync doesn't set it) |
| Its ACP server refuses `session/new` until a sign-in (Cline, ClinePass or ChatGPT) or `CLINE_API_KEY` is set: a provider saved by `cline auth` alone, such as an OpenAI-compatible one, isn't enough (`acpAgent.ts`, 3.0.76) | none: the bot asks the user to sign in. The upstream check sets `CLINE_API_KEY` (`tools/agent-upstream/agents.mjs`) | Not reported yet | Cline's ACP server accepts any configured provider |
| Codync's MCP tools (passed in `session/new`) never reach the model's tool list (the upstream check's `mcp` scenario, 3.0.76 on 2026-12-14, still so on 3.0.77 on 2026-12-20; not investigated further) | none: that scenario is `known` in `tools/agent-upstream/accepted.json` | Not reported yet | The check's `mcp` scenario finds `read_memory` |
| Answers a switch of mode and goes on in the one the session began with, in later turns too: it builds a session's runtime with the mode at the first prompt, or at `session/load` always with Act, and never reads it again (`acpAgent.ts` `ensureSessionManager`, 3.0.77; the upstream check's `mode-switch`, 2026-12-28) | `codync_agent::modes::fixed_at_first_prompt`: a turn in another mode opens a new session told the chat so far ([mode switch](../features/mode-switch.md#agents-that-keep-a-sessions-mode)). Picking the session's `provider` again would have Cline build it anew with its own history, but it refuses that where `CLINE_PROVIDER` is set or the provider isn't one it signs in to | [cline#13040](https://github.com/cline/cline/issues/13040) | A switch reaches the next turn by itself |
