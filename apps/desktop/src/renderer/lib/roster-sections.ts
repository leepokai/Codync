import { isBelow } from '../../shared/compat.ts'
import type { Dot } from '../../shared/dot.ts'
import { chatsDot } from './notification-dot.ts'
import { movedSections, orderedSections, renamedSectionOrder } from './roster-section-order.ts'
import { rosterBand } from './computer-roster.ts'
import { BOT_STATUS_GROUPS, botStatusGroup, type BotStatusGroup } from '../../shared/work.ts'

/** The first host with roster sections. */
const ROSTER_SECTIONS_HOST = '2.32.0'

/** Whether a host of `version` keeps roster sections (an older one leaves them out). */
export function hostHasSections(version: string): boolean {
  return !isBelow(version, ROSTER_SECTIONS_HOST)
}

/** What placing a bot in the roster reads: its pin, the section the user put it in its chat's notification dot and whether it leads its computer. */
interface Placed {
  pinned: boolean
  section?: string
  dot: Dot | null
  lead?: boolean
}

/** One line of a computer's roster: a bot's row, a section header holding its rows, or the "Bots" label. */
export type RosterLine<T> =
  | { kind: 'row'; item: T }
  | { kind: 'section'; name: string; count: number; dot: Dot | null; folded: boolean; items: T[] }
  | { kind: 'label' }

/**
 * A computer's roster (already in roster order, hidden bots left out) as lines: the pinned rows, then
 * each section by name with its rows, then rows without a section, under a "Bots" label when there are
 * sections. A pinned bot shows only on top. A folded section still holds its rows, so its fold can
 * animate. Frozen, the lead bot renders above the pinned rows, outside every section.
 */
export function rosterLines<T extends { bot: Placed }>(items: T[], folded: readonly string[], order: readonly string[] = [], freezeLead = false): RosterLine<T>[] {
  const row = (item: T): RosterLine<T> => ({ kind: 'row', item })
  const lead = freezeLead ? items.filter((item) => item.bot.lead) : []
  const rest = freezeLead ? items.filter((item) => !item.bot.lead) : items
  const groups = rosterGroups(rest, folded, order)
  const labeled = groups.some((group) => group.name !== '')
  return [...lead.map(row), ...rest.filter((item) => item.bot.pinned).map(row), ...groups.flatMap((group): RosterLine<T>[] =>
    group.name !== '' ? [group] : [...(labeled ? [{ kind: 'label' } as const] : []), ...group.items.map(row)])]
}

/** The same whole groups for rendering, keyboard navigation, dragging, and renaming. Frozen, the lead
 * takes no part: it renders above this split, outside every section. */
export function rosterGroups<T extends { bot: Placed }>(items: T[], folded: readonly string[], order: readonly string[] = [], freezeLead = false): Extract<RosterLine<T>, { kind: 'section' }>[] {
  const unpinned = items.filter((item) => !item.bot.pinned && !(freezeLead && item.bot.lead))
  const names = [...sectionNames(unpinned.map((item) => item.bot)), ...(unpinned.some((item) => !item.bot.section) ? [''] : [])]
  return orderedSections(names, order).map((name) => {
    const rows = unpinned.filter((item) => (item.bot.section ?? '') === name)
    return { kind: 'section', name, count: rows.length, dot: chatsDot(rows.map((item) => item.bot)), folded: name !== '' && folded.includes(name), items: rows }
  })
}

/** A block's Hidden section: its bots (a computer's `hiddenBots`, or several computers' at once) by name, as the
 * user's language sorts them; its rows are on screen only while it's `open`. */
export function hiddenSection<T extends { bot: { name: string } }>(items: T[], open: boolean): { items: T[]; open: boolean; shown: T[] } {
  const sorted = [...items].sort((a, b) => a.bot.name.localeCompare(b.bot.name))
  return { items: sorted, open, shown: open ? sorted : [] }
}

/** The rows on screen, top to bottom: a folded section's rows are left out. */
export function shownRows<T>(lines: RosterLine<T>[]): T[] {
  return lines.flatMap((line) => (line.kind === 'row' ? [line.item] : line.kind === 'label' || line.folded ? [] : line.items))
}

