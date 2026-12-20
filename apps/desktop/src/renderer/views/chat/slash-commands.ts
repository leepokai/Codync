// The composer's `/` commands. While the draft is just `/partial`, all of them: `/new` runs here through `newSession`
// (the bot menu's New session, without its confirm); a skill fills in `/<id> `, and the host turns that message into
// "read this skill first" (host/src/market/skills.rs `expand_command`). A group lists every skill one of its members
// has. A bot's own chat then lists its agent's commands (`agentCommands`), which fill in `/<name> ` and reach the agent
// as typed. A `/` later in the text (command-capsules.ts `slashTrigger`) offers only the skills, Codync's and the
// agent's own the host hands over by file (`skill`): the others work only at the start of a message. Each command's
// symbol says where it comes from, the same in the list, the box and a sent bubble (docs/design/visual-language.md,
// "Slash commands"). docs/features/marketplace.md, "Commands".
import { runningAgent } from '../../../shared/fallbacks.ts'
import type { AgentCommand, AgentCommandSource, Bot } from '../../../shared/models.ts'
import type { PlanUnavailable } from '../../../shared/plans.ts'
import type { Capsule, SlashPlace } from './command-capsules.ts'

export type SlashAction = { kind: 'side' } | { kind: 'new' } | { kind: 'plan' } | { kind: 'context' } | { kind: 'skill'; id: string } | { kind: 'agent'; agent: string; skill: boolean }

export interface SlashCommand {
  /** What follows the `/`. */
  name: string
  /** The SF Symbol of where it comes from, or the agent's logo (`agentMark`) (docs/design/visual-language.md, "Slash commands"). */
  icon: string
  title: string
  detail: string
  action: SlashAction
  /** Listed but can't run here, and why: Plan where the bot has no plan mode (`planUnavailable`). Picking it shows the
   * why instead of filling in. */
  unavailable?: PlanUnavailable
}

/** What Plan says in the list where the bot has no plan mode here, the same on every client. */
export const PLAN_UNAVAILABLE_DETAIL = 'Not available here'

/** The command name being typed after a leading `/`, before any space; otherwise null. */
function slashQuery(draft: string): string | null {
  return /^\/\S*$/.test(draft) ? draft.slice(1) : null
}

/** The symbol of each source of the agent's commands; the agent's own commands and skills show its logo (`agentMark`). */
const SOURCE_ICON: Record<AgentCommandSource, string | null> = {
  command: null,
  skill: null,
  plugin: 'puzzlepiece.extension',
  mcp: 'point.3.connected.trianglepath.dotted',
}

const AGENT_MARK = 'agent:'

/** The icon of a command from `agent` itself: its logo (CommandIcon.tsx draws it). */
export function agentMark(agent: string): string {
  return `${AGENT_MARK}${agent}`
}

/** The agent whose logo `icon` is, or null for an SF Symbol. */
export function markedAgent(icon: string): string | null {
  return icon.startsWith(AGENT_MARK) ? icon.slice(AGENT_MARK.length) : null
}

/**
 * Where one of the agent's commands comes from: the host's `source`, or, from a host older than it (or a newer one's
 * source this app doesn't know), its `skill` mark.
 */
function sourceOf(command: AgentCommand): AgentCommandSource {
  return command.source && command.source in SOURCE_ICON ? command.source : command.skill ? 'skill' : 'command'
}

/** The bot's built-in commands; a group has none. `planThreads`: the host's `hello.planThreads`. Fast mode isn't one:
 * it is set in the chat's run options and the bot's settings. */
function builtIn(bot: Bot, planThreads: boolean): SlashCommand[] {
  // `/side` is a host command: one read-only question from the chat so far, in the OS sandbox. Only a bot's own chat,
  // never a group. Where no sandbox holds the bot's agent, the row says why (the host's words, as on every client).
  const side = bot.kind !== 'group'
  const sideDetail = bot.sideUnavailable ?? 'Ask one question about the chat so far, read only, without a new turn'
  const sideCommand = side ? [{ name: 'side', icon: 'questionmark.circle', title: 'Side question', detail: sideDetail, action: { kind: 'side' as const } }] : []
  // `/new`: the bot menu's New session, typed. Only a bot's own chat, as the menu.
  const newSession = bot.kind !== 'group'
  const newCommand = newSession ? [{ name: 'new', icon: 'arrow.counterclockwise', title: 'New session', detail: 'Start over with a fresh context; the messages above stay in the chat', action: { kind: 'new' as const } }] : []
  // `/codync-context`: the Context sheet, without a model turn. Claude Code's own `/context` stays reachable.
  const contextCommand = newSession ? [{ name: 'codync-context', icon: 'chart.bar', title: 'Context', detail: 'What this chat is carrying, without a model turn', action: { kind: 'context' as const } }] : []
  // `/plan` is one too: a plan thread on the topic, opened from the chat. A bot's own chat, on a host with plan threads;
  // listed where the bot has no plan mode here too, as unavailable, so picking it says why.
  const unavailable = bot.planUnavailable
  const plan: SlashCommand = {
    name: 'plan', icon: 'list.bullet.clipboard', title: 'Plan', action: { kind: 'plan' },
    ...(unavailable ? { detail: PLAN_UNAVAILABLE_DETAIL, unavailable } : { detail: 'Plan it in a read-only thread before any work starts' }),
  }
  const planCommand = bot.kind !== 'group' && planThreads ? [plan] : []
  return [...sideCommand, ...newCommand, ...contextCommand, ...planCommand]
}

