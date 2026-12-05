// The composer's `/` commands. While the draft is just `/partial`, all of them: Fast mode runs here
// through the host's `updateBot`, `/new` through `newSession` (the bot menu's New session, without its confirm); a skill fills in `/<id> `, and the host turns that message into "read this skill first"
// (host/src/market/skills.rs `expand_command`). A group lists its members' commands: Fast mode
// for all of them, and every skill one of them has. A bot's own chat then lists its agent's commands (`agentCommands`),
// which fill in `/<name> ` and reach the agent as typed. A `/` later in the text (skill-chips.ts `slashTrigger`) offers
// only the skills, Codync's and the agent's own the host hands over by file (`skill`): the others work only at the start
// of a message. docs/features/marketplace.md, "Commands".
import { isBelow } from '../../../shared/compat.ts'
import { fastModeDetail, fastModeShown, fastModeState, groupFastMode, type FastModeState } from '../../../shared/fast-mode.ts'
import { runningAgent } from '../../../shared/fallbacks.ts'
import type { Bot } from '../../../shared/models.ts'
import type { ChipSkill, SlashPlace } from './skill-chips.ts'

export type SlashAction = { kind: 'fast' } | { kind: 'side' } | { kind: 'new' } | { kind: 'plan' } | { kind: 'skill'; id: string } | { kind: 'agent'; agent: string; skill: boolean }

export interface SlashCommand {
  /** What follows the `/`. */
  name: string
  icon: string
  title: string
  detail: string
  warning: boolean
  action: SlashAction
}

/** The command name being typed after a leading `/`, before any space; otherwise null. */
function slashQuery(draft: string): string | null {
  return /^\/\S*$/.test(draft) ? draft.slice(1) : null
}

/** The first host that answers `/side` off to the side; an older one would run it as a turn of the bot's. */
const SIDE_HOST = '2.55.0'

/** The first host that reads a `/<skill id>` later in a message too; an older one reads only one starting it. */
const MID_TEXT_SKILL_HOST = '2.57.1'

/** The first host that draws `/new`'s New session divider; with an older one only the bot menu's confirmed New session shows. */
const NEW_SESSION_HOST = '2.57.3'

/** Whether the computer's host reads a skill named later in a message (an unknown version is taken as current). */
function readsMidText(hostVersion: string | undefined): boolean {
  return !hostVersion || !isBelow(hostVersion, MID_TEXT_SKILL_HOST)
}

/** The bot's built-in commands; a group's Fast mode is its members' (`groupFastMode`). `planThreads`: the host's
 * `hello.planThreads`. */
function builtIn(bot: Bot, members: Bot[], hostVersion: string | undefined, planThreads: boolean): SlashCommand[] {
  const fast = bot.kind === 'group' ? groupFastMode(members) : ownFastMode(bot)
  const fastCommand = fast ? [{ name: 'fast', icon: 'bolt', title: 'Fast mode', detail: fast.detail, warning: fast.state === 'refused', action: { kind: 'fast' as const } }] : []
  // `/side` is a host command: one read-only question from the chat so far. Only a bot's own chat, never a group.
  const side = bot.kind !== 'group' && (!hostVersion || !isBelow(hostVersion, SIDE_HOST))
  const sideCommand = side ? [{ name: 'side', icon: 'questionmark.circle', title: 'Side question', detail: 'Ask one question about the chat so far, without tools or a new turn (Claude Code bots)', warning: false, action: { kind: 'side' as const } }] : []
  // `/new`: the bot menu's New session, typed. Only a bot's own chat, as the menu.
  const newSession = bot.kind !== 'group' && (!hostVersion || !isBelow(hostVersion, NEW_SESSION_HOST))
  const newCommand = newSession ? [{ name: 'new', icon: 'arrow.counterclockwise', title: 'New session', detail: 'Start over with a fresh context; the messages above stay in the chat', warning: false, action: { kind: 'new' as const } }] : []
  // `/plan` is one too: a plan thread on the topic, opened from the chat. A bot's own chat, on a host with plan threads.
  const planCommand = bot.kind !== 'group' && planThreads ? [{ name: 'plan', icon: 'list.bullet.clipboard', title: 'Plan', detail: 'Plan it in a read-only thread before any work starts', warning: false, action: { kind: 'plan' as const } }] : []
  return [...fastCommand, ...sideCommand, ...newCommand, ...planCommand]
}

