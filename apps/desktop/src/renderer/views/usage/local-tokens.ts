import type { LocalTokens, LocalTokensFilter, LocalTokensRow, LocalTokensTotals } from '@shared/models'

/** Ranges offered on the Usage page, separate from the subscription plan's own windows. */
export const LOCAL_TOKEN_RANGES = [
  { id: 'today', label: 'Today' },
  { id: '7d', label: 'Last 7 days' },
  { id: '30d', label: 'Last 30 days' },
  { id: 'custom', label: 'Custom range' },
] as const

/** `null`/`undefined` means the agent didn't report the field; it is never presented as zero. */
export function formatTokens(value: number | null | undefined): string {
  if (value === null || value === undefined || !Number.isFinite(value)) return '—'
  if (value >= 1_000_000) return `${(value / 1_000_000).toFixed(2)}M`
  if (value >= 10_000) return `${(value / 1_000).toFixed(1)}K`
  return String(value)
}

export function formatCost(totals: LocalTokensTotals | undefined): string | null {
  if (!totals || totals.cost === null || totals.cost === undefined || !Number.isFinite(totals.cost)) return null
  return `${totals.currency ?? ''} ${totals.cost.toFixed(4)}`.trim()
}

/** Keeps only rows matching the chosen agent and model. */
export function filterRows(local: LocalTokens): LocalTokensRow[] {
  const { agent, model } = local.filter
  return local.rows.filter((row) => {
    if (agent && row.agent !== agent) return false
    if (model && row.model !== model) return false
    return true
  })
}

/** Every distinct model reported by any opted-in agent, for the model filter. */
export function modelOptions(local: LocalTokens): { id: string; label: string }[] {
  const models = new Set<string>()
  for (const row of local.rows) if (row.model) models.add(row.model)
  return [{ id: '', label: 'All models' }, ...[...models].sort().map((model) => ({ id: model, label: model }))]
}

/** Every agent with at least one row, for the agent filter. */
export function agentOptions(local: LocalTokens): { id: string; label: string }[] {
  const agents = new Map<string, string>()
  for (const row of local.rows) agents.set(row.agent, row.agentName)
  return [{ id: '', label: 'All agents' }, ...[...agents].sort(([a], [b]) => a.localeCompare(b)).map(([id, label]) => ({ id, label }))]
}

/** Blank filter for a fresh request. */
export function localTokensFilter(range: LocalTokensFilter['range'] = '30d'): LocalTokensFilter {
  return { range }
}