/** The commands the agent a bot runs on lists, each with its source's symbol. */
function agentCommands(bot: Bot): SlashCommand[] {
  const agent = runningAgent(bot)
  return bot.agentCommands.map((c) => ({ name: c.name, icon: SOURCE_ICON[sourceOf(c)] ?? agentMark(agent), title: c.name, detail: c.description || (c.hint ?? ''), action: { kind: 'agent', agent, skill: c.skill === true } }))
}

/** A skill: Codync's, or one of the agent's own the host hands over by file. It counts later in the text too, as a chip. */
export function isSkill(command: SlashCommand): boolean {
  return command.action.kind === 'skill' || (command.action.kind === 'agent' && command.action.skill)
}

/**
 * Built-in commands, then the bot's skills (ids in `bot.skills`; a group's `members` have them), then a bot's
 * agent's own commands, whose name (or, for Codync's, title) holds `query`.
 */
export function slashCommands(bot: Bot | null, query: string, installedSkills: { id: string; name: string; description: string }[], members: Bot[] = [], planThreads = false): SlashCommand[] {
  if (!bot) return []
  const enabled = bot.kind === 'group' ? members.flatMap((m) => m.skills) : bot.skills
  const skills = installedSkills
    .filter((s) => enabled.includes(s.id))
    .map((s): SlashCommand => ({ name: s.id, icon: 'book.pages', title: s.name, detail: s.description, action: { kind: 'skill', id: s.id } }))
  const all = [...builtIn(bot, planThreads), ...skills, ...(bot.kind === 'group' ? [] : agentCommands(bot))]
  return matching(all, query)
}

/**
 * The commands a chat offers: all of them, except in a thread, where Codync's own (`/side`, `/new`, `/plan`) don't run
 * (they are the bot's own chat's). `/codync-context` still does, so the thread can open its Context sheet.
 */
export function chatCommands(commands: SlashCommand[], inThread: boolean): SlashCommand[] {
  return inThread ? commands.filter((c) => c.action.kind === 'skill' || c.action.kind === 'agent' || c.action.kind === 'context') : commands
}

/** The commands whose name (or, for Codync's, title: an agent command's is its agent's name) holds `query`. */
export function matching(commands: SlashCommand[], query: string): SlashCommand[] {
  const q = query.toLowerCase()
  return commands.filter((c) => c.name.toLowerCase().includes(q) || (c.action.kind !== 'agent' && c.title.toLowerCase().includes(q)))
}

/** A draft that is just a built-in command (`/new`): sending it runs the command. One unavailable here (`/plan` without
 * plan mode) is sent as typed: the host says why. In a thread only `/codync-context` runs. */
export function builtInCommand(bot: Bot | null, draft: string, planThreads = false, inThread = false): SlashCommand | null {
  const name = slashQuery(draft.trim())
  if (!bot || name === null) return null
  if (inThread) return bot.kind === 'group' ? null : (builtIn(bot, planThreads).find((c) => c.name === name && c.action.kind === 'context') ?? null)
  return builtIn(bot, planThreads).find((c) => c.name === name && !c.unavailable) ?? null
}

/**
 * What a `/` offers: every command for a whole-draft `/partial`; later in the text only skills (`isSkill`).
 */
export function offeredAt(commands: SlashCommand[], place: SlashPlace): SlashCommand[] {
  switch (place) {
    case 'wholeDraft': return commands
    case 'midText': return commands.filter(isSkill)
  }
}

/**
 * The capsule each of `commands` draws as, by name: its symbol and title, and where it acts (`CapsuleReach`).
 */
export function capsules(commands: SlashCommand[]): Map<string, Capsule> {
  const reach = (c: SlashCommand): Capsule['reach'] => !isSkill(c) ? 'start' : c.action.kind === 'skill' ? 'codync' : 'agentSkill'
  return new Map(commands.map((c) => [c.name, { icon: c.icon, title: c.title, detail: c.detail, reach: reach(c) }]))
}

/**
 * What Return does with `picked` highlighted while `query` follows the `/`: run it, except a skill or agent command
 * whose name is already typed out, which sends.
 */
export function returnRuns(picked: SlashCommand, query: string): boolean {
  return picked.action.kind === 'new' || picked.action.kind === 'context' || isChatCommand(picked) || query !== picked.name
}

/** A host command that fills in `/<name> ` and works only in a bot's own chat, never in a thread: `/side`, `/plan`. */
export function isChatCommand(command: SlashCommand): boolean {
  return command.action.kind === 'side' || command.action.kind === 'plan'
}