/** Every bot of a computer's roster in the order its rows are on screen, folded sections included: the pinned ones,
 * then section by section in the user's order. Frozen, the lead comes first. */
export function rosterRows<T extends { bot: Placed }>(items: T[], order: readonly string[] = [], freezeLead = false): T[] {
  return shownRows(rosterLines(items, [], order, freezeLead))
}

/** The section a bot shows in: none for pinned bots, which stay on top (terminal `Bot::shown_section`); none
 * for the lead while it is frozen at the top. */
export function shownSection(bot: Pick<Placed, 'pinned' | 'section' | 'lead'>, freezeLead = false): string | undefined {
  if (freezeLead && bot.lead) return undefined
  return bot.pinned ? undefined : bot.section || undefined
}

/** Whether a drag (or Alt+↑/↓) may move one bot past another: the same band (pinned, the rest), the same section
 * shown and, with Group by status on (`statusOf`), the same status group. */
export function sameRosterGroup<B extends Pick<Placed, 'pinned' | 'section' | 'lead'>>(a: B, b: B, statusOf?: (bot: B) => BotStatusGroup | null, freezeLead = false): boolean {
  if (freezeLead && (a.lead || b.lead)) return false
  return rosterBand(a) === rosterBand(b) && shownSection(a) === shownSection(b) && statusOf?.(a) === statusOf?.(b)
}

/** The status group (`botStatusGroup`) a bot shows under with Group by status on; null for a pinned bot or one in a
 * section, which stay where the user put them. */
export function rosterStatus(bot: Parameters<typeof botStatusGroup>[0] & Pick<Placed, 'pinned' | 'section'>): BotStatusGroup | null {
  return shownSection(bot) || bot.pinned ? null : botStatusGroup(bot)
}

/** `items` with the bots in no section stood by status group (`BOT_STATUS_GROUPS`), each group in its own order;
 * the rest as they are. */
export function byStatusGroup<T extends { bot: Parameters<typeof rosterStatus>[0] }>(items: T[]): T[] {
  const rank = (item: T) => {
    const group = rosterStatus(item.bot)
    return group ? BOT_STATUS_GROUPS.indexOf(group) : -1
  }
  return [...items].sort((a, b) => rank(a) - rank(b))
}

/** The bots in no section under their status headings (`BOT_STATUS_GROUPS`'s order, each in `items`' order), the
 * groups with none left out. */
export function statusRuns<T extends { bot: B }, B>(items: T[], statusOf: (bot: B) => BotStatusGroup | null): { group: BotStatusGroup; items: T[] }[] {
  return BOT_STATUS_GROUPS.map((group) => ({ group, items: items.filter((item) => statusOf(item.bot) === group) }))
    .filter((run) => run.items.length)
}

/**
 * The user's order (`manual`, keys) after a drag in a list shown stood by `groupOf` (`shown`, keys): each group's
 * bots take the places that group held, in `shown`'s order, so the groups the list stands by never leak into the
 * order kept. A key in only one of them (a bot added or gone meanwhile) keeps its place.
 */
export function keepPlaces<G>(manual: readonly string[], shown: readonly string[], groupOf: (key: string) => G): string[] {
  const both = new Set(shown.filter((key) => manual.includes(key)))
  const queues = new Map<G, string[]>()
  for (const key of both) queues.set(groupOf(key), [...queues.get(groupOf(key)) ?? [], key])
  return manual.map((key) => (both.has(key) ? queues.get(groupOf(key))?.shift() ?? key : key))
}

/** Every section among `bots` once, by name as the user's language sorts it ("İş" too; "work" before "Work", as on the phones). */
export function sectionNames(bots: Iterable<{ section?: string }>): string[] {
  const names = new Set<string>()
  for (const bot of bots) if (bot.section) names.add(bot.section)
  return [...names].sort((a, b) => a.localeCompare(b))
}

/** The section a typed name names: trimmed of whitespace and control characters, null when nothing is left (iOS `RosterSection.name(typed:)`). */
export function sectionName(typed: string | null): string | null {
  return typed?.replace(/^[\s\p{Cc}]+|[\s\p{Cc}]+$/gu, '') || null
}

