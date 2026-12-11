import { useEffect, useState } from 'react'
import { windowTitle, type UsageProvider, type UsageWindow } from '@shared/models'
import { IconButton } from '../../components/Controls'
import { HStack, Spacer } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModels } from '../../lib/observable'
import { prefs, usePref } from '../../lib/prefs'
import { useResetLine, useTr } from '../../lib/use-language'
import type { AppModel } from '../../store/app-model'
import { ProviderMascot } from './ProviderMascot'
import { isBalanceWindow, isDockCollapsed, isDockNarrow, startDockRefresh } from './usage-dock-model'
import { isOutOfDate, logins, type UsageLogin } from './usage-logins'
import { resetDate, resetDescription, untilText, windowReading } from './usage-model'
import './usage.css'

const RING_SIZE = 46
const RING_STROKE = 5
const RING_R = (RING_SIZE - RING_STROKE) / 2
const RING_CIRC = 2 * Math.PI * RING_R

function ringColor(remaining: number): string {
  if (remaining <= 20) return 'var(--danger)'
  if (remaining <= 50) return 'var(--warning)'
  return 'var(--added)'
}

/** Compact bottom-right persistent donut-ring Usage dock on the main Bots view. */
export function UsageDock({ app, windowWidth, sidebarWidth }: { app: AppModel; windowWidth: number; sidebarWidth: number }) {
  const tr = useTr()
  const [userCollapsed, setUserCollapsed] = usePref(prefs.usageDockCollapsed)
  const [manualOverride, setManualOverride] = useState(false)
  const stores = app.computers.flatMap((c) => app.store(c.id) ?? [])
  useModels(stores)

  const onlineStores = stores.filter((s) => s.connection.kind === 'online')
  const providers = onlineStores.flatMap((s) => s.usage.providers)

  useEffect(() => {
    const refreshAll = () => {
      for (const s of app.computers.flatMap((c) => app.store(c.id) ?? [])) {
        if (s.connection.kind === 'online') void s.refreshUsage()
      }
    }
    return startDockRefresh(refreshAll)
  }, [app])

  const narrow = isDockNarrow(windowWidth, sidebarWidth)
  const collapsed = isDockCollapsed(userCollapsed, narrow, manualOverride)

  const toggle = () => {
    if (narrow) {
      setManualOverride((v) => !v)
    } else {
      setUserCollapsed(!userCollapsed)
    }
  }

  const refreshNow = () => {
    for (const s of onlineStores) void s.refreshUsage()
  }

  // Pair 2-window providers (Claude Code, Codex) side by side on top; 4-window providers (Antigravity) span full row below.
  const pairProviders = providers.filter((p) => (p.windows?.length ?? 0) <= 2)
  const wideProviders = providers.filter((p) => (p.windows?.length ?? 0) > 2)

  return (
    <aside className={`usage-dock-wrap ${collapsed ? 'usage-dock-collapsed' : ''}`} aria-label={tr('Usage')}>
      {collapsed ? (
        <div className="usage-dock-rail">
          <IconButton title={tr('Usage')} icon="chevron.left" size={24} onClick={toggle} />
        </div>
      ) : (
        <div className="usage-dock-card">
          <HStack gap={4} className="usage-dock-header">
            <Text size="footnote" weight="semibold" tone="text" truncate>{tr('Usage')}</Text>
            <Spacer />
            <IconButton title={tr('Refresh')} icon="arrow.clockwise" size={22} onClick={refreshNow} />
            <IconButton title={tr('Hide')} icon="chevron.right" size={22} onClick={toggle} />
          </HStack>
          <div className="usage-dock-body">
            {providers.length === 0 ? (
              <Text size="caption" tone="secondary">{tr('No usage information yet.')}</Text>
            ) : (
              <>
                {pairProviders.length > 0 ? (
                  <div className="usage-dock-pair-row">
                    {pairProviders.map((provider) => (
                      <DockProvider key={provider.id} provider={provider} columns={2} />
                    ))}
                  </div>
                ) : null}
                {wideProviders.map((provider) => (
                  <DockProvider key={provider.id} provider={provider} columns={4} />
                ))}
              </>
            )}
          </div>
        </div>
      )}
    </aside>
  )
}

