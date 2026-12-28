---
description: Read before you change the import of Grok Bot agents, or when an export file doesn't import as expected.
---

# Bot import

People coming from Grok Bot (or from an app that already imported their Grok Bot agents) bring their agents
over in one step: an export file (`.zip`) on this computer becomes bots and group chats with their
instructions, avatars, skills, routines, memories and workspace files. Chats aren't copied; the export
keeps what matters in them as memories.

## Flow

1. The user adds the export skill to an agent in Grok Bot. The skill is `host/src/import/export-skill.md`
   (`EXPORT_SKILL`); the desktop app copies it (**+ → Import bots… → Copy export skill**, host method
   `importSkill`) and `codync-host import --skill` prints it.
2. They ask that agent "Export my agents for Codync". It writes `~/Downloads/codync-export-<date>.zip`.
3. They choose the file: desktop **+ → Import bots…** (`app:pickExport` opens the dialog in the main
   process and returns a path), or `codync-host import <file>` (`--dry-run` lists it, `--only a,b` picks
   agents). Both call `previewImport` then `importBots` with the path; both methods are loopback only
   (`LOCAL_ONLY`), since the path is on this computer.

Phones and the terminal UI have no import screen: the export file is on the computer, and the CLI covers
the terminal.

## Export (`host/src/import/export.rs`)

Settings → General → **Bots → Export…** (desktop; `app:saveExport` opens the save dialog in the main process and
returns a path) or `codync-host export <file>` call `exportBots {path}` (loopback only, `LOCAL_ONLY`; hosts that
have it say `hello.botExport`). It writes every bot and group chat (not thread or plain bots, nor a group another computer owns) in Codync's own
`codync-import.json` format, so the import below reads it back: name, description, `provider` (the agent),
`avatarColor` / `avatarShape`, the custom icon as `avatar.png`, the section (as `settings.sidebarSections`), each skill
the bot has on or wrote (whole folder, without links or what the import leaves out; one that would take the file past
the import's 5000 files or 500 MB is left out with a warning), routines (one per trigger: cron as `custom`, intervals in whole
minutes, hours or days, future one-time runs; webhook and event triggers are left out with a warning) and the facts of
its `MEMORY.md`. Groups become `channels` with their first member as lead. Keys come from the name (`bot`, `bot-2` for
names without ASCII letters). The zip is written to `<file>.part` and renamed when complete. Chats, connectors, keys,
workspace files and other memory notes aren't exported. Counts as `bots_exported` in analytics.

Settings → General → **Bots** also opens the import sheet (**Import…**), beside **+ → Import bots…**. Phones and the
terminal UI have neither, for the same reason as the import: the file is on the computer.

## Formats (`host/src/import/manifest.rs`)

| Manifest | `format` | Written by |
| --- | --- | --- |
| `codync-import.json` | `codync-bot-import` | Codync's export skill |
| `openbot-import.json` | `openbot-agent-import` | Other apps' Grok Bot export agents |
| `openbot-transfer.json` | `openbot-instance-transfer` | Those apps' own transfer files (agents, memories, sections) |

The three share one shape (agents with `key`, `name`, `title`, `description`, `avatar`, optional `avatarColor` / `avatarShape`, `skills`,
`routines`, `memories`, `files`; optional `channels`). `version` above 1 is refused. A manifest inside one
top-level folder is found too. An agent, group or routine that doesn't check out is left out with a
warning; the rest imports. An import reads only the first 200 agents and 200 group chats, the first 64 routines of a
bot or group and its first 512 memories; past those, both the import and the export say what is cut, with a warning.

## What each part becomes (`host/src/import/mod.rs`)

- **Bot**: `createBot` with defaults; `description` = title, then instructions. A transfer file's
  `provider` is kept when that agent runs on this computer, else the bot gets the default agent and a
  warning; its model isn't (other apps' model ids aren't ACP ids).
  Colors and shapes cycle through the avatar choices.
- **Avatar**: `setIcon` for `bot:<id>`; needs the computer signed in, else a warning and the default face.
- **Skills**: each folder becomes a skill of that bot's own (`add_custom_skill` written by the bot, on for
  it only), with the folder's other files beside `SKILL.md`.
- **Routines**: schedules map to cron, interval or one-time triggers (`schedule.rs`) in the routine's time
  zone (else this computer's).
- **Memories**: into the bot's `MEMORY.md` as imported facts, through the same path as the old memory move
  (`chat::memory::add_facts`): checked, capped, the rest into `earlier.md`. The count reported is what was
  written.
- **Workspace files**: copied to `imported/` in the bot's workspace.
- **Group chats**: a group of the imported members; its routines and memories go to its lead (or first
  member), since Codync keeps them per bot. A group whose bots already share one (two channels of the same
  members, or one the user made) isn't made again: a warning says it joins that group.

A bot whose skills or files fail is deleted again with the skills and `imported/` files it got; the others
carry on. Import counts as `bots_imported` in analytics (source and counts only).

## Safety (`host/src/import/archive.rs`)

Entries are listed before anything is read: at most 5,000 entries and 500 MB inflated. Paths that leave the
archive and links are skipped; so are `.env*`, `*private*key*`, nested archives, `.git` and `node_modules`
(reported back), and Mac zip noise (silently). Every manifest path of an agent must sit in
`agents/<key>/`, and keys are lowercase letters, digits and hyphens.
