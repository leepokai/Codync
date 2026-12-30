---
description: Read when changing how a bot chat uses its default project's instructions, settings, skills or MCP servers.
---

# Project agent settings in the chat

A bot's chat runs in its own folder ([bot workspaces](bot-workspaces.md)), and its threads run in its projects. An
agent reads its native config from the folder it starts in, so since bots moved home the chat stopped seeing what its
default project keeps for agents: `.mcp.json`, `CLAUDE.md`, `.claude/settings.json`, skills, `AGENTS.md`,
`.codex/config.toml`, `.pi/mcp.json`. People keep this config native so the same setup works through Codync and over SSH with the
CLI, so Codync brings the project's own files into the chat, **live** (links, read when the session starts, or files
made again before each session opens), never as copies that drift. Host code: `host/src/agent/project_settings/`; the
agent facts (which files each agent reads, `.mcp.json`'s format, how a hook is made to run in the project) in
`host/crates/agent/src/project_config.rs`, `project_mcp.rs`, `pi/project.rs` and `project_hooks.rs`.

The chat stays in the bot's folder and threads keep working in the project; this changes only what the chat's agent
reads. It is the one way a project's agent config reaches the chat: a project given to the agent as a folder to work in
is given for its files ([task execution](bot-workspaces.md#task-execution)).

## What is linked, per agent

Only the default project's (the first in `projects`). Each file or folder entry it has is brought in; an agent reads
the ones that are its own (a Claude Code bot that falls back to Codex finds Codex's too).

| Agent | Project files | How |
| --- | --- | --- |
| Claude Code | `CLAUDE.md`, `.claude/CLAUDE.md`, `CLAUDE.local.md`, `.claude/settings.json`, `.claude/settings.local.json` | a link by the same name in the bot's folder; settings with [hooks](#hooks) are a file that follows the project's |
| Claude Code | `.claude/skills/*`, `.claude/agents/*`, `.claude/commands/*`, `.claude/rules/*` | one link per entry, so the bot's own entries of other names stay beside them |
| Claude Code | `.mcp.json` | read at session start; each server handed to the session with Codync's (ACP `mcpServers`) |
| Codex | `AGENTS.md`, `.codex/config.toml`, `.agents/skills/*` | links; the config only in a trusted folder (below) |
| Pi | `AGENTS.override.md`, `AGENTS.md`, `CLAUDE.md` | context file links, with the bot's own context first |
| Pi | `.pi/mcp.json`, `.pi/skills/*`, `.agents/skills/*`, `.pi/prompts/*.md` | supplied by [the extension](#pi-project-trust) after Pi trust |
| Gemini CLI | `GEMINI.md`, `.gemini/settings.json` | links |
| Cursor | `.cursor/mcp.json`, `.cursor/rules/*` | links |
| OpenCode | `opencode.json` | link |
| DeepSeek Harness | `.dsh/skills/*` (it reads `.agents/skills/*`, above, too) | one link per entry |

- **Links** are symlinks. On Windows, where a symlink needs Developer Mode or the right to make one, a refused symlink
  (error 1314) becomes a junction for a folder (as live, and needing no right) and a copy for a file (written whole, or
  not at all); each sync (before each session opens) remakes a copy that fell behind its project file, so the next
  session still reads the project's file as it is. Never a hard link: an in-place edit of the project's file would
  change it too, and once that file was saved anew the bot's would match neither, reading as the user's. A copy is
  recorded as one, with the SHA-256 of what Codync put there: a copy the user edited in the bot's folder is theirs
  from then on, like a link they pointed elsewhere. A link that can't be made at all is left out, counted
  (`project_settings_link_failed`, once per bot and reason a host run: every sync tries again) and recorded,
  and settings show it as *Couldn't link it*. Codync records the links it made, each with its target, in
  `<data>/bots/<id>/project-links.json` and only ever removes those, while they still point where it made them: one
  the user pointed elsewhere is theirs from then on. A link the user made at the place, even to the same project
  file, is theirs too: settings show the file as linked (it is), and Codync never records or removes it. It lists its
  links in the folder's `.git/info/exclude`, so the bot's
  [versions](bot-workspaces.md#versions) never save them. Deleting the bot removes its links, the Codex trust Codync
  added for its folder, and the record.
- **`.mcp.json` isn't linked**: Claude Code would start its servers in the bot's folder, where a relative path
  (`node ./mcp/server.js`) is wrong, and a server that fails would just be missing. Instead each local server runs
  through `codync-host mcp project --bot … --name … --dir <project> -- <command> <args>` in the project folder, with
  `${VAR}` and `${VAR:-default}` filled in from the agent's environment as Claude Code does. The server's `env` goes
  in the wrapper's environment (`CODYNC_PROJECT_MCP_ENV`), never its command line, which other local users can read.
  A server the user turned off in Claude Code (`disabledMcpjsonServers` in the project's `.claude/settings.json` or
  `.claude/settings.local.json`, and the user's settings and the project's entry of `.claude.json` of the login the
  chat runs on: its login profile's `CLAUDE_CONFIG_DIR` (`<dir>/settings.json`, `<dir>/.claude.json`), else the one
  saved for Claude Code or the host's, else `~/.claude/settings.json` and `~/.claude.json`) isn't handed over, nor
  listed. Remote servers (`type`
  `http` / `sse`) go to the session as they are, their `${VAR}`s filled in from the host's environment. Only for a
  Claude Code session: `.mcp.json` is Claude Code's file, so a bot whose agent isn't Claude Code doesn't list it in
  settings, isn't offered it, and its instructions don't mention its servers.
- **When it is read**: links are made again before the chat opens a session (a new conversation, or one resumed when
  the agent starts), so a skill added to the project later appears then; a linked file's edits apply at once, to the
  next session that reads it. A change of the answer, or of the default project, starts the agent again before its next
  turn (it resumes its session).
- **The bot's instructions** say the chat uses its default project's settings, that their paths are relative to the
  project, and that a file of the bot's own of the same name comes first (`chat::context`).

## Hooks

Claude Code runs a hook from the folder its session started in and names that folder in `CLAUDE_PROJECT_DIR`; an
environment variable or the settings' `env` doesn't change it (tested with 2.1.354). In a bot's chat that is the bot's
folder, so a hook that runs the project's script (`node "$CLAUDE_PROJECT_DIR/tools/guard.mjs"`) found none, failed at
every tool call, and what it guards went unguarded. So a `.claude/settings.json` or `.claude/settings.local.json` with
command hooks isn't linked: Codync writes the project's file into the bot's folder with each command run in the project
(`codync_agent::project_hooks`): `CLAUDE_PROJECT_DIR` is the project, and a hook that starts in the bot's folder starts
in the project. Nothing runs that didn't before: the same hooks, once the user allowed the project's settings.

- The file is made again at each sync (before each session opens) when the project's changed, and a link takes its place
  when the hooks go. An edit of the project's hooks therefore reaches the next conversation or agent start, not the
  session under way. It is recorded with the SHA-256 of what Codync wrote, readable by the user only (settings can hold
  secrets), and settings show it as *Linked*.
- **An edit in the bot's folder stays there**: an *Always allow* writes its rule into `.claude/settings.local.json`,
  which is then the bot's own file when the project's has hooks (through a link it lands in the project's). Codync no
  longer copies the project's other settings over it, but keeps its hooks in step with the project's (also when those
  left run no command, or go and come back, alone or with the project's whole file), and takes them out when the
  project's settings are turned off, as long as the file still holds the hooks Codync put there. While the project's
  file can't be read (saved half-edited), the last hooks stay in it.
- **Limits**: only the hooks in those two settings files are made to run in the project. Hooks written in a skill's or
  a subagent's own file, and in other agents' config (Codex, Gemini CLI), reach the chat as they are, through a link,
  so a path to the project's script may not be found there. On Windows a hook with `args` gets the project's path but
  starts in the bot's folder (there is no shell to change it).
- **Not verified**: hooks on Windows (Git Bash, PowerShell, `args`) haven't been run with Claude Code there; the
  PowerShell form has a unit test of its text only.
- A hook that fails in such a chat (any exit code but 0 and 2, which refuses the call) is counted as
  `project_hook_failed`, with whether it looked for a file in the bot's folder; Claude Code reports it because the
  session asks for `--include-hook-events`.

## When a name is already taken: the bot's own comes first

The user's rule: when the bot's folder already has its own file (`CLAUDE.md`, `AGENTS.md`, or any other of the same
name), the bot's own wins. Codync never overwrites or moves it, nor a link someone else put there.

- **Layered** where the agent reads two: the bot's own `CLAUDE.md` stays, the project's is linked as
  `.claude/CLAUDE.md` (Claude Code reads both `./CLAUDE.md` and `./.claude/CLAUDE.md`), and the instructions say the
  bot's comes first. Settings show it as *Under the bot's own*. That place is the project's own `.claude/CLAUDE.md`'s
  too: each place goes to the first file that claims it, in the table's order, so with a `CLAUDE.md` of the bot's own
  the project's root `CLAUDE.md` takes `.claude/CLAUDE.md` and the project's `.claude/CLAUDE.md` is kept out (*Not
  used: the bot has its own*; Claude Code reads one file there).
- **`AGENTS.md` for Claude Code**: Claude Code reads `AGENTS.md` only in a folder without a `CLAUDE.md` (the crate's
  `Item::stands_in_for`). When the project has `AGENTS.md` and no `CLAUDE.md` and the bot's folder has a `CLAUDE.md`
  of its own, Codync also links the project's `AGENTS.md` at `.claude/CLAUDE.md` (if that place is free), so Claude
  Code reads it under the bot's own; that holds whether the project's `AGENTS.md` is linked by name or kept out by
  an `AGENTS.md` of the bot's own (`links::plan`, `Planned::stand_in`). Without a `CLAUDE.md` of the bot's own there
  is no second link: Claude Code reads the `AGENTS.md` in the bot's folder, the project's link or the bot's own.
  Settings show the file's status by its name (linked, or *Not used: the bot has its own*).
- **Kept** where the agent reads one: `AGENTS.md` (Codex reads one per folder), `.claude/settings.json` (Claude Code
  has no project-level slot under it; key by key merging would need a copy), a skill of the same name. The project's
  isn't linked by that name (a kept `AGENTS.md` can still go under the bot's own `CLAUDE.md`, above); settings show it
  as *Not used: the bot has its own*.
- **MCP server names**: Codync's servers (`chat`, `memory`, …), the bot's connectors and the bot's own `.mcp.json`
  keep their names; a project server named like one of them goes to the session as `project-<name>`. Settings show
  the new name.

## Pi project trust

The chat needs **Use project settings**. Pi reads the first context file in its folder in this order:
`AGENTS.override.md`, `AGENTS.md`, `AGENTS.MD`, `CLAUDE.md`, `CLAUDE.MD`. An existing bot context takes priority
over all project context files. Shared paths keep their usual agent headings in the file list.

For dynamic resources the host also requires a saved yes in the Pi login's `trust.json` (under
`PI_CODING_AGENT_DIR`, by default `~/.pi/agent`). It checks the project's real path and then each parent,
stopping at the first boolean. A refusal, missing decision or unreadable store keeps them out and shows a file
error with the remedy. The host never writes Pi trust or passes `--approve`. Session-only consent and global
trust defaults don't grant project access through this bridge. A Pi task still uses its actual folder and Pi's
own trust and discovery.

- The host sends absolute paths for skills and prompt templates through the Pi extension's
  [resources_discover](https://docs.earendil.com/pi/latest/extensions#resources_discover) handler. A bot entry
  at the same path wins. Prompts appear under Commands. Chat skips project packages, extensions, themes,
  system prompt replacements and `.pi/settings.json`, which can load executable resources.
- [Pi's MCP file](https://docs.earendil.com/pi/latest/mcp) uses `mcpServers`. Complete enabled stdio and HTTP
  entries go to `registerMcpServer` in the existing extension, separately from ACP. Stdio starts in the project
  or its configured `cwd` resolved there. Pi still reports the chat folder as the MCP session root. Pi handles
  environment expansion, exposure, headers and timeouts. Review `!` commands in environment values or headers
  before trusting the project. These are evaluated by Pi, outside the server's configured working directory.
  Global, bot, connector and built-in names are reserved. Collisions get `project-` and a number if needed.
  Chat ignores file-wide options such as `autoEnableCodemode`. Global-only overrides and project `auth` are unsupported and reported. Only names and errors reach clients.
  Registration requires Pi 0.99+ with its MCP extension enabled. Listed servers can still fail to connect.
- Before a Pi chat turn, the host checks the project and trust again. A changed launch payload or trust result
  retires the process, including when settings are turned off. The connection retains a digest. Project MCP
  configuration and dynamic resources stay out of the bot's directory. Code in `host/src/agent/project_settings/pi.rs`
  and `host/crates/agent/src/pi/project.rs`.

## Codex trust

Codex reads a folder's `.codex/config.toml` only when that folder is trusted in its own config
(`[projects."<real path>"] trust_level = "trusted"` in `$CODEX_HOME/config.toml`; a `-c` override isn't read for it,
tested with codex-cli 0.172). A folder without an entry of its own counts as its git repository's root does, as in
Codex; the path is the real one, without Windows' `\\?\` prefix. Codync follows the user's own decision: for a bot that runs Codex (its agent, a fallback
or its threads'), when the project is trusted in Codex, it adds the bot's folder as trusted too, and takes that entry
out again when the link goes (only an entry it added). When the project isn't trusted, the file is still linked but
settings show *Codex doesn't trust this project yet*, with how to fix it: open the project once with `codex` and trust
it. The project is checked first, at every sync (before a session opens, and when the answer or the default
project changes): once the project isn't trusted (the user took it back, or the default project is another one),
the entry Codync added for the bot's folder is taken out, so a project nobody trusted never reads through the bot's
folder; an entry the user made for the folder is never touched. The config is each Codex login's the bot runs (its
own agent, a fallback, its threads'): `CODEX_HOME` of its login profile (an account's folder), else the one saved for
Codex in Codync, else the host's, else `~/.codex`; one written through a profile's link is written where it points.
Every read, change and write of a Codex config is one step under a host-wide lock, and the file is replaced whole
(written beside it, then renamed), so two bots never write over each other's entry and Codex never reads half a file.

## When a Claude Code project MCP server fails

`codync-host mcp project` passes the server's stdio through and keeps the end of its stderr. When it can't start the
command, or the server ends before it ever answered, it calls the host (`projectMcpFailed {botId, name, stage:
start | exit, error}`, loopback only), and the chat gets an error notice: "The project's MCP server db (.mcp.json in
/code/app) didn't start: couldn't start node: …", at most once in 10 minutes per server. Ending by a signal (the agent
closing the session) isn't a failure, nor is any end of a server that answered (the session closing its pipes). A remote server's failure isn't seen by Codync. A server in a linked
`.codex/config.toml` is started by Codex itself, from the bot's folder: give it a `cwd` there if it uses relative
paths.

## Asking

`BotConfig::projectSettings` holds the answer, `{project, on}`; it counts only while `project` is the default project,
so a new default project is asked about again. Only the host and `setProjectSettings` change it (`updateBot` ignores
the field, as it does `lead`).

- **Bots that already have a project** (Pi gets an offer instead), at the first host start with this version (kv `project_settings.migrated`,
  once): each whose default project has agent config is turned **on** without asking, and its chat gets one info
  notice saying so and where to turn it off. Recommended over asking: these bots ran in their project before they
  moved home and read exactly these files, so this gives back what they had; a question per bot would be the same
  question dozens of times, and one bulk question would still interrupt every user for a default nearly everyone
  takes. The rest stay unasked.
- **A new bot, or a bot whose default project changes** to one with agent config: its chat gets an offer, an info
  notice with `projectSettings: <project>` and two actions, **Use project settings** and **Not now**
  (`setProjectSettings {botId, on, via: "offer"}`). The answer is written into the notice
  (`projectSettingsAnswer: on | off`), which then shows no actions. A project without agent config asks nothing.

## Wire

`setProjectSettings {botId, on, via?: "offer" | "settings"}` → `{bot}`. Each agent bot gains `projectSettings` (null without a
default project, or when it has no agent config and isn't on):

```json
{"project": "/code/app", "state": "ask | on | off",
 "files": [{"path": "CLAUDE.md", "name": "CLAUDE.md", "agent": "claude",
            "category": "instructions | settings | mcp | skills | agents | commands | rules",
            "status": "linked | layered | kept | untrusted | failed",
            "at": ".claude/CLAUDE.md", "servers": [{"name": "memory", "as": "project-memory"}], "error": "…"}]}
```

`category` is what the file is for (`project_config::Category`, an agent fact) and `name` its name within it: a
folder's entry by its own name (`animate` for `.claude/skills/animate`), a file by its path. `at` only when it is
linked somewhere else (layered); `servers` on MCP files, `error` on those files and blocked Pi resources. Additive: older apps ignore it, and
`updateBot` ignores what they send back; an app reading a host without `category` puts every file in one *Files*
group under its path.

Building it scans the project and reads config files, and a bot's snapshot is built under the hub's event lock, so
the host keeps each bot's value in memory (`project_settings::Cache`) and snapshots only read it. It is rebuilt off
the lock whenever it may change: each sync (an answer, a session opening, the migration) and each create or update of
the bot. A snapshot whose bot config changed since (or that was never built) carries the last value, or null, and a
blocking refresh sends the bot again once it differs. A file added to the project shows at the next of these.

## Clients

All four show the same things:

- **The offer** in the chat: the notice's text, then **Use project settings** (primary) and **Not now** while the
  bot's `projectSettings.state` is `ask` for that project and the notice has no `projectSettingsAnswer`. The terminal
  UI: the notice, and `p` / `n` keys on it (or the settings field).
- **Bot settings → Workspace → Project agent settings**, under Projects, shown when `projectSettings` isn't null: a
  switch *Use the project's agent settings in the chat* (on = `state` `on`), the default project's name, and the
  files, grouped so a project with dozens of skills stays easy to scan (below). Each file shows its status:
  *Linked*, *Under the bot's own* (layered), *Not used: the bot has its own* (kept), *Codex doesn't trust this
  project yet* (untrusted, with the fix in a line under it), *Couldn't link it* (failed; a status a client doesn't
  know shows none), and for `.mcp.json` or `.pi/mcp.json` its servers (`name → as` where renamed) or its `error`. Turning it off
  removes the links; the files stay in the project (a settings file edited in the bot's folder stays there, without
  the project's [hooks](#hooks)).
- **Agents**: each agent's heading (its icon and name) folds all its groups at once, with a turning chevron; folded,
  it sums up all its files' statuses the same way a group does (*17 linked · 1 not used*, in the attention color when
  a group has a problem). Agents start open; a fold is kept **on this device** for every bot, by agent id
  (`foldedProjectAgents`: desktop pref, iPhone `@AppStorage`, Android `codync-ui` shared preferences; the terminal
  keeps it for the run, like its roster folds). A filter with text opens every agent with a match, and a tap on an agent's
  heading meanwhile changes nothing.
- **Groups**: by agent (its icon and name, in the order the host lists them), then by `category` in a fixed order
  (Instructions, Settings, MCP servers, Skills, Subagents, Commands, Rules; a category a client doesn't know, or none,
  is *Files*). A group's heading is foldable: its title, its count, and a summary of its statuses, most problematic
  last (*12 linked*, *11 linked · 1 not used*; also *under the bot's own*, *not trusted*, *couldn't link*). Groups
  are **folded** by default; a group with a problem (kept, untrusted, failed, or an `error`) starts **open** and its
  summary shows in the attention color. The user's own fold or unfold wins for as long as the screen is open, also
  across a filter that hides the group for a while. Inside
  a group a file shows by its `name` (no repeated `.claude/skills/`), on one line, truncated at the end; its full
  path is the tooltip (desktop), a long press that offers *Copy path* (iPhone, Android), or the line itself (terminal).
  The shared logic (groups, order, summary, filter) is a pure function each client tests: desktop
  `views/bots/project-settings.ts`, CodyncKit `ProjectSettings.swift`, Android core `ProjectSettings.kt`, terminal
  `tui/app/project_groups.rs`.
- **Filter**: past 6 files a search field *Filter files* sits above the groups. It matches a file's name or path,
  case-insensitively; while it has text every group with a match shows open with only its matches, the others hide,
  and nothing matching shows *No files match*. Leading and trailing spaces don't count, and once a live update leaves
  6 files or fewer the field goes and its text no longer filters.
- **Motion**: folding animates (`Motion`/`Reveal` on desktop, `Motion.layout` on iPhone, `Motion` on Android), and
  the chevron turns.
- **Terminal UI**: the form field shows the switch's lines, then one line per group (`▸ Claude Code · Skills  12
  linked`, `!` and the amber color on a group with a problem), at most 12, then "and N more". Enter on the field
  opens the files on a sheet of their own, each agent's heading over its groups: ↑/↓ move, Enter or → opens an agent
  or a group, ← closes it (or, on a file, goes to its group's heading),
  typing or a paste filters (Backspace erases, Esc clears the filter, then closes), and a file's line shows its full
  path.
- **An answer** the terminal UI shows at once; when `setProjectSettings` fails, it shows the answer before again (an
  offer's keys come back) with the error.

## Analytics

`pi_project_settings` counts Pi chat launches with project settings by outcome (ready, untrusted, invalid).

`project_settings_set` (`on`, `via`, `files`, `agent`), `project_settings_offered` (`files`),
`project_settings_migrated` (`count`), `project_settings_link_failed` (`reason`; once per bot and reason a host run),
`project_mcp_failed` (`stage`: `start` | `exit`), `project_hook_failed` (`event`, `reason`: `bot_folder` | `not_found` |
`other`; once per bot, event and reason a host run). Never paths, file names, server names or commands.