function DockProvider({ provider, columns }: { provider: UsageProvider; columns: 2 | 4 }) {
  const [style] = usePref(prefs.usageIconStyle)
  return (
    <div className={`usage-dock-provider ${columns === 4 ? 'usage-dock-provider-wide' : ''}`}>
      <div className="usage-dock-group-title">
        <ProviderMascot provider={provider} size={13} style={style} />
        <Text size="caption" weight="semibold" tone="text" truncate>{provider.name}</Text>
      </div>
      {logins(provider).map((login) => (
        <DockLogin
          key={login.id ?? ''}
          login={login}
          named={!!provider.loginProfiles?.length}
          columns={columns}
        />
      ))}
    </div>
  )
}

function DockLogin({ login, named, columns }: { login: UsageLogin; named: boolean; columns: 2 | 4 }) {
  const tr = useTr()
  return (
    <>
      {named ? <Text as="div" size={10} tone="secondary" className="usage-dock-sub">{login.name ?? tr('Default login profile')}</Text> : null}
      {login.windows.length === 0 ? (
        <Text as="div" size={10} tone="secondary" className="usage-dock-sub">{tr('No reading yet')}</Text>
      ) : (
        <div className={`usage-dock-rings cols-${columns}`}>
          {login.windows.map((w) => <DockRing key={w.id} window={w} />)}
        </div>
      )}
      {isOutOfDate(login) ? <Text as="div" size={10} tone="secondary" className="usage-dock-sub">{tr('Out of date')}</Text> : null}
    </>
  )
}

function DockRing({ window: w }: { window: UsageWindow }) {
  const tr = useTr()
  const resetLine = useResetLine()
  const fullReset = resetDescription(w)
  const d = resetDate(w)
  const shortReset = d ? untilText(d) : ''
  const label = tr(windowTitle(w))
  const tooltip = `${label} · ${windowReading(w, tr)}${fullReset ? ` · ${resetLine(fullReset)}` : ''}`

  if (isBalanceWindow(w)) {
    return (
      <div className="usage-dock-ring-item" title={tooltip}>
        <div className="usage-dock-balance">
          <Text size={10} weight="semibold" tone="text" tabular truncate>{w.text}</Text>
        </div>
        <Text size={10} tone="secondary" truncate className="usage-dock-ring-label">{label}</Text>
        <Text size={9.5} tone="tertiary" className="usage-dock-ring-reset">{shortReset}</Text>
      </div>
    )
  }

  const remaining = Math.min(100, Math.max(0, 100 - w.percent))
  const displayPct = Math.round(remaining)
  const offset = RING_CIRC * (1 - remaining / 100)
  const color = ringColor(remaining)

  return (
    <div className="usage-dock-ring-item" title={tooltip}>
      <div className="usage-dock-ring-svg-wrap" role="progressbar" aria-valuenow={displayPct} aria-valuemin={0} aria-valuemax={100} aria-label={`${label} ${displayPct}% left`}>
        <svg width={RING_SIZE} height={RING_SIZE} viewBox={`0 0 ${RING_SIZE} ${RING_SIZE}`}>
          <circle
            cx={RING_SIZE / 2}
            cy={RING_SIZE / 2}
            r={RING_R}
            fill="none"
            stroke="var(--bubble-agent)"
            strokeWidth={RING_STROKE}
          />
          {remaining > 0 ? (
            <circle
              cx={RING_SIZE / 2}
              cy={RING_SIZE / 2}
              r={RING_R}
              fill="none"
              stroke={color}
              strokeWidth={RING_STROKE}
              strokeLinecap="round"
              strokeDasharray={RING_CIRC}
              strokeDashoffset={offset}
              transform={`rotate(-90 ${RING_SIZE / 2} ${RING_SIZE / 2})`}
            />
          ) : null}
        </svg>
        <Text size={11} weight="semibold" tone="text" tabular className="usage-dock-ring-pct">{displayPct}%</Text>
      </div>
      <Text size={10} tone="secondary" truncate className="usage-dock-ring-label">{label}</Text>
      <Text size={9.5} tone="tertiary" className="usage-dock-ring-reset">{shortReset}</Text>
    </div>
  )
}
