/**
 * The Bots list with Group by computer off: one order across computers. Each host keeps the order of
 * its own bots (synced to every device); this device keeps only how the computers' bots interleave,
 * as a saved list of `computer/bot` keys read, group by group (`sameRosterGroup`), as a pattern of
 * computer slots. Within a group, filtered to one computer, the merged list is always that computer's
 * own order, so grouping again shows each host's order.
 */
import type { Bot } from '@shared/models'
import { parseRef, refKey, type BotRef } from './bot-ref.ts'
import { rosterBand } from './computer-roster.ts'
import { shownSection } from './roster-sections.ts'

/** The merged list's key where a computer's id would be (`rosterSectionOrder`, drags). */
export const MERGED = '*'

interface Placed {
  ref: BotRef
  bot: Pick<Bot, 'pinned' | 'section'>
}

/** A drag group (`sameRosterGroup`) as a key that sorts the groups: its band, then its section, a band's bots in none last. */
const groupKey = (bot: Placed['bot']) => {
  const section = shownSection(bot)
  return `${rosterBand(bot)}${section === undefined ? '1' : `0${section}`}`
}

/**
 * `items` (computer by computer, each in its host's order) as one list, drag group by drag group in
 * a fixed order (pinned bots first, as every host sorts them), each group interleaved apart. Each slot
 * `saved` gives a computer takes that computer's next bot of the group. A bot the saved list doesn't
 * account for (new, or from a computer that came online) goes after its computer's last bot of the
 * group, else at its end.
 */
export function mergedRoster<T extends Placed>(items: T[], saved: readonly string[]): T[] {
  const groups = new Map<string, T[]>()
  for (const item of items) groups.set(groupKey(item.bot), [...(groups.get(groupKey(item.bot)) ?? []), item])
  return [...groups].sort(([a], [b]) => (a < b ? -1 : 1)).flatMap(([, group]) => interleaved(group, saved))
}

function interleaved<T extends Placed>(items: T[], saved: readonly string[]): T[] {
  const queues = new Map<string, T[]>()
  for (const item of items) queues.set(item.ref.computerId, [...(queues.get(item.ref.computerId) ?? []), item])
  const known = new Map(items.map((item) => [refKey(item.ref), item.ref.computerId]))
  const merged: T[] = []
  for (const key of new Set(saved)) {
    const computer = known.get(key)
    const next = computer === undefined ? undefined : queues.get(computer)?.shift()
    if (next) merged.push(next)
  }
  for (const [computer, rest] of queues) {
    if (!rest.length) continue
    const last = merged.findLastIndex((item) => item.ref.computerId === computer)
    merged.splice(last < 0 ? merged.length : last + 1, 0, ...rest)
  }
  return merged
}

/**
 * What this device saves after a drag that left the list as `keys`: they take the slots `saved` gave
 * the list's computers, so a computer filtered out of the list keeps its place among them.
 */
export function savedOrder(saved: readonly string[], keys: readonly string[]): string[] {
  const computerOf = (key: string) => parseRef(key)?.computerId
  const listed = new Set(keys.map(computerOf))
  const next = keys.values()
  const kept = saved.flatMap((key) => (listed.has(computerOf(key)) ? (next.next().value ?? []) : [key]))
  return [...kept, ...next]
}

/**
 * What each computer's host is told (`reorderBots`): its order (`current`) with each drag group's bots in
 * the order `items` gives them, in the places that group has there, so its other bots keep theirs.
 */
export function computerOrders(items: Placed[], current: (computerId: string) => readonly string[]): Map<string, string[]> {
  const queues = new Map<string, string[]>()
  const groupOf = new Map<string, string>()
  for (const { ref, bot } of items) {
    const group = `${ref.computerId}/${groupKey(bot)}`
    groupOf.set(refKey(ref), group)
    queues.set(group, [...(queues.get(group) ?? []), ref.botId])
  }
  const computers = new Set(items.map((item) => item.ref.computerId))
  return new Map([...computers].map((computerId) => [computerId, current(computerId).map((botId) => {
    const group = groupOf.get(refKey({ computerId, botId }))
    return (group === undefined ? undefined : queues.get(group)?.shift()) ?? botId
  })]))
}
