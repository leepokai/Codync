import { useMemo, useState } from 'react'
import type { LocalTokens, LocalTokensFilter, LocalTokensTotals } from '@shared/models'
import { ChoicePicker, SegmentedChoice, Switch } from '../../components/Controls'
import { TextInput } from '../../components/Primitives'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { agentOptions, filterRows, formatCost, formatTokens, LOCAL_TOKEN_RANGES, modelOptions } from './local-tokens'
import '../settings/settings.css'

function dateInput(ms: number | undefined): string {
  return ms ? new Date(ms).toISOString().slice(0, 10) : ''
}

function TotalsLine({ totals, label }: { totals: LocalTokensTotals; label: string }) {
  const tr = useTr()
  const cost = formatCost(totals)
  return (
    <VStack gap={6} align="stretch" data-local-tokens-total={label}>
      <Text size="body" weight="semibold" tone="text">{tr(label)}</Text>
      <HStack gap={12} wrap>
        <Text tone="secondary" truncate>{tr('Input')}: {formatTokens(totals.input)}</Text>
        <Text tone="secondary" truncate>{tr('Cached')}: {formatTokens(totals.cachedInput)}</Text>
        <Text tone="secondary" truncate>{tr('Output')}: {formatTokens(totals.output)}</Text>
        <Text tone="secondary" truncate>{tr('Total')}: {formatTokens(totals.total)}</Text>
        <Text tone="secondary" truncate>{tr('Requests')}: {formatTokens(totals.requests)}</Text>
        <Text tone="secondary" truncate>{tr('Sessions')}: {totals.sessions}</Text>
        {cost ? <Text tone="secondary" truncate>{tr('Reported cost')}: {cost}</Text> : null}
      </HStack>
    </VStack>
  )
}

