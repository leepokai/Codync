# Grok Build

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| Not a defect: Codync's MCP tools sit behind Grok's own `search_tool` / `use_tool`, not in the model's tool list by name, so the upstream check's `mcp` scenario (which calls `read_memory` by name or through some agents' own ways to their MCP tools, not this one yet) doesn't check the MCP path on Grok Build | none | none: its design | The upstream check calls MCP tools through `use_tool` (drop the `known` entry in `tools/agent-upstream/accepted.json` then) |
| Not every build answers ACP's extension name `_x.ai/billing`, and the 1.0.75 binary names `x.ai/billing` | `host/crates/agent/src/usage/grok.rs`: asks `x.ai/billing`, then `_x.ai/billing` | No issue opened: seen only in the binary's strings, with no login to run it | The oldest build we support answers one name |

## Fork

Checked 2026-11-15 for threads ([spikes](../archive/background-tasks-plan-2026-11-15.md#spikes)). `initialize` advertises no `sessionCapabilities.fork` (grok 1.0.77, `grok agent stdio`; it has `list`, `resume`, `close`). Nothing further was run: not signed in here (`session/new`: `Authentication required`), so a thread starts from a brief. Not a defect: the capability is optional.
