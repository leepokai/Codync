---
description: Read when a bot on Cortex Code misbehaves, or before you change or drop what Codync works around in it.
---

# Cortex Code

What Codync works around in Cortex Code (`cortex acp serve`). Rows follow [upstream agent bugs](README.md).

| Behavior | Codync's workaround | Upstream | Remove when |
| --- | --- | --- | --- |
| Ignores the `mcpServers` of `session/new`, `session/load` and `session/resume`: it reads only `cwd` and `_meta` and takes MCP servers from its own config or profile, so Codync's servers (chat, memory, connectors) likely never reach a Cortex bot (read from the 1.2.70 binary's strings, 2026-12-19; not yet confirmed by a run) | none yet: to confirm with the upstream check's `mcp` scenario, then give Cortex the servers another way or mark it in the catalog ([every agent, as researched](../archive/cold-rebase/every-agent.md)) | none | Cortex connects the servers a client sends |
| Not a defect: its notebook tools reuse any Jupyter server already running (`detectExistingJupyterServer`, "Reusing existing server at …"; one it starts is detached and outlives it), so cells run outside an OS sandbox around `cortex` (1.2.70 bundle, 2026-12-14) | `codync_agent::footprint::sandbox_gap`: a Cortex Code plan thread is never sandboxed (plan mode isn't offered for it) | none: its design | Its notebooks run only in a kernel it starts as its own child |
