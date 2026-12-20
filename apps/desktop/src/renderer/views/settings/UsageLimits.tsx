import { useEffect, useRef, useState, type ReactNode } from 'react'
import { windowTitle, type Usage, type UsageProvider, type UsageWindow } from '@shared/models'
import { billedLine, normalizeUsageInsight, type UsageInsight } from '@shared/context-insight'
import { fill } from '@shared/fill'
import { IconButton, Reveal, SegmentedChoice } from '../../components/Controls'
import { HStack, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { prefs, usePref } from '../../lib/prefs'
import { useResetLine, useTr } from '../../lib/use-language'
import type { BotStore } from '../../store/bot-store'
import { ProviderMascot } from '../usage/ProviderMascot'
import { UsageBar } from '../usage/UsageBar'
import { isOutOfDate, logins, type UsageLogin } from '../usage/usage-logins'
import { providerTintCSS, resetDescription } from '../usage/usage-model'
import { UsageChooser } from './UsageChooser'
import './settings.css'

/** Every provider seen, in the order the host gives, so that one turned off can still fold away; and the ones the page opened with. */
function useProvidersSeen({ providers, services }: Usage) {
  const seen = useRef(new Map<string, UsageProvider>())
  const atFirst = useRef(new Set(providers.map((p) => p.id)))
  for (const provider of providers) seen.current.set(provider.id, provider)
  const rank = (id: string) => {
    const at = services?.findIndex((s) => s.id === id) ?? -1
    return at < 0 ? Number.MAX_SAFE_INTEGER : at
  }
  return { seen: [...seen.current.values()].sort((a, b) => rank(a.id) - rank(b.id)), atFirst: atFirst.current }
}

/** One computer's usage: its name, what its agents have used, and behind a button which agents show and in what order. */
export function UsageSection({ title, usage, store, onShown, onOrder }: {
  title: ReactNode
  usage: Usage
  store: BotStore
  onShown: (id: string, shown: boolean) => void
  onOrder: (ids: string[]) => Promise<void>
}) {
  const tr = useTr()
  const [editing, setEditing] = useState(false)
  const canEdit = !!usage.services?.length
  return (
    <VStack gap={10}>
      <HStack gap={6} className="settings-usage-computer">
        {title}
        <Spacer />
        {canEdit ? (
          <IconButton
            title={tr(editing ? 'Done' : 'Choose and arrange')}
            icon={editing ? 'checkmark' : 'slider.horizontal.3'}
            onClick={() => setEditing(!editing)}
          />
        ) : null}
      </HStack>
      {editing ? <UsageChooser usage={usage} onShown={onShown} onOrder={onOrder} /> : <UsageLimits usage={usage} store={store} />}
    </VStack>
  )
}

/** Tokens and cache of the last 1, 7 or 30 days, then every limit as a bar under its provider. */
function UsageLimits({ usage, store }: { usage: Usage; store: BotStore }) {
  const tr = useTr()
  const { seen, atFirst } = useProvidersSeen(usage)
  const [days, setDays] = useState<'1' | '7' | '30'>('7')
  const [insight, setInsight] = useState<UsageInsight | null>(null)
  useEffect(() => {
    const client = store.client
    if (!client) return
    let current = true
    void client.call('usageInsight', { days: Number(days) }).then(
      (raw) => {
        if (current) setInsight(normalizeUsageInsight(raw))
      },
      () => {
        if (current) setInsight(null)
      },
    )
    return () => {
      current = false
    }
  }, [store.client, days])
  return (
    <VStack gap={10} align="stretch">
      {insight && insight.turns > 0 ? (
        <div className="settings-usage-card settings-usage-tokens fade-in">
          <VStack gap={10} align="stretch">
            <HStack gap={8}>
              <Text size="body" weight="semibold" tone="text" grow>{tr('Tokens')}</Text>
              <SegmentedChoice
                selection={days}
                options={[{ id: '1', label: 'Today' }, { id: '7', label: '7 days' }, { id: '30', label: '30 days' }]}
                onChange={setDays}
              />
            </HStack>
            <Text size="body" tone="text">{fill(tr('{count} turns'), { count: String(insight.turns) })}</Text>
            <Text size="footnote" tone="secondary" tabular>{fill(tr('{used} billed input'), { used: billedLine(insight) })}</Text>
            {insight.hitRate != null ? <Text size="footnote" tone="secondary" tabular>{fill(tr('{percent}% cache hit'), { percent: String(Math.round(insight.hitRate * 100)) })}</Text> : null}
          </VStack>
        </div>
      ) : null}
      {usage.providers.length === 0 ? <Text tone="secondary">{tr('No usage information yet.')}</Text> : (
        <div className="settings-usage-card fade-in">
          {seen.map((provider) => (
            <Reveal key={provider.id} show={usage.providers.some((p) => p.id === provider.id)} animateOnMount={!atFirst.has(provider.id)}>
              <ProviderLimits provider={provider} />
            </Reveal>
          ))}
        </div>
      )}
    </VStack>
  )
}

function ProviderLimits({ provider }: { provider: UsageProvider }) {
  const [style] = usePref(prefs.usageIconStyle)
  return (
    <VStack gap={12} className="settings-usage-provider">
      <HStack gap={8}>
        <ProviderMascot provider={provider} size={18} style={style} />
        <Text size="body" weight="semibold" tone="text">{provider.name}</Text>
      </HStack>
      {logins(provider).map((login) => (
        <LoginLimits key={login.id ?? ''} login={login} named={!!provider.loginProfiles?.length} providerId={provider.id} />
      ))}
    </VStack>
  )
}

/** A login's limits, marked when its last check failed; under its name when the agent has several logins. */
function LoginLimits({ login, named, providerId }: { login: UsageLogin; named: boolean; providerId: string }) {
  const tr = useTr()
  const limits = (
    <>
      {login.windows.map((w) => <WindowLimit key={w.id} window={w} providerId={providerId} />)}
      {isOutOfDate(login) ? <Text tone="secondary">{tr('Out of date')}</Text> : null}
    </>
  )
  if (!named) return limits
  return (
    <VStack gap={8} align="stretch" className="settings-usage-login">
      <Text tone="secondary" truncate>{login.name ?? tr('Default login profile')}</Text>
      {limits}
      {login.windows.length ? null : <Text tone="secondary">{tr('No reading yet')}</Text>}
    </VStack>
  )
}

/** A limit's name and when it resets, how much is used, and under them the bar; or the note an agent gives instead. */
function WindowLimit({ window: w, providerId }: { window: UsageWindow; providerId: string }) {
  const resetLine = useResetLine()
  const tr = useTr()
  return (
    <VStack gap={6} align="stretch">
      <HStack gap={8}>
        <Text tone="text" truncate>{tr(windowTitle(w))}</Text>
        {w.text ? (
          <Text tone="secondary" truncate grow className="settings-usage-note">{w.text}</Text>
        ) : (
          <>
            <Text tone="secondary" truncate grow>{resetLine(resetDescription(w) ?? '')}</Text>
            <Text tone="text" weight="medium" tabular>{Math.round(w.percent)}%</Text>
          </>
        )}
      </HStack>
      {w.text ? null : <UsageBar percent={w.percent} tint={providerTintCSS(providerId)} />}
    </VStack>
  )
}
