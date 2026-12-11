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
import { isOutOfDate, logins, type UsageLogin } from './usage-logins'
import { resetDate, resetDescription, untilText, windowReading } from './usage-model'
import './usage.css'

const STORAGE_KEY = 'codync.usageDock.collapsed'
const NARROW_WIDTH = 1024
const REFRESH_MS = 60_000
const RING_SIZE = 46
const RING_STROKE = 5
const RING_R = (RING_SIZE - RING_STROKE) / 2
const RING_CIRC = 2 * Math.PI * RING_R

function readCollapsed(): boolean {
  try {
    return localStorage.getItem(STORAGE_KEY) === '1'
  } catch {
    return false
  }
}

function saveCollapsed(collapsed: boolean) {
  try {
    localStorage.setItem(STORAGE_KEY, collapsed ? '1' : '0')
  } catch {
    // Ignore storage quota or private-mode errors.
  }
}

function ringColor(remaining: number): string {
  if (remaining <= 20) return 'var(--danger)'
  if (remaining <= 50) return 'var(--warning)'
  return '#22c55e'
}

/** Compact bottom-right persistent donut-ring Usage dock on the main Bots view. */
export function UsageDock({ app, windowWidth }: { app: AppModel; windowWidth: number }) {
  const tr = useTr()
  const [userCollapsed, setUserCollapsed] = useState(readCollapsed)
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
    refreshAll()
    const timer = setInterval(refreshAll, REFRESH_MS)
    return () => clearInterval(timer)
  }, [app])

  const narrow = windowWidth > 0 && windowWidth < NARROW_WIDTH
  const collapsed = narrow ? !manualOverride : userCollapsed

  const toggle = () => {
    if (narrow) {
      setManualOverride((v) => !v)
    } else {
      const next = !userCollapsed
      setUserCollapsed(next)
      saveCollapsed(next)
    }
  }

  const refreshNow = () => {
    for (const s of onlineStores) void s.refreshUsage()
  }

  if (collapsed) {
    return (
      <aside className="usage-dock-wrap usage-dock-collapsed" aria-label={tr('Usage')}>
        <IconButton title={tr('Usage')} icon="chevron.left" size={24} onClick={toggle} />
      </aside>
    )
  }

  // Pair 2-window providers (Claude Code, Codex) side by side on top; 4-window providers (Antigravity) span full row below.
  const pairProviders = providers.filter((p) => (p.windows?.length ?? 0) <= 2)
  const wideProviders = providers.filter((p) => (p.windows?.length ?? 0) > 2)

  return (
    <aside className="usage-dock-wrap" aria-label={tr('Usage')}>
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
    </aside>
  )
}

function DockProvider({ provider, columns }: { provider: UsageProvider; columns: 2 | 4 }) {
  const [style] = usePref(prefs.usageIconStyle)
  return (
    <div className={`usage-dock-provider ${columns === 4 ? 'usage-dock-provider-wide' : ''}`}>
      <div className="usage-dock-group-title">
        <ProviderMascot provider={provider} size={13} style={style} />
        <span className="usage-dock-group-name">{provider.name}</span>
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
      {named ? <div className="usage-dock-sub">{login.name ?? tr('Default login profile')}</div> : null}
      {login.windows.length === 0 ? (
        <div className="usage-dock-sub">{tr('No reading yet')}</div>
      ) : (
        <div className={`usage-dock-rings cols-${columns}`}>
          {login.windows.map((w) => <DockRing key={w.id} window={w} />)}
        </div>
      )}
      {isOutOfDate(login) ? <div className="usage-dock-sub">{tr('Out of date')}</div> : null}
    </>
  )
}

function DockRing({ window: w }: { window: UsageWindow }) {
  const tr = useTr()
  const resetLine = useResetLine()
  const fullReset = resetDescription(w)
  const d = resetDate(w)
  const shortReset = d ? untilText(d) : ''
  const remaining = Math.min(100, Math.max(0, 100 - w.percent))
  const displayPct = Math.round(remaining)
  const label = tr(windowTitle(w))
  const tooltip = `${label} · ${windowReading(w, tr)}${fullReset ? ` · ${resetLine(fullReset)}` : ''}`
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
        <span className="usage-dock-ring-pct">{displayPct}%</span>
      </div>
      <span className="usage-dock-ring-label">{label}</span>
      <span className="usage-dock-ring-reset">{shortReset}</span>
    </div>
  )
}
