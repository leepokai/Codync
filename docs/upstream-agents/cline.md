# Cline

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| Not a defect: `cline --acp` runs its sessions, tools included, in Cline's hub (`.cline --cline-hub-daemon`), a daemon it starts detached and that every later Cline client connects to over loopback (`backendMode` `auto` prefers a running hub, `sdk/packages/core/src/runtime/host/host.ts`), so an OS sandbox around `cline --acp` holds nothing: after an ordinary turn started the hub, a sandboxed plan thread's `printf beta > notes.txt` ran in it and changed the file (the upstream check's `turn,plan`, Cline 3.0.76, macOS, 2026-12-14) | `codync_agent::footprint::sandbox_gap`: a Cline plan thread is never sandboxed and keeps its throwaway copy, with the reason under its read-only line. The upstream check stops the hub after each run (`DETACHED` in `tools/agent-upstream/processes.mjs`) | none: its design | Cline runs an ACP session in its own process (per its source, `CLINE_SESSION_BACKEND_MODE=local` would; untested, Codync doesn't set it) |
| Its ACP server refuses `session/new` until a sign-in (Cline, ClinePass or ChatGPT) or `CLINE_API_KEY` is set: a provider saved by `cline auth` alone, such as an OpenAI-compatible one, isn't enough (`acpAgent.ts`, 3.0.76) | none: the bot asks the user to sign in. The upstream check sets `CLINE_API_KEY` (`tools/agent-upstream/agents.mjs`) | Not reported yet | Cline's ACP server accepts any configured provider |
| Codync's MCP tools (passed in `session/new`) never reach the model's tool list (the upstream check's `mcp` and `plan` scenarios, 3.0.76, 2026-12-14; not investigated further) | none: those scenarios are `known` in `tools/agent-upstream/accepted.json` | Not reported yet | The check's `mcp` scenario finds `read_memory` |