/** `renameSection`'s payload: `to` as `sectionName` reads it, and null (sent, not left out) to remove the section. */
export function sectionRename(from: string, to: string | null): { from: string; to: string | null } {
  return { from, to: sectionName(to) }
}

/** Every section a roster has, hidden ones included: a frozen lead's and a pinned bot's section are still
 * sections the user put bots in, and a saved order that drops one shows it last once the freeze is lifted. */
function allSectionNames(bots: Iterable<{ section?: string }>): string[] {
  const list = [...bots]
  const names = sectionNames(list)
  return list.some((bot) => !bot.section) ? [...names, ''] : names
}

/** This device's saved section order after renaming section `from` to `to` (null: removes it): every section
 * of the roster keeps its place, including the ones the screen hides. */
export function sectionOrderAfterRename(bots: Iterable<{ section?: string }>, saved: readonly string[], from: string, to: string | null): string[] {
  return renamedSectionOrder(orderedSections(allSectionNames(bots), saved), from, to)
}

/** This device's saved section order after the sections on screen (`shown`) move among them: the sections the
 * screen hides keep their slots. */
export function sectionOrderAfterMove(bots: Iterable<{ section?: string }>, saved: readonly string[], shown: readonly string[]): string[] {
  return movedSections(orderedSections(allSectionNames(bots), saved), shown)
}

/**
 * This device's folded sections after it renames section `from` to `to` (null: removes it): a folded
 * `from` stays folded under `to`, so a merge folds the section it joins; an unfolded one changes nothing.
 */
export function foldsAfterRename(folded: readonly string[], from: string, to: string | null): string[] {
  if (!folded.includes(from)) return [...folded]
  const rest = folded.filter((name) => name !== from)
  return to === null || rest.includes(to) ? rest : [...rest, to]
}

/** The ids of the bots in section `name`: what renaming or removing it moves, and a refusal moves back (never bots already in the target). */
export function sectionMembers(bots: Iterable<{ id: string; section?: string }>, name: string): string[] {
  return [...bots].filter((bot) => bot.section === name).map((bot) => bot.id)
}

/** The bots with these ids still there, each put in `section` (none: undefined) and otherwise as they are now: a section change shown before the host confirms it. */
export function placedBots<T extends { section?: string }>(bots: ReadonlyMap<string, T>, ids: readonly string[], section: string | undefined): [string, T][] {
  return ids.flatMap((id): [string, T][] => {
    const bot = bots.get(id)
    return bot ? [[id, { ...bot, section }]] : []
  })
}

/** A section change shown before the host accepted it: bot `id` from section `from` to `to` (none: undefined). */
export interface SectionMove {
  id: string
  from: string | undefined
  to: string | undefined
}

/**
 * Taking back `moves` the host refused: each bot still in the section its move put it in goes back to
 * the one it left, otherwise as it is now. A bot moved again since (here or on another device) keeps
 * its newer section, and a deleted one stays deleted.
 */
export function restoredBots<T extends { section?: string }>(bots: ReadonlyMap<string, T>, moves: readonly SectionMove[]): [string, T][] {
  return moves.flatMap(({ id, from, to }): [string, T][] => {
    const bot = bots.get(id)
    return bot && bot.section === to ? [[id, { ...bot, section: from }]] : []
  })
}

/**
 * The moves still waiting (`pending`, oldest first) that started where `refused` put its bot: later
 * moves of the same bot from its `to`. They start where `refused` began instead, so taking one of
 * them back too lands where the host still has the bot.
 */
export function chainedMoves(pending: readonly SectionMove[], refused: SectionMove): SectionMove[] {
  return pending.slice(pending.indexOf(refused) + 1).filter((move) => move.id === refused.id && move.from === refused.to)
}

/** The most characters a section name may have, counted as the host counts them (code points). */
const SECTION_NAME_LIMIT = 40

/** What a name field holds: at most `SECTION_NAME_LIMIT` characters, never cut inside an emoji. */
export function limitSectionName(typed: string): string {
  const chars = [...typed]
  return chars.length > SECTION_NAME_LIMIT ? chars.slice(0, SECTION_NAME_LIMIT).join('') : typed
}
