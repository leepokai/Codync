// The access rules as the host groups them (`networkView`'s `accessRules`), and the whole table `setAccessRules` takes:
// docs/features/codync-network.md#access-rules.

import type { AccessGroup, AccessLevel, AccessRow } from '@shared/network'

export const ANY = '*'

/** Every level, least first, with the words the pickers show. */
export const accessLevels: { id: AccessLevel; label: string; detail: string }[] = [
  { id: 'deny', label: 'Deny', detail: 'Refused.' },
  { id: 'read', label: 'Read only', detail: 'It lists and reads, and sends nothing.' },
  { id: 'ask', label: 'Ask for every request', detail: 'Every change and command a bot makes for it waits for your approval.' },
  { id: 'auto', label: 'Auto', detail: 'A bot does by itself only what its agent judges safe, and asks you about the rest.' },
  { id: 'allow', label: 'Allow', detail: 'As the bot is set to work.' },
]

/** What `allow` means from one app to another: no freer than the app that sends. */
const AS_SENDER = 'As the sending app'

/** What each level means for a rule from one app to another: it only ever makes that direction stricter. */
const betweenApps: Record<AccessLevel, string> = {
  deny: 'Nothing gets through, answers included.',
  read: "It lists and reads that app's threads, and sends nothing, answers included.",
  ask: "Every change and command that app's thread makes for it waits for your approval.",
  auto: "That app's thread does by itself only what its agent judges safe, and asks you about the rest.",
  allow: 'The same as no limit.',
}

/** The levels a rule from a `kind` of sender can take, of those the host offers, with what each means for it. */
export const levelChoices = (kind: string, offered: AccessLevel[]) =>
  accessLevels.filter((l) => offered.includes(l.id)).map((l) => (kind === 'app' ? { ...l, label: l.id === 'allow' ? AS_SENDER : l.label, detail: betweenApps[l.id] } : l))

/** The outside apps a new rule can go between; empty while there are fewer than two, or the host has no such rules. */
export function ruleApps(groups: AccessGroup[]): { id: string; label: string }[] {
  const targets = groups.find((g) => g.kind === 'app')?.targets ?? []
  return targets.length > 1 ? targets : []
}

/** The groups the Network page's "Who may do what here" card lists, in order. Each network's computers stay in its own card. */
export const ownGroups = ['cloud', 'session', 'app']

/** A level's name; a row to a session's mailbox (deny or allow only) says Delivered for allow, one between apps As the sending app. */
export function levelLabel(level: AccessLevel, row?: Pick<AccessRow, 'levels' | 'toKind'>): string {
  if (level === 'allow' && row?.toKind === 'app') return AS_SENDER
  if (level === 'allow' && row?.levels?.length === 2) return 'Delivered'
  return accessLevels.find((l) => l.id === level)?.label ?? 'Deny'
}

/** The groups as the host sends them; a group or row this app can't read is left out, never the whole list. */
export function readAccessGroups(raw: unknown): AccessGroup[] {
  if (!Array.isArray(raw)) return []
  const known = (l: unknown): l is AccessLevel => accessLevels.some((x) => x.id === l)
  return raw.flatMap((g): AccessGroup[] => {
    const v = g as Partial<AccessGroup>
    if (typeof v?.kind !== 'string' || !Array.isArray(v.rows)) return []
    const rows = v.rows.flatMap((r): AccessRow[] => {
      const x = r as Partial<AccessRow>
      if (typeof x?.from !== 'string' || typeof x.to !== 'string') return []
      // A level this app doesn't know reads as deny, never wider than it is.
      return [{ ...x, from: x.from, to: x.to, access: known(x.access) ? x.access : 'deny', levels: (x.levels ?? []).filter(known), defaultLevel: known(x.defaultLevel) ? x.defaultLevel : undefined }]
    })
    const targets = (Array.isArray(v.targets) ? v.targets : []).filter((t) => typeof t?.id === 'string' && typeof t.label === 'string')
    const level = (l: unknown) => (l === undefined ? undefined : known(l) ? l : 'deny')
    return [{
      ...v, kind: v.kind, levels: (v.levels ?? []).filter(known), rows, targets,
      access: level(v.access), defaultAccess: level(v.defaultAccess), defaultLevel: known(v.defaultLevel) ? v.defaultLevel : undefined,
    }]
  })
}

/** The whole table, every group's rows in order, without what only the apps read, and without the rows the host filled
 * in: sent back after the default moved, they would read as the user's own. */