/** Observed local agent/model token usage, kept apart from the plan/quota card above it. */
export function LocalTokensSection({ local, onOptIn, onFilter }: {
  local: LocalTokens
  onOptIn: (id: string, enabled: boolean) => void
  onFilter: (filter: LocalTokensFilter) => void
}) {
  const tr = useTr()
  const [from, setFrom] = useState('')
  const [to, setTo] = useState('')
  const rows = useMemo(() => filterRows(local), [local])
  const agents = useMemo(() => agentOptions(local), [local])
  const models = useMemo(() => modelOptions(local), [local])
  const range = local.filter.range === 'custom' ? 'custom' : local.filter.range
  const anyEnabled = local.agents.some((a) => a.enabled)

  const setRange = (next: string) => {
    if (next === 'custom') {
      const today = new Date().toISOString().slice(0, 10)
      setFrom((current) => current || dateInput(local.filter.fromMs) || today)
      setTo((current) => current || dateInput(local.filter.toMs) || today)
      onFilter({ ...local.filter, range: 'custom', fromMs: Date.parse(`${from || today}T00:00:00Z`), toMs: Date.parse(`${to || today}T23:59:59Z`) })
    } else {
      onFilter({ ...local.filter, range: next, fromMs: undefined, toMs: undefined })
    }
  }

  return (
    <VStack gap={10} align="stretch" className="settings-usage-tokens" data-local-tokens="section">
      <HStack gap={8}>
        <Text size="body" weight="semibold" tone="text">{tr('Observed token usage')}</Text>
        <Text tone="secondary" truncate>{tr('Local CLI sessions · separate from plan limits')}</Text>
      </HStack>
      <VStack gap={6} align="stretch" className="settings-usage-card settings-usage-tokens-optin">
        <Text tone="secondary">{tr('Opt in per agent to read local token counts only. Prompts, chat content, credentials and file paths are never read or uploaded.')}</Text>
        {local.agents.map((agent) => (
          <HStack key={agent.id} gap={8} data-local-tokens-agent={agent.id}>
            <Switch on={agent.enabled} onChange={(on) => onOptIn(agent.id, on)} label={agent.name} className="settings-usage-switch">
              <Text tone="text">{agent.name}</Text>
            </Switch>
            <Text tone="secondary" truncate>
              {agent.enabled
                ? tr(agent.status === 'ok' ? 'Reading' : agent.status === 'corrupt' ? 'Unavailable · unreadable logs' : 'No local usage found')
                : tr('Off')}
            </Text>
          </HStack>
        ))}
      </VStack>
      <VStack gap={8} align="stretch" className="settings-usage-card settings-usage-tokens-card">
        <HStack gap={8} wrap>
          <SegmentedChoice selection={range} options={LOCAL_TOKEN_RANGES.map((r) => ({ id: r.id, label: tr(r.label) }))} onChange={setRange} />
          <ChoicePicker
            selection={local.filter.agent ?? ''}
            options={agents.map((a) => ({ id: a.id, label: tr(a.label) }))}
            onChange={(agent) => onFilter({ ...local.filter, agent: agent || undefined })}
          />
          <ChoicePicker
            selection={local.filter.model ?? ''}
            options={models.map((m) => ({ id: m.id, label: m.label }))}
            onChange={(model) => onFilter({ ...local.filter, model: model || undefined })}
          />
        </HStack>
        {range === 'custom' ? (
          <HStack gap={8} wrap>
            <TextInput type="date" aria-label={tr('From date')} value={from || dateInput(local.filter.fromMs)} onChange={(e) => {
              setFrom(e.target.value)
              onFilter({ ...local.filter, fromMs: Date.parse(`${e.target.value}T00:00:00Z`), toMs: Date.parse(`${to || dateInput(local.filter.toMs) || e.target.value}T23:59:59Z`) })
            }} />
            <TextInput type="date" aria-label={tr('To date')} value={to || dateInput(local.filter.toMs)} onChange={(e) => {
              setTo(e.target.value)
              onFilter({ ...local.filter, toMs: Date.parse(`${e.target.value}T23:59:59Z`), fromMs: Date.parse(`${from || dateInput(local.filter.fromMs) || e.target.value}T00:00:00Z`) })
            }} />
          </HStack>
        ) : null}
        {!anyEnabled ? (
          <Text tone="secondary">{tr('No agent opted in. Turn on an agent above to see observed token counts.')}</Text>
        ) : rows.length === 0 ? (
          <Text tone="secondary">{tr('No local token usage in this range. An unknown field is never shown as zero.')}</Text>
        ) : (
          <VStack gap={10} align="stretch">
            {local.summary && !local.filter.agent && !local.filter.model ? <TotalsLine totals={local.summary} label="Combined total" /> : null}
            {rows.map((row, index) => (
              <VStack key={`${row.agent}:${row.provider ?? ''}:${row.model ?? ''}:${index}`} gap={4} align="stretch" data-local-tokens-row={row.model ?? row.agent}>
                <HStack gap={8}>
                  <Text tone="text" weight="semibold">{row.agentName}</Text>
                  {row.provider ? <Text tone="secondary" truncate>{row.provider}</Text> : null}
                  {row.model ? <Text tone="secondary" truncate>{row.model}</Text> : null}
                </HStack>
                <HStack gap={12} wrap>
                  <Text tone="secondary" truncate>{tr('Input')}: {formatTokens(row.input)}</Text>
                  <Text tone="secondary" truncate>{tr('Cached')}: {formatTokens(row.cachedInput)}</Text>
                  <Text tone="secondary" truncate>{tr('Output')}: {formatTokens(row.output)}</Text>
                  <Text tone="secondary" truncate>{tr('Total')}: {formatTokens(row.total)}</Text>
                  <Text tone="secondary" truncate>{tr('Requests')}: {formatTokens(row.requests)}</Text>
                  <Text tone="secondary" truncate>{tr('Sessions')}: {row.sessions}</Text>
                  {formatCost(row) ? <Text tone="secondary" truncate>{tr('Reported cost')}: {formatCost(row)}</Text> : null}
                </HStack>
              </VStack>
            ))}
          </VStack>
        )}
      </VStack>
    </VStack>
  )
}
