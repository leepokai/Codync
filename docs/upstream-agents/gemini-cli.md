# Gemini CLI

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| **Not patched.** Refuses every stdio MCP server in a folder it doesn't trust ("uses stdio transport but current folder is not trusted", `packages/core/src/tools/mcp-client.ts`), and folder trust is on by default (`security.folderTrust.enabled`, 0.73.0): a Gemini bot in a folder the user never trusted gets none of Codync's MCP tools (memory, chat, a plan thread's `save_plan`). Seen by the upstream check's `mcp` and `plan` scenarios, 2026-12-14 | none: the user trusts the folder (`gemini trust`, or `trustedFolders.json`) or turns folder trust off. The upstream check turns it off in its own home (`tools/agent-upstream/agents.mjs`). A sandboxed plan thread can't trust its folder itself: `trustedFolders.json` is locked | none: its design | Gemini starts the servers an ACP client passes in `session/new`, or Codync trusts its bots' folders |
