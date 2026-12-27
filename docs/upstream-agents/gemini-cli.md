---
description: Read when a bot on Gemini CLI misbehaves, or before you change or drop what Codync works around in it.
---

# Gemini CLI

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| **Not patched.** Refuses every stdio MCP server in a folder it doesn't trust ("uses stdio transport but current folder is not trusted", `packages/core/src/tools/mcp-client.ts`), and folder trust is on by default (`security.folderTrust.enabled`, 0.73.0): a Gemini bot in a folder the user never trusted gets none of Codync's MCP tools (memory, chat, a plan thread's `save_plan`). Seen by the upstream check's `mcp` and `plan` scenarios, 2026-12-14; its source still does it in 0.74.1 (2026-12-20) | none: the user trusts the folder (`gemini trust`, or `trustedFolders.json`) or turns folder trust off. The upstream check turns it off in its own home (`tools/agent-upstream/agents.mjs`). A sandboxed plan thread can't trust its folder itself: `trustedFolders.json` is locked. Gemini has an official flag for one session, `--skip-trust` (its source, 0.74.1; not tried), so [folder trust](../features/folder-trust.md)'s card could ask for it as it does for Cursor. Gemini doesn't refuse the session, though: it only leaves the servers out, so the host would have to ask before the first turn in every new folder | none: its design | Gemini starts the servers an ACP client passes in `session/new`, or Codync trusts its bots' folders |
