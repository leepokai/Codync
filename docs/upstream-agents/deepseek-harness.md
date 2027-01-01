---
description: Read when a bot on DeepSeek Harness misbehaves, or before you change or drop what Codync works around in it.
---

# DeepSeek Harness

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| 0.1.0 releases (seen on 0.1.0-rc.6) have no `acp` profile: `dsh --profile acp` prints `profile acp does not exist` and exits during `initialize`, so the bot fails with only "agent process exited" | `host/crates/agent/src/backends/catalog.rs` (`OUTDATED`) + `backends::exit_reason`: the start error says the CLI is too old and gives the update command through Codync's own npm | none: later releases have the `acp` profile, nothing to report | Keep while users can still run a 0.1.0 `dsh` (the update hint is cheap) |
| A command's permission request names no command: its title is `bash` and nothing else (0.2.1-rc.5, seen by the [upstream check](../guides/test-stack/upstream-agents.md) on 2026-11-24) | none: the approval card can't show what will run | Not reported yet | The request carries the command |
| Goes on towards a session's goal in turns of its own and tells a client of neither their begin nor their end; only its goal tools' answers say whether it goes on (0.4.0-rc.1, the upstream check's `goal`, 2026-12-29). A prompt that comes in one is no defect: its bridge [queues it](https://github.com/deepseek-ai/DeepSeek-Harness/blob/dsh-v0.4.0-rc.2/packages/acp/acp/src/session.ts#L223-L290) behind the running round (`Capabilities::queues_prompts`; [seen in the cloud](https://github.com/leepokai/Codync/actions/runs/53048525780), 2027-01-01) | `host/src/agent/bot/untold_turns.rs` (`Capabilities::own_turns_untold`) and `goal_goes_on` in `host/crates/agent/src/acp/own_turns.rs` ([own turns](../features/chat-messages/own-turns.md)) | none | It tells when such a turn begins and ends |
| A goal can keep running after `session/cancel` ([upstream check](https://github.com/leepokai/Codync/actions/runs/52671942897/job/163006549681), 2026-12-30, 137 more model requests in 10 s). The [round driver](https://github.com/deepseek-ai/DeepSeek-Harness/blob/dsh-v0.4.0-rc.2/packages/goal/goal-round-driver/src/index.ts#L274-L301) can schedule another round between attempts. | `stop_unanswered` in `host/src/agent/bot/untold_turns.rs` closes the session even between rounds. The next message resumes it. | none | A cancel reliably pauses the goal even between rounds |

## Fork

Checked 2026-11-15 for threads ([spikes](../archive/background-tasks-plan-2026-11-15.md#spikes)). `initialize` advertises no `sessionCapabilities.fork` (deepseek-harness-acp 0.0.1 in dsh 0.2.1-rc.5, `dsh --profile acp`; it has `close`, `list`, `resume`), and `session/fork` answers `-32601 "Method not found": session/fork`, so a thread starts from a brief. Not a defect: the capability is optional.

## Skills

Checked 2026-12-17 in `@deepseek-ai/dsh-skill-filesystem` 0.3.0-rc.3 (its README, its source, and its provider run on sample folders), which the `acp` profile mounts with its defaults. The first of these with a skill's name wins:

1. `<project>/.dsh/skills`
2. `<project>/.agents/skills`
3. `~/.dsh/skills` (`$DSH_HOME/skills`)
4. `~/.agents/skills` (`$DSH_AGENTS_HOME/skills`)

It follows links, so a project's skills [linked into a bot's folder](../features/project-agent-settings.md) are read. Codync reads the same folders in the same order, except:

- A skill kept as one file (`.dsh/skills/<name>.md`) isn't in Codync's list of what the agent brings, which looks for `<name>/SKILL.md`; dsh itself still reads it, and the project's are linked.
- A skill in a folder inside another (`.dsh/skills/<group>/<name>/SKILL.md`) is in that list, though dsh reads only one level down.
- `DSH_HOME` and `DSH_AGENTS_HOME` aren't followed: Codync looks in the home folder.
- dsh's project is the nearest folder up with a `.git`; Codync looks only in the folder the agent starts in.
- dsh sends no `available_commands_update` over ACP (0.2.1-rc.5 and 0.3.0-rc.3), so its skills aren't in the `/` menu.
