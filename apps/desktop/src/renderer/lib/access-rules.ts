// The access rules as the host groups them (`networkView`'s `accessRules`), and the whole table `setAccessRules` takes:
// docs/features/codync-network.md#access-rules.

import type { AccessGroup, AccessLevel, AccessRow, Network, NetworkRule } from '@shared/network'

export const ANY = '*'

/** Every level, least first, with the words the pickers show. */
export const accessLevels: { id: AccessLevel; label: string; detail: string }[] = [
  { id: 'deny', label: 'Deny', detail: 'Refused.' },
  { id: 'read', label: 'Read only', detail: 'It lists and reads, and sends nothing.' },
  { id: 'ask', label: 'Ask for every request', detail: 'Every change and command a bot makes for it waits for your approval.' },
  { id: 'auto', label: 'Auto', detail: 'A bot does by itself only what its agent judges safe, and asks you about the rest.' },
  { id: 'allow', label: 'Allow', detail: 'As the bot is set to work.' },
]

/** The groups this app shows on the Network page, with their titles. Each network's computers stay in its own card. */
export const accessGroupTitles: Record<string, string> = {
  cloud: 'Cloud assistants',
  session: 'Sessions on this computer',
  app: 'Apps',
}

/** A level's name; a row to a session's mailbox (deny or allow only) says Delivered for allow. */
export function levelLabel(level: AccessLevel, row?: AccessRow): string {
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
      return [{ ...x, from: x.from, to: x.to, access: known(x.access) ? x.access : 'deny', levels: (x.levels ?? []).filter(known) }]
    })
    return [{ ...v, kind: v.kind, levels: (v.levels ?? []).filter(known), rows }]
  })
}

/** The whole table, every group's rows in order, without what only the apps read. */
export function accessTable(groups: AccessGroup[]): AccessRow[] {
  return groups.flatMap((g) => g.rows.map(({ from, to, access, network }) => (network ? { from, to, access, network } : { from, to, access })))
}

/** Whether a row is its group's catch-all, which is the group's own level and stays. */
export const isCatchAll = (row: AccessRow) => row.from.endsWith(':*') && row.to === ANY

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

/** The whole table with network `net`'s rows replaced by `rules` (the rule editor's list). */
export function withNetworkRules(groups: AccessGroup[], net: Network, rules: NetworkRule[]): AccessRow[] {
  const others = accessTable(groups).filter((r) => r.network !== net.id)
  const from = (r: NetworkRule) => (r.fromAgent === ANY && r.fromComputer === ANY ? ANY : `${r.fromAgent}@${r.fromComputer}`)
  return [...others, ...rules.map((r) => ({ from: from(r), to: r.toAgent, access: r.access, network: net.id }))]
}

/** "chatgpt@cloud → Reviewer", "Any assistant → any bot", through `tr`. */
export function accessRowLine(row: AccessRow, tr: (s: string) => string): string {
  const who = row.from.slice(row.from.indexOf(':') + 1)
  const from = who === ANY ? tr(row.from.startsWith('cloud:') ? 'Any assistant' : row.from.startsWith('app:') ? 'Any app' : 'Any session') : row.label ?? who
  const to = row.to === ANY ? tr('any bot') : row.toLabel ?? row.to
  return `${from} → ${to}`
}
