// The composer's `/` commands. While the draft is just `/partial`, all of them: Fast mode runs here
// through the host's `updateBot` (a new session is in the bot's menu); a skill fills in `/<id> `, and the host turns that message into "read this skill first"
// (host/src/market/skills.rs `expand_command`). A group lists its members' commands: Fast mode
// for all of them, and every skill one of them has. A bot's own chat then lists its agent's commands (`agentCommands`),
// which fill in `/<name> ` and reach the agent as typed. A `/` later in the text (skill-chips.ts `slashTrigger`) offers
// only the skills: the others work only at the start of a message. docs/features/marketplace.md, "Commands".
import { isBelow } from '../../../shared/compat.ts'
import { fastModeDetail, fastModeShown, fastModeState, groupFastMode, type FastModeState } from '../../../shared/fast-mode.ts'
import { runningAgent } from '../../../shared/fallbacks.ts'
import type { Bot } from '../../../shared/models.ts'

export type SlashAction = { kind: 'fast' } | { kind: 'side' } | { kind: 'skill'; id: string } | { kind: 'agent'; agent: string }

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

/** The bot's built-in commands; a group's Fast mode is its members' (`groupFastMode`). */
function builtIn(bot: Bot, members: Bot[], hostVersion: string | undefined): SlashCommand[] {
  const fast = bot.kind === 'group' ? groupFastMode(members) : ownFastMode(bot)
  const fastCommand = fast ? [{ name: 'fast', icon: 'bolt', title: 'Fast mode', detail: fast.detail, warning: fast.state === 'refused', action: { kind: 'fast' as const } }] : []
  // `/side` is a host command: one read-only question from the chat so far. Only a bot's own chat, never a group.
  const side = bot.kind !== 'group' && (!hostVersion || !isBelow(hostVersion, SIDE_HOST))
  const sideCommand = side ? [{ name: 'side', icon: 'questionmark.circle', title: 'Side question', detail: 'Ask one question about the chat so far, without tools or a new turn (Claude Code bots)', warning: false, action: { kind: 'side' as const } }] : []
  return [...fastCommand, ...sideCommand]
}

/** A bot's own Fast mode, while it shows it. */
function ownFastMode(bot: Bot): { state: FastModeState; detail: string } | null {
  return fastModeShown(bot) ? { state: fastModeState(bot), detail: fastModeDetail(bot) } : null
}

/** The commands the agent a bot runs on lists, drawn with that agent's logo. */
function agentCommands(bot: Bot): SlashCommand[] {
  const agent = runningAgent(bot)
  return bot.agentCommands.map((c) => ({ name: c.name, icon: '', title: c.name, detail: c.description || (c.hint ?? ''), warning: false, action: { kind: 'agent', agent } }))
}

/**
 * Built-in commands, then the bot's skills (ids in `bot.skills`; a group's `members` have them), then a bot's
 * agent's own commands, whose name (or, for Codync's, title) holds `query`. `hostVersion` is the computer's host's.
 */
export function slashCommands(bot: Bot | null, query: string, installedSkills: { id: string; name: string; description: string }[], members: Bot[] = [], hostVersion?: string): SlashCommand[] {
  if (!bot) return []
  const enabled = bot.kind === 'group' ? members.flatMap((m) => m.skills) : bot.skills
  const skills = installedSkills
    .filter((s) => enabled.includes(s.id))
    .map((s): SlashCommand => ({ name: s.id, icon: 'book.pages', title: s.name, detail: s.description, warning: false, action: { kind: 'skill', id: s.id } }))
  const q = query.toLowerCase()
  const own = [...builtIn(bot, members, hostVersion), ...skills].filter((c) => c.name.includes(q) || c.title.toLowerCase().includes(q))
  return bot.kind === 'group' ? own : [...own, ...agentCommands(bot).filter((c) => c.name.toLowerCase().includes(q))]
}

/** A draft that is just a built-in command (`/fast`): sending it runs the command. */
export function builtInCommand(bot: Bot | null, draft: string, members: Bot[] = [], hostVersion?: string): SlashCommand | null {
  const name = slashQuery(draft.trim())
  return bot && name !== null ? (builtIn(bot, members, hostVersion).find((c) => c.name === name) ?? null) : null
}

/** What a `/` offers: every command for a whole-draft `/partial`, only skills later in the text. */
export function offeredAt(commands: SlashCommand[], whole: boolean): SlashCommand[] {
  return whole ? commands : commands.filter((c) => c.action.kind === 'skill')
}

/**
 * What Return does with `picked` highlighted while `query` follows the `/`: run it, except a skill or agent command
 * whose name is already typed out, which sends.
 */
export function returnRuns(picked: SlashCommand, query: string): boolean {
  return picked.action.kind === 'fast' || picked.action.kind === 'side' || query !== picked.name
}
