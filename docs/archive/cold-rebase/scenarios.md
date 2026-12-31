---
description: Read when you ask what each change to a bot did to a running session before the rebase, and what was decided for it.
---
# Every scenario, before and as decided

Everything that changed a session's instructions, tool list or MCP servers when this was planned. *Today* is 2026-12-19, before the plan, and *New* what was decided. How it works now: [changes in a session](../../features/context-and-memory/changes-in-a-session.md).

*Prefix* names what the change touches in the cached request: the system prompt
(**system**), the tool definitions (**tools**), or only later messages (**messages**).

| # | Scenario | What changes | Prefix | Today | New |
|---|---|---|---|---|---|
| 1 | Memory files change (the bot's, shared, dreaming, an edit on the computer) | the `bot_memory` index and `MEMORY.md` the opening holds | messages | `<memory_update>` line on the next message | warm patch `memory` (same line); the next rebase renders the opening at the current revision |
| 2 | Shared memory turned on or off for the bot | the memory section | messages | one line, `memory::shared_switched` | warm patch `memory_switch`; folded in |
| 3 | Name, description, skills, projects, project settings line | `agent_profile`, `bot_skills` | messages | `<agent_profile_update>`, only the changed parts | warm patch `profile`; folded in |
| 4 | Lead role given or taken | the profile, and the `chat` server's `--lead` tools (`open_plan`) | messages; tools stale | profile update only; the tool stays as the session opened with it | warm patch `profile`; the rebase opens the `chat` server with the current `--lead` |
| 5 | A host update adds or changes a paragraph of the instructions (`context::Missing`, `PRECEDENCE`) | `codync_instructions` | messages | told once (`codync_note kind="instructions"`), `PRECEDENCE` with every message | warm patch `instructions`; folded in |
| 6 | Instructions re-rendered after the memory move (`context::invalidate`) | the whole prompt | system | re-rendered on the next turn, warm or not; a resumed Claude ignores it and its profile updates are lost ([the finding](../cold-rebase.md#what-held-before-this-plan)) | becomes a pending rebase (idle, else cold) |
| 7 | A connector turned on or off for the bot | MCP set | tools (deferred on Claude Code: none) | agent restarts before its next turn, reopening with the new set | off: now, a safety boundary (the tools go); on: [decision 1](../cold-rebase.md#decided) |
| 8 | A connector the bot asked for is set up (`request_connection` completes) | MCP set | tools | restart before the next turn, "Continue your work" note | as 7 "on", [decision 1](../cold-rebase.md#decided) |
| 9 | A connector the bot has is edited (credentials) | its proxy process; tools usually the same | none, when the tools are the same | restart before its next turn | unchanged: the restart keeps prompt and tools, so it is cache-safe |
| 10 | A connector paused or back (`market::unavailable`) | MCP set | tools | left out of new sessions; back through `RefreshTools` | warm patch `connectors` ("paused", "back"); folded in at the rebase |
| 11 | Computer use turned on or off (`cfg.computer`) | the computer MCP server | tools | restart before the next turn | as 7 |
| 12 | Remote computers turned on or off (plan A) | the `<computers>` block; the `remote` server's tools are stable | messages | being built as an update note | warm patch `computers`; the `<computers>` block rendered anew at the rebase |
| 13 | Team management turned on or off (`manage_team`) | the `manage` server | tools | restart | as 7 |
| 14 | Codync's memory turned on or off | the `memory` server (always loaded) and the memory section | tools, system | restart | off: now (the user withdraws it); on: as 7 "on" |
| 15 | The harness's own memory kept or not (`own_memory::kept`) | what the agent reads at start (its own memory prompt) | system (the agent's) | restart; resumes, or a new session if it can't | waits for the rebase (warm patch `settings`); a new session where it can't resume stays as today |
| 16 | Claude Code's session messaging (`agent_messaging`) | the agent's settings | none known | restart | waits for the rebase |
| 17 | The project's agent settings linked or not (`.mcp.json`, links) | MCP set, links | tools | restart | as 7 |
| 18 | The size the agent compacts at (`agent_compact_at`) | the agent's settings | none | restart | waits for the rebase |
| 19 | Turbo crossed, the sandbox, folder trust | the process's permission boundary | none | restart | unchanged: safety, applied now |
| 20 | Sign-in replaced, a cloud computer's keeper restarted | the process's credentials | none | restart (`restart_stale`, `keeper_restarted`) | unchanged: prompt and tools stay, so it is cache-safe |
| 21 | Model, folder, agent or another login | a new session (or a model switch, which has its own cache) | all | restart with a recap | unchanged: a new session is a fresh render. The cache is cold by definition, so a switch inside the session counts as cold for the rule |
| 22 | Fast mode, effort (where they keep separate caches) | the live session | cache lost | set on the live session | unchanged; the next turn counts as cold for the rule |
| 23 | An agent dropped Codync's servers (OpenCode, `ServersLost`) | MCP set | tools | restart, reopening with them | unchanged: a repair |
| 24 | A compaction | the conversation layer | messages | patches sent again after it | every compaction Codync triggers (manual, threshold, idle) is a rebase ([every compaction](design.md#every-compaction-is-a-rebase)); the agent's own mid-turn compaction at its limit can't be: patches sent again after it, as today, and the condition applies once the turn ends |
| 25 | Rollover (a large conversation gone cold, or long away) | a new session from a handoff | all | handoff card | unchanged, and it goes before a rebase |
| 26 | *New session*, `/new` | a new session | all | fresh render | unchanged |
| 27 | A thread's or group chat's session, a workflow step's | each has its own snapshot | as above | as above | no rebase; a thread is [compacted beside its work](../../features/context-and-memory/compact-beside-work.md) |
| 28 | A host update changes Codync's own MCP tool descriptions or server instructions | tools | tools | the next process start loads them; on a warm reopen (after the idle stop) a cache write on agents that load tools upfront | unavoidable, since the old host's servers are gone: a host update counts as a cold point for the rule, and the next rebase folds whatever else waits |
| 29 | The project's `.mcp.json` edited on disk | MCP set | tools | read again on every reopen (`project_settings::session_servers`) | warm reopen keeps the recorded set (above); warm patch `connectors`; folded in |
| 30 | A server renamed to avoid a clash with the agent's own config (`mcp_names::avoid_clashes`) | MCP names | tools | renamed again on every reopen | warm reopen keeps the recorded names; folded in |
| 31 | Composio turned on or off | the `composio` server | tools | in the set on the next start | as 7 |

The safety rows (7 off, 14 off, 19, 20) stay immediate: "guide, don't fence" exempts permission and isolation
boundaries ([overview](../../architecture/overview.md#guide-agents-dont-fence-them)). A tool the user took away goes at
once, even at the price of a cache write.