export function accessTable(groups: AccessGroup[]): AccessRow[] {
  return groups.flatMap((g) => g.rows.filter((r) => !r.inherited).map(({ from, to, access, network }) => (network ? { from, to, access, network } : { from, to, access })))
}

/** Whether a row is its group's catch-all, which is the group's own level and stays. */
export const isCatchAll = (row: AccessRow) => row.defaultLevel !== undefined || (row.from.endsWith(':*') && row.to === ANY)

/** Whether the row can be deleted. An app's own level (to any bot) goes only where the app then follows the Any app
 * default; on a host without that default it stays with the app. */
export const canDelete = (row: AccessRow, group: AccessGroup) =>
  !isCatchAll(row) && (group.kind !== 'app' || row.to !== ANY || group.rows.some((r) => r.defaultLevel !== undefined))

/** A row of the "Who may do what here" card: where it is in its group, for `changedRow`. */
export interface ListedRow { g: AccessGroup; row: AccessRow; i: number }

/** The card's rows: the user's own rules, then the defaults they come before. An app that follows the default isn't
 * listed, nor the default between apps while there is one app alone. */
export function listedRows(groups: AccessGroup[]): ListedRow[] {
  const rows = groups.filter((g) => ownGroups.includes(g.kind)).flatMap((g) => g.rows.map((row, i) => ({ g, row, i })))
    .filter(({ row }) => !row.inherited)
    .filter(({ row }) => !(row.defaultLevel && row.toKind === 'app' && row.access === row.defaultLevel && ruleApps(groups).length === 0))
  // Without `defaultLevel` (an older host) every row stays in the host's order.
  return [...rows.filter((r) => !r.row.defaultLevel), ...rows.filter((r) => r.row.defaultLevel)]
}

/** This computer's own row, between its threads and bots; none from a host without it. */
export const localRow = (groups: AccessGroup[]) => {
  const g = groups.find((x) => x.kind === 'local')
  return g?.access && g.defaultLevel ? { access: g.access, defaultLevel: g.defaultLevel, levels: g.levels, detail: g.detail } : null
}

/** The default a new rule from `kind` comes before; none from an older host. */
export const defaultFor = (groups: AccessGroup[], kind: string) =>
  groups.find((g) => g.kind === kind)?.rows.find((r) => r.defaultLevel && (kind !== 'app' || r.toKind === 'app'))

/** What computers of `network` no rule matches get, where the host lets it change. */
export const networkDefault = (groups: AccessGroup[], network: string) => {
  const g = groups.find((x) => x.kind === 'computer' && x.network === network)
  return g?.defaultAccess && g.defaultLevel ? { access: g.defaultAccess, defaultLevel: g.defaultLevel, levels: g.levels } : null
}

/** An app's level when nothing is set for it (`app:* → *`): what a new one starts at. Auto on an older host. */
export const newAppLevel = (groups: AccessGroup[]): AccessLevel =>
  groups.find((g) => g.kind === 'app')?.rows.find((r) => r.from === 'app:*' && r.to === ANY)?.access ?? 'auto'

/** The groups with the row `at` of group `kind` changed by `change` (`null`: deleted). */
export function changedRow(groups: AccessGroup[], kind: string, at: number, change: AccessLevel | null): AccessGroup[] {
  return groups.map((g) => {
    if (g.kind !== kind) return g
    const rows = change === null ? g.rows.filter((_, i) => i !== at) : g.rows.map((r, i) => (i === at ? { ...r, access: change } : r))
    return { ...g, rows }
  })
}

/** The groups with `row` added to group `kind`, before its catch-all (the host puts rows naming one sender or bot first anyway). */
export function withRow(groups: AccessGroup[], kind: string, row: AccessRow): AccessGroup[] {
  return groups.map((g) => (g.kind === kind ? { ...g, rows: [row, ...g.rows.filter((r) => !(r.from === row.from && r.to === row.to))] } : g))
}

/** "chatgpt@cloud → Reviewer", "Any assistant → any bot", through `tr`. */
export function accessRowLine(row: AccessRow, tr: (s: string) => string): string {
  const who = row.from.slice(row.from.indexOf(':') + 1)
  const from = who === ANY ? tr(row.from.startsWith('cloud:') ? 'Any assistant' : row.from.startsWith('app:') ? 'Any app' : 'Any session') : row.label ?? who
  const to = row.to === ANY ? tr('any bot') : row.to === 'app:*' ? tr('Any app') : row.toLabel ?? row.to
  return `${from} → ${to}`
}