/** A bot's own Fast mode, while it shows it. */
function ownFastMode(bot: Bot): { state: FastModeState; detail: string } | null {
  return fastModeShown(bot) ? { state: fastModeState(bot), detail: fastModeDetail(bot) } : null
}

/** The commands the agent a bot runs on lists, drawn with that agent's logo. */
function agentCommands(bot: Bot): SlashCommand[] {
  const agent = runningAgent(bot)
  return bot.agentCommands.map((c) => ({ name: c.name, icon: '', title: c.name, detail: c.description || (c.hint ?? ''), warning: false, action: { kind: 'agent', agent, skill: c.skill === true } }))
}

/** A skill: Codync's, or one of the agent's own the host hands over by file. It counts later in the text too, as a chip. */
export function isSkill(command: SlashCommand): boolean {
  return command.action.kind === 'skill' || (command.action.kind === 'agent' && command.action.skill)
}

/**
 * Built-in commands, then the bot's skills (ids in `bot.skills`; a group's `members` have them), then a bot's
 * agent's own commands, whose name (or, for Codync's, title) holds `query`. `hostVersion` is the computer's host's.
 */
export function slashCommands(bot: Bot | null, query: string, installedSkills: { id: string; name: string; description: string }[], members: Bot[] = [], hostVersion?: string, planThreads = false): SlashCommand[] {
  if (!bot) return []
  const enabled = bot.kind === 'group' ? members.flatMap((m) => m.skills) : bot.skills
  const skills = installedSkills
    .filter((s) => enabled.includes(s.id))
    .map((s): SlashCommand => ({ name: s.id, icon: 'book.pages', title: s.name, detail: s.description, warning: false, action: { kind: 'skill', id: s.id } }))
  const all = [...builtIn(bot, members, hostVersion, planThreads), ...skills, ...(bot.kind === 'group' ? [] : agentCommands(bot))]
  return matching(all, query)
}

/** The commands whose name (or, for Codync's, title: an agent command's is its agent's name) holds `query`. */
export function matching(commands: SlashCommand[], query: string): SlashCommand[] {
  const q = query.toLowerCase()
  return commands.filter((c) => c.name.toLowerCase().includes(q) || (c.action.kind !== 'agent' && c.title.toLowerCase().includes(q)))
}

/** A draft that is just a built-in command (`/fast`): sending it runs the command. */
export function builtInCommand(bot: Bot | null, draft: string, members: Bot[] = [], hostVersion?: string, planThreads = false): SlashCommand | null {
  const name = slashQuery(draft.trim())
  return bot && name !== null ? (builtIn(bot, members, hostVersion, planThreads).find((c) => c.name === name) ?? null) : null
}

/**
 * What a `/` offers: every command for a whole-draft `/partial`; later in the text only skills (`isSkill`), and none on a host that
 * reads a skill only at a message's start.
 */
export function offeredAt(commands: SlashCommand[], place: SlashPlace, hostVersion?: string): SlashCommand[] {
  switch (place) {
    case 'wholeDraft': return commands
    case 'midText': return readsMidText(hostVersion) ? commands.filter(isSkill) : []
  }
}

/**
 * What a chip shows for each skill among `commands`, by id; none on a host that reads a skill only at a message's
 * start, where a `/<id>` stays plain text.
 */
export function chipSkills(commands: SlashCommand[], hostVersion?: string): Map<string, ChipSkill> {
  if (!readsMidText(hostVersion)) return new Map()
  return new Map(commands.filter(isSkill).map((c) => [c.name, { title: c.title, detail: c.detail, source: c.action.kind === 'skill' ? 'codync' : 'agent' }]))
}

/**
 * What Return does with `picked` highlighted while `query` follows the `/`: run it, except a skill or agent command
 * whose name is already typed out, which sends.
 */
export function returnRuns(picked: SlashCommand, query: string): boolean {
  return picked.action.kind === 'fast' || picked.action.kind === 'new' || isChatCommand(picked) || query !== picked.name
}

/** A host command that fills in `/<name> ` and works only in a bot's own chat, never in a thread: `/side`, `/plan`. */
export function isChatCommand(command: SlashCommand): boolean {
  return command.action.kind === 'side' || command.action.kind === 'plan'
}
